//! All filesystem traversal and frontend work runs off the world thread.
use super::sources::{ParseError, ParseOutcome, Sources};
use super::{now_epoch_ms, Action, Admin, Batch, Command, Diagnostic, HotReloadConfig};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Source,
    Skin,
    Media,
    Catalog,
    Client,
    Environment,
}

type Stamp = dm::dependencies::FileStamp;

pub(super) struct Watch {
    root: PathBuf,
    dme: PathBuf,
    client: PathBuf,
    fixed: BTreeMap<PathBuf, Kind>,
    entries: HashMap<PathBuf, Option<Stamp>>,
    directories: HashMap<(PathBuf, bool), (SystemTime, Vec<PathBuf>, Vec<PathBuf>)>,
    failed: HashSet<PathBuf>,
    active_errors: BTreeMap<String, Vec<Diagnostic>>,
    pending_sources: HashSet<PathBuf>,
    boot: SystemTime,
    sources: Sources,
    fonts: serde_json::Value,
    skins: Vec<PathBuf>,
    admin: Option<Arc<Admin>>,
}

impl Watch {
    pub fn new(
        dme: &Path,
        files: &dm::FileList,
        skins: Vec<PathBuf>,
        sources: Sources,
        fonts: serde_json::Value,
        boot: SystemTime,
    ) -> Self {
        let root = dme.parent().unwrap().to_owned();
        let mut fixed = BTreeMap::new();
        files.for_each(|p| {
            if p.extension().is_some_and(|ext| ext == "dm") {
                fixed.insert(root.join(p), Kind::Source);
            }
        });
        fixed.insert(dme.into(), Kind::Environment);
        for p in &skins {
            fixed.insert(p.clone(), Kind::Skin);
        }
        Self {
            root,
            dme: dme.to_owned(),
            client: crate::net::client_dir(),
            fixed,
            entries: HashMap::new(),
            directories: HashMap::new(),
            failed: HashSet::new(),
            active_errors: BTreeMap::new(),
            pending_sources: HashSet::new(),
            boot,
            sources,
            fonts,
            skins,
            admin: None,
        }
    }

    pub fn with_admin(mut self, admin: Arc<Admin>) -> Self {
        self.admin = Some(admin);
        self
    }

    /// Cache directory listings. Unchanged polls stat tracked files and
    /// directories without reopening or decoding any source or media.
    fn discover(&mut self, dir: &Path, client: bool, found: &mut BTreeMap<PathBuf, Kind>) {
        let Ok(time) = dir.metadata().and_then(|m| m.modified()) else {
            return;
        };
        let key = (dir.to_owned(), client);
        if !self
            .directories
            .get(&key)
            .is_some_and(|(t, _, _)| *t == time)
        {
            let Ok(entries) = dir.read_dir() else { return };
            let (mut dirs, mut files) = (Vec::new(), Vec::new());
            for e in entries.flatten() {
                let path = e.path();
                let Ok(ty) = e.file_type() else { continue };
                if ty.is_dir() || (ty.is_symlink() && dir == self.root && path.is_dir()) {
                    if !client && dir == self.root && matches!(e.file_name().to_str(), Some("data" | "tmp")) {
                        continue;
                    }
                    if !matches!(
                        e.file_name().to_str(),
                        Some(".git" | "node_modules" | "target" | "dmrun-cache" | "dmrun-rsc")
                    ) {
                        dirs.push(path);
                    }
                } else if client || crate::net::is_media(&path) || self.catalog(&path) {
                    files.push(path);
                }
            }
            self.directories.insert(key.clone(), (time, dirs, files));
        }
        let (_, dirs, files) = &self.directories[&key];
        for path in files {
            found.insert(
                path.clone(),
                if client {
                    Kind::Client
                } else if self.catalog(path) {
                    Kind::Catalog
                } else {
                    Kind::Media
                },
            );
        }
        for sub in dirs.clone() {
            self.discover(&sub, client, found);
        }
    }

