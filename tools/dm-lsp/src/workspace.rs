//! Workspace indexing, symbol resolution, hover, completion and diagnostics
//! backed directly by `dmrun-lang`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;
use dm::ast::{
    Expression, InputType, Parameter, ProcDeclKind, Spanned, Statement, Term, VarType, VarTypeFlags,
};
use dm::constants::{ConstFn, Constant};
use dm::objtree::{ObjectTree, ProcDeclaration, ProcRef, ProcReturnType, ProcValue, TypeRef, TypeVar};
use dm::preprocessor::Define;
use dm::{FileId, FileList, Location, Severity};
use serde::Serialize;
use serde_json::{json, Value};
use url::Url;

/// Canonicalize a path if it exists on disk, otherwise return an absolute path.
pub fn normalize_path(path: &Path) -> PathBuf {
    if let Ok(canon) = path.canonicalize() {
        return canon;
    }
    if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    }
}

/// Convert a filesystem path to a `file://` URI string.
pub fn path_to_uri(path: &Path) -> Option<String> {
    let abs = normalize_path(path);
    Url::from_file_path(abs).ok().map(|u| u.to_string())
}

/// Convert a `file://` URI string to a normalized `PathBuf`.
pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let url = Url::parse(uri).ok()?;
    let path = url.to_file_path().ok()?;
    Some(normalize_path(&path))
}

/// Auto-discover the primary `.dme` environment file under `root`.
pub fn discover_dme(root: &Path) -> Option<PathBuf> {
    let root = normalize_path(root);
    if root.is_file() && root.extension().is_some_and(|e| e.eq_ignore_ascii_case("dme")) {
        return Some(root);
    }
    let preferred_name = root
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| format!("{s}.dme"));

    let pick_from = |dir: &Path| -> Option<PathBuf> {
        let entries = fs::read_dir(dir).ok()?;
        let mut dmes: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dme")))
            .collect();
        if dmes.is_empty() {
            return None;
        }
        dmes.sort();
        if let Some(pref) = &preferred_name {
            if let Some(found) = dmes
                .iter()
                .find(|p| p.file_name().and_then(|s| s.to_str()) == Some(pref.as_str()))
            {
                return Some(normalize_path(found));
            }
        }
        if let Some(found) = dmes
            .iter()
            .find(|p| p.file_name().and_then(|s| s.to_str()) == Some("tgstation.dme"))
        {
            return Some(normalize_path(found));
        }
        Some(normalize_path(&dmes[0]))
    };

    if let Some(found) = pick_from(&root) {
        return Some(found);
    }

    // Fall back to one directory level deep (skipping build/VCS dirs).
    let entries = fs::read_dir(&root).ok()?;
    let mut subdirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && !matches!(
                    p.file_name().and_then(|s| s.to_str()),
                    Some("target" | ".git" | "node_modules" | "data")
                )
        })
        .collect();
    subdirs.sort();
    for subdir in subdirs {
        if let Some(found) = pick_from(&subdir) {
            return Some(found);
        }
    }
    None
}

/// Read `"defines"` from `dmrun.json` alongside the `.dme` if present.
pub fn load_dmrun_defines(dme_dir: &Path) -> Vec<(String, String)> {
    let config_path = dme_dir.join("dmrun.json");
    let Ok(text) = fs::read_to_string(&config_path) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    let Some(arr) = json.get("defines").and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(Value::as_str)
        .map(parse_define_arg)
        .collect()
}

/// Parse a `NAME` or `NAME=VALUE` define string.
pub fn parse_define_arg(spec: &str) -> (String, String) {
    match spec.split_once('=') {
        Some((name, value)) => (name.trim().to_owned(), value.to_owned()),
        None => (spec.trim().to_owned(), String::new()),
    }
}

/// Summary statistics from indexing a DM environment.
#[derive(Debug, Clone, Serialize)]
pub struct IndexStats {
    pub dme_path: String,
    pub files: usize,
    pub types: usize,
    pub procs: usize,
    pub vars: usize,
    pub macros: usize,
    pub user_macros: usize,
    pub symbols: usize,
    pub diagnostics: usize,
    pub errors: usize,
    pub warnings: usize,
    pub elapsed_ms: f64,
}

#[derive(Debug, Clone)]
pub struct DiagnosticNoteEntry {
    pub path: Option<PathBuf>,
    pub line: u32,
    pub column: u32,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct DiagnosticEntry {
    pub path: PathBuf,
    pub line: u32,
    pub column: u32,
    pub severity: Severity,
    pub message: String,
    pub notes: Vec<DiagnosticNoteEntry>,
}

#[derive(Debug, Clone)]
pub struct MacroInfo {
    pub name: String,
    pub location: Location,
    pub path: Option<PathBuf>,
    pub signature: String,
    pub is_builtin: bool,
    pub is_function: bool,
}

#[derive(Debug, Clone)]
pub struct LocalVarInfo {
    pub name: String,
    pub type_path: Vec<String>,
    pub location: Location,
    pub is_param: bool,
    pub input_type: Option<InputType>,
}

#[derive(Debug, Clone)]
pub struct ProcRange {
    pub type_path: String,
    pub proc_name: String,
    pub kind: ProcDeclKind,
    pub is_override: bool,
    pub start_line: u32,
    pub start_col: u16,
    pub end_line: u32,
    pub params: Vec<String>,
    pub locals: Vec<LocalVarInfo>,
}

impl ProcRange {
    pub fn qualified_name(&self) -> String {
        let kind_str = match self.kind {
            ProcDeclKind::Proc => "proc",
            ProcDeclKind::Verb => "verb",
        };
        if self.type_path.is_empty() {
            format!("/{kind_str}/{}", self.proc_name)
        } else {
            format!("{}/{kind_str}/{}", self.type_path, self.proc_name)
        }
    }

