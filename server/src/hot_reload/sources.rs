//! Match fragments by source file and override order on the fast path, and
//! escalate to a background full-tree structural diff when macros, includes,
//! vars, or proc layouts change.
use crate::interp::{HotProcChainPatch, HotVarPatch};
use dm::{
    ast::{
        Block, Case, Expression, Follow, Parameter, PathOp, ProcDeclKind, Statement, Term, UnaryOp,
        VarStatement,
    },
    constants::{Constant, Pop},
    objtree::{NodeIndex, ObjectTree, ProcValue, TypeProc, VarValue},
    preprocessor::Preprocessor,
    Context, FileId,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc,
    },
};

pub(super) type Patch = (NodeIndex, usize, &'static str, ProcValue);

pub(super) const COMMIT_PENDING: u8 = 0;
pub(super) const COMMIT_APPLIED: u8 = 1;
pub(super) const COMMIT_REJECTED: u8 = 2;

pub(super) enum ParseError {
    Diagnostics(Vec<super::Diagnostic>),
    Fatal(anyhow::Error),
}

impl From<anyhow::Error> for ParseError {
    fn from(err: anyhow::Error) -> Self {
        Self::Fatal(err)
    }
}

pub(super) enum ParseOutcome {
    Fast {
        slot_patches: Vec<Patch>,
        chain_patches: Vec<HotProcChainPatch>,
    },
    NeedsFullTreeDiff,
}

pub(super) struct FullDiffResult {
    pub slot_patches: Vec<Patch>,
    pub chain_patches: Vec<HotProcChainPatch>,
    pub var_patches: Vec<HotVarPatch>,
    pub needs_reboot: Vec<String>,
    pub new_source_files: Vec<PathBuf>,
    pub structural_reloaded: bool,
    pub commit_status: Option<Arc<AtomicU8>>,
}

#[derive(Default)]
struct Layout {
    procs: HashMap<(String, String), Vec<usize>>,
    vars: HashSet<(String, String)>,
    var_values: HashSet<(String, String)>,
}

struct BaselineSnapshot {
    context: Context,
    active_tree: Option<ObjectTree>,
    history: crate::compiled_cache::BootHistory,
    dirty_since_baseline: HashSet<(NodeIndex, String)>,
}

pub(super) struct Sources {
    context: Context,
    world: &'static ObjectTree,
    active_tree: Option<ObjectTree>,
    dme: PathBuf,
    defines: Vec<(String, String)>,
    history: crate::compiled_cache::BootHistory,
    layouts: Option<HashMap<FileId, Layout>>,
    dirty_since_baseline: HashSet<(NodeIndex, String)>,
    pending_rollback: Option<(Arc<AtomicU8>, BaselineSnapshot)>,
}

impl Sources {
    pub fn new(
        ctx: Context,
        world: &'static ObjectTree,
        dme: PathBuf,
        defines: Vec<(String, String)>,
        history: crate::compiled_cache::BootHistory,
    ) -> Self {
        Self {
            context: ctx,
            world,
            active_tree: None,
            dme,
            defines,
            history,
            layouts: None,
            dirty_since_baseline: HashSet::new(),
            pending_rollback: None,
        }
    }

    fn baseline_tree(&self) -> &ObjectTree {
        self.active_tree.as_ref().unwrap_or(self.world)
    }

    /// Reconcile any in-flight structural commit with the main thread's atomic
    /// validation outcome so `Sources` never diverges from the running VM.
    pub fn reconcile_pending_commit(&mut self) {
        let Some((status, _)) = &self.pending_rollback else {
            return;
        };
        match status.load(Ordering::Acquire) {
            COMMIT_APPLIED => {
                self.pending_rollback = None;
            }
            COMMIT_REJECTED => {
                let (_, prev) = self.pending_rollback.take().unwrap();
                self.context = prev.context;
                self.active_tree = prev.active_tree;
                self.history = prev.history;
                self.dirty_since_baseline = prev.dirty_since_baseline;
                self.layouts = None;
            }
            _ => {}
        }
    }

    pub fn boot_stamp(
        &mut self,
        path: &Path,
    ) -> anyhow::Result<Option<dm::dependencies::FileStamp>> {
        let history = self.history.get()?;
        Ok(self.context.get_file(path).and_then(|id| history.source_stamp(id)))
    }

    fn layouts(tree: &ObjectTree) -> HashMap<FileId, Layout> {
        let mut files = HashMap::<_, Layout>::new();
        for ty in tree.iter_types() {
            let path = ty.get().path.as_str();
            for (name, proc) in &ty.get().procs {
                for (i, value) in proc
                    .value
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| !v.location.is_builtins())
                {
                    files
                        .entry(value.location.file)
                        .or_default()
                        .procs
                        .entry((path.to_owned(), name.clone()))
                        .or_default()
                        .push(i);
                }
            }
            for (name, var) in &ty.get().vars {
                if let Some(decl) = &var.declaration {
                    if !decl.location.is_builtins() {
                        files
                            .entry(decl.location.file)
                            .or_default()
                            .vars
                            .insert((path.to_owned(), name.clone()));
                    }
                }
                if name == "parent_type" && !var.value.location.is_builtins() {
                    files
                        .entry(var.value.location.file)
                        .or_default()
                        .vars
                        .insert((path.to_owned(), name.clone()));
                } else if !var.value.location.is_builtins() {
                    files
                        .entry(var.value.location.file)
                        .or_default()
                        .var_values
                        .insert((path.to_owned(), name.clone()));
                }
            }
        }
        files
    }

    /// Fast single-file fragment parse. Returns `NeedsFullTreeDiff` whenever
    /// macros, includes, types, var declarations/values, or proc chains changed.
    pub fn parse(&mut self, path: &Path) -> std::result::Result<ParseOutcome, ParseError> {
        self.reconcile_pending_commit();
        let Some(id) = self.context.get_file(path) else {
            return Ok(ParseOutcome::NeedsFullTreeDiff);
        };
        let history = self.history.get()?;
        let ctx = &self.context;
        let file = self.dme.parent().unwrap_or(Path::new(".")).join(path);
        let mut pp = match Preprocessor::fragment(ctx, &self.dme, &file, id, history.clone()) {
            Ok(pp) => pp,
            Err(_) => {
                // Missing/ambiguous include entry or newly removed file: let full-tree
                // parsing either resolve cleanly or emit exact diagnostics.
                return Ok(ParseOutcome::NeedsFullTreeDiff);
            }
        };
        let tokens = dm::indents::IndentProcessor::new(ctx, pp.by_ref());
        let tree = dm::parser::Parser::parse_fragment(ctx, tokens);
        let directives_changed = pp
            .take_history()
            .is_none_or(|frag| history.directives_changed(id, &frag));
        let raw_errors = ctx.take_errors();
        let include_changed = raw_errors.iter().any(|e| {
            e.severity() == dm::Severity::Error
                && e.description() == "changed or ambiguous include requires reboot"
        });
        if directives_changed || include_changed {
            return Ok(ParseOutcome::NeedsFullTreeDiff);
        }
        let fallback_file = path.to_string_lossy().replace('\\', "/");
        let ts = super::now_epoch_ms();
        let diagnostics: Vec<super::Diagnostic> = raw_errors
            .into_iter()
            .filter(|e| e.severity() == dm::Severity::Error)
            .map(|e| {
                let loc = e.location();
                let file = if loc.file.is_valid_source() {
                    ctx.file_path(loc.file)
                        .to_string_lossy()
                        .replace('\\', "/")
                } else {
                    fallback_file.clone()
                };
                super::Diagnostic {
                    file,
                    line: loc.line,
                    column: loc.column,
                    message: e.description().to_owned(),
                    timestamp_ms: ts,
                }
            })
            .collect();
        if !diagnostics.is_empty() {
            return Err(ParseError::Diagnostics(diagnostics));
        }

        if self.layouts.is_none() {
            let built = Self::layouts(self.baseline_tree());
            self.layouts = Some(built);
        }
        let baseline = self.active_tree.as_ref().unwrap_or(self.world);
        let layouts = self.layouts.as_ref().unwrap();
        let empty = Layout::default();
        let layout = layouts.get(&id).unwrap_or(&empty);

        let mut slot_patches = Vec::new();
        let mut chain_patches = Vec::new();
        let mut seen_vars = HashSet::new();
        let mut seen_var_values = HashSet::new();
        let mut seen_procs = HashSet::new();

        for ty in tree.iter_types() {
            let path_str = ty.get().path.as_str();
            let Some(boot_owner) = self.world.find(path_str) else {
                return Ok(ParseOutcome::NeedsFullTreeDiff);
            };
            let Some(base_owner) = baseline.find(path_str) else {
                return Ok(ParseOutcome::NeedsFullTreeDiff);
            };

            for (name, var) in &ty.get().vars {
                let name_str = name.as_str();
                let key = (path_str.to_owned(), name_str.to_owned());
                if var
                    .declaration
                    .as_ref()
                    .is_some_and(|d| d.location.file == id)
                {
                    if !layout.vars.contains(&key)
                        || base_owner
                            .vars
                            .get(name_str)
                            .and_then(|v| v.declaration.as_ref())
                            .map(|d| &d.var_type)
                            != var.declaration.as_ref().map(|d| &d.var_type)
                    {
                        return Ok(ParseOutcome::NeedsFullTreeDiff);
                    }
                    seen_vars.insert(key.clone());
                }
                if name_str == "parent_type" && var.value.location.file == id {
                    let new_parent =
                        dm::objtree::parent_constant(None, var.value.expression.as_ref());
                    if new_parent.as_deref() != base_owner.parent_type().map(|p| p.get().path.as_str())
                    {
                        return Ok(ParseOutcome::NeedsFullTreeDiff);
                    }
                    seen_vars.insert(key);
                } else if var.value.location.file == id {
                    let Some(base_var) = base_owner.vars.get(name_str) else {
                        return Ok(ParseOutcome::NeedsFullTreeDiff);
                    };
                    if layout.var_values.contains(&key) {
                        seen_var_values.insert(key);
                        if !fragment_var_value_matches(&var.value, &base_var.value) {
                            return Ok(ParseOutcome::NeedsFullTreeDiff);
                        }
                    } else if var.declaration.is_none() {
                        // A brand-new override in a file that did not previously set this var.
                        return Ok(ParseOutcome::NeedsFullTreeDiff);
                    }
                }
            }

            for (name, proc) in &ty.get().procs {
                let values: Vec<_> = proc
                    .value
                    .iter()
                    .filter(|v| v.location.file == id)
                    .collect();
                if values.is_empty() {
                    continue;
                }
                let key = (path_str.to_owned(), name.clone());
                let Some(indices) = layout
                    .procs
                    .get(&key)
                    .filter(|slots| slots.len() == values.len())
                else {
                    return Ok(ParseOutcome::NeedsFullTreeDiff);
                };
                seen_procs.insert(key);
                let Some(base_proc) = base_owner.get().procs.get(name.as_str()) else {
                    return Ok(ParseOutcome::NeedsFullTreeDiff);
                };
                let declared_kind = |p: &TypeProc| {
                    p.declaration
                        .as_ref()
                        .filter(|d| d.location.file == id)
                        .map(|d| (d.kind, d.flags))
                };
                if declared_kind(base_proc) != declared_kind(proc) {
                    return Ok(ParseOutcome::NeedsFullTreeDiff);
                }

                let boot_proc = boot_owner.get().procs.get_key_value(name.as_str());
                if let Some((stable_name, _)) =
                    boot_proc.filter(|(_, p)| p.value.len() == base_proc.value.len())
                {
                    let stable_name = stable_name.as_str();
                    for (&idx, value) in indices.iter().zip(values) {
                        slot_patches.push((boot_owner.index(), idx, stable_name, value.clone()));
                    }
                } else {
                    // Hot-added proc or hot-extended chain from an earlier structural reload.
                    if indices.len() != base_proc.value.len()
                        && self
                            .dirty_since_baseline
                            .contains(&(boot_owner.index(), name.clone()))
                    {
                        return Ok(ParseOutcome::NeedsFullTreeDiff);
                    }
                    let mut merged = base_proc.value.clone();
                    for (&idx, value) in indices.iter().zip(values) {
                        if idx >= merged.len() {
                            return Ok(ParseOutcome::NeedsFullTreeDiff);
                        }
                        merged[idx] = value.clone();
                    }
                    chain_patches.push(HotProcChainPatch {
                        ty: boot_owner.index(),
                        name: name.clone(),
                        values: merged,
                    });
                }
            }
        }

        if layout.vars.iter().any(|k| !seen_vars.contains(k))
            || layout.var_values.iter().any(|k| !seen_var_values.contains(k))
            || layout.procs.keys().any(|k| !seen_procs.contains(k))
        {
            return Ok(ParseOutcome::NeedsFullTreeDiff);
        }

        for (ty, _, name, _) in &slot_patches {
            self.dirty_since_baseline.insert((*ty, (*name).to_owned()));
        }
        for chain in &chain_patches {
            self.dirty_since_baseline
                .insert((chain.ty, chain.name.clone()));
        }

        Ok(ParseOutcome::Fast {
            slot_patches,
            chain_patches,
        })
    }

    /// Re-parse the entire `.dme` into an owned, non-leaked `ObjectTree` and
    /// diff against the active baseline tree. Runs strictly on the background
    /// `dmrun-reload` worker thread.
    pub fn full_tree_diff(&mut self) -> std::result::Result<FullDiffResult, ParseError> {
        self.reconcile_pending_commit();
        let (new_ctx, new_tree, new_history) =
            match crate::parse_tree_for_hot_reload(&self.dme, &self.defines)? {
                Ok(parsed) => parsed,
                Err(diagnostics) => return Err(ParseError::Diagnostics(diagnostics)),
            };

        let mut new_source_files = Vec::new();
        new_ctx.clone_file_list().for_each(|p| {
            if p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("dm")) {
                new_source_files.push(p.to_path_buf());
            }
        });

        let baseline = self.baseline_tree();
        let mut slot_patches = Vec::new();
        let mut chain_patches = Vec::new();
        let mut var_patches = Vec::new();
        let mut needs_reboot = Vec::new();

        // 1. Removed types.
        for base_ty in baseline.iter_types() {
            let path = base_ty.get().path.as_str();
            if new_tree.find(path).is_none() {
                needs_reboot.push(format!("removed type {path}"));
            }
        }

        // 2. New types, parent_type changes, vars, and procs on surviving types.
        for new_ty in new_tree.iter_types() {
            let path = new_ty.get().path.as_str();
            let Some(boot_ty) = self.world.find(path) else {
                needs_reboot.push(format!("new type {path}"));
                continue;
            };
            let Some(base_ty) = baseline.find(path) else {
                needs_reboot.push(format!("new type {path}"));
                continue;
            };

            let new_parent = new_ty.parent_type().map(|p| p.get().path.as_str());
            let base_parent = base_ty.parent_type().map(|p| p.get().path.as_str());
            if new_parent != base_parent {
                needs_reboot.push(format!("changed {path}/parent_type"));
            }

            // 2a. Removed vars on this type.
            for (name, base_var) in &base_ty.get().vars {
                if name == "parent_type" {
                    continue;
                }
                let base_is_builtin = base_var.value.location.is_builtins()
                    && base_var
                        .declaration
                        .as_ref()
                        .is_none_or(|d| d.location.is_builtins());
                if base_is_builtin {
                    continue;
                }
                match new_ty.get().vars.get(name) {
                    None => {
                        needs_reboot.push(format!("removed var {path}/var/{name}"));
                    }
                    Some(new_var) => {
                        let lost_decl = base_var
                            .declaration
                            .as_ref()
                            .is_some_and(|d| !d.location.is_builtins())
                            && new_var
                                .declaration
                                .as_ref()
                                .is_none_or(|d| d.location.is_builtins());
                        let reverted_to_builtin = new_var.value.location.is_builtins()
                            && new_var
                                .declaration
                                .as_ref()
                                .is_none_or(|d| d.location.is_builtins());
                        if lost_decl || reverted_to_builtin {
                            needs_reboot.push(format!("removed var {path}/var/{name}"));
                        }
                    }
                }
            }

            // 2b. New or modified vars on this type.
            for (name, new_var) in &new_ty.get().vars {
                if name == "parent_type" {
                    continue;
                }
                let new_is_builtin = new_var.value.location.is_builtins()
                    && new_var
                        .declaration
                        .as_ref()
                        .is_none_or(|d| d.location.is_builtins());
                if new_is_builtin {
                    continue;
                }
                let new_decl = new_var
                    .declaration
                    .as_deref()
                    .or_else(|| new_ty.get_var_declaration(name));
                let new_is_static =
                    new_ty.is_root() || new_decl.is_some_and(|d| d.var_type.flags.is_static());
                let new_decl_type_path = new_decl.and_then(|d| {
                    (!d.var_type.type_path.is_empty()).then(|| d.var_type.type_path.to_vec())
                });

                let changed = if let Some(base_var) = base_ty.get().vars.get(name) {
                    let base_decl = base_var
                        .declaration
                        .as_deref()
                        .or_else(|| base_ty.get_var_declaration(name));
                    let base_is_static = base_ty.is_root()
                        || base_decl.is_some_and(|d| d.var_type.flags.is_static());
                    if new_is_static != base_is_static {
                        needs_reboot.push(format!("changed static flag {path}/var/{name}"));
                        continue;
                    }
                    let base_was_builtin = base_var.value.location.is_builtins()
                        && base_var
                            .declaration
                            .as_ref()
                            .is_none_or(|d| d.location.is_builtins());
                    let base_decl_type_path = base_decl.and_then(|d| {
                        (!d.var_type.type_path.is_empty()).then(|| d.var_type.type_path.to_vec())
                    });
                    let newly_declared =
                        new_var.declaration.is_some() && base_var.declaration.is_none();
                    base_was_builtin
                        || newly_declared
                        || new_decl_type_path != base_decl_type_path
                        || !var_value_eq_no_loc(&base_var.value, &new_var.value)
                } else {
                    // Check whether an inherited var had a conflicting static flag.
                    if let Some(base_inherited) = base_ty.get_var_declaration(name) {
                        let base_is_static =
                            base_ty.is_root() || base_inherited.var_type.flags.is_static();
                        if new_is_static != base_is_static {
                            needs_reboot.push(format!("changed static flag {path}/var/{name}"));
                            continue;
                        }
                    }
                    true
                };

                if !changed {
                    continue;
                }
                let Some(normalized) = normalize_hot_var_value(&new_var.value) else {
                    needs_reboot.push(format!(
                        "complex non-constant var initializer {path}/var/{name}"
                    ));
                    continue;
                };
                var_patches.push(HotVarPatch {
                    ty: boot_ty.index(),
                    name: name.clone(),
                    is_static: new_is_static,
                    value: normalized,
                    decl_type_path: new_decl_type_path,
                });
            }

            // 2c. Removed procs on this type.
            for (name, base_proc) in &base_ty.get().procs {
                let base_has_user = base_proc.value.iter().any(|v| !v.location.is_builtins());
                if !base_has_user {
                    continue;
                }
                let still_has_user = new_ty
                    .get()
                    .procs
                    .get(name)
                    .is_some_and(|p| p.value.iter().any(|v| !v.location.is_builtins()));
                if !still_has_user {
                    needs_reboot.push(format!("removed proc {path}/{name}"));
                }
            }

            // 2d. New or modified procs on this type.
            for (name, new_proc) in &new_ty.get().procs {
                let new_vals = &new_proc.value;
                let new_has_user = new_vals.iter().any(|v| !v.location.is_builtins());
                if !new_has_user {
                    continue;
                }
                let base_proc = base_ty.get().procs.get(name);
                let boot_proc = boot_ty.get().procs.get_key_value(name);

                if let Some(base_proc) = base_proc {
                    let decl_sig = |p: &TypeProc| p.declaration.as_ref().map(|d| (d.kind, d.flags));
                    if decl_sig(base_proc) != decl_sig(new_proc) {
                        needs_reboot.push(format!("changed proc or verb declaration {path}/{name}"));
                        continue;
                    }
                } else if new_proc
                    .declaration
                    .as_ref()
                    .is_some_and(|d| d.kind == ProcDeclKind::Verb)
                {
                    needs_reboot.push(format!("new verb declaration {path}/{name}"));
                    continue;
                }

                let boot_len = boot_proc.map_or(0, |(_, p)| p.value.len());
                let base_len = base_proc.map_or(0, |p| p.value.len());
                if new_vals.len() < boot_len || new_vals.len() < base_len {
                    needs_reboot.push(format!("shrunk override chain {path}/{name}"));
                    continue;
                }

                let is_dirty = self
                    .dirty_since_baseline
                    .contains(&(boot_ty.index(), name.clone()));
                let same_as_base = base_proc.is_some_and(|bp| {
                    bp.value.len() == new_vals.len()
                        && bp
                            .value
                            .iter()
                            .zip(new_vals)
                            .all(|(a, b)| proc_value_eq_no_loc(a, b))
                });
                if same_as_base && !is_dirty {
                    continue;
                }

                if boot_len > 0 && new_vals.len() == boot_len {
                    let (stable_name, orig_proc) = boot_proc.unwrap();
                    let stable_name = stable_name.as_str();
                    for (idx, new_val) in new_vals.iter().enumerate() {
                        let slot_unchanged = !is_dirty
                            && base_proc
                                .and_then(|bp| bp.value.get(idx))
                                .is_some_and(|old_val| proc_value_eq_no_loc(old_val, new_val));
                        if slot_unchanged {
                            continue;
                        }
                        if !static_sites_compatible(&orig_proc.value[idx], new_val) {
                            needs_reboot.push(format!("changed proc-static layout {path}/{name}"));
                            continue;
                        }
                        slot_patches.push((boot_ty.index(), idx, stable_name, new_val.clone()));
                    }
                } else {
                    let boot_vals = boot_proc.map(|(_, p)| p.value.as_slice()).unwrap_or(&[]);
                    let mut static_ok = true;
                    for (boot_pv, next_pv) in boot_vals.iter().zip(new_vals.iter()) {
                        if !static_sites_compatible(boot_pv, next_pv) {
                            static_ok = false;
                            break;
                        }
                    }
                    if static_ok
                        && new_vals[boot_vals.len()..]
                            .iter()
                            .any(|pv| !proc_static_sites(pv).is_empty())
                    {
                        static_ok = false;
                    }
                    if !static_ok {
                        needs_reboot.push(format!("changed proc-static layout {path}/{name}"));
                        continue;
                    }
                    chain_patches.push(HotProcChainPatch {
                        ty: boot_ty.index(),
                        name: name.clone(),
                        values: new_vals.clone(),
                    });
                }
            }
        }

        // Strict atomic safety: if ANY unreloadable change exists, discard ALL
        // patches and drop `new_ctx`/`new_tree`/`new_history` cleanly (zero leaks).
        if !needs_reboot.is_empty() {
            return Ok(FullDiffResult {
                slot_patches: Vec::new(),
                chain_patches: Vec::new(),
                var_patches: Vec::new(),
                needs_reboot,
                new_source_files,
                structural_reloaded: false,
                commit_status: None,
            });
        }

        // Install parent-type var patches before subtype overrides.
        var_patches.sort_by_key(|patch| type_depth(self.world, patch.ty));

        let status = Arc::new(AtomicU8::new(COMMIT_PENDING));
        let prev = BaselineSnapshot {
            context: std::mem::replace(&mut self.context, new_ctx),
            active_tree: self.active_tree.replace(new_tree),
            history: std::mem::replace(
                &mut self.history,
                crate::compiled_cache::BootHistory::Ready(Arc::new(new_history)),
            ),
            dirty_since_baseline: std::mem::take(&mut self.dirty_since_baseline),
        };
        self.layouts = None;
        self.pending_rollback = Some((status.clone(), prev));

        Ok(FullDiffResult {
            slot_patches,
            chain_patches,
            var_patches,
            needs_reboot,
            new_source_files,
            structural_reloaded: true,
            commit_status: Some(status),
        })
    }
}