    fn catalog(&self, p: &Path) -> bool {
        p.parent() == Some(self.root.join("i18n").as_path())
            && p.extension().is_some_and(|e| e == "json")
    }

    fn scan(&mut self, explicit: Option<Vec<String>>, automatic: bool, watch_client: bool) -> Batch {
        self.sources.reconcile_pending_commit();
        let had_active_errors = !self.active_errors.is_empty();
        let mut batch = Batch {
            started_at: Some(Instant::now()),
            is_scan: true,
            ..Batch::default()
        };
        let mut paths = BTreeMap::new();
        let is_full_scan = explicit.is_none();
        let force = explicit.is_some();
        if let Some(names) = explicit {
            for name in names {
                let path = Path::new(&name);
                let rel = path.strip_prefix(&self.root).unwrap_or(path);
                if rel
                    .components()
                    .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
                {
                    let message = format!("invalid game-relative path {name}");
                    batch.report.errors.push(message.clone());
                    batch.report.diagnostics.push(Diagnostic {
                        file: name,
                        line: 0,
                        column: 0,
                        message,
                        timestamp_ms: now_epoch_ms(),
                    });
                    continue;
                }
                let p = self.root.join(rel);
                let kind = self.fixed.get(&p).copied().or_else(|| {
                    if self.catalog(&p) {
                        Some(Kind::Catalog)
                    } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dm"))
                        && p.is_file()
                    {
                        Some(Kind::Source)
                    } else if crate::net::is_media(&p)
                        && crate::net::safe_join(&self.root, &rel.to_string_lossy(), true).is_some()
                    {
                        Some(Kind::Media)
                    } else {
                        None
                    }
                });
                if let Some(kind) = kind {
                    paths.insert(p, kind);
                } else {
                    let message = format!("untracked reload path {name}");
                    batch.report.errors.push(message.clone());
                    batch.report.diagnostics.push(Diagnostic {
                        file: name,
                        line: 0,
                        column: 0,
                        message,
                        timestamp_ms: now_epoch_ms(),
                    });
                }
            }
        } else {
            self.discover(&self.root.clone(), false, &mut paths);
            if automatic && watch_client {
                self.discover(&self.client.join("dist"), true, &mut paths);
                paths.insert(self.client.join("index.html"), Kind::Client);
            }
            paths.extend(self.fixed.clone());
            for p in self.entries.keys() {
                if !paths.contains_key(p) {
                    let kind = if p.starts_with(&self.client) {
                        if !automatic || !watch_client {
                            continue;
                        }
                        Kind::Client
                    } else if self.catalog(p) {
                        Kind::Catalog
                    } else {
                        Kind::Media
                    };
                    paths.insert(p.clone(), kind);
                }
            }
            let watched_count = paths.len();
            batch.watched_files = Some(watched_count);
            if let Some(admin) = self.admin.as_ref() {
                admin.set_watched_files(watched_count);
            }
        }
        let mut parse_sources = false;
        let mut run_full_tree_diff = false;
        let mut changed_skins = Vec::new();
        for (p, kind) in paths {
            let stamp = p
                .metadata()
                .ok()
                .and_then(|m| Stamp::from_metadata(&m));
            // An explicit reload of generated media must not enroll it in future polls.
            let runtime_path = p.strip_prefix(&self.root).is_ok_and(|rel| rel.starts_with("data") || rel.starts_with("tmp"));
            let mut previous = if runtime_path && !self.fixed.contains_key(&p) {
                None
            } else {
                self.entries.insert(p.clone(), stamp)
            };
            if previous.is_none() && matches!(kind, Kind::Source | Kind::Environment) {
                match self
                    .sources
                    .boot_stamp(if matches!(kind, Kind::Environment) {
                        &p // The DME is registered under the original path.
                    } else {
                        p.strip_prefix(&self.root).unwrap_or(&p)
                    })
                {
                    Ok(Some(boot_stamp)) => previous = Some(Some(boot_stamp)),
                    Err(error) => {
                        let rel_str = p
                            .strip_prefix(&self.root)
                            .unwrap_or(&p)
                            .to_string_lossy()
                            .replace('\\', "/");
                        batch.report.errors.push(error.to_string());
                        batch.report.diagnostics.push(Diagnostic {
                            file: rel_str,
                            line: 0,
                            column: 0,
                            message: error.to_string(),
                            timestamp_ms: now_epoch_ms(),
                        });
                        continue;
                    }
                    Ok(None) => {}
                }
            }
            let changed = previous.map_or_else(
                || {
                    stamp.is_some_and(|s| s.modified >= self.boot)
                        || (stamp.is_none() && self.fixed.contains_key(&p))
                },
                |last| last != stamp,
            );
            if !force && !changed && (automatic || !self.failed.contains(&p)) {
                continue;
            }
            let rel = p.strip_prefix(&self.root).unwrap_or(&p);
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            batch.changed_files.insert(rel_str.clone());
            let result = match kind {
                Kind::Source if stamp.is_some() => {
                    self.pending_sources.insert(p.clone());
                    parse_sources = true;
                    Ok(())
                }
                Kind::Source => {
                    self.pending_sources.remove(&p);
                    run_full_tree_diff = true;
                    Ok(())
                }
                Kind::Environment => {
                    run_full_tree_diff = true;
                    Ok(())
                }
                Kind::Media => {
                    batch.assets.insert(rel_str.clone());
                    Ok(())
                }
                Kind::Skin => {
                    changed_skins.push(p.clone());
                    Ok(())
                }
                Kind::Catalog => crate::i18n::read_catalog(&p).map(|cat| {
                    batch
                        .catalogs
                        .push((p.file_stem().unwrap().to_string_lossy().into_owned(), cat));
                }),
                Kind::Client => {
                    batch.client = true;
                    Ok(())
                }
            };
            if let Err(error) = result {
                self.failed.insert(p.clone());
                let diag = Diagnostic {
                    file: rel_str.clone(),
                    line: 0,
                    column: 0,
                    message: error.to_string(),
                    timestamp_ms: now_epoch_ms(),
                };
                self.active_errors.insert(rel_str.clone(), vec![diag.clone()]);
                batch.report.diagnostics.push(diag);
                batch
                    .report
                    .errors
                    .push(format!("{}: {error}", rel.display()));
            } else if !matches!(kind, Kind::Source | Kind::Skin | Kind::Environment) {
                self.failed.remove(&p);
                self.active_errors.remove(&rel_str);
            }
        }
        if !changed_skins.is_empty() {
            match crate::skin::load_payload(&self.skins, &self.fonts) {
                Ok(skin) => {
                    for p in &changed_skins {
                        self.failed.remove(p);
                        let rel_str = p
                            .strip_prefix(&self.root)
                            .unwrap_or(p)
                            .to_string_lossy()
                            .replace('\\', "/");
                        self.active_errors.remove(&rel_str);
                    }
                    batch.skin = Some(skin);
                }
                Err(error) => {
                    let message = format!("{error:#}");
                    for p in &changed_skins {
                        let rel_str = p
                            .strip_prefix(&self.root)
                            .unwrap_or(p)
                            .to_string_lossy()
                            .replace('\\', "/");
                        let diag = Diagnostic {
                            file: rel_str.clone(),
                            line: 0,
                            column: 0,
                            message: message.clone(),
                            timestamp_ms: now_epoch_ms(),
                        };
                        self.active_errors.insert(rel_str, vec![diag.clone()]);
                        batch.report.diagnostics.push(diag);
                    }
                    self.failed.extend(changed_skins);
                    batch.report.errors.push(format!("skin: {message}"));
                }
            }
        }
        // When a prior structural change latched `needs_reboot_pending`, escalate
        // any `.dm` source scan (or manual full scan) to a full-tree diff so
        // reverting the structural change is verified across the entire `.dme` tree
        // rather than taking the single-file fast path.
        if !run_full_tree_diff
            && self.admin.as_ref().is_some_and(|a| a.needs_reboot_pending())
            && (parse_sources || (!automatic && is_full_scan))
        {
            run_full_tree_diff = true;
        }
        if parse_sources && !run_full_tree_diff {
            let mut fast_slots = Vec::new();
            let mut fast_chains = Vec::new();
            let mut fast_cleared = Vec::new();
            let mut fast_errors: Vec<(PathBuf, String, Vec<Diagnostic>, Vec<String>)> = Vec::new();
            for p in &self.pending_sources {
                let rel = p.strip_prefix(&self.root).unwrap_or(p);
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                match self.sources.parse(rel) {
                    Ok(ParseOutcome::Fast {
                        slot_patches,
                        chain_patches,
                    }) => {
                        fast_cleared.push(rel_str);
                        fast_slots.extend(slot_patches);
                        fast_chains.extend(chain_patches);
                    }
                    Ok(ParseOutcome::NeedsFullTreeDiff) => {
                        run_full_tree_diff = true;
                        break;
                    }
                    Err(ParseError::Diagnostics(diags)) => {
                        let errs = diags
                            .iter()
                            .map(|d| format!("{}: line {}:{}: {}", d.file, d.line, d.column, d.message))
                            .collect();
                        fast_errors.push((p.clone(), rel_str, diags, errs));
                    }
                    Err(ParseError::Fatal(error)) => {
                        let diag = Diagnostic {
                            file: rel_str.clone(),
                            line: 0,
                            column: 0,
                            message: error.to_string(),
                            timestamp_ms: now_epoch_ms(),
                        };
                        let err_msg = format!("{}: {error}", rel.display());
                        fast_errors.push((p.clone(), rel_str, vec![diag], vec![err_msg]));
                    }
                }
            }
            if !run_full_tree_diff {
                if fast_errors.is_empty() {
                    for rel_str in fast_cleared {
                        self.active_errors.remove(&rel_str);
                    }
                    batch.procs = fast_slots;
                    batch.hot_chains = fast_chains;
                    for p in self.pending_sources.drain() {
                        self.failed.remove(&p);
                    }
                } else {
                    // Atomic rollback: discard every pending proc patch when any source fails to compile.
                    for (p, rel_str, diags, errs) in fast_errors {
                        self.failed.insert(p);
                        self.active_errors.insert(rel_str, diags.clone());
                        batch.report.diagnostics.extend(diags);
                        batch.report.errors.extend(errs);
                    }
                }
            }
        }
        if run_full_tree_diff {
            let is_dm_file = |path: &str| {
                Path::new(path)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("dm") || e.eq_ignore_ascii_case("dme"))
            };
            match self.sources.full_tree_diff() {
                Ok(result) => {
                    self.active_errors.retain(|k, _| !is_dm_file(k));
                    self.failed.retain(|p| {
                        !p.extension().is_some_and(|e| {
                            e.eq_ignore_ascii_case("dm") || e.eq_ignore_ascii_case("dme")
                        })
                    });
                    self.pending_sources.clear();

                    let new_abs: HashSet<PathBuf> = result
                        .new_source_files
                        .iter()
                        .map(|rel| self.root.join(rel))
                        .collect();
                    let mut fixed_delta: isize = 0;
                    if result.needs_reboot.is_empty() {
                        let removed: Vec<PathBuf> = self
                            .fixed
                            .iter()
                            .filter_map(|(p, k)| {
                                (*k == Kind::Source && !new_abs.contains(p)).then(|| p.clone())
                            })
                            .collect();
                        for p in removed {
                            self.fixed.remove(&p);
                            self.entries.remove(&p);
                            self.failed.remove(&p);
                            fixed_delta -= 1;
                        }
                    }
                    for abs in new_abs {
                        if !self.fixed.contains_key(&abs) {
                            self.fixed.insert(abs.clone(), Kind::Source);
                            let stamp = abs
                                .metadata()
                                .ok()
                                .and_then(|m| Stamp::from_metadata(&m));
                            self.entries.insert(abs, stamp);
                            fixed_delta += 1;
                        }
                    }
                    if fixed_delta != 0 {
                        if let Some(count) = batch.watched_files.as_mut() {
                            *count = count.saturating_add_signed(fixed_delta);
                            if let Some(admin) = self.admin.as_ref() {
                                admin.set_watched_files(*count);
                            }
                        } else if let Some(admin) = self.admin.as_ref() {
                            admin.set_watched_files(self.fixed.len());
                        }
                    }

                    batch.report.structural_reload = result.structural_reloaded;
                    batch.structural_commit = result.commit_status;
                    if result.needs_reboot.is_empty() {
                        batch.procs = result.slot_patches;
                        batch.hot_chains = result.chain_patches;
                        batch.hot_vars = result.var_patches;
                        if batch.report.errors.is_empty() {
                            batch.full_tree_verified = true;
                        }
                    } else {
                        batch.report.needs_reboot.extend(result.needs_reboot);
                    }
                }
                Err(ParseError::Diagnostics(diags)) => {
                    self.active_errors.retain(|k, _| !is_dm_file(k));
                    self.failed.insert(self.dme.clone());
                    for d in &diags {
                        batch.report.errors.push(format!(
                            "{}: line {}:{}: {}",
                            d.file, d.line, d.column, d.message
                        ));
                        self.active_errors
                            .entry(d.file.clone())
                            .or_default()
                            .push(d.clone());
                        let abs = self.root.join(&d.file);
                        if abs.extension().is_some_and(|e| e.eq_ignore_ascii_case("dm"))
                            && abs.is_file()
                        {
                            self.failed.insert(abs.clone());
                            if !self.fixed.contains_key(&abs) {
                                self.fixed.insert(abs.clone(), Kind::Source);
                                let stamp = abs
                                    .metadata()
                                    .ok()
                                    .and_then(|m| Stamp::from_metadata(&m));
                                self.entries.insert(abs, stamp);
                            }
                        }
                    }
                    batch.report.diagnostics.extend(diags);
                }
                Err(ParseError::Fatal(error)) => {
                    self.active_errors.retain(|k, _| !is_dm_file(k));
                    self.failed.insert(self.dme.clone());
                    let rel = self.dme.strip_prefix(&self.root).unwrap_or(&self.dme);
                    let rel_str = rel.to_string_lossy().replace('\\', "/");
                    let diag = Diagnostic {
                        file: rel_str.clone(),
                        line: 0,
                        column: 0,
                        message: error.to_string(),
                        timestamp_ms: now_epoch_ms(),
                    };
                    self.active_errors.insert(rel_str, vec![diag.clone()]);
                    batch.report.diagnostics.push(diag);
                    batch
                        .report
                        .errors
                        .push(format!("{}: {error}", rel.display()));
                }
            }
        }
        let current_diagnostics: Vec<Diagnostic> = self
            .active_errors
            .values()
            .flat_map(|diags| diags.iter().cloned())
            .collect();
        batch.errors_cleared = had_active_errors && current_diagnostics.is_empty();
        batch.active_diagnostics = Some(current_diagnostics);
        batch
    }

    pub fn run(
        mut self,
        mut cfg: HotReloadConfig,
        commands: Receiver<Command>,
        world: SyncSender<(Batch, Option<super::Reply>)>,
    ) {
        // Establish the initial baseline before the first interval elapses.
        let mut next = Instant::now();
        loop {
            let interval = cfg.watch.then(|| Duration::from_millis(cfg.interval_ms.clamp(250, 10_000)));
            let cmd = if interval.is_some() && Instant::now() >= next {
                None
            } else if interval.is_some() {
                match commands.recv_timeout(next.saturating_duration_since(Instant::now())) {
                    Ok(cmd) => Some(cmd),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            } else {
                match commands.recv() {
                    Ok(cmd) => Some(cmd),
                    Err(_) => break,
                }
            };
            let timer = cmd.is_none();
            let (action, reply) = cmd.unwrap_or((Action::Scan(None), None));
            let batch = match action {
                Action::Scan(paths) => self.scan(paths, timer, cfg.watch_client),
                Action::Configure(next_cfg) => {
                    let turning_on = !cfg.watch && next_cfg.watch;
                    cfg = next_cfg;
                    if turning_on {
                        next = Instant::now();
                    }
                    if let Some(reply) = reply {
                        let _ = reply.send(serde_json::json!({
                            "ok": true,
                            "watch": cfg.watch,
                            "interval_ms": cfg.interval_ms,
                            "watch_client": cfg.watch_client,
                        }));
                    }
                    continue;
                }
                Action::Client => Batch {
                    refresh_clients: true,
                    ..Batch::default()
                },
                Action::Arm => Batch {
                    arm: true,
                    ..Batch::default()
                },
                Action::Reboot => Batch {
                    reboot: true,
                    ..Batch::default()
                },
            };
            if timer {
                next = Instant::now() + interval.unwrap();
            }
            if (reply.is_some() || !batch.empty()) && world.send((batch, reply)).is_err() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warm_boot_uses_validation_stamps_even_if_the_journal_is_loaded_later() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let dme = root.join("game.dme");
        let body = root.join("body.dm");
        std::fs::write(&dme, "#include \"body.dm\"\n").unwrap();
        std::fs::write(&body, "/world/name = \"test\"\n").unwrap();
        let load_world = || {
            let mut history = None;
            let (ctx, tree, _) = crate::load_with_history(
                &dme, &[], false, false, None, Some(&mut history),
            ).unwrap();
            let files = ctx.clone_file_list();
            let sources = Sources::new(dm::Context::from_files(files.clone()), tree, dme.clone(),
                vec![], history.unwrap());
            let mut watch = Watch::new(&dme, &files, vec![], sources,
                serde_json::Value::Null, SystemTime::UNIX_EPOCH);
            watch.client = root.join("no-client");
            watch
        };
        let retime = |path: &Path, seconds| {
            let t = SystemTime::now() - std::time::Duration::from_secs(seconds);
            std::fs::File::options().write(true).open(path).unwrap().set_modified(t).unwrap();
        };
        drop(load_world());
        retime(&body, 30);
        retime(&dme, 30);
        let mut warm = load_world();
        assert!(warm.scan(None, true, true).changed_files.is_empty());
        let delayed = load_world();
        std::fs::write(&body, "/world/name = \"next\"\n").unwrap();
        retime(&body, 60);
        retime(&dme, 60);
        for mut watch in [warm, delayed] {
            let changed = watch.scan(None, true, true).changed_files;
            assert!(changed.contains("body.dm") && changed.contains("game.dme"), "{changed:?}");
        }
    }

    #[test]
    fn runtime_media_only_reloads_when_named() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let dme = root.join("game.dme");
        std::fs::write(&dme, "/world/name = \"test\"").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let files = ctx.clone_file_list();
        let sources = Sources::new(dm::Context::from_files(files.clone()), tree, dme.clone(),
            vec![], crate::compiled_cache::BootHistory::Ready(Default::default()));
        let mut watch = Watch::new(&dme, &files, vec![], sources, serde_json::Value::Null, SystemTime::UNIX_EPOCH);
        watch.client = root.join("no-client");
        watch.scan(None, true, true);
        for sub in ["data/spritesheets", "tmp", "icons/data"] {
            std::fs::create_dir_all(root.join(sub)).unwrap();
        }
        for path in ["data/spritesheets/ui.png", "data/spritesheets/atlas.dmi", "tmp/render.dmi", "icons/data/real.dmi"] {
            std::fs::write(root.join(path), [1]).unwrap();
        }
        let auto = watch.scan(None, true, true);
        assert_eq!(auto.assets.into_iter().collect::<Vec<_>>(), ["icons/data/real.dmi"]);
        let path = "data/spritesheets/ui.png";
        assert!(watch.scan(Some(vec![path.into()]), false, true).assets.contains(path));
        std::fs::write(root.join(path), [1, 2]).unwrap();
        assert!(watch.scan(None, true, true).assets.is_empty());
    }
}