    pub fn trace_pattern(&self) -> String {
        if self.type_path.is_empty() {
            format!("/{}", self.proc_name)
        } else {
            format!("{}/{}", self.type_path, self.proc_name)
        }
    }
}

/// LSP `SymbolKind` integer values.
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum SymbolKind {
    Class = 5,
    Method = 6,
    Field = 8,
    Function = 12,
    Variable = 13,
    Constant = 14,
}

#[derive(Debug, Clone)]
pub struct IndexedSymbol {
    pub name: String,
    pub detail: String,
    pub kind: SymbolKind,
    pub container: String,
    pub path: PathBuf,
    pub start_line: u32,
    pub start_col: u32,
    pub end_line: u32,
    pub end_col: u32,
}

/// Complete indexed view of a DM environment.
pub struct WorkspaceIndex {
    pub dme_path: PathBuf,
    pub env_dir: PathBuf,
    pub tree: ObjectTree,
    pub files: FileList,
    pub file_paths: HashMap<FileId, PathBuf>,
    pub path_to_file_id: HashMap<PathBuf, FileId>,
    pub diagnostics: HashMap<PathBuf, Vec<DiagnosticEntry>>,
    pub macros: HashMap<String, MacroInfo>,
    pub file_symbols: HashMap<PathBuf, Vec<IndexedSymbol>>,
    pub all_symbols: Vec<IndexedSymbol>,
    pub proc_ranges_by_file: HashMap<PathBuf, Vec<ProcRange>>,
    pub included_files: Vec<PathBuf>,
    pub stats: IndexStats,
}

impl WorkspaceIndex {
    /// Parse and index `dme_path` with optional preprocessor defines and
    /// in-memory unsaved buffer overlays.
    pub fn build(
        dme_path: &Path,
        defines: &[(String, String)],
        overlays: &HashMap<PathBuf, String>,
    ) -> Result<Self> {
        let start = Instant::now();
        let dme_path = normalize_path(dme_path);
        let env_dir = dme_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();

        let ctx = dm::Context::default();
        let byte_overlays: HashMap<PathBuf, Vec<u8>> = overlays
            .iter()
            .map(|(p, text)| (p.clone(), text.as_bytes().to_vec()))
            .collect();

        let mut pp = dm::preprocessor::Preprocessor::with_overlays(
            &ctx,
            dme_path.clone(),
            true,
            byte_overlays,
        )
        .map_err(|e| anyhow::anyhow!("failed to open {}: {}", dme_path.display(), e.description()))?;

        // Apply dmrun.json defines first, then explicit CLI/LSP defines.
        let mut seen_defs = HashSet::new();
        for (name, val) in defines {
            seen_defs.insert(name.clone());
            pp.define(name, val);
        }
        for (name, val) in load_dmrun_defines(&env_dir) {
            if seen_defs.insert(name.clone()) {
                pp.define(&name, &val);
            }
        }

        let tree = dm::parser::parse(&ctx, dm::indents::IndentProcessor::new(&ctx, pp.by_ref()));
        let files = ctx.clone_file_list();
        let raw_errors = ctx.take_errors();
        let deps = pp.take_dependencies();

        let mut file_paths = HashMap::new();
        let mut path_to_file_id = HashMap::new();
        for (id, registered) in files.iter_with_ids() {
            let abs = if registered.is_absolute() {
                normalize_path(registered)
            } else {
                normalize_path(&env_dir.join(registered))
            };
            path_to_file_id.insert(abs.clone(), id);
            file_paths.insert(id, abs);
        }

        let included_files: Vec<PathBuf> = deps
            .as_ref()
            .map(|d| d.included_files().map(normalize_path).collect())
            .unwrap_or_else(|| file_paths.values().cloned().collect());

        // Diagnostics grouped by canonical file path.
        let mut diagnostics: HashMap<PathBuf, Vec<DiagnosticEntry>> = HashMap::new();
        let mut error_count = 0usize;
        let mut warning_count = 0usize;
        let total_diagnostics = raw_errors.len();
        for err in raw_errors {
            match err.severity() {
                Severity::Error => error_count += 1,
                Severity::Warning => warning_count += 1,
                Severity::Info | Severity::Hint => {}
            }
            let loc = err.location();
            let path = file_paths
                .get(&loc.file)
                .cloned()
                .unwrap_or_else(|| dme_path.clone());
            let notes = err
                .notes()
                .iter()
                .map(|note| DiagnosticNoteEntry {
                    path: file_paths.get(&note.location.file).cloned(),
                    line: note.location.line.saturating_sub(1),
                    column: note.location.column.saturating_sub(1) as u32,
                    message: note.description.clone(),
                })
                .collect();
            diagnostics.entry(path.clone()).or_default().push(DiagnosticEntry {
                path,
                line: loc.line.saturating_sub(1),
                column: loc.column.saturating_sub(1) as u32,
                severity: err.severity(),
                message: err.description().to_owned(),
                notes,
            });
        }

        // Macros from the preprocessor.
        let mut macros = HashMap::new();
        let mut file_symbols: HashMap<PathBuf, Vec<IndexedSymbol>> = HashMap::new();
        let mut all_symbols: Vec<IndexedSymbol> = Vec::new();
        let mut user_macros = 0usize;

        for (name, (loc, def)) in pp.defines().iter() {
            let is_builtin = loc.is_builtins();
            let path = file_paths.get(&loc.file).cloned();
            let signature = def.display_with_name(name).to_string();
            let is_function = matches!(def, Define::Function { .. });
            if !is_builtin {
                user_macros += 1;
                if let Some(p) = &path {
                    let line0 = loc.line.saturating_sub(1);
                    let col0 = loc.column.saturating_sub(1) as u32;
                    let sym = IndexedSymbol {
                        name: name.to_owned(),
                        detail: signature.clone(),
                        kind: SymbolKind::Constant,
                        container: "(macro)".to_owned(),
                        path: p.clone(),
                        start_line: line0,
                        start_col: col0,
                        end_line: line0,
                        end_col: col0 + name.len() as u32,
                    };
                    file_symbols.entry(p.clone()).or_default().push(sym.clone());
                    all_symbols.push(sym);
                }
            }
            macros.insert(
                name.to_owned(),
                MacroInfo {
                    name: name.to_owned(),
                    location: *loc,
                    path,
                    signature,
                    is_builtin,
                    is_function,
                },
            );
        }

        // Walk the ObjectTree to index types, vars, procs, and proc line ranges.
        let mut types_count = 0usize;
        let mut procs_count = 0usize;
        let mut vars_count = 0usize;
        let mut proc_ranges_by_file: HashMap<PathBuf, Vec<ProcRange>> = HashMap::new();

        for ty in tree.iter_types() {
            if !ty.is_root() {
                types_count += 1;
                if !ty.location.is_builtins() {
                    if let Some(p) = file_paths.get(&ty.location.file) {
                        let line0 = ty.location.line.saturating_sub(1);
                        let col0 = ty.location.column.saturating_sub(1) as u32;
                        let sym = IndexedSymbol {
                            name: ty.path.clone(),
                            detail: ty
                                .parent_type_without_root()
                                .map(|parent| format!("extends {}", parent.path))
                                .unwrap_or_default(),
                            kind: SymbolKind::Class,
                            container: ty.parent_path_str().to_owned(),
                            path: p.clone(),
                            start_line: line0,
                            start_col: col0,
                            end_line: line0,
                            end_col: col0 + ty.name().len() as u32,
                        };
                        file_symbols.entry(p.clone()).or_default().push(sym.clone());
                        all_symbols.push(sym);
                    }
                }
            }

            let container = if ty.is_root() {
                "(global)".to_owned()
            } else {
                ty.path.clone()
            };

            for (var_name, var) in ty.vars.iter() {
                vars_count += 1;
                let loc = var
                    .declaration
                    .as_ref()
                    .map(|d| d.location)
                    .unwrap_or(var.value.location);
                if loc.is_builtins() {
                    continue;
                }
                if let Some(p) = file_paths.get(&loc.file) {
                    let line0 = loc.line.saturating_sub(1);
                    let col0 = loc.column.saturating_sub(1) as u32;
                    let is_const = var
                        .declaration
                        .as_ref()
                        .is_some_and(|d| d.var_type.flags.is_const());
                    let kind = if is_const {
                        SymbolKind::Constant
                    } else if ty.is_root() {
                        SymbolKind::Variable
                    } else {
                        SymbolKind::Field
                    };
                    let detail = format_var_detail(var_name, var);
                    let sym = IndexedSymbol {
                        name: var_name.clone(),
                        detail,
                        kind,
                        container: container.clone(),
                        path: p.clone(),
                        start_line: line0,
                        start_col: col0,
                        end_line: line0,
                        end_col: col0 + var_name.len() as u32,
                    };
                    file_symbols.entry(p.clone()).or_default().push(sym.clone());
                    all_symbols.push(sym);
                }
            }

            for (proc_name, type_proc) in ty.procs.iter() {
                let decl = type_proc
                    .declaration
                    .as_deref()
                    .or_else(|| ty.get_proc_declaration(proc_name));
                let kind = decl.map(|d| d.kind).unwrap_or(ProcDeclKind::Proc);
                for (val_idx, proc_val) in type_proc.value.iter().enumerate() {
                    procs_count += 1;
                    if proc_val.location.is_builtins() {
                        continue;
                    }
                    let Some(p) = file_paths.get(&proc_val.location.file) else {
                        continue;
                    };
                    let mut end_line = proc_val.location.line;
                    let mut locals = Vec::new();
                    for param in proc_val.parameters.iter() {
                        locals.push(LocalVarInfo {
                            name: param.name.clone(),
                            type_path: param.var_type.type_path.to_vec(),
                            location: param.location,
                            is_param: true,
                            input_type: param.input_type,
                        });
                    }
                    if let Some(block) = proc_val.code.as_deref() {
                        inspect_block(block, proc_val.location.file, &mut end_line, &mut locals);
                    }
                    let is_override = type_proc.declaration.is_none() || val_idx > 0;
                    let sig = format_proc_signature(&ty.path, proc_name, decl, proc_val);

                    let start_line0 = proc_val.location.line.saturating_sub(1);
                    let start_col0 = proc_val.location.column.saturating_sub(1) as u32;
                    let end_line0 = end_line.saturating_sub(1).max(start_line0);
                    let sym = IndexedSymbol {
                        name: proc_name.clone(),
                        detail: sig,
                        kind: if ty.is_root() {
                            SymbolKind::Function
                        } else {
                            SymbolKind::Method
                        },
                        container: container.clone(),
                        path: p.clone(),
                        start_line: start_line0,
                        start_col: start_col0,
                        end_line: end_line0,
                        end_col: if end_line0 == start_line0 {
                            start_col0 + proc_name.len() as u32
                        } else {
                            0
                        },
                    };
                    file_symbols.entry(p.clone()).or_default().push(sym.clone());
                    all_symbols.push(sym);

                    proc_ranges_by_file.entry(p.clone()).or_default().push(ProcRange {
                        type_path: ty.path.clone(),
                        proc_name: proc_name.clone(),
                        kind,
                        is_override,
                        start_line: proc_val.location.line,
                        start_col: proc_val.location.column,
                        end_line,
                        params: proc_val.parameters.iter().map(|p| p.name.clone()).collect(),
                        locals,
                    });
                }
            }
        }

        for syms in file_symbols.values_mut() {
            syms.sort_by_key(|s| (s.start_line, s.start_col, s.name.clone()));
        }
        for ranges in proc_ranges_by_file.values_mut() {
            ranges.sort_by_key(|r| (r.start_line, r.start_col));
        }

        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        let stats = IndexStats {
            dme_path: dme_path.display().to_string(),
            files: files.len(),
            types: types_count,
            procs: procs_count,
            vars: vars_count,
            macros: macros.len(),
            user_macros,
            symbols: all_symbols.len(),
            diagnostics: total_diagnostics,
            errors: error_count,
            warnings: warning_count,
            elapsed_ms,
        };

        Ok(Self {
            dme_path,
            env_dir,
            tree,
            files,
            file_paths,
            path_to_file_id,
            diagnostics,
            macros,
            file_symbols,
            all_symbols,
            proc_ranges_by_file,
            included_files,
            stats,
        })
    }

    /// Resolve a `dm::Location` into an absolute canonical `PathBuf`.
    pub fn location_path(&self, loc: Location) -> Option<&PathBuf> {
        if loc.is_builtins() {
            return None;
        }
        self.file_paths.get(&loc.file)
    }

