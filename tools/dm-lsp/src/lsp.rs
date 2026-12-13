//! DM Language Server Protocol (LSP) server over JSON-RPC 2.0 stdio framing.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde_json::{json, Value};

use crate::rpc::{read_message, write_message};
use crate::workspace::{
    discover_dme, normalize_path, parse_define_arg, path_to_uri, uri_to_path, WorkspaceIndex,
};

#[derive(Debug, Clone, Default)]
pub struct LspConfig {
    pub dme_path: Option<PathBuf>,
    pub defines: Vec<(String, String)>,
}

pub struct LspServer {
    config: LspConfig,
    workspace_root: Option<PathBuf>,
    dme_path: Option<PathBuf>,
    defines: Vec<(String, String)>,
    overlays: HashMap<PathBuf, String>,
    index: Option<WorkspaceIndex>,
    published_diag_paths: HashSet<PathBuf>,
    shutdown_requested: bool,
}

impl LspServer {
    pub fn new(config: LspConfig) -> Self {
        let dme_path = config.dme_path.as_deref().map(normalize_path);
        let defines = config.defines.clone();
        Self {
            config,
            workspace_root: None,
            dme_path,
            defines,
            overlays: HashMap::new(),
            index: None,
            published_diag_paths: HashSet::new(),
            shutdown_requested: false,
        }
    }

    /// Run the LSP message loop until `exit` or EOF. Returns the process exit code.
    pub fn run<R: BufRead, W: Write>(&mut self, reader: &mut R, writer: &mut W) -> Result<i32> {
        while let Some(msg) = read_message(reader)? {
            let method = msg.get("method").and_then(Value::as_str);
            let id = msg.get("id").cloned();
            let params = msg.get("params").cloned().unwrap_or(Value::Null);

            match (method, id) {
                (Some("initialize"), Some(id)) => {
                    let result = self.handle_initialize(&params);
                    self.send_result(writer, id, result)?;
                }
                (Some("initialized"), _) => {
                    self.reindex(writer, None)?;
                }
                (Some("shutdown"), Some(id)) => {
                    self.shutdown_requested = true;
                    self.send_result(writer, id, Value::Null)?;
                }
                (Some("exit"), _) => {
                    return Ok(if self.shutdown_requested { 0 } else { 1 });
                }
                (Some("textDocument/didOpen"), _) => {
                    self.handle_did_open(&params, writer)?;
                }
                (Some("textDocument/didChange"), _) => {
                    self.handle_did_change(&params, writer)?;
                }
                (Some("textDocument/didSave"), _) => {
                    self.handle_did_save(&params, writer)?;
                }
                (Some("textDocument/didClose"), _) => {
                    self.handle_did_close(&params, writer)?;
                }
                (Some("textDocument/definition"), Some(id)) => {
                    let result = self.handle_definition(&params);
                    self.send_result(writer, id, result)?;
                }
                (Some("textDocument/hover"), Some(id)) => {
                    let result = self.handle_hover(&params);
                    self.send_result(writer, id, result)?;
                }
                (Some("textDocument/completion"), Some(id)) => {
                    let result = self.handle_completion(&params);
                    self.send_result(writer, id, result)?;
                }
                (Some("textDocument/documentSymbol"), Some(id)) => {
                    let result = self.handle_document_symbol(&params);
                    self.send_result(writer, id, result)?;
                }
                (Some("workspace/symbol"), Some(id)) => {
                    let result = self.handle_workspace_symbol(&params);
                    self.send_result(writer, id, result)?;
                }
                (Some("$/cancelRequest"), _) | (Some("$/setTrace"), _) => {}
                (Some(other), Some(id)) => {
                    self.send_error(writer, id, -32601, &format!("method not found: {other}"))?;
                }
                _ => {}
            }
        }
        Ok(if self.shutdown_requested { 0 } else { 0 })
    }