fn type_depth(tree: &ObjectTree, mut ty: NodeIndex) -> usize {
    let mut depth = 0;
    while let Some(parent) = tree[ty].parent_type_index() {
        depth += 1;
        ty = parent;
    }
    depth
}

fn is_empty_list_expr(mut expr: &Expression) -> bool {
    while let Some(Term::Expr(inner)) = expr.as_term() {
        expr = inner;
    }
    matches!(expr.as_term(), Some(Term::List(items)) if items.is_empty())
}

fn try_fold_literal_expr(expr: &Expression) -> Option<Constant> {
    match expr {
        Expression::Base { term, follow } => {
            if follow.is_empty() {
                match &term.elem {
                    Term::Null => Some(Constant::Null(None)),
                    Term::Int(i) => Some(Constant::Float(*i as f32)),
                    Term::Float(f) => Some(Constant::Float(*f)),
                    Term::String(s) if !s.is_raw() => Some(Constant::String(s.clone())),
                    Term::Resource(r) => Some(Constant::Resource(dm::ast::Ident2::from(r.as_str()))),
                    Term::Prefab(p)
                        if p.vars.is_empty()
                            && !p.path.is_empty()
                            && p.path.iter().all(|(op, _)| matches!(op, PathOp::Slash)) =>
                    {
                        let path: Box<[String]> =
                            p.path.iter().map(|(_, seg)| seg.clone()).collect();
                        Some(Constant::Prefab(Box::new(Pop {
                            path,
                            vars: Box::new([]),
                        })))
                    }
                    Term::Expr(inner) => try_fold_literal_expr(inner),
                    _ => None,
                }
            } else if follow.len() == 1 {
                match (&follow[0].elem, &term.elem) {
                    (Follow::Unary(UnaryOp::Neg), Term::Int(i)) => {
                        Some(Constant::Float(-(*i as f32)))
                    }
                    (Follow::Unary(UnaryOp::Neg), Term::Float(f)) => Some(Constant::Float(-*f)),
                    (Follow::Unary(UnaryOp::Neg), Term::Expr(inner)) => {
                        match try_fold_literal_expr(inner) {
                            Some(Constant::Float(f)) => Some(Constant::Float(-f)),
                            _ => None,
                        }
                    }
                    _ => None,
                }
            } else {
                None
            }
        }
        _ => None,
    }
}