    /// Convert a `dm::Location` into an LSP `Location` JSON object.
    pub fn to_lsp_location(&self, loc: Location, ident_len: usize) -> Option<Value> {
        let path = self.location_path(loc)?;
        let uri = path_to_uri(path)?;
        let line = loc.line.saturating_sub(1);
        let col = loc.column.saturating_sub(1) as u32;
        Some(json!({
            "uri": uri,
            "range": {
                "start": { "line": line, "character": col },
                "end": { "line": line, "character": col + ident_len as u32 }
            }
        }))
    }

    /// Find the enclosing `ProcRange` covering 1-based `line` in `path`.
    pub fn proc_at(&self, path: &Path, line_1based: u32) -> Option<&ProcRange> {
        let key = normalize_path(path);
        let ranges = self.proc_ranges_by_file.get(&key)?;
        // Pick the tightest matching range (largest start_line <= line <= end_line).
        ranges
            .iter()
            .filter(|r| line_1based >= r.start_line && line_1based <= r.end_line)
            .max_by_key(|r| r.start_line)
    }

    /// Find the first `ProcRange` matching a type/proc pattern (for DAP stack resolution).
    pub fn find_proc_location(&self, pattern: &str) -> Option<(PathBuf, &ProcRange)> {
        let normalized = pattern.trim();
        let (want_type, want_name) = match normalized.rsplit_once('/') {
            Some((t, n)) => (t, n),
            None => ("", normalized),
        };
        let want_type = want_type
            .strip_suffix("/proc")
            .or_else(|| want_type.strip_suffix("/verb"))
            .unwrap_or(want_type);

        for (path, ranges) in &self.proc_ranges_by_file {
            for r in ranges {
                if r.proc_name == want_name && r.type_path == want_type {
                    return Some((path.clone(), r));
                }
            }
        }
        // Fallback: match by proc name suffix.
        for (path, ranges) in &self.proc_ranges_by_file {
            for r in ranges {
                if r.proc_name == want_name {
                    return Some((path.clone(), r));
                }
            }
        }
        None
    }

    /// Read text for a file, preferring active editor overlays over disk.
    pub fn read_text(&self, path: &Path, overlays: &HashMap<PathBuf, String>) -> Option<String> {
        let norm = normalize_path(path);
        if let Some(text) = overlays.get(&norm) {
            return Some(text.clone());
        }
        fs::read_to_string(&norm).ok()
    }

    /// Infer the enclosing DM type path at `(path, line_1based)`.
    pub fn enclosing_type_at(
        &self,
        path: &Path,
        line_1based: u32,
        text: &str,
    ) -> (String, Option<&ProcRange>) {
        if let Some(proc_range) = self.proc_at(path, line_1based) {
            return (proc_range.type_path.clone(), Some(proc_range));
        }
        // Scan backwards through indentation levels to infer the active type header.
        let lines: Vec<&str> = text.lines().collect();
        let idx = (line_1based as usize)
            .saturating_sub(1)
            .min(lines.len().saturating_sub(1));
        if lines.is_empty() {
            return (String::new(), None);
        }
        let mut target_indent = leading_indent(lines[idx]);
        let mut segments: Vec<String> = Vec::new();
        for i in (0..=idx).rev() {
            let line = lines[i];
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with('#') {
                continue;
            }
            let ind = leading_indent(line);
            if i == idx && trimmed.starts_with('/') && !trimmed.contains('(') && !trimmed.contains('=') {
                if let Some(path_part) = extract_header_type_path(trimmed) {
                    if self.tree.find(&path_part).is_some() {
                        return (path_part, None);
                    }
                }
            }
            if ind < target_indent || (i < idx && ind == 0 && target_indent == 0 && trimmed.starts_with('/')) {
                if let Some(header) = extract_header_type_path(trimmed) {
                    if header.starts_with('/') {
                        let mut full = header.clone();
                        for seg in segments.iter().rev() {
                            if !matches!(seg.as_str(), "var" | "proc" | "verb") {
                                full.push('/');
                                full.push_str(seg);
                            }
                        }
                        if self.tree.find(&full).is_some() {
                            return (full, None);
                        }
                        if self.tree.find(&header).is_some() {
                            return (header, None);
                        }
                        break;
                    } else {
                        segments.push(header);
                    }
                }
                if ind == 0 {
                    break;
                }
                target_indent = ind;
            }
        }
        (String::new(), None)
    }

    /// Resolve `textDocument/definition` at `(path, line_0based, col_0based)`.
    pub fn goto_definition(
        &self,
        path: &Path,
        line0: u32,
        col0: u32,
        overlays: &HashMap<PathBuf, String>,
    ) -> Option<Value> {
        let text = self.read_text(path, overlays)?;
        let line_str = text.lines().nth(line0 as usize)?;

        // Special case: `#include "path/to/file.dm"`
        if let Some(inc_target) = extract_include_path(line_str, col0 as usize) {
            let base = path.parent().unwrap_or(&self.env_dir);
            let candidates = [base.join(&inc_target), self.env_dir.join(&inc_target)];
            for cand in candidates {
                if cand.is_file() {
                    if let Some(uri) = path_to_uri(&cand) {
                        return Some(json!({
                            "uri": uri,
                            "range": {
                                "start": { "line": 0, "character": 0 },
                                "end": { "line": 0, "character": 0 }
                            }
                        }));
                    }
                }
            }
        }

        let (current_type, enclosing_proc) = self.enclosing_type_at(path, line0 + 1, &text);
        let ctx = analyze_cursor(line_str, col0 as usize)?;

        match ctx {
            CursorTarget::Path { prefix, full } => {
                // Try prefix first (if user clicked on `/obj/toy` inside `/obj/toy/mech`),
                // then full path.
                for candidate in [&prefix, &full] {
                    if let Some(loc) = self.resolve_path_definition(candidate, &current_type) {
                        return Some(loc);
                    }
                }
                None
            }
            CursorTarget::Member { receiver, member } => {
                if let Some(recv_ty) = self.resolve_receiver_type(&receiver, &current_type, enclosing_proc) {
                    if let Some(loc) = self.resolve_member_definition(recv_ty, &member) {
                        return Some(loc);
                    }
                }
                self.fallback_symbol_definition(&member)
            }
            CursorTarget::Ident(ident) => {
                // 1. Macro definition
                if let Some(m) = self.macros.get(&ident) {
                    if !m.is_builtin {
                        return self.to_lsp_location(m.location, ident.len());
                    }
                }
                // 2. Local variable / parameter inside enclosing proc
                if let Some(pr) = enclosing_proc {
                    if let Some(local) = pr.locals.iter().find(|l| l.name == ident) {
                        if !local.location.is_builtins() {
                            return self.to_lsp_location(local.location, ident.len());
                        }
                    }
                }
                // 3. Member proc or var on enclosing type
                if !current_type.is_empty() {
                    if let Some(ty) = self.tree.find(&current_type) {
                        if let Some(loc) = self.resolve_member_definition(ty, &ident) {
                            return Some(loc);
                        }
                    }
                }
                // 4. Global proc or var on root
                if let Some(loc) = self.resolve_member_definition(self.tree.root(), &ident) {
                    return Some(loc);
                }
                // 5. Top-level type name (e.g. `mob`, `turf`)
                let as_abs = format!("/{ident}");
                if let Some(ty) = self.tree.find(&as_abs) {
                    if !ty.location.is_builtins() {
                        return self.to_lsp_location(ty.location, ident.len());
                    }
                }
                // 6. Workspace fallback for untyped calls
                self.fallback_symbol_definition(&ident)
            }
        }
    }

    fn resolve_path_definition(&self, raw_path: &str, current_type: &str) -> Option<Value> {
        let norm = normalize_dm_path(raw_path, current_type);
        // Check explicit `/type/proc/name`, `/type/verb/name`, `/type/var/name`
        if let Some((owner, marker, name)) = split_member_path(&norm) {
            let ty = if owner.is_empty() {
                self.tree.root()
            } else {
                self.tree.find(owner)?
            };
            return match marker {
                "proc" | "verb" => {
                    let proc_ref = ty.get_proc(name)?;
                    if !proc_ref.location.is_builtins() {
                        self.to_lsp_location(proc_ref.location, name.len())
                    } else {
                        None
                    }
                }
                "var" => {
                    let loc = ty
                        .get_var_declaration(name)
                        .map(|d| d.location)
                        .or_else(|| ty.get_value(name).map(|v| v.location))?;
                    if !loc.is_builtins() {
                        self.to_lsp_location(loc, name.len())
                    } else {
                        None
                    }
                }
                _ => None,
            };
        }
        // Check direct type path `/a/b/c`
        if let Some(ty) = self.tree.find(&norm) {
            if !ty.location.is_builtins() {
                return self.to_lsp_location(ty.location, ty.name().len());
            }
        }
        // Check shorthand proc/var path like `/mob/player/Login` or `/obj/toy/Click`
        if let Some((owner, name)) = norm.rsplit_once('/') {
            let ty = if owner.is_empty() {
                self.tree.root()
            } else {
                self.tree.find(owner)?
            };
            if let Some(loc) = self.resolve_member_definition(ty, name) {
                return Some(loc);
            }
        }
        None
    }