    fn handle_initialize(&mut self, params: &Value) -> Value {
        // Determine workspace root from rootUri, workspaceFolders, or rootPath.
        if let Some(root_uri) = params.get("rootUri").and_then(Value::as_str) {
            self.workspace_root = uri_to_path(root_uri);
        } else if let Some(first_folder) = params
            .get("workspaceFolders")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(|f| f.get("uri"))
            .and_then(Value::as_str)
        {
            self.workspace_root = uri_to_path(first_folder);
        } else if let Some(root_path) = params.get("rootPath").and_then(Value::as_str) {
            self.workspace_root = Some(normalize_path(Path::new(root_path)));
        }

        // Parse initializationOptions: { dmePath?: string, defines?: string[] | Record<string, string> }
        if let Some(opts) = params.get("initializationOptions") {
            if self.dme_path.is_none() {
                if let Some(dme) = opts
                    .get("dmePath")
                    .or_else(|| opts.get("dme"))
                    .and_then(Value::as_str)
                {
                    let p = PathBuf::from(dme);
                    let resolved = if p.is_absolute() {
                        p
                    } else if let Some(root) = &self.workspace_root {
                        root.join(p)
                    } else {
                        p
                    };
                    self.dme_path = Some(normalize_path(&resolved));
                }
            }
            if let Some(defs) = opts.get("defines") {
                if let Some(arr) = defs.as_array() {
                    for item in arr.iter().filter_map(Value::as_str) {
                        self.defines.push(parse_define_arg(item));
                    }
                } else if let Some(map) = defs.as_object() {
                    for (k, v) in map {
                        let val = match v {
                            Value::String(s) => s.clone(),
                            Value::Null => String::new(),
                            other => other.to_string(),
                        };
                        self.defines.push((k.clone(), val));
                    }
                }
            }
        }

        if self.dme_path.is_none() {
            if let Some(root) = &self.workspace_root {
                self.dme_path = discover_dme(root);
            }
        }

        json!({
            "capabilities": {
                "textDocumentSync": {
                    "openClose": true,
                    "change": 1,
                    "save": { "includeText": true }
                },
                "definitionProvider": true,
                "hoverProvider": true,
                "completionProvider": {
                    "triggerCharacters": ["/", ".", ":"]
                },
                "documentSymbolProvider": true,
                "workspaceSymbolProvider": true
            },
            "serverInfo": {
                "name": "dmrun-lsp",
                "version": env!("CARGO_PKG_VERSION")
            }
        })
    }

    fn handle_did_open<W: Write>(&mut self, params: &Value, writer: &mut W) -> Result<()> {
        let Some(td) = params.get("textDocument") else {
            return Ok(());
        };
        let Some(uri) = td.get("uri").and_then(Value::as_str) else {
            return Ok(());
        };
        let Some(text) = td.get("text").and_then(Value::as_str) else {
            return Ok(());
        };
        let Some(path) = uri_to_path(uri) else {
            return Ok(());
        };

        // Discover `.dme` from the file's directory or parent if not set yet.
        if self.dme_path.is_none() {
            self.dme_path = discover_dme_upwards(&path);
        }

        let disk_matches = std::fs::read_to_string(&path).ok().as_deref() == Some(text);
        self.overlays.insert(path.clone(), text.to_owned());

        if self.index.is_none() || !disk_matches {
            self.reindex(writer, Some(&path))?;
        } else {
            // Index is already current; publish diagnostics for this opened file.
            self.publish_for_file(writer, &path)?;
        }
        Ok(())
    }

    fn handle_did_change<W: Write>(&mut self, params: &Value, writer: &mut W) -> Result<()> {
        let Some(uri) = params
            .get("textDocument")
            .and_then(|td| td.get("uri"))
            .and_then(Value::as_str)
        else {
            return Ok(());
        };
        let Some(path) = uri_to_path(uri) else {
            return Ok(());
        };
        let Some(changes) = params.get("contentChanges").and_then(Value::as_array) else {
            return Ok(());
        };

        let mut text = self
            .overlays
            .get(&path)
            .cloned()
            .or_else(|| std::fs::read_to_string(&path).ok())
            .unwrap_or_default();

        for change in changes {
            let Some(new_text) = change.get("text").and_then(Value::as_str) else {
                continue;
            };
            if let Some(range) = change.get("range") {
                apply_incremental_change(&mut text, range, new_text);
            } else {
                text = new_text.to_owned();
            }
        }
        self.overlays.insert(path.clone(), text);
        self.reindex(writer, Some(&path))
    }

    fn handle_did_save<W: Write>(&mut self, params: &Value, writer: &mut W) -> Result<()> {
        let Some(uri) = params
            .get("textDocument")
            .and_then(|td| td.get("uri"))
            .and_then(Value::as_str)
        else {
            return Ok(());
        };
        let Some(path) = uri_to_path(uri) else {
            return Ok(());
        };
        if let Some(text) = params.get("text").and_then(Value::as_str) {
            self.overlays.insert(path.clone(), text.to_owned());
        } else {
            self.overlays.remove(&path);
        }
        self.reindex(writer, Some(&path))
    }