fn normalize_hot_var_value(raw: &VarValue) -> Option<VarValue> {
    let mut val = raw.clone();
    match &val.constant {
        Some(Constant::List(items)) => {
            if !items.is_empty() {
                return None;
            }
            if let Some(expr) = val.expression.as_ref() {
                if !is_empty_list_expr(expr) {
                    return None;
                }
            }
            Some(val)
        }
        Some(Constant::New { .. }) | Some(Constant::Call(..)) => None,
        Some(Constant::Prefab(pop)) if !pop.vars.is_empty() => None,
        Some(
            Constant::Null(_)
            | Constant::Float(_)
            | Constant::String(_)
            | Constant::Resource(_)
            | Constant::Prefab(_),
        ) => Some(val),
        None => match val.expression.as_ref() {
            None => Some(val),
            Some(expr) if is_empty_list_expr(expr) => Some(val),
            Some(expr) => {
                let folded = try_fold_literal_expr(expr)?;
                val.constant = Some(folded);
                Some(val)
            }
        },
    }
}

/// Compare a fragment-parsed `VarValue` (unfolded) against a compacted baseline
/// `VarValue` without false positives on normal single-file proc edits.
fn fragment_var_value_matches(frag: &VarValue, base: &VarValue) -> bool {
    if let Some(base_expr) = base.expression.as_ref() {
        return frag
            .expression
            .as_ref()
            .is_some_and(|frag_expr| expr_eq_no_loc(frag_expr, base_expr));
    }
    match (frag.expression.as_ref().and_then(|e| e.as_term()), &base.constant) {
        (None, None | Some(Constant::Null(_))) => frag.expression.is_none(),
        (Some(Term::Null), Some(Constant::Null(_))) => true,
        (Some(Term::Int(a)), Some(Constant::Float(b))) => (*a as f32).to_bits() == b.to_bits(),
        (Some(Term::Float(a)), Some(Constant::Float(b))) => a.to_bits() == b.to_bits(),
        (Some(Term::String(a)), Some(Constant::String(b))) => !a.is_raw() && a == b,
        _ => false,
    }
}