    fn resolve_member_definition(&self, ty: TypeRef<'_>, name: &str) -> Option<Value> {
        if let Some(proc_ref) = ty.get_proc(name) {
            if !proc_ref.location.is_builtins() {
                return self.to_lsp_location(proc_ref.location, name.len());
            }
        }
        if let Some(decl) = ty.get_var_declaration(name) {
            if !decl.location.is_builtins() {
                return self.to_lsp_location(decl.location, name.len());
            }
        }
        if let Some(val) = ty.get_value(name) {
            if !val.location.is_builtins() {
                return self.to_lsp_location(val.location, name.len());
            }
        }
        None
    }

    fn fallback_symbol_definition(&self, ident: &str) -> Option<Value> {
        let sym = self.all_symbols.iter().find(|s| s.name == ident)?;
        let uri = path_to_uri(&sym.path)?;
        Some(json!({
            "uri": uri,
            "range": {
                "start": { "line": sym.start_line, "character": sym.start_col },
                "end": { "line": sym.end_line, "character": sym.end_col }
            }
        }))
    }

    /// Resolve `textDocument/hover` at `(path, line_0based, col_0based)`.
    pub fn hover(
        &self,
        path: &Path,
        line0: u32,
        col0: u32,
        overlays: &HashMap<PathBuf, String>,
    ) -> Option<Value> {
        let text = self.read_text(path, overlays)?;
        let line_str = text.lines().nth(line0 as usize)?;
        let (current_type, enclosing_proc) = self.enclosing_type_at(path, line0 + 1, &text);
        let ctx = analyze_cursor(line_str, col0 as usize)?;

        let markdown = match ctx {
            CursorTarget::Path { prefix, full } => {
                self.hover_path(&prefix, &current_type, overlays)
                    .or_else(|| self.hover_path(&full, &current_type, overlays))?
            }
            CursorTarget::Member { receiver, member } => {
                if let Some(recv_ty) = self.resolve_receiver_type(&receiver, &current_type, enclosing_proc) {
                    self.hover_member(recv_ty, &member, overlays)?
                } else {
                    return None;
                }
            }
            CursorTarget::Ident(ident) => {
                if let Some(m) = self.macros.get(&ident) {
                    self.format_macro_hover(m, overlays)
                } else if let Some(local) = enclosing_proc.and_then(|pr| pr.locals.iter().find(|l| l.name == ident)) {
                    self.format_local_hover(local, enclosing_proc.unwrap())
                } else if let Some(md) = (!current_type.is_empty())
                    .then(|| self.tree.find(&current_type))
                    .flatten()
                    .and_then(|ty| self.hover_member(ty, &ident, overlays))
                {
                    md
                } else if let Some(md) = self.hover_member(self.tree.root(), &ident, overlays) {
                    md
                } else if let Some(ty) = self.tree.find(&format!("/{ident}")) {
                    self.format_type_hover(ty, overlays)
                } else {
                    return None;
                }
            }
        };

        Some(json!({
            "contents": {
                "kind": "markdown",
                "value": markdown
            }
        }))
    }

    fn hover_path(
        &self,
        raw_path: &str,
        current_type: &str,
        overlays: &HashMap<PathBuf, String>,
    ) -> Option<String> {
        let norm = normalize_dm_path(raw_path, current_type);
        if let Some((owner, marker, name)) = split_member_path(&norm) {
            let ty = if owner.is_empty() {
                self.tree.root()
            } else {
                self.tree.find(owner)?
            };
            return match marker {
                "proc" | "verb" => ty.get_proc(name).map(|p| self.format_proc_hover(p, overlays)),
                "var" => self.hover_var(ty, name, overlays),
                _ => None,
            };
        }
        if let Some(ty) = self.tree.find(&norm) {
            return Some(self.format_type_hover(ty, overlays));
        }
        if let Some((owner, name)) = norm.rsplit_once('/') {
            let ty = if owner.is_empty() {
                self.tree.root()
            } else {
                self.tree.find(owner)?
            };
            return self.hover_member(ty, name, overlays);
        }
        None
    }

    fn hover_member(
        &self,
        ty: TypeRef<'_>,
        name: &str,
        overlays: &HashMap<PathBuf, String>,
    ) -> Option<String> {
        if let Some(proc_ref) = ty.get_proc(name) {
            return Some(self.format_proc_hover(proc_ref, overlays));
        }
        self.hover_var(ty, name, overlays)
    }

    fn hover_var(
        &self,
        ty: TypeRef<'_>,
        name: &str,
        overlays: &HashMap<PathBuf, String>,
    ) -> Option<String> {
        let mut defining_ty = None;
        let mut owner_ty = None;
        let mut var_val = None;
        for parent in ty.iter_parent_types() {
            if let Some(tv) = parent.get().vars.get(name) {
                if owner_ty.is_none() {
                    owner_ty = Some(parent);
                    var_val = Some(&tv.value);
                }
                if tv.declaration.is_some() {
                    defining_ty = Some((parent, tv.declaration.as_deref().unwrap()));
                    break;
                }
            }
        }
        let val = var_val?;
        let owner = owner_ty?;
        let decl = defining_ty.map(|(_, d)| d);
        let mut header = String::from("var");
        if let Some(d) = decl {
            let vt = format_var_type(&d.var_type);
            if !vt.is_empty() {
                header.push('/');
                header.push_str(&vt);
            }
        }
        header.push('/');
        header.push_str(name);
        if let Some(constant) = &val.constant {
            header.push_str(" = ");
            header.push_str(&format_constant(constant));
        }

        let mut lines = vec![format!("```dm\n{header}\n```")];
        if !owner.is_root() {
            lines.push(format!("Member of `{}`", owner.path));
        } else {
            lines.push("Global variable".to_owned());
        }
        if let Some((def_ty, d)) = defining_ty {
            if def_ty.path != owner.path && !def_ty.is_root() {
                lines.push(format!("Declared on `{}`", def_ty.path));
            }
            if let Some(doc) = self.doc_for_location(d.location, overlays) {
                lines.push(doc);
            }
            if let Some(where_str) = self.format_loc_brief(d.location) {
                lines.push(format!("Defined at `{where_str}`"));
            }
        } else if let Some(where_str) = self.format_loc_brief(val.location) {
            lines.push(format!("Set at `{where_str}`"));
        }
        Some(lines.join("\n\n"))
    }

    fn format_type_hover(&self, ty: TypeRef<'_>, overlays: &HashMap<PathBuf, String>) -> String {
        let mut lines = vec![format!("```dm\n{}\n```", ty.pretty_path())];
        let chain: Vec<&str> = ty
            .iter_parent_types()
            .filter(|t| !t.is_root())
            .map(|t| t.get().path.as_str())
            .collect();
        if chain.len() > 1 {
            lines.push(format!("**Hierarchy:** `{}`", chain.join("` → `")));
        }
        let subtypes = ty.children().count();
        lines.push(format!(
            "Direct members: **{}** vars, **{}** procs, **{}** subtypes",
            ty.vars.len(),
            ty.procs.len(),
            subtypes
        ));
        if let Some(doc) = self.doc_for_location(ty.location, overlays) {
            lines.push(doc);
        }
        if let Some(where_str) = self.format_loc_brief(ty.location) {
            lines.push(format!("Defined at `{where_str}`"));
        } else if ty.location.is_builtins() {
            lines.push("Built-in DM type".to_owned());
        }
        lines.join("\n\n")
    }

    fn format_proc_hover(&self, proc_ref: ProcRef<'_>, overlays: &HashMap<PathBuf, String>) -> String {
        let decl = proc_ref.get_declaration();
        let sig = format_proc_signature(&proc_ref.ty().path, proc_ref.name(), decl, proc_ref.get());
        let mut lines = vec![format!("```dm\n{sig}\n```")];

        let mut overrides = Vec::new();
        let mut cur = proc_ref.parent_proc();
        while let Some(parent) = cur {
            let p_path = if parent.ty().is_root() {
                format!("/proc/{}", parent.name())
            } else {
                format!("{}/proc/{}", parent.ty().path, parent.name())
            };
            overrides.push(p_path);
            cur = parent.parent_proc();
        }
        if !overrides.is_empty() {
            lines.push(format!("**Overrides:** `{}`", overrides.join("` → `")));
        }

        if let Some(doc) = self.doc_for_location(proc_ref.location, overlays) {
            lines.push(doc);
        }
        if let Some(where_str) = self.format_loc_brief(proc_ref.location) {
            lines.push(format!("Defined at `{where_str}`"));
        } else if proc_ref.is_builtin() {
            lines.push("Built-in DM proc".to_owned());
        }
        lines.join("\n\n")
    }

