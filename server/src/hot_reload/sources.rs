//! Match fragments by source file and override order. A declaration cannot
//! acquire a new runtime slot while existing frames and instances use the tree.
use anyhow::anyhow;
use dm::{
    objtree::{NodeIndex, ObjectTree, ProcValue},
    preprocessor::Preprocessor,
    Context, FileId,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

pub(super) type Patch = (NodeIndex, usize, &'static str, ProcValue);

pub(super) enum ParseError {
    Diagnostics(Vec<super::Diagnostic>),
    Fatal(anyhow::Error),
}

impl From<anyhow::Error> for ParseError {
    fn from(err: anyhow::Error) -> Self {
        Self::Fatal(err)
    }
}

#[derive(Default)]
struct Layout {
    procs: HashMap<(&'static str, &'static str), Vec<usize>>,
    vars: HashSet<(&'static str, &'static str)>,
}

pub(super) struct Sources {
    context: Context,
    world: &'static ObjectTree,
    dme: PathBuf,
    history: crate::compiled_cache::BootHistory,
    layouts: Option<HashMap<FileId, Layout>>,
}

impl Sources {
    pub fn new(
        ctx: Context,
        world: &'static ObjectTree,
        dme: PathBuf,
        history: crate::compiled_cache::BootHistory,
    ) -> Self {
        Self {
            context: ctx,
            world,
            dme,
            history,
            layouts: None,
        }
    }

    pub fn boot_stamp(
        &mut self,
        path: &Path,
    ) -> anyhow::Result<Option<dm::dependencies::FileStamp>> {
        let history = self.history.get()?;
        Ok(self.context.get_file(path).and_then(|id| history.source_stamp(id)))
    }

    fn layouts(world: &'static ObjectTree) -> HashMap<FileId, Layout> {
        let mut files = HashMap::<_, Layout>::new();
        for ty in world.iter_types() {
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
                        .entry((path, name))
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
                            .insert((path, name));
                    }
                }
                if name == "parent_type" && !var.value.location.is_builtins() {
                    files
                        .entry(var.value.location.file)
                        .or_default()
                        .vars
                        .insert((path, name));
                }
            }
        }
        files
    }

    pub fn parse(
        &mut self,
        path: &Path,
        warnings: &mut Vec<String>,
    ) -> std::result::Result<Vec<Patch>, ParseError> {
        let id = self
            .context
            .get_file(path)
            .ok_or_else(|| anyhow!("{} is outside the boot include graph", path.display()))?;
        let history = self.history.get()?;
        let ctx = &self.context;
        let file = self.dme.parent().unwrap().join(path);
        let mut pp = Preprocessor::fragment(ctx, &self.dme, &file, id, history.clone())
            .map_err(anyhow::Error::from)?;
        let tokens = dm::indents::IndentProcessor::new(ctx, pp.by_ref());
        let tree = dm::parser::Parser::parse_fragment(ctx, tokens);
        if history.directives_changed(id, &pp.take_history().unwrap()) {
            warnings.push(format!(
                "changed preprocessor directives in {}; other files retain their boot macros",
                path.display()
            ));
        }
        let fallback_file = path.to_string_lossy().replace('\\', "/");
        let ts = super::now_epoch_ms();
        let diagnostics: Vec<super::Diagnostic> = ctx
            .take_errors()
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
        let layouts = self
            .layouts
            .get_or_insert_with(|| Self::layouts(self.world));
        let empty = Layout::default();
        let layout = layouts.get(&id).unwrap_or(&empty);
        let mut patches = Vec::new();
        let mut seen_vars = HashSet::new();
        let mut seen_procs = HashSet::new();
        for ty in tree.iter_types() {
            let path = ty.get().path.as_str();
            let Some(owner) = self.world.find(path) else {
                warnings.push(format!("new type {path}"));
                continue;
            };
            for (name, var) in &ty.get().vars {
                let name = name.as_str();
                let key = (path, name);
                if var
                    .declaration
                    .as_ref()
                    .is_some_and(|d| d.location.file == id)
                {
                    seen_vars.insert(key);
                    if !layout.vars.contains(&key)
                        || owner
                            .vars
                            .get(name)
                            .and_then(|v| v.declaration.as_ref())
                            .map(|d| &d.var_type)
                            != var.declaration.as_ref().map(|d| &d.var_type)
                    {
                        warnings.push(format!("changed declaration {path}/var/{name}"));
                    }
                }
                if name == "parent_type" && var.value.location.file == id {
                    seen_vars.insert(key);
                    let new = dm::objtree::parent_constant(None, var.value.expression.as_ref());
                    if new.as_deref() != owner.parent_type().map(|p| p.get().path.as_str()) {
                        warnings.push(format!("changed {path}/parent_type"));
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
                let key = (path, name.as_str());
                seen_procs.insert(key);
                let Some(((_, name), indices)) = layout
                    .procs
                    .get_key_value(&key)
                    .filter(|(_, slots)| slots.len() == values.len())
                else {
                    warnings.push(format!("new or changed override chain {path}/{name}"));
                    continue;
                };
                let (stable_name, original) = owner.get().procs.get_key_value(name).unwrap();
                let declared_kind = |proc: &dm::objtree::TypeProc| {
                    proc.declaration
                        .as_ref()
                        .filter(|d| d.location.file == id)
                        .map(|d| (d.kind, d.flags))
                };
                if declared_kind(original) != declared_kind(proc) {
                    warnings.push(format!("changed proc or verb declaration {path}/{name}"));
                }
                let stable_name = stable_name.as_str();
                for (&idx, value) in indices.iter().zip(values) {
                    patches.push((owner.index(), idx, stable_name, value.clone()));
                }
            }
        }
        for (path, name) in layout.vars.difference(&seen_vars) {
            warnings.push(format!("removed {path}/{name}"));
        }
        for &(path, name) in layout.procs.keys().filter(|key| !seen_procs.contains(*key)) {
            warnings.push(format!("removed proc {path}/{name}"));
        }
        Ok(patches)
    }
}