fn collect_static_block<'a>(block: &'a Block, out: &mut Vec<&'a VarStatement>) {
    for statement in block.iter() {
        collect_static_statement(&statement.elem, out);
    }
}

fn collect_static_statement<'a>(statement: &'a Statement, out: &mut Vec<&'a VarStatement>) {
    match statement {
        Statement::Var(v) if v.var_type.flags.is_static() => out.push(v),
        Statement::Vars(vs) => {
            for v in vs.iter().filter(|v| v.var_type.flags.is_static()) {
                out.push(v);
            }
        }
        Statement::If { arms, else_arm } => {
            for (_, block) in arms.iter() {
                collect_static_block(block, out);
            }
            if let Some(block) = else_arm {
                collect_static_block(block, out);
            }
        }
        Statement::ForLoop { init, block, .. } => {
            if let Some(init) = init {
                collect_static_statement(init, out);
            }
            collect_static_block(block, out);
        }
        Statement::While { block, .. }
        | Statement::DoWhile { block, .. }
        | Statement::ForInfinite { block }
        | Statement::Spawn { block, .. }
        | Statement::Label { block, .. } => collect_static_block(block, out),
        Statement::Switch { cases, default, .. } => {
            for (_, block) in cases.iter() {
                collect_static_block(block, out);
            }
            if let Some(block) = default {
                collect_static_block(block, out);
            }
        }
        Statement::TryCatch {
            try_block,
            catch_block,
            ..
        } => {
            collect_static_block(try_block, out);
            collect_static_block(catch_block, out);
        }
        Statement::ForList(f) => collect_static_block(&f.block, out),
        Statement::ForRange(f) => collect_static_block(&f.block, out),
        Statement::ForKeyValue(f) => collect_static_block(&f.block, out),
        _ => {}
    }
}