    fn format_local_hover(&self, local: &LocalVarInfo, proc_range: &ProcRange) -> String {
        let kind = if local.is_param { "parameter" } else { "local var" };
        let mut sig = String::from("var");
        if !local.type_path.is_empty() {
            sig.push('/');
            sig.push_str(&local.type_path.join("/"));
        }
        sig.push('/');
        sig.push_str(&local.name);
        if let Some(input) = local.input_type {
            let it = format_input_type(input);
            if !it.is_empty() {
                sig.push_str(" as ");
                sig.push_str(&it);
            }
        }
        format!(
            "```dm\n{sig}\n```\n\n{kind} in `{}`",
            proc_range.qualified_name()
        )
    }

    fn format_macro_hover(&self, m: &MacroInfo, overlays: &HashMap<PathBuf, String>) -> String {
        let mut lines = vec![format!("```dm\n{}\n```", m.signature)];
        if m.is_builtin {
            lines.push("Built-in preprocessor macro".to_owned());
        } else {
            if let Some(doc) = self.doc_for_location(m.location, overlays) {
                lines.push(doc);
            }
            if let Some(where_str) = self.format_loc_brief(m.location) {
                lines.push(format!("Defined at `{where_str}`"));
            }
        }
        lines.join("\n\n")
    }

    fn doc_for_location(
        &self,
        loc: Location,
        overlays: &HashMap<PathBuf, String>,
    ) -> Option<String> {
        let path = self.location_path(loc)?;
        let text = self.read_text(path, overlays)?;
        extract_preceding_comment(&text, loc.line)
    }

    fn format_loc_brief(&self, loc: Location) -> Option<String> {
        let path = self.location_path(loc)?;
        let rel = path.strip_prefix(&self.env_dir).unwrap_or(path);
        Some(format!("{}:{}", rel.display(), loc.line))
    }