    fn handle_did_close<W: Write>(&mut self, params: &Value, writer: &mut W) -> Result<()> {
        let Some(uri) = params
            .get("textDocument")
            .and_then(|td| td.get("uri"))
            .and_then(Value::as_str)
        else {
            return Ok(());
        };
        let Some(path) = uri_to_path(uri) else {
            return Ok(());
        };
        let prev = self.overlays.remove(&path);
        let disk = std::fs::read_to_string(&path).ok();
        if prev != disk {
            self.reindex(writer, Some(&path))?;
        }
        Ok(())
    }

    fn ensure_indexed(&mut self) {
        if self.index.is_none() {
            if let Some(dme) = &self.dme_path {
                if let Ok(idx) = WorkspaceIndex::build(dme, &self.defines, &self.overlays) {
                    self.index = Some(idx);
                }
            }
        }
    }

    fn reindex<W: Write>(&mut self, writer: &mut W, focus_file: Option<&Path>) -> Result<()> {
        let Some(dme) = self.dme_path.clone() else {
            return Ok(());
        };
        match WorkspaceIndex::build(&dme, &self.defines, &self.overlays) {
            Ok(idx) => {
                self.index = Some(idx);
                self.publish_diagnostics(writer, focus_file)?;
            }
            Err(err) => {
                if let Some(uri) = path_to_uri(&dme) {
                    self.send_notification(
                        writer,
                        "textDocument/publishDiagnostics",
                        json!({
                            "uri": uri,
                            "diagnostics": [{
                                "range": {
                                    "start": { "line": 0, "character": 0 },
                                    "end": { "line": 0, "character": 1 }
                                },
                                "severity": 1,
                                "source": "dmrun-lang",
                                "message": err.to_string()
                            }]
                        }),
                    )?;
                }
            }
        }
        Ok(())
    }

    fn publish_diagnostics<W: Write>(
        &mut self,
        writer: &mut W,
        focus_file: Option<&Path>,
    ) -> Result<()> {
        let Some(index) = &self.index else {
            return Ok(());
        };
        let current_map = index.lsp_diagnostics_map();
        let mut next_published = HashSet::new();

        // Clear previously errored files that now have 0 diagnostics.
        let mut cleared: Vec<PathBuf> = self
            .published_diag_paths
            .iter()
            .filter(|p| !current_map.contains_key(*p))
            .cloned()
            .collect();
        cleared.sort();
        for path in cleared {
            if let Some(uri) = path_to_uri(&path) {
                self.send_notification(
                    writer,
                    "textDocument/publishDiagnostics",
                    json!({ "uri": uri, "diagnostics": [] }),
                )?;
            }
        }

        // Publish current diagnostics.
        let mut focus_published = false;
        let focus_norm = focus_file.map(normalize_path);
        for (path, diags) in &current_map {
            if focus_norm.as_deref() == Some(path.as_path()) {
                focus_published = true;
            }
            next_published.insert(path.clone());
            if let Some(uri) = path_to_uri(path) {
                self.send_notification(
                    writer,
                    "textDocument/publishDiagnostics",
                    json!({ "uri": uri, "diagnostics": diags }),
                )?;
            }
        }

        // Ensure the actively edited/opened file gets an explicit empty diagnostics
        // notification if it had no errors and wasn't already cleared above.
        if let Some(focus) = focus_norm {
            if !focus_published && !self.published_diag_paths.contains(&focus) {
                if let Some(uri) = path_to_uri(&focus) {
                    self.send_notification(
                        writer,
                        "textDocument/publishDiagnostics",
                        json!({ "uri": uri, "diagnostics": [] }),
                    )?;
                }
            }
        }

        self.published_diag_paths = next_published;
        Ok(())
    }

    fn publish_for_file<W: Write>(&self, writer: &mut W, path: &Path) -> Result<()> {
        let norm = normalize_path(path);
        let diags = self
            .index
            .as_ref()
            .and_then(|idx| idx.lsp_diagnostics_map().remove(&norm))
            .unwrap_or_default();
        if let Some(uri) = path_to_uri(&norm) {
            self.send_notification(
                writer,
                "textDocument/publishDiagnostics",
                json!({ "uri": uri, "diagnostics": diags }),
            )?;
        }
        Ok(())
    }

    fn handle_definition(&mut self, params: &Value) -> Value {
        self.ensure_indexed();
        let Some((path, line, col)) = extract_text_doc_pos(params) else {
            return Value::Null;
        };
        self.index
            .as_ref()
            .and_then(|idx| idx.goto_definition(&path, line, col, &self.overlays))
            .unwrap_or(Value::Null)
    }

    fn handle_hover(&mut self, params: &Value) -> Value {
        self.ensure_indexed();
        let Some((path, line, col)) = extract_text_doc_pos(params) else {
            return Value::Null;
        };
        self.index
            .as_ref()
            .and_then(|idx| idx.hover(&path, line, col, &self.overlays))
            .unwrap_or(Value::Null)
    }