fn proc_static_sites(value: &ProcValue) -> Vec<&VarStatement> {
    let mut sites = Vec::new();
    if let Some(block) = &value.code {
        collect_static_block(block, &mut sites);
    }
    sites
}

fn static_sites_compatible(old: &ProcValue, new: &ProcValue) -> bool {
    let a = proc_static_sites(old);
    let b = proc_static_sites(new);
    a.len() == b.len()
        && a.iter()
            .zip(&b)
            .all(|(x, y)| x.name == y.name && x.var_type == y.var_type)
}

pub(super) fn proc_value_eq_no_loc(a: &ProcValue, b: &ProcValue) -> bool {
    a.parameters.len() == b.parameters.len()
        && a.parameters
            .iter()
            .zip(b.parameters.iter())
            .all(|(x, y)| param_eq_no_loc(x, y))
        && match (&a.code, &b.code) {
            (None, None) => true,
            (Some(x), Some(y)) => block_eq_no_loc(x, y),
            _ => false,
        }
}

fn var_value_eq_no_loc(a: &VarValue, b: &VarValue) -> bool {
    a.constant == b.constant
        && match (&a.expression, &b.expression) {
            (None, None) => true,
            (Some(x), Some(y)) => expr_eq_no_loc(x, y),
            _ => false,
        }
}