    /// Context-aware `textDocument/completion` at `(path, line_0based, col_0based)`.
    pub fn completion(
        &self,
        path: &Path,
        line0: u32,
        col0: u32,
        overlays: &HashMap<PathBuf, String>,
    ) -> Value {
        let Some(text) = self.read_text(path, overlays) else {
            return json!([]);
        };
        let line_str = text.lines().nth(line0 as usize).unwrap_or("");
        let (current_type, enclosing_proc) = self.enclosing_type_at(path, line0 + 1, &text);
        let ctx = completion_context(line_str, col0 as usize);

        let mut items: Vec<Value> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        match ctx {
            CompletionContext::TypePath { base, prefix } => {
                let prefix_lc = prefix.to_ascii_lowercase();
                // Handle `/type/proc/<prefix>` or `/type/verb/<prefix>` or `/type/var/<prefix>`
                if let Some((owner, marker)) = split_trailing_marker(&base) {
                    let owner_ty = if owner.is_empty() {
                        Some(self.tree.root())
                    } else {
                        self.tree.find(owner)
                    };
                    if let Some(ty) = owner_ty {
                        match marker {
                            "proc" | "verb" => {
                                let want_verb = marker == "verb";
                                for (name, tp) in ty.procs.iter() {
                                    let is_verb = tp
                                        .declaration
                                        .as_ref()
                                        .is_some_and(|d| d.kind == ProcDeclKind::Verb);
                                    if want_verb != is_verb {
                                        continue;
                                    }
                                    if matches_prefix(name, &prefix_lc) && seen.insert(name.clone()) {
                                        let detail = tp
                                            .value
                                            .last()
                                            .map(|v| format_proc_signature(&ty.path, name, tp.declaration.as_deref(), v))
                                            .unwrap_or_default();
                                        items.push(json!({
                                            "label": name,
                                            "kind": 2, // Method
                                            "detail": detail,
                                        }));
                                    }
                                }
                            }
                            "var" => {
                                for (name, tv) in ty.vars.iter() {
                                    if matches_prefix(name, &prefix_lc) && seen.insert(name.clone()) {
                                        items.push(json!({
                                            "label": name,
                                            "kind": 5, // Field
                                            "detail": format_var_detail(name, tv),
                                        }));
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                } else {
                    let parent = if base.is_empty() {
                        Some(self.tree.root())
                    } else {
                        self.tree.find(&base)
                    };
                    if let Some(parent_ty) = parent {
                        for child in parent_ty.children() {
                            let name = child.name();
                            if matches_prefix(name, &prefix_lc) && seen.insert(name.to_owned()) {
                                items.push(json!({
                                    "label": name,
                                    "kind": 7, // Class
                                    "detail": child.path,
                                }));
                            }
                        }
                        for kw in ["proc", "verb", "var"] {
                            if matches_prefix(kw, &prefix_lc) && seen.insert(kw.to_owned()) {
                                items.push(json!({
                                    "label": kw,
                                    "kind": 14, // Keyword
                                    "detail": format!("{}/{kw}", parent_ty.path),
                                }));
                            }
                        }
                        // Also allow overriding procs directly as `/type/ProcName`
                        for (name, tp) in parent_ty.procs.iter() {
                            if matches_prefix(name, &prefix_lc) && seen.insert(name.clone()) {
                                let detail = tp
                                    .value
                                    .last()
                                    .map(|v| format_proc_signature(&parent_ty.path, name, tp.declaration.as_deref(), v))
                                    .unwrap_or_default();
                                items.push(json!({
                                    "label": name,
                                    "kind": 2, // Method
                                    "detail": detail,
                                }));
                            }
                        }
                    }
                }
            }
            CompletionContext::Member { receiver, prefix } => {
                let prefix_lc = prefix.to_ascii_lowercase();
                if let Some(recv_ty) = self.resolve_receiver_type(&receiver, &current_type, enclosing_proc) {
                    self.collect_type_member_completions(recv_ty, &prefix_lc, &mut seen, &mut items);
                }
            }
            CompletionContext::Identifier { prefix } => {
                let prefix_lc = prefix.to_ascii_lowercase();
                // 1. Locals & params
                if let Some(pr) = enclosing_proc {
                    for local in &pr.locals {
                        if matches_prefix(&local.name, &prefix_lc) && seen.insert(local.name.clone()) {
                            let detail = if local.type_path.is_empty() {
                                if local.is_param { "parameter".to_owned() } else { "local var".to_owned() }
                            } else {
                                format!("/{}", local.type_path.join("/"))
                            };
                            items.push(json!({
                                "label": local.name,
                                "kind": 6, // Variable
                                "detail": detail,
                            }));
                        }
                    }
                }
                // 2. Enclosing type members
                if !current_type.is_empty() {
                    if let Some(ty) = self.tree.find(&current_type) {
                        self.collect_type_member_completions(ty, &prefix_lc, &mut seen, &mut items);
                    }
                }
                // 3. Global procs and vars/constants
                for (name, tp) in self.tree.root().procs.iter() {
                    if items.len() >= 150 {
                        break;
                    }
                    if matches_prefix(name, &prefix_lc) && seen.insert(name.clone()) {
                        let detail = tp
                            .value
                            .last()
                            .map(|v| format_proc_signature("", name, tp.declaration.as_deref(), v))
                            .unwrap_or_default();
                        items.push(json!({
                            "label": name,
                            "kind": 3, // Function
                            "detail": detail,
                        }));
                    }
                }
                for (name, tv) in self.tree.root().vars.iter() {
                    if items.len() >= 180 {
                        break;
                    }
                    if matches_prefix(name, &prefix_lc) && seen.insert(name.clone()) {
                        let is_const = tv.declaration.as_ref().is_some_and(|d| d.var_type.flags.is_const());
                        items.push(json!({
                            "label": name,
                            "kind": if is_const { 21 } else { 6 },
                            "detail": format_var_detail(name, tv),
                        }));
                    }
                }
                // 4. Macros
                for (name, m) in &self.macros {
                    if items.len() >= 210 {
                        break;
                    }
                    if matches_prefix(name, &prefix_lc) && seen.insert(name.clone()) {
                        items.push(json!({
                            "label": name,
                            "kind": 21, // Constant
                            "detail": m.signature,
                        }));
                    }
                }
                // 5. DM keywords
                for kw in DM_KEYWORDS {
                    if matches_prefix(kw, &prefix_lc) && seen.insert((*kw).to_owned()) {
                        items.push(json!({
                            "label": kw,
                            "kind": 14, // Keyword
                            "detail": "DM keyword",
                        }));
                    }
                }
            }
        }

        items.sort_by(|a, b| {
            let la = a["label"].as_str().unwrap_or("");
            let lb = b["label"].as_str().unwrap_or("");
            la.cmp(lb)
        });
        items.truncate(150);
        Value::Array(items)
    }

    fn collect_type_member_completions(
        &self,
        ty: TypeRef<'_>,
        prefix_lc: &str,
        seen: &mut HashSet<String>,
        items: &mut Vec<Value>,
    ) {
        for cur in ty.iter_parent_types() {
            if cur.is_root() {
                break;
            }
            for (name, tp) in cur.procs.iter() {
                if matches_prefix(name, prefix_lc) && seen.insert(name.clone()) {
                    let detail = tp
                        .value
                        .last()
                        .map(|v| format_proc_signature(&cur.path, name, tp.declaration.as_deref(), v))
                        .unwrap_or_default();
                    items.push(json!({
                        "label": name,
                        "kind": 2, // Method
                        "detail": detail,
                    }));
                }
            }
            for (name, tv) in cur.vars.iter() {
                if matches_prefix(name, prefix_lc) && seen.insert(name.clone()) {
                    items.push(json!({
                        "label": name,
                        "kind": 5, // Field
                        "detail": format!("{} ({})", format_var_detail(name, tv), cur.path),
                    }));
                }
            }
        }
    }

    /// Resolve the DM `TypeRef` of a receiver expression like `world`, `src`,
    /// `usr`, `C`, or `old.loc`.
    fn resolve_receiver_type<'a>(
        &'a self,
        receiver: &str,
        current_type: &str,
        enclosing_proc: Option<&ProcRange>,
    ) -> Option<TypeRef<'a>> {
        let mut parts = receiver.split('.').map(str::trim).filter(|s| !s.is_empty());
        let first = parts.next()?;
        let mut cur = self.resolve_ident_type(first, current_type, enclosing_proc)?;
        for field in parts {
            let decl = cur.get_var_declaration(field)?;
            if decl.var_type.type_path.is_empty() {
                return None;
            }
            let path = format!("/{}", decl.var_type.type_path.join("/"));
            cur = self.tree.find(&path)?;
        }
        Some(cur)
    }

    fn resolve_ident_type<'a>(
        &'a self,
        ident: &str,
        current_type: &str,
        enclosing_proc: Option<&ProcRange>,
    ) -> Option<TypeRef<'a>> {
        match ident {
            "world" => return self.tree.find("/world"),
            "usr" => return self.tree.find("/mob"),
            "client" => return self.tree.find("/client"),
            "src" => {
                return if current_type.is_empty() {
                    self.tree.find("/datum")
                } else {
                    self.tree.find(current_type)
                };
            }
            _ => {}
        }
        if let Some(pr) = enclosing_proc {
            if let Some(local) = pr.locals.iter().find(|l| l.name == ident) {
                if !local.type_path.is_empty() {
                    let path = format!("/{}", local.type_path.join("/"));
                    if let Some(ty) = self.tree.find(&path) {
                        return Some(ty);
                    }
                }
            }
        }
        if !current_type.is_empty() {
            if let Some(ty) = self.tree.find(current_type) {
                if let Some(decl) = ty.get_var_declaration(ident) {
                    if !decl.var_type.type_path.is_empty() {
                        let path = format!("/{}", decl.var_type.type_path.join("/"));
                        if let Some(target) = self.tree.find(&path) {
                            return Some(target);
                        }
                    }
                }
            }
        }
        if let Some(decl) = self.tree.root().get_var_declaration(ident) {
            if !decl.var_type.type_path.is_empty() {
                let path = format!("/{}", decl.var_type.type_path.join("/"));
                if let Some(target) = self.tree.find(&path) {
                    return Some(target);
                }
            }
        }
        None
    }

    /// Return LSP `DocumentSymbol[]` for a single file.
    pub fn document_symbols(&self, path: &Path) -> Value {
        let norm = normalize_path(path);
        let Some(syms) = self.file_symbols.get(&norm) else {
            return json!([]);
        };
        let list: Vec<Value> = syms
            .iter()
            .map(|s| {
                let sel_end_col = s.start_col + s.name.len() as u32;
                let range_end_line = s.end_line.max(s.start_line);
                let range_end_col = if range_end_line == s.start_line {
                    s.end_col.max(sel_end_col)
                } else {
                    s.end_col
                };
                json!({
                    "name": s.name,
                    "detail": s.detail,
                    "kind": s.kind as u32,
                    "range": {
                        "start": { "line": s.start_line, "character": s.start_col },
                        "end": { "line": range_end_line, "character": range_end_col }
                    },
                    "selectionRange": {
                        "start": { "line": s.start_line, "character": s.start_col },
                        "end": { "line": s.start_line, "character": sel_end_col }
                    }
                })
            })
            .collect();
        Value::Array(list)
    }

    /// Return LSP `SymbolInformation[]` matching `query` across the workspace.
    pub fn workspace_symbols(&self, query: &str) -> Value {
        let q = query.trim().to_ascii_lowercase();
        let mut results = Vec::new();
        for s in &self.all_symbols {
            if !q.is_empty()
                && !s.name.to_ascii_lowercase().contains(&q)
                && !s.container.to_ascii_lowercase().contains(&q)
                && !s.detail.to_ascii_lowercase().contains(&q)
            {
                continue;
            }
            let Some(uri) = path_to_uri(&s.path) else {
                continue;
            };
            results.push(json!({
                "name": s.name,
                "kind": s.kind as u32,
                "containerName": s.container,
                "location": {
                    "uri": uri,
                    "range": {
                        "start": { "line": s.start_line, "character": s.start_col },
                        "end": { "line": s.end_line, "character": s.end_col }
                    }
                }
            }));
            if results.len() >= 200 {
                break;
            }
        }
        Value::Array(results)
    }

    /// Build `textDocument/publishDiagnostics` payloads for all files with diagnostics.
    pub fn lsp_diagnostics_map(&self) -> BTreeMap<PathBuf, Vec<Value>> {
        let mut out: BTreeMap<PathBuf, Vec<Value>> = BTreeMap::new();
        for (path, entries) in &self.diagnostics {
            let mut diags = Vec::with_capacity(entries.len());
            for entry in entries {
                let severity = match entry.severity {
                    Severity::Error => 1,
                    Severity::Warning => 2,
                    Severity::Info => 3,
                    Severity::Hint => 4,
                };
                let related: Vec<Value> = entry
                    .notes
                    .iter()
                    .filter_map(|note| {
                        let uri = path_to_uri(note.path.as_deref()?)?;
                        Some(json!({
                            "location": {
                                "uri": uri,
                                "range": {
                                    "start": { "line": note.line, "character": note.column },
                                    "end": { "line": note.line, "character": note.column + 1 }
                                }
                            },
                            "message": note.message
                        }))
                    })
                    .collect();
                let mut diag = json!({
                    "range": {
                        "start": { "line": entry.line, "character": entry.column },
                        "end": { "line": entry.line, "character": entry.column + 1 }
                    },
                    "severity": severity,
                    "source": "dmrun-lang",
                    "message": entry.message,
                });
                if !related.is_empty() {
                    diag["relatedInformation"] = Value::Array(related);
                }
                diags.push(diag);
            }
            out.insert(path.clone(), diags);
        }
        out
    }
}

// ---------------------------------------------------------------------------
// AST inspection & text helpers

const DM_KEYWORDS: &[&str] = &[
    "var", "proc", "verb", "if", "else", "for", "while", "do", "switch", "return", "spawn",
    "sleep", "new", "del", "in", "to", "as", "src", "usr", "args", "world", "null", "try",
    "catch", "throw", "break", "continue", "goto", "set", "tmp", "const", "static", "global",
    "final", "step", "arglist", "locate", "input", "pick", "call",
];

fn inspect_block(
    block: &[Spanned<Statement>],
    file: FileId,
    max_line: &mut u32,
    locals: &mut Vec<LocalVarInfo>,
) {
    for stmt in block {
        if stmt.location.file == file && stmt.location.line > *max_line {
            *max_line = stmt.location.line;
        }
        match &stmt.elem {
            Statement::Var(v) => {
                locals.push(LocalVarInfo {
                    name: v.name.as_str().to_owned(),
                    type_path: v.var_type.type_path.to_vec(),
                    location: stmt.location,
                    is_param: false,
                    input_type: (!v.var_type.input_type.is_empty()).then_some(v.var_type.input_type),
                });
            }
            Statement::Vars(vs) => {
                for v in vs.iter() {
                    locals.push(LocalVarInfo {
                        name: v.name.as_str().to_owned(),
                        type_path: v.var_type.type_path.to_vec(),
                        location: stmt.location,
                        is_param: false,
                        input_type: (!v.var_type.input_type.is_empty())
                            .then_some(v.var_type.input_type),
                    });
                }
            }
            Statement::While { block, .. }
            | Statement::DoWhile { block, .. }
            | Statement::ForInfinite { block }
            | Statement::Spawn { block, .. }
            | Statement::Label { block, .. }
            | Statement::Block(block) => {
                inspect_block(block, file, max_line, locals);
            }
            Statement::If { arms, else_arm } => {
                for (cond, arm_block) in arms.iter() {
                    if cond.location.file == file && cond.location.line > *max_line {
                        *max_line = cond.location.line;
                    }
                    inspect_block(arm_block, file, max_line, locals);
                }
                if let Some(else_block) = else_arm.as_deref() {
                    inspect_block(else_block, file, max_line, locals);
                }
            }
            Statement::ForLoop { init, inc, block, .. } => {
                if let Some(init_stmt) = init.as_deref() {
                    match init_stmt {
                        Statement::Var(v) => {
                            locals.push(LocalVarInfo {
                                name: v.name.as_str().to_owned(),
                                type_path: v.var_type.type_path.to_vec(),
                                location: stmt.location,
                                is_param: false,
                                input_type: None,
                            });
                        }
                        Statement::Vars(vs) => {
                            for v in vs.iter() {
                                locals.push(LocalVarInfo {
                                    name: v.name.as_str().to_owned(),
                                    type_path: v.var_type.type_path.to_vec(),
                                    location: stmt.location,
                                    is_param: false,
                                    input_type: None,
                                });
                            }
                        }
                        Statement::Block(init_block) => {
                            inspect_block(init_block, file, max_line, locals);
                        }
                        _ => {}
                    }
                }
                if let Some(Statement::Block(inc_block)) = inc.as_deref() {
                    inspect_block(inc_block, file, max_line, locals);
                }
                inspect_block(block, file, max_line, locals);
            }
            Statement::ForList(fl) => {
                if let Some(vt) = &fl.var_type {
                    if !matches!(fl.name.as_str(), dm::ast::LOOP_VALUE | dm::ast::LOOP_KEY) {
                        locals.push(LocalVarInfo {
                            name: fl.name.as_str().to_owned(),
                            type_path: vt.type_path.to_vec(),
                            location: stmt.location,
                            is_param: false,
                            input_type: fl.input_type,
                        });
                    }
                }
                inspect_block(&fl.block, file, max_line, locals);
            }
            Statement::ForKeyValue(fkv) => {
                if let Some(vt) = &fkv.var_type {
                    if !matches!(fkv.key.as_str(), dm::ast::LOOP_KEY | dm::ast::LOOP_VALUE) {
                        locals.push(LocalVarInfo {
                            name: fkv.key.as_str().to_owned(),
                            type_path: vt.type_path.to_vec(),
                            location: stmt.location,
                            is_param: false,
                            input_type: None,
                        });
                    }
                    if !matches!(fkv.value.as_str(), dm::ast::LOOP_VALUE | dm::ast::LOOP_KEY) {
                        locals.push(LocalVarInfo {
                            name: fkv.value.as_str().to_owned(),
                            type_path: Vec::new(),
                            location: stmt.location,
                            is_param: false,
                            input_type: None,
                        });
                    }
                }
                inspect_block(&fkv.block, file, max_line, locals);
            }
            Statement::ForRange(fr) => {
                if let Some(vt) = &fr.var_type {
                    if !matches!(fr.name.as_str(), dm::ast::LOOP_VALUE | dm::ast::LOOP_KEY) {
                        locals.push(LocalVarInfo {
                            name: fr.name.as_str().to_owned(),
                            type_path: vt.type_path.to_vec(),
                            location: stmt.location,
                            is_param: false,
                            input_type: None,
                        });
                    }
                }
                inspect_block(&fr.block, file, max_line, locals);
            }
            Statement::Switch { cases, default, .. } => {
                for (case_span, case_block) in cases.iter() {
                    if case_span.location.file == file && case_span.location.line > *max_line {
                        *max_line = case_span.location.line;
                    }
                    inspect_block(case_block, file, max_line, locals);
                }
                if let Some(def_block) = default.as_deref() {
                    inspect_block(def_block, file, max_line, locals);
                }
            }
            Statement::TryCatch {
                try_block,
                catch_block,
                ..
            } => {
                inspect_block(try_block, file, max_line, locals);
                inspect_block(catch_block, file, max_line, locals);
            }
            _ => {}
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum CursorTarget {
    Path { prefix: String, full: String },
    Member { receiver: String, member: String },
    Ident(String),
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_path_byte(b: u8) -> bool {
    is_ident_byte(b) || b == b'/'
}

fn char_col_to_byte(line: &str, col_utf16_or_char: usize) -> usize {
    let mut cur = 0usize;
    for (byte_idx, ch) in line.char_indices() {
        if cur >= col_utf16_or_char {
            return byte_idx;
        }
        cur += ch.len_utf16();
    }
    line.len()
}

fn analyze_cursor(line: &str, col: usize) -> Option<CursorTarget> {
    let bytes = line.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let mut pos = char_col_to_byte(line, col).min(bytes.len());
    if pos == bytes.len() || !is_ident_byte(bytes[pos]) {
        if pos > 0 && is_ident_byte(bytes[pos - 1]) {
            pos -= 1;
        } else {
            return None;
        }
    }

    // Extract identifier covering `pos`.
    let mut id_start = pos;
    while id_start > 0 && is_ident_byte(bytes[id_start - 1]) {
        id_start -= 1;
    }
    let mut id_end = pos + 1;
    while id_end < bytes.len() && is_ident_byte(bytes[id_end]) {
        id_end += 1;
    }
    let ident = &line[id_start..id_end];

    // Check if part of a slash-delimited DM path (e.g. `/obj/toy/mech`, `var/mob/cat/C`).
    let mut path_start = id_start;
    while path_start > 0 && is_path_byte(bytes[path_start - 1]) {
        path_start -= 1;
    }
    let mut path_end = id_end;
    while path_end < bytes.len() && is_path_byte(bytes[path_end]) {
        path_end += 1;
    }
    let full_path = &line[path_start..path_end];
    if full_path.contains('/') {
        let prefix = line[path_start..id_end].trim_end_matches('/');
        let full = full_path.trim_end_matches('/');
        // Strip leading `var/` prefix if cursor is on the type in `var/mob/cat/C`.
        let strip_var = |s: &str| -> String {
            if let Some(rest) = s.strip_prefix("var/") {
                format!("/{rest}")
            } else {
                s.to_owned()
            }
        };
        if !prefix.is_empty() {
            return Some(CursorTarget::Path {
                prefix: strip_var(prefix),
                full: strip_var(full),
            });
        }
    }

    // Check if member access: `expr.ident`, `expr?.ident`, `expr:ident`.
    if id_start > 0 && matches!(bytes[id_start - 1], b'.' | b':') {
        let mut recv_end = id_start - 1;
        if recv_end > 0 && bytes[recv_end - 1] == b'?' {
            recv_end -= 1;
        }
        let mut recv_start = recv_end;
        while recv_start > 0
            && (is_ident_byte(bytes[recv_start - 1]) || bytes[recv_start - 1] == b'.')
        {
            recv_start -= 1;
        }
        let receiver = line[recv_start..recv_end].trim();
        if !receiver.is_empty() {
            return Some(CursorTarget::Member {
                receiver: receiver.to_owned(),
                member: ident.to_owned(),
            });
        }
    }

    Some(CursorTarget::Ident(ident.to_owned()))
}

#[derive(Debug, PartialEq, Eq)]
enum CompletionContext {
    TypePath { base: String, prefix: String },
    Member { receiver: String, prefix: String },
    Identifier { prefix: String },
}

fn completion_context(line: &str, col: usize) -> CompletionContext {
    let pos = char_col_to_byte(line, col).min(line.len());
    let before = &line[..pos];
    let bytes = before.as_bytes();

    // Scan trailing identifier prefix.
    let mut id_start = bytes.len();
    while id_start > 0 && is_ident_byte(bytes[id_start - 1]) {
        id_start -= 1;
    }
    let prefix = before[id_start..].to_owned();

    // Check if immediately preceded by `/` (type path completion).
    if id_start > 0 && bytes[id_start - 1] == b'/' {
        let mut path_start = id_start - 1;
        while path_start > 0 && is_path_byte(bytes[path_start - 1]) {
            path_start -= 1;
        }
        let raw_base = before[path_start..id_start - 1].trim();
        let base = if let Some(rest) = raw_base.strip_prefix("var/") {
            format!("/{rest}")
        } else if raw_base == "var" || raw_base.is_empty() {
            String::new()
        } else if raw_base.starts_with('/') {
            raw_base.to_owned()
        } else {
            format!("/{raw_base}")
        };
        return CompletionContext::TypePath { base, prefix };
    }

    // Check if immediately preceded by `.`, `?.`, or `:`.
    if id_start > 0 && matches!(bytes[id_start - 1], b'.' | b':') {
        let mut recv_end = id_start - 1;
        if recv_end > 0 && bytes[recv_end - 1] == b'?' {
            recv_end -= 1;
        }
        let mut recv_start = recv_end;
        while recv_start > 0
            && (is_ident_byte(bytes[recv_start - 1]) || bytes[recv_start - 1] == b'.')
        {
            recv_start -= 1;
        }
        let receiver = before[recv_start..recv_end].trim();
        if !receiver.is_empty() {
            return CompletionContext::Member {
                receiver: receiver.to_owned(),
                prefix,
            };
        }
    }

    CompletionContext::Identifier { prefix }
}

fn extract_include_path(line: &str, col: usize) -> Option<String> {
    let trimmed = line.trim();
    if !trimmed.starts_with("#include") {
        return None;
    }
    let first_q = line.find('"')?;
    let rest = &line[first_q + 1..];
    let second_q = first_q + 1 + rest.find('"')?;
    let byte_col = char_col_to_byte(line, col);
    if byte_col >= first_q && byte_col <= second_q {
        Some(line[first_q + 1..second_q].replace('\\', "/"))
    } else {
        None
    }
}

fn leading_indent(line: &str) -> usize {
    line.bytes().take_while(|b| *b == b' ' || *b == b'\t').count()
}

fn extract_header_type_path(trimmed: &str) -> Option<String> {
    let end = trimmed
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '/')
        .unwrap_or(trimmed.len());
    let head = trimmed[..end].trim_end_matches('/');
    if head.is_empty() {
        None
    } else {
        Some(head.to_owned())
    }
}

fn extract_preceding_comment(text: &str, line_1based: u32) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let idx = line_1based.checked_sub(1)? as usize;
    if idx == 0 || idx > lines.len() {
        return None;
    }
    let mut collected = Vec::new();
    let mut cur = idx - 1;
    loop {
        let trimmed = lines[cur].trim();
        if let Some(body) = trimmed
            .strip_prefix("///")
            .or_else(|| trimmed.strip_prefix("//"))
        {
            collected.push(body.trim().to_owned());
        } else {
            break;
        }
        if cur == 0 {
            break;
        }
        cur -= 1;
    }
    if collected.is_empty() {
        None
    } else {
        collected.reverse();
        Some(collected.join("\n"))
    }
}

fn normalize_dm_path(raw: &str, current_type: &str) -> String {
    let cleaned = raw.trim().trim_end_matches('/');
    if cleaned.starts_with('/') {
        cleaned.to_owned()
    } else if current_type.is_empty() {
        format!("/{cleaned}")
    } else {
        format!("{current_type}/{cleaned}")
    }
}

fn split_member_path(path: &str) -> Option<(&str, &str, &str)> {
    for marker in ["/proc/", "/verb/", "/var/"] {
        if let Some((owner, rest)) = path.rsplit_once(marker) {
            let name = rest.rsplit('/').next().unwrap_or(rest);
            if !name.is_empty() {
                return Some((owner, marker.trim_matches('/'), name));
            }
        }
    }
    None
}

fn split_trailing_marker(base: &str) -> Option<(&str, &str)> {
    for marker in ["/proc", "/verb", "/var"] {
        if let Some(owner) = base.strip_suffix(marker) {
            return Some((owner, marker.trim_start_matches('/')));
        }
    }
    None
}

fn matches_prefix(name: &str, prefix_lc: &str) -> bool {
    prefix_lc.is_empty() || name.to_ascii_lowercase().starts_with(prefix_lc)
}

pub fn format_var_type(vt: &VarType) -> String {
    let mut parts = Vec::new();
    if vt.flags.contains(VarTypeFlags::CONST) {
        parts.push("const".to_owned());
    }
    if vt.flags.contains(VarTypeFlags::STATIC) {
        parts.push("static".to_owned());
    }
    if vt.flags.contains(VarTypeFlags::TMP) {
        parts.push("tmp".to_owned());
    }
    if vt.flags.contains(VarTypeFlags::FINAL) {
        parts.push("final".to_owned());
    }
    for seg in vt.type_path.iter() {
        parts.push(seg.clone());
    }
    parts.join("/")
}

pub fn format_var_detail(name: &str, var: &TypeVar) -> String {
    let mut out = String::from("var");
    if let Some(decl) = &var.declaration {
        let vt = format_var_type(&decl.var_type);
        if !vt.is_empty() {
            out.push('/');
            out.push_str(&vt);
        }
    }
    out.push('/');
    out.push_str(name);
    if let Some(c) = &var.value.constant {
        out.push_str(" = ");
        out.push_str(&format_constant(c));
    }
    out
}

pub fn format_input_type(input: InputType) -> String {
    if input.is_empty() {
        return String::new();
    }
    let mut names = Vec::new();
    const BITS: &[(InputType, &str)] = &[
        (InputType::MOB, "mob"),
        (InputType::OBJ, "obj"),
        (InputType::TEXT, "text"),
        (InputType::NUM, "num"),
        (InputType::FILE, "file"),
        (InputType::TURF, "turf"),
        (InputType::KEY, "key"),
        (InputType::NULL, "null"),
        (InputType::AREA, "area"),
        (InputType::ICON, "icon"),
        (InputType::SOUND, "sound"),
        (InputType::MESSAGE, "message"),
        (InputType::ANYTHING, "anything"),
        (InputType::PASSWORD, "password"),
        (InputType::COMMAND_TEXT, "command_text"),
        (InputType::COLOR, "color"),
        (InputType::LIST, "list"),
    ];
    for &(flag, label) in BITS {
        if input.contains(flag) {
            names.push(label);
        }
    }
    names.join("|")
}

pub fn format_parameter(param: &Parameter) -> String {
    let mut out = String::new();
    let vt = format_var_type(&param.var_type);
    if !vt.is_empty() {
        out.push_str(&vt);
        out.push('/');
    }
    out.push_str(&param.name);
    if let Some(expr) = &param.default {
        out.push_str(" = ");
        out.push_str(&format_expr_brief(expr));
    }
    if let Some(it) = param.input_type {
        let formatted = format_input_type(it);
        if !formatted.is_empty() {
            out.push_str(" as ");
            out.push_str(&formatted);
        }
    }
    out
}

fn format_expr_brief(expr: &Expression) -> String {
    match expr.as_term() {
        Some(Term::Null) => "null".to_owned(),
        Some(Term::Int(n)) => n.to_string(),
        Some(Term::Float(f)) => format_f32(*f),
        Some(Term::String(s)) => format!("{:?}", s.as_str()),
        Some(Term::Resource(r)) => format!("'{r}'"),
        Some(Term::Ident(id)) => id.as_str().to_owned(),
        Some(Term::Prefab(p)) => {
            let mut s = String::new();
            for (_, seg) in p.path.iter() {
                s.push('/');
                s.push_str(seg);
            }
            s
        }
        Some(Term::List(items)) if items.is_empty() => "list()".to_owned(),
        Some(Term::List(_)) => "list(...)".to_owned(),
        _ => "...".to_owned(),
    }
}

pub fn format_proc_signature(
    type_path: &str,
    name: &str,
    decl: Option<&ProcDeclaration>,
    val: &ProcValue,
) -> String {
    let kind_str = match decl.map(|d| d.kind).unwrap_or(ProcDeclKind::Proc) {
        ProcDeclKind::Proc => "proc",
        ProcDeclKind::Verb => "verb",
    };
    let final_prefix = if decl.is_some_and(|d| d.flags.is_final()) {
        "final/"
    } else {
        ""
    };
    let params: Vec<String> = val.parameters.iter().map(format_parameter).collect();
    let mut sig = format!("{type_path}/{kind_str}/{final_prefix}{name}({})", params.join(", "));
    if let Some(d) = decl {
        match &d.return_type {
            ProcReturnType::InputType(it) if !it.is_empty() => {
                sig.push_str(" as ");
                sig.push_str(&format_input_type(*it));
            }
            ProcReturnType::TypePath(parts) if !parts.is_empty() => {
                sig.push_str(" as /");
                sig.push_str(&parts.join("/"));
            }
            _ => {}
        }
    }
    sig
}

pub fn format_constant(c: &Constant) -> String {
    match c {
        Constant::Null(_) => "null".to_owned(),
        Constant::Float(f) => format_f32(*f),
        Constant::String(s) => format!("{:?}", s.as_str()),
        Constant::Resource(r) => format!("'{}'", r.as_str()),
        Constant::Prefab(pop) => format!("/{}", pop.path.join("/")),
        Constant::List(items) if items.is_empty() => "list()".to_owned(),
        Constant::List(items) => format!("list({} items)", items.len()),
        Constant::New { type_, .. } => match type_ {
            Some(pop) => format!("new /{}()", pop.path.join("/")),
            None => "new()".to_owned(),
        },
        Constant::Call(func, _) => {
            let fname = match func {
                ConstFn::Icon => "icon",
                ConstFn::Matrix => "matrix",
                ConstFn::Newlist => "newlist",
                ConstFn::Sound => "sound",
                ConstFn::Filter => "filter",
                ConstFn::File => "file",
                ConstFn::Generator => "generator",
            };
            format!("{fname}(...)")
        }
    }
}

fn format_f32(f: f32) -> String {
    if f.fract() == 0.0 && f.abs() < 1e7 {
        format!("{}", f as i64)
    } else {
        format!("{f}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspect_block_filters_synthetic_for_target_locals() {
        let ctx = dm::Context::default();
        let src = r#"/proc/f(H, list/L)
    for(H.idx in L)
        var/inside = 1
    for(L[1], L[2] in L)
        world.log << L[1]
    for(var/k, H.idx in L)
        world.log << k
    for(H.idx = 1 to 3)
        world.log << H.idx
"#;
        let file = ctx.register_file(Path::new("test.dm"));
        let lexer = dm::lexer::Lexer::new(&ctx, file, src.as_bytes());
        let tree = dm::parser::parse(&ctx, dm::indents::IndentProcessor::new(&ctx, lexer));
        let proc_val = tree.root().get_proc("f").unwrap();
        let code = proc_val.code.as_ref().unwrap();
        let mut locals = Vec::new();
        let mut max_line = 0;
        inspect_block(code, file, &mut max_line, &mut locals);
        let names: Vec<&str> = locals.iter().map(|l| l.name.as_str()).collect();
        assert!(names.contains(&"inside"), "locals: {names:?}");
        assert!(names.contains(&"k"), "locals: {names:?}");
        assert!(!names.contains(&dm::ast::LOOP_VALUE), "leaked LOOP_VALUE: {names:?}");
        assert!(!names.contains(&dm::ast::LOOP_KEY), "leaked LOOP_KEY: {names:?}");
    }
}