    fn handle_completion(&mut self, params: &Value) -> Value {
        self.ensure_indexed();
        let Some((path, line, col)) = extract_text_doc_pos(params) else {
            return json!([]);
        };
        self.index
            .as_ref()
            .map(|idx| idx.completion(&path, line, col, &self.overlays))
            .unwrap_or_else(|| json!([]))
    }

    fn handle_document_symbol(&mut self, params: &Value) -> Value {
        self.ensure_indexed();
        let Some(uri) = params
            .get("textDocument")
            .and_then(|td| td.get("uri"))
            .and_then(Value::as_str)
        else {
            return json!([]);
        };
        let Some(path) = uri_to_path(uri) else {
            return json!([]);
        };
        self.index
            .as_ref()
            .map(|idx| idx.document_symbols(&path))
            .unwrap_or_else(|| json!([]))
    }

    fn handle_workspace_symbol(&mut self, params: &Value) -> Value {
        self.ensure_indexed();
        let query = params.get("query").and_then(Value::as_str).unwrap_or("");
        self.index
            .as_ref()
            .map(|idx| idx.workspace_symbols(query))
            .unwrap_or_else(|| json!([]))
    }

    fn send_result<W: Write>(&self, writer: &mut W, id: Value, result: Value) -> Result<()> {
        write_message(
            writer,
            &json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": result
            }),
        )?;
        Ok(())
    }

    fn send_error<W: Write>(
        &self,
        writer: &mut W,
        id: Value,
        code: i32,
        message: &str,
    ) -> Result<()> {
        write_message(
            writer,
            &json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": code,
                    "message": message
                }
            }),
        )?;
        Ok(())
    }

    fn send_notification<W: Write>(
        &self,
        writer: &mut W,
        method: &str,
        params: Value,
    ) -> Result<()> {
        write_message(
            writer,
            &json!({
                "jsonrpc": "2.0",
                "method": method,
                "params": params
            }),
        )?;
        Ok(())
    }

    pub fn config(&self) -> &LspConfig {
        &self.config
    }
}

fn extract_text_doc_pos(params: &Value) -> Option<(PathBuf, u32, u32)> {
    let uri = params
        .get("textDocument")
        .and_then(|td| td.get("uri"))
        .and_then(Value::as_str)?;
    let path = uri_to_path(uri)?;
    let pos = params.get("position")?;
    let line = pos.get("line").and_then(Value::as_u64)? as u32;
    let col = pos.get("character").and_then(Value::as_u64)? as u32;
    Some((path, line, col))
}

fn discover_dme_upwards(file: &Path) -> Option<PathBuf> {
    if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("dme")) {
        return Some(normalize_path(file));
    }
    let mut dir = file.parent();
    for _ in 0..5 {
        let Some(d) = dir else { break };
        if let Some(found) = discover_dme(d) {
            return Some(found);
        }
        dir = d.parent();
    }
    None
}

fn apply_incremental_change(text: &mut String, range: &Value, replacement: &str) {
    let Some(start_line) = range.pointer("/start/line").and_then(Value::as_u64) else {
        return;
    };
    let Some(start_char) = range.pointer("/start/character").and_then(Value::as_u64) else {
        return;
    };
    let Some(end_line) = range.pointer("/end/line").and_then(Value::as_u64) else {
        return;
    };
    let Some(end_char) = range.pointer("/end/character").and_then(Value::as_u64) else {
        return;
    };
    let start_offset = lsp_pos_to_byte_offset(text, start_line as usize, start_char as usize);
    let end_offset = lsp_pos_to_byte_offset(text, end_line as usize, end_char as usize);
    if start_offset <= end_offset && end_offset <= text.len() {
        text.replace_range(start_offset..end_offset, replacement);
    }
}

fn lsp_pos_to_byte_offset(text: &str, target_line: usize, target_utf16_col: usize) -> usize {
    let mut line = 0usize;
    let mut line_start = 0usize;
    for (idx, ch) in text.char_indices() {
        if line == target_line {
            line_start = idx;
            break;
        }
        if ch == '\n' {
            line += 1;
            line_start = idx + 1;
        }
    }
    if line < target_line {
        return text.len();
    }
    let mut col = 0usize;
    for (rel_idx, ch) in text[line_start..].char_indices() {
        if col >= target_utf16_col || ch == '\n' {
            return line_start + rel_idx;
        }
        col += ch.len_utf16();
    }
    text.len()
}