fn opt_expr_eq_no_loc(a: Option<&Expression>, b: Option<&Expression>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => expr_eq_no_loc(x, y),
        _ => false,
    }
}

fn slice_expr_eq_no_loc(a: &[Expression], b: &[Expression]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| expr_eq_no_loc(x, y))
}

fn opt_slice_expr_eq_no_loc(
    a: Option<&[Expression]>,
    b: Option<&[Expression]>,
) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => slice_expr_eq_no_loc(x, y),
        _ => false,
    }
}

fn param_eq_no_loc(a: &Parameter, b: &Parameter) -> bool {
    a.var_type == b.var_type
        && a.name == b.name
        && a.input_type == b.input_type
        && opt_expr_eq_no_loc(a.default.as_ref(), b.default.as_ref())
        && opt_expr_eq_no_loc(a.in_list.as_deref(), b.in_list.as_deref())
}

fn prefab_eq_no_loc(a: &dm::ast::Prefab, b: &dm::ast::Prefab) -> bool {
    a.path == b.path
        && a.vars.len() == b.vars.len()
        && a.vars
            .iter()
            .zip(b.vars.iter())
            .all(|((ka, va), (kb, vb))| ka == kb && expr_eq_no_loc(va, vb))
}

fn follow_eq_no_loc(a: &Follow, b: &Follow) -> bool {
    match (a, b) {
        (Follow::Index(ka, ea), Follow::Index(kb, eb)) => ka == kb && expr_eq_no_loc(ea, eb),
        (Follow::Field(ka, ia), Follow::Field(kb, ib)) => ka == kb && ia == ib,
        (Follow::Call(ka, ia, aa), Follow::Call(kb, ib, ab)) => {
            ka == kb && ia == ib && slice_expr_eq_no_loc(aa, ab)
        }
        (Follow::Unary(oa), Follow::Unary(ob)) => oa == ob,
        (Follow::StaticField(ia), Follow::StaticField(ib)) => ia == ib,
        (Follow::ProcReference(ia), Follow::ProcReference(ib)) => ia == ib,
        _ => false,
    }
}

fn term_eq_no_loc(a: &Term, b: &Term) -> bool {
    match (a, b) {
        (Term::Null, Term::Null) => true,
        (Term::Int(x), Term::Int(y)) => x == y,
        (Term::Float(x), Term::Float(y)) => x.to_bits() == y.to_bits(),
        (Term::Ident(x), Term::Ident(y)) => x == y,
        (Term::String(x), Term::String(y)) => x == y,
        (Term::Resource(x), Term::Resource(y)) => x == y,
        (Term::As(x), Term::As(y)) => x == y,
        (Term::__PROC__, Term::__PROC__) => true,
        (Term::__TYPE__, Term::__TYPE__) => true,
        (Term::__IMPLIED_TYPE__, Term::__IMPLIED_TYPE__) => true,
        (Term::Expr(x), Term::Expr(y)) => expr_eq_no_loc(x, y),
        (Term::Prefab(x), Term::Prefab(y)) => prefab_eq_no_loc(x, y),
        (Term::InterpString(ha, pa), Term::InterpString(hb, pb)) => {
            ha == hb
                && pa.len() == pb.len()
                && pa
                    .iter()
                    .zip(pb.iter())
                    .all(|((ea, sa), (eb, sb))| sa == sb && opt_expr_eq_no_loc(ea.as_ref(), eb.as_ref()))
        }
        (Term::Call(ia, aa), Term::Call(ib, ab)) => ia == ib && slice_expr_eq_no_loc(aa, ab),
        (Term::SelfCall(aa), Term::SelfCall(ab)) => slice_expr_eq_no_loc(aa, ab),
        (Term::ParentCall(aa), Term::ParentCall(ab)) => slice_expr_eq_no_loc(aa, ab),
        (Term::NewImplicit { args: aa }, Term::NewImplicit { args: ab }) => {
            opt_slice_expr_eq_no_loc(aa.as_deref(), ab.as_deref())
        }
        (
            Term::NewPrefab {
                prefab: pa,
                args: aa,
            },
            Term::NewPrefab {
                prefab: pb,
                args: ab,
            },
        ) => prefab_eq_no_loc(pa, pb) && opt_slice_expr_eq_no_loc(aa.as_deref(), ab.as_deref()),
        (
            Term::NewMiniExpr {
                expr: ea,
                args: aa,
            },
            Term::NewMiniExpr {
                expr: eb,
                args: ab,
            },
        ) => ea == eb && opt_slice_expr_eq_no_loc(aa.as_deref(), ab.as_deref()),
        (Term::List(aa), Term::List(ab)) => slice_expr_eq_no_loc(aa, ab),
        (
            Term::Input {
                args: aa,
                input_type: ita,
                in_list: ila,
            },
            Term::Input {
                args: ab,
                input_type: itb,
                in_list: ilb,
            },
        ) => {
            ita == itb
                && slice_expr_eq_no_loc(aa, ab)
                && opt_expr_eq_no_loc(ila.as_deref(), ilb.as_deref())
        }
        (
            Term::Locate {
                args: aa,
                in_list: ila,
            },
            Term::Locate {
                args: ab,
                in_list: ilb,
            },
        ) => slice_expr_eq_no_loc(aa, ab) && opt_expr_eq_no_loc(ila.as_deref(), ilb.as_deref()),
        (Term::Pick(pa), Term::Pick(pb)) => {
            pa.len() == pb.len()
                && pa.iter().zip(pb.iter()).all(|((wa, ea), (wb, eb))| {
                    opt_expr_eq_no_loc(wa.as_ref(), wb.as_ref()) && expr_eq_no_loc(ea, eb)
                })
        }
        (Term::DynamicCall(la, aa), Term::DynamicCall(lb, ab)) => {
            slice_expr_eq_no_loc(la, lb) && slice_expr_eq_no_loc(aa, ab)
        }
        (
            Term::ExternalCall {
                library: la,
                function: fa,
                args: aa,
            },
            Term::ExternalCall {
                library: lb,
                function: fb,
                args: ab,
            },
        ) => {
            opt_expr_eq_no_loc(la.as_deref(), lb.as_deref())
                && expr_eq_no_loc(fa, fb)
                && slice_expr_eq_no_loc(aa, ab)
        }
        (Term::GlobalIdent(x), Term::GlobalIdent(y)) => x == y,
        (Term::GlobalCall(ia, aa), Term::GlobalCall(ib, ab)) => {
            ia == ib && slice_expr_eq_no_loc(aa, ab)
        }
        _ => false,
    }
}

fn expr_eq_no_loc(a: &Expression, b: &Expression) -> bool {
    match (a, b) {
        (
            Expression::Base {
                term: ta,
                follow: fa,
            },
            Expression::Base {
                term: tb,
                follow: fb,
            },
        ) => {
            term_eq_no_loc(&ta.elem, &tb.elem)
                && fa.len() == fb.len()
                && fa
                    .iter()
                    .zip(fb.iter())
                    .all(|(x, y)| follow_eq_no_loc(&x.elem, &y.elem))
        }
        (
            Expression::BinaryOp {
                op: oa,
                lhs: la,
                rhs: ra,
            },
            Expression::BinaryOp {
                op: ob,
                lhs: lb,
                rhs: rb,
            },
        ) => oa == ob && expr_eq_no_loc(la, lb) && expr_eq_no_loc(ra, rb),
        (
            Expression::AssignOp {
                op: oa,
                lhs: la,
                rhs: ra,
            },
            Expression::AssignOp {
                op: ob,
                lhs: lb,
                rhs: rb,
            },
        ) => oa == ob && expr_eq_no_loc(la, lb) && expr_eq_no_loc(ra, rb),
        (
            Expression::TernaryOp {
                cond: ca,
                if_: ia,
                else_: ea,
            },
            Expression::TernaryOp {
                cond: cb,
                if_: ib,
                else_: eb,
            },
        ) => expr_eq_no_loc(ca, cb) && expr_eq_no_loc(ia, ib) && expr_eq_no_loc(ea, eb),
        _ => false,
    }
}

fn var_stmt_eq_no_loc(a: &VarStatement, b: &VarStatement) -> bool {
    a.var_type == b.var_type
        && a.name == b.name
        && opt_expr_eq_no_loc(a.value.as_ref(), b.value.as_ref())
}

fn case_eq_no_loc(a: &Case, b: &Case) -> bool {
    match (a, b) {
        (Case::Exact(ea), Case::Exact(eb)) => expr_eq_no_loc(ea, eb),
        (Case::Range(sa, ea), Case::Range(sb, eb)) => {
            expr_eq_no_loc(sa, sb) && expr_eq_no_loc(ea, eb)
        }
        _ => false,
    }
}

fn block_eq_no_loc(a: &Block, b: &Block) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .all(|(x, y)| stmt_eq_no_loc(&x.elem, &y.elem))
}

fn opt_block_eq_no_loc(a: Option<&Block>, b: Option<&Block>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => block_eq_no_loc(x, y),
        _ => false,
    }
}

fn stmt_eq_no_loc(a: &Statement, b: &Statement) -> bool {
    match (a, b) {
        (Statement::Expr(ea), Statement::Expr(eb)) => expr_eq_no_loc(ea, eb),
        (Statement::Return(ea), Statement::Return(eb)) => {
            opt_expr_eq_no_loc(ea.as_deref(), eb.as_deref())
        }
        (Statement::Throw(ea), Statement::Throw(eb)) => expr_eq_no_loc(ea, eb),
        (
            Statement::While {
                condition: ca,
                block: ba,
            },
            Statement::While {
                condition: cb,
                block: bb,
            },
        ) => expr_eq_no_loc(ca, cb) && block_eq_no_loc(ba, bb),
        (
            Statement::DoWhile {
                block: ba,
                condition: ca,
            },
            Statement::DoWhile {
                block: bb,
                condition: cb,
            },
        ) => block_eq_no_loc(ba, bb) && expr_eq_no_loc(&ca.elem, &cb.elem),
        (
            Statement::If {
                arms: aa,
                else_arm: ea,
            },
            Statement::If {
                arms: ab,
                else_arm: eb,
            },
        ) => {
            aa.len() == ab.len()
                && aa.iter().zip(ab.iter()).all(|((ca, ba), (cb, bb))| {
                    expr_eq_no_loc(&ca.elem, &cb.elem) && block_eq_no_loc(ba, bb)
                })
                && opt_block_eq_no_loc(ea.as_ref(), eb.as_ref())
        }
        (Statement::ForInfinite { block: ba }, Statement::ForInfinite { block: bb }) => {
            block_eq_no_loc(ba, bb)
        }
        (
            Statement::ForLoop {
                init: ia,
                test: ta,
                inc: inca,
                block: ba,
            },
            Statement::ForLoop {
                init: ib,
                test: tb,
                inc: incb,
                block: bb,
            },
        ) => {
            let opt_stmt = |x: Option<&Statement>, y: Option<&Statement>| match (x, y) {
                (None, None) => true,
                (Some(x), Some(y)) => stmt_eq_no_loc(x, y),
                _ => false,
            };
            opt_stmt(ia.as_deref(), ib.as_deref())
                && opt_expr_eq_no_loc(ta.as_deref(), tb.as_deref())
                && opt_stmt(inca.as_deref(), incb.as_deref())
                && block_eq_no_loc(ba, bb)
        }
        (Statement::ForList(fa), Statement::ForList(fb)) => {
            fa.var_type == fb.var_type
                && fa.name == fb.name
                && fa.input_type == fb.input_type
                && opt_expr_eq_no_loc(fa.in_list.as_ref(), fb.in_list.as_ref())
                && block_eq_no_loc(&fa.block, &fb.block)
        }
        (Statement::ForKeyValue(fa), Statement::ForKeyValue(fb)) => {
            fa.var_type == fb.var_type
                && fa.key == fb.key
                && fa.value == fb.value
                && opt_expr_eq_no_loc(fa.in_list.as_ref(), fb.in_list.as_ref())
                && block_eq_no_loc(&fa.block, &fb.block)
        }
        (Statement::ForRange(fa), Statement::ForRange(fb)) => {
            fa.var_type == fb.var_type
                && fa.name == fb.name
                && expr_eq_no_loc(&fa.start, &fb.start)
                && expr_eq_no_loc(&fa.end, &fb.end)
                && opt_expr_eq_no_loc(fa.step.as_deref(), fb.step.as_deref())
                && block_eq_no_loc(&fa.block, &fb.block)
        }
        (Statement::Var(va), Statement::Var(vb)) => var_stmt_eq_no_loc(va, vb),
        (Statement::Vars(va), Statement::Vars(vb)) => {
            va.len() == vb.len()
                && va
                    .iter()
                    .zip(vb.iter())
                    .all(|(x, y)| var_stmt_eq_no_loc(x, y))
        }
        (
            Statement::Setting {
                name: na,
                mode: ma,
                value: va,
            },
            Statement::Setting {
                name: nb,
                mode: mb,
                value: vb,
            },
        ) => na == nb && ma == mb && expr_eq_no_loc(va, vb),
        (
            Statement::Spawn {
                delay: da,
                block: ba,
            },
            Statement::Spawn {
                delay: db,
                block: bb,
            },
        ) => opt_expr_eq_no_loc(da.as_deref(), db.as_deref()) && block_eq_no_loc(ba, bb),
        (
            Statement::Switch {
                input: ia,
                cases: ca,
                default: da,
            },
            Statement::Switch {
                input: ib,
                cases: cb,
                default: db,
            },
        ) => {
            expr_eq_no_loc(ia, ib)
                && ca.len() == cb.len()
                && ca.iter().zip(cb.iter()).all(|((ksa, ba), (ksb, bb))| {
                    ksa.elem.len() == ksb.elem.len()
                        && ksa
                            .elem
                            .iter()
                            .zip(ksb.elem.iter())
                            .all(|(x, y)| case_eq_no_loc(x, y))
                        && block_eq_no_loc(ba, bb)
                })
                && opt_block_eq_no_loc(da.as_ref(), db.as_ref())
        }
        (
            Statement::TryCatch {
                try_block: ta,
                catch_params: pa,
                catch_block: ca,
            },
            Statement::TryCatch {
                try_block: tb,
                catch_params: pb,
                catch_block: cb,
            },
        ) => pa == pb && block_eq_no_loc(ta, tb) && block_eq_no_loc(ca, cb),
        (Statement::Continue(la), Statement::Continue(lb)) => la == lb,
        (Statement::Break(la), Statement::Break(lb)) => la == lb,
        (Statement::Goto(la), Statement::Goto(lb)) => la == lb,
        (
            Statement::Label {
                name: na,
                block: ba,
            },
            Statement::Label {
                name: nb,
                block: bb,
            },
        ) => na == nb && block_eq_no_loc(ba, bb),
        (Statement::Del(ea), Statement::Del(eb)) => expr_eq_no_loc(ea, eb),
        (Statement::Crash(ea), Statement::Crash(eb)) => {
            opt_expr_eq_no_loc(ea.as_deref(), eb.as_deref())
        }
        _ => false,
    }
}
