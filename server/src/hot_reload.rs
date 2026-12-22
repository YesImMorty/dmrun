//! The worker observes and parses files. Only the world thread publishes a
//! generation, between ticks, while suspended coroutines retain their frames.
mod sources;
mod watch;

use crate::compiled_cache::BootHistory;
use crate::{interp::Vm, net, value::ObjId};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    mpsc::{self, Receiver, SyncSender},
    Arc, RwLock,
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub(crate) use dmrun_core::shutdown::{ARM_SIGNAL, SCAN_SIGNAL};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct Diagnostic {
    pub file: String,
    pub line: u32,
    pub column: u16,
    pub message: String,
    pub timestamp_ms: u64,
}

pub(crate) fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis().min(u64::MAX as u128) as u64)
        .unwrap_or(0)
}

#[derive(Default, Clone)]
struct AuditState {
    reload_count: u64,
    failed_reload_count: u64,
    last_reload_ms: Option<f64>,
    last_reload_at_ms: Option<u64>,
    last_changed_files: Vec<String>,
    recompiled_procs: Vec<String>,
    total_procs_reloaded: u64,
    total_vars_reloaded: u64,
    total_assets_reloaded: u64,
    errors: Vec<Diagnostic>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct HotReloadConfig {
    pub watch: bool,
    pub interval_ms: u64,
    pub watch_client: bool,
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct HotReloadConfigPatch {
    pub watch: Option<bool>,
    pub interval_ms: Option<u64>,
    pub watch_client: Option<bool>,
}

pub(crate) enum Action {
    Scan(Option<Vec<String>>),
    Configure(HotReloadConfig),
    Client,
    Arm,
    Reboot,
}
pub(crate) type Reply = mpsc::Sender<Value>;
type Command = (Action, Option<Reply>);

pub(crate) struct Admin {
    commands: SyncSender<Command>,
    worker: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
    pub skin: RwLock<String>,
    config: RwLock<HotReloadConfig>,
    armed: AtomicBool,
    needs_reboot_pending: AtomicBool,
    watched_files: AtomicUsize,
    rsc_rev: AtomicU64,
    skin_rev: AtomicU64,
    client_rev: AtomicU64,
    audit: RwLock<AuditState>,
}

impl Admin {
    fn start_worker(&self) -> std::io::Result<()> {
        if let Some(work) = self.worker.lock().unwrap().take() {
            std::thread::Builder::new()
                .name("dmrun-reload".into())
                .spawn(work)?;
        }
        Ok(())
    }

    pub fn request(&self, action: Action) -> anyhow::Result<Receiver<Value>> {
        self.start_worker()?;
        let (tx, rx) = mpsc::channel();
        self.commands
            .try_send((action, Some(tx)))
            .map_err(|_| anyhow::anyhow!("reload worker busy"))?;
        Ok(rx)
    }

    pub fn configure(&self, patch: HotReloadConfigPatch) -> anyhow::Result<Value> {
        let next = {
            let mut cfg = self.config.write().unwrap();
            if let Some(w) = patch.watch {
                cfg.watch = w;
            }
            if let Some(ms) = patch.interval_ms {
                cfg.interval_ms = ms.clamp(250, 10_000);
            }
            if let Some(wc) = patch.watch_client {
                cfg.watch_client = wc;
            }
            *cfg
        };
        if next.watch || self.worker.lock().unwrap().is_none() {
            self.start_worker()?;
            let _ = self.commands.try_send((Action::Configure(next), None));
        }
        Ok(self.hot_reload_status())
    }

    pub(super) fn set_watched_files(&self, count: usize) {
        self.watched_files.store(count, Ordering::Relaxed);
    }

    pub(super) fn needs_reboot_pending(&self) -> bool {
        self.needs_reboot_pending.load(Ordering::Acquire)
    }

    pub(super) fn set_needs_reboot_pending(&self, pending: bool) {
        self.needs_reboot_pending.store(pending, Ordering::Release);
    }

    pub fn status(&self, status: &mut Value) {
        if self.armed.load(Ordering::Relaxed) {
            status["upgrade_armed"] = true.into();
        }
        let cfg = *self.config.read().unwrap();
        let active_errors = self.audit.read().unwrap().errors.len();
        status["hot_reload"] = json!({
            "watch": cfg.watch,
            "interval_ms": if cfg.watch { Some(cfg.interval_ms) } else { None },
            "configured_interval_ms": cfg.interval_ms,
            "watch_client": cfg.watch_client,
            "watched_files": self.watched_files.load(Ordering::Relaxed),
            "active_errors": active_errors,
            "rsc_rev": self.rsc_rev.load(Ordering::Relaxed),
            "skin_rev": self.skin_rev.load(Ordering::Relaxed),
            "client_rev": self.client_rev.load(Ordering::Relaxed),
            "client_watch_silent": true,
        });
    }

    pub fn hot_reload_status(&self) -> Value {
        let cfg = *self.config.read().unwrap();
        let audit = self.audit.read().unwrap();
        json!({
            "ok": true,
            "enabled": true,
            "watch": cfg.watch,
            "interval_ms": if cfg.watch { Some(cfg.interval_ms) } else { None },
            "configured_interval_ms": cfg.interval_ms,
            "watch_client": cfg.watch_client,
            "watched_files": self.watched_files.load(Ordering::Relaxed),
            "reload_count": audit.reload_count,
            "failed_reload_count": audit.failed_reload_count,
            "last_reload_ms": audit.last_reload_ms,
            "last_reload_at_ms": audit.last_reload_at_ms,
            "last_changed_files": audit.last_changed_files,
            "recompiled_procs": audit.recompiled_procs,
            "total_procs_reloaded": audit.total_procs_reloaded,
            "total_vars_reloaded": audit.total_vars_reloaded,
            "total_assets_reloaded": audit.total_assets_reloaded,
            "rsc_rev": self.rsc_rev.load(Ordering::Relaxed),
            "skin_rev": self.skin_rev.load(Ordering::Relaxed),
            "client_rev": self.client_rev.load(Ordering::Relaxed),
            "errors": audit.errors,
        })
    }

    pub fn client_updated(&self) -> bool {
        self.client_rev.load(Ordering::Relaxed) != 0
    }

    fn arm(&self) {
        if !self.armed.swap(true, Ordering::Relaxed) {
            eprintln!("[dmrun] binary upgrade armed; will exec new binary on next world.Reboot()");
        }
    }
}

#[derive(Default, serde::Serialize)]
struct Report {
    ok: bool,
    procs_reloaded: usize,
    vars_reloaded: usize,
    structural_reload: bool,
    assets_reloaded: usize,
    skin_reloaded: bool,
    i18n_reloaded: bool,
    reload_ms: f64,
    changed_files: Vec<String>,
    recompiled_procs: Vec<String>,
    warnings: Vec<String>,
    needs_reboot: Vec<String>,
    errors: Vec<String>,
    diagnostics: Vec<Diagnostic>,
}

#[derive(Default)]
struct Batch {
    report: Report,
    procs: Vec<sources::Patch>,
    hot_chains: Vec<crate::interp::HotProcChainPatch>,
    hot_vars: Vec<crate::interp::HotVarPatch>,
    structural_commit: Option<Arc<std::sync::atomic::AtomicU8>>,
    assets: BTreeSet<String>,
    changed_files: BTreeSet<String>,
    catalogs: Vec<(String, Option<crate::i18n::Catalog>)>,
    skin: Option<Value>,
    client: bool,
    refresh_clients: bool,
    arm: bool,
    reboot: bool,
    is_scan: bool,
    full_tree_verified: bool,
    errors_cleared: bool,
    started_at: Option<Instant>,
    watched_files: Option<usize>,
    active_diagnostics: Option<Vec<Diagnostic>>,
}
impl Batch {
    fn empty(&self) -> bool {
        self.procs.is_empty()
            && self.hot_chains.is_empty()
            && self.hot_vars.is_empty()
            && self.assets.is_empty()
            && self.catalogs.is_empty()
            && self.skin.is_none()
            && !self.client
            && !self.refresh_clients
            && !self.arm
            && !self.reboot
            && !self.full_tree_verified
            && !self.errors_cleared
            && self.report.errors.is_empty()
            && self.report.needs_reboot.is_empty()
            && self.report.warnings.is_empty()
    }
}

pub(crate) struct Runtime {
    pub admin: Arc<Admin>,
    incoming: Receiver<(Batch, Option<Reply>)>,
    resumes: HashMap<ObjId, (uuid::Uuid, Instant)>,
    changed_assets: BTreeSet<String>,
    needs_reboot_pending: bool,
}

impl Runtime {
    pub fn start(
        dme: &Path,
        vm: &Vm,
        history: BootHistory,
        defines: &[(String, String)],
        skins: Vec<PathBuf>,
        skin: Option<&Value>,
        interval: Option<Duration>,
        boot: SystemTime,
    ) -> anyhow::Result<Self> {
        let (commands, requests) = mpsc::sync_channel(16);
        let (world, incoming) = mpsc::sync_channel(2);
        let files = vm.ctx.clone_file_list();
        let tree = vm.tree;
        let fonts = skin
            .map(|s| s["fonts"].clone())
            .unwrap_or_else(|| json!([]));
        let dme = dme.to_owned();
        let defines = defines.to_vec();
        let mut initial_watched = 1 + skins.len();
        files.for_each(|p| {
            if p.extension().is_some_and(|ext| ext == "dm") {
                initial_watched += 1;
            }
        });
        let initial_cfg = HotReloadConfig {
            watch: interval.is_some(),
            interval_ms: interval.map(|d| (d.as_millis() as u64).clamp(250, 10_000)).unwrap_or(1000),
            watch_client: true,
        };
        let admin = Arc::new(Admin {
            commands,
            worker: std::sync::Mutex::new(None),
            config: RwLock::new(initial_cfg),
            skin: RwLock::new(
                skin.cloned()
                    .unwrap_or_else(|| json!({"windows":{}}))
                    .to_string(),
            ),
            armed: false.into(),
            needs_reboot_pending: false.into(),
            watched_files: AtomicUsize::new(initial_watched),
            rsc_rev: 0.into(),
            skin_rev: 0.into(),
            client_rev: 0.into(),
            audit: RwLock::new(AuditState::default()),
        });
        let worker_admin = admin.clone();
        let work = move || {
            let source = sources::Sources::new(
                dm::Context::from_files(files.clone()),
                tree,
                dme.clone(),
                defines,
                history,
            );
            watch::Watch::new(&dme, &files, skins, source, fonts, boot)
                .with_admin(worker_admin)
                .run(initial_cfg, requests, world);
        };
        *admin.worker.lock().unwrap() = Some(Box::new(work));
        if interval.is_some() {
            admin.start_worker()?;
        }
        Ok(Self {
            admin,
            incoming,
            resumes: HashMap::new(),
            changed_assets: BTreeSet::new(),
            needs_reboot_pending: false,
        })
    }

    pub(crate) fn reset_round(&mut self){self.resumes.clear();}
    pub fn needs_reboot_pending(&self) -> bool {
        self.needs_reboot_pending
    }

    fn broadcast(vm: &Vm, msg: Value) {
        let wire = msg.to_string();
        for c in vm.clients.values().filter(|c| !c.out.is_native()) {
            let _ = c.out.send(wire.clone());
        }
    }

    pub fn sync_assets(&self, vm: &Vm, id: ObjId) {
        let rev = self.admin.rsc_rev.load(Ordering::Relaxed);
        if self.changed_assets.is_empty() {
            return;
        }
        let paths: Vec<_> = self.changed_assets.iter().collect();
        for group in paths.chunks(128) {
            vm.send(id, json!({"t":"reload_assets","rev":rev,"paths":group}));
        }
    }

    pub fn held(&self, client: ObjId) -> bool {
        self.resumes.contains_key(&client)
    }

    pub fn resume(&mut self, vm: &mut Vm, login: &net::Login, out: &net::WsOut) -> Option<ObjId> {
        let ticket = out.resume_ticket()?;
        let (&id, _) = self
            .resumes
            .iter()
            .find(|(_, (t, until))| *t == ticket && *until > Instant::now())?;
        use crate::interp::sym;
        let obj = vm.obj(id)?;
        let field = |key| {
            obj.vars.get_sym(key).and_then(|v| match v {
                crate::value::Value::Text(text) => Some(text.as_str()),
                _ => None,
            })
        };
        let anonymous = login.key.starts_with("Guest-")
            && field(sym::KEY).is_some_and(|key| key.starts_with("Guest-"));
        if (!anonymous && vm.client_by_key(&login.key) != Some(id))
            || field(sym::ADDRESS) != Some(login.address.as_str())
            || field(sym::COMPUTER_ID) != Some(login.cid.as_str())
        {
            return None;
        }
        self.resumes.remove(&id);
        vm.clear_move_trace(id);
        let c = vm.clients.get_mut(&id)?;
        c.out.close_with_reason("hot_reload_resume");
        c.out = out.clone();
        c.locale.clone_from(&login.locale);
        c.delta_enabled = login.view_delta;
        c.last_snapshot = None;
        c.spare_snapshot = None;
        c.last_view.clear();
        c.last_stat.clear();
        let scope = c.cache_scope.clone();
        vm.send(id, json!({"t":"world_cache_scope","id":scope}));
        vm.send(id, json!({"t":"clock","wt":vm.time,"tl":vm.tick_lag()}));
        self.sync_assets(vm, id);
        vm.send_verbs(id);
        Some(id)
    }

    pub fn tick(&mut self, vm: &mut Vm, conns: &crate::fast::HashMap<u64, ObjId>) {
        if ARM_SIGNAL.swap(false, Ordering::Relaxed) {
            self.admin.arm();
        }
        if SCAN_SIGNAL.swap(false, Ordering::Relaxed) {
            if let Err(error) = self.admin.start_worker() {
                eprintln!("[reload] {error}");
            } else if let Err(mpsc::TrySendError::Full(_)) =
                self.admin.commands.try_send((Action::Scan(None), None))
            {
                SCAN_SIGNAL.store(true, Ordering::Relaxed);
            }
        }
        self.resumes.retain(|id, (_, until)| {
            if *until > Instant::now() {
                return true;
            }
            if !conns.values().any(|c| c == id) && vm.clients.contains_key(id) {
                vm.disconnect(*id);
            }
            false
        });
        let Ok((mut batch, reply)) = self.incoming.try_recv() else {
            return;
        };
        let report = &mut batch.report;
        let apply_start = batch.started_at.unwrap_or_else(Instant::now);
        report.changed_files = batch.changed_files.into_iter().collect();
        let mut slot_changed_names = crate::fast::HashSet::default();
        let mut structural_types = crate::fast::HashSet::default();
        let mut structural_names = crate::fast::HashSet::default();

        // Filter unchanged slot and chain patches, then atomically pre-validate
        // every patch before mutating ANY VM state (even under `--lenient`).
        let mut pending_procs = Vec::new();
        let mut pending_chains = Vec::new();
        if report.errors.is_empty() && report.needs_reboot.is_empty() {
            for (ty, idx, name, value) in batch.procs {
                if let Some(old) = vm.active_proc_at(ty, idx, name) {
                    if sources::proc_value_eq_no_loc(old, &value) {
                        continue;
                    }
                }
                pending_procs.push((ty, idx, name, value));
            }
            for chain in batch.hot_chains {
                let unchanged = (0..chain.values.len()).all(|idx| {
                    vm.active_proc_at(chain.ty, idx, &chain.name)
                        .is_some_and(|old| sources::proc_value_eq_no_loc(old, &chain.values[idx]))
                }) && vm
                    .active_proc_at(chain.ty, chain.values.len(), &chain.name)
                    .is_none();
                if unchanged {
                    continue;
                }
                pending_chains.push(chain);
            }

            // Phase 1: Atomic pre-validation (zero VM mutations).
            for (ty, idx, name, value) in &pending_procs {
                if !vm.can_install_proc(*ty, *idx, name, value) {
                    report.needs_reboot.push(format!(
                        "incompatible proc slot {}/{name}",
                        vm.type_path(*ty).trim_end_matches('/')
                    ));
                }
            }
            for chain in &pending_chains {
                if !vm.can_install_proc_chain(chain.ty, &chain.name, &chain.values) {
                    report.needs_reboot.push(format!(
                        "incompatible proc chain {}/{}",
                        vm.type_path(chain.ty).trim_end_matches('/'),
                        chain.name
                    ));
                }
            }
            for var in &batch.hot_vars {
                if !vm.can_install_hot_var(var) {
                    report.needs_reboot.push(format!(
                        "incompatible hot var {}/var/{}",
                        vm.type_path(var.ty).trim_end_matches('/'),
                        var.name
                    ));
                }
            }
        }

        // Phase 2: Atomic apply — only mutate VM when ZERO errors AND ZERO needs_reboot.
        let can_apply = report.errors.is_empty() && report.needs_reboot.is_empty();
        if can_apply {
            if !batch.hot_vars.is_empty() {
                report.vars_reloaded = vm.install_hot_vars(batch.hot_vars);
            }
            for (ty, idx, name, value) in pending_procs {
                if vm.install_proc(ty, idx, name, value) {
                    slot_changed_names.insert(name);
                    report.procs_reloaded += 1;
                    let owner = vm.type_path(ty).trim_end_matches('/');
                    let full = if owner.is_empty() {
                        format!("/proc/{name}")
                    } else {
                        format!("{owner}/{name}")
                    };
                    report.recompiled_procs.push(full);
                } else {
                    report.needs_reboot.push(format!(
                        "incompatible proc slot {}/{name}",
                        vm.type_path(ty).trim_end_matches('/')
                    ));
                }
            }
            for chain in pending_chains {
                let ty = chain.ty;
                let name_for_report = chain.name.clone();
                if let Some(stable_name) = vm.install_proc_chain(chain) {
                    structural_types.insert(ty);
                    structural_names.insert(stable_name);
                    report.procs_reloaded += 1;
                    let owner = vm.type_path(ty).trim_end_matches('/');
                    let full = if owner.is_empty() {
                        format!("/proc/{name_for_report}")
                    } else {
                        format!("{owner}/{name_for_report}")
                    };
                    report.recompiled_procs.push(full);
                } else {
                    report.needs_reboot.push(format!(
                        "incompatible proc chain {}/{name_for_report}",
                        vm.type_path(ty).trim_end_matches('/')
                    ));
                }
            }
        } else {
            report.structural_reload = false;
        }

        if let Some(commit) = batch.structural_commit {
            let applied = can_apply && report.needs_reboot.is_empty();
            commit.store(
                if applied {
                    sources::COMMIT_APPLIED
                } else {
                    sources::COMMIT_REJECTED
                },
                Ordering::Release,
            );
        }

        if !structural_names.is_empty() {
            vm.invalidate_structural_procs(&structural_types, &structural_names);
        }
        if !slot_changed_names.is_empty() {
            vm.invalidate_proc_settings(&slot_changed_names);
        }
        if !structural_names.is_empty() || !slot_changed_names.is_empty() {
            for id in vm.clients.keys() {
                vm.send_verbs(*id);
            }
        }
        if !batch.assets.is_empty() {
            crate::icons::invalidate_media(&batch.assets);
            net::invalidate_assets();
            let rev = self.admin.rsc_rev.fetch_add(1, Ordering::Relaxed) + 1;
            report.assets_reloaded = batch.assets.len();
            self.changed_assets.extend(batch.assets.iter().cloned());
            let paths: Vec<_> = batch.assets.into_iter().collect();
            for group in paths.chunks(128) {
                Self::broadcast(vm, json!({"t":"reload_assets","rev":rev,"paths":group}));
                Self::broadcast(vm, json!({"t":"rsc_reload","rev":rev,"files":group}));
            }
        }
        if let Some(skin) = batch.skin {
            vm.ext.skin_controls = crate::skin::collect_controls(&skin);
            *self.admin.skin.write().unwrap() = skin.to_string();
            net::invalidate_assets();
            let rev = self.admin.skin_rev.fetch_add(1, Ordering::Relaxed) + 1;
            Self::broadcast(vm, json!({"t":"reload_skin","rev":rev}));
            report.skin_reloaded = true;
        }
        if !batch.catalogs.is_empty() {
            for (locale, cat) in batch.catalogs {
                if let Some(cat) = cat {
                    vm.catalogs.insert(locale, cat);
                } else {
                    vm.catalogs.remove(&locale);
                }
            }
            for c in vm.clients.values_mut() {
                c.last_view.clear();
                c.last_snapshot = None;
                c.spare_snapshot = None;
            }
            report.i18n_reloaded = true;
        }
        if batch.client || batch.refresh_clients {
            net::invalidate_assets();
            self.admin.client_rev.fetch_add(1, Ordering::Relaxed);
        }
        if batch.refresh_clients {
            let rev = self.admin.client_rev.load(Ordering::Relaxed);
            for &id in conns.values() {
                let Some(c) = vm.clients.get(&id).filter(|c| !c.out.is_native()) else {
                    continue;
                };
                // A second deployment can overlap the first page navigation.
                let ticket = self
                    .resumes
                    .get(&id)
                    .map(|(t, _)| *t)
                    .unwrap_or_else(uuid::Uuid::new_v4);
                if c.out
                    .send(
                        json!({"t":"reload_client","rev":rev,"resume":ticket.to_string()})
                            .to_string(),
                    )
                    .is_ok()
                {
                    self.resumes
                        .insert(id, (ticket, Instant::now() + Duration::from_secs(15)));
                }
            }
        }
        if batch.arm {
            self.admin.arm();
        }
        // Successful preparation permanently closes admission for this round.
        if batch.reboot && report.errors.is_empty() {
            if let Err(error) = vm.prepare_reboot() {
                report.errors.push(error.msg);
            }
        }
        report.needs_reboot.sort();
        report.needs_reboot.dedup();
        if !report.needs_reboot.is_empty() {
            self.needs_reboot_pending = true;
            self.admin.set_needs_reboot_pending(true);
        } else if batch.full_tree_verified && can_apply && report.errors.is_empty() {
            self.needs_reboot_pending = false;
            self.admin.set_needs_reboot_pending(false);
        }
        report.warnings.extend(
            report
                .needs_reboot
                .iter()
                .map(|w| format!("requires round reboot: {w}")),
        );
        report.ok = report.errors.is_empty();
        report.reload_ms = (apply_start.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0;
        if let Some(count) = batch.watched_files {
            self.admin.set_watched_files(count);
        }
        if batch.is_scan {
            let mut audit = self.admin.audit.write().unwrap();
            let applied_any = report.procs_reloaded > 0
                || report.vars_reloaded > 0
                || report.assets_reloaded > 0
                || report.skin_reloaded
                || report.i18n_reloaded
                || batch.client;
            if !report.ok {
                audit.failed_reload_count += 1;
            } else if applied_any {
                audit.reload_count += 1;
                audit.total_procs_reloaded += report.procs_reloaded as u64;
                audit.total_vars_reloaded += report.vars_reloaded as u64;
                audit.total_assets_reloaded += report.assets_reloaded as u64;
            }
            if !report.ok || applied_any || !report.changed_files.is_empty() {
                audit.last_reload_ms = Some(report.reload_ms);
                audit.last_reload_at_ms = Some(now_epoch_ms());
                audit.last_changed_files = report.changed_files.clone();
                if report.ok {
                    audit.recompiled_procs = report.recompiled_procs.clone();
                }
            }
            if let Some(active) = batch.active_diagnostics {
                audit.errors = active;
            }
        }
        let result = json!(report);
        eprintln!("[reload] {result}");
        if let Some(reply) = reply {
            let _ = reply.send(result);
        }
        if batch.reboot && report.ok {
            crate::reboot();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{Login, WsOut};

    fn setup_world(source: &str) -> (tempfile::TempDir, PathBuf, Vm, Runtime, crate::fast::HashMap<ObjId, mpsc::Receiver<String>>) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let dme = root.join("fixture.dme");
        std::fs::write(&dme, "#include \"game.dm\"\n").unwrap();
        std::fs::write(root.join("game.dm"), source).unwrap();
        std::fs::write(
            root.join("art.dmi"),
            include_bytes!("../../tests/native/equipment.dmi"),
        )
        .unwrap();

        let ctx: &'static mut dm::Context = Box::leak(Box::default());
        let mut pp = dm::preprocessor::Preprocessor::with_dependencies(ctx, dme.clone(), false).unwrap();
        pp.record_history();
        let tokens: Vec<_> = pp.by_ref().collect();
        let history = crate::compiled_cache::BootHistory::Ready(Arc::new(pp.take_history().unwrap()));
        let indents = dm::indents::IndentProcessor::new(ctx, tokens);
        let mut parser = dm::parser::Parser::new(ctx, indents);
        parser.enable_procs();
        let (fatal, mut tree) = parser.parse_object_tree_2();
        assert!(!fatal);
        tree.compact_runtime_initializers();
        let tree: &'static dm::objtree::ObjectTree = Box::leak(Box::new(tree));
        let mut vm = Vm::new(ctx, tree, root.into(), Default::default());
        let runtime = Runtime::start(
            &dme,
            &vm,
            history,
            &[],
            vec![],
            None,
            None,
            SystemTime::now() - Duration::from_secs(1),
        )
        .unwrap();
        vm.boot(&[]).unwrap();

        let (tx, rx) = mpsc::channel();
        let login = Login {
            key: "HotTester".into(),
            locale: "en".into(),
            token: String::new(),
            cid: "1".into(),
            address: "127.0.0.1".into(),
            view_delta: false,
        };
        let client = vm.connect(&login, WsOut::from_channel(tx));
        let mut sockets = crate::fast::HashMap::default();
        sockets.insert(client, rx);
        (dir, dme, vm, runtime, sockets)
    }

    fn run_action(runtime: &mut Runtime, vm: &mut Vm, action: Action) -> Value {
        let rx = runtime.admin.request(action).unwrap();
        let conns = crate::fast::HashMap::default();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            runtime.tick(vm, &conns);
            match rx.try_recv() {
                Ok(val) => return val,
                Err(mpsc::TryRecvError::Empty) => {
                    assert!(Instant::now() < deadline, "timed out waiting for hot-reload reply");
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(mpsc::TryRecvError::Disconnected) => panic!("hot-reload worker disconnected"),
            }
        }
    }

    fn eval_val(vm: &mut Vm) -> String {
        let mut frame = crate::interp::Frame::new(crate::value::Value::Null, crate::value::Value::Null);
        let res = vm.call_global_pub(&mut frame, "val", vec![]).unwrap();
        vm.flat(&res).to_string()
    }

    #[test]
    fn rollback_on_compile_error_preserves_bytecode_and_exposes_structured_diagnostics() {
        let make_src = |ver: &str, extra: &str| {
            format!(
                "/world\n    maxx = 2\n    maxy = 2\n    maxz = 1\n/proc/val()\n    return \"{ver}\"\n/proc/helper()\n    return \"{ver}-h\"\n{extra}\n"
            )
        };
        let (dir, _dme, mut vm, mut runtime, _sockets) = setup_world(&make_src("v1", ""));
        assert_eq!(eval_val(&mut vm), "v1");

        // 1. Clean reload -> updates bytecode and audit status.
        std::fs::write(dir.path().join("game.dm"), make_src("v2", "")).unwrap();
        let ok_report = run_action(&mut runtime, &mut vm, Action::Scan(Some(vec!["game.dm".into()])));
        assert_eq!(ok_report["ok"], true, "{ok_report}");
        assert_eq!(ok_report["procs_reloaded"], 2);
        assert_eq!(eval_val(&mut vm), "v2");
        let status = runtime.admin.hot_reload_status();
        assert_eq!(status["enabled"], true);
        assert_eq!(status["reload_count"], 1);
        assert_eq!(status["failed_reload_count"], 0);
        assert_eq!(status["errors"].as_array().unwrap().len(), 0);
        assert!(status["recompiled_procs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p == "/proc/val"));

        // 2. Syntax error alongside another edited proc -> atomic rollback, structured diagnostics recorded.
        std::fs::write(dir.path().join("game.dm"), make_src("v3_broken", "/proc/bad(")).unwrap();
        let err_report = run_action(&mut runtime, &mut vm, Action::Scan(Some(vec!["game.dm".into()])));
        assert_eq!(err_report["ok"], false, "{err_report}");
        assert_eq!(err_report["procs_reloaded"], 0);
        let diags = err_report["diagnostics"].as_array().unwrap();
        assert!(!diags.is_empty(), "expected structured diagnostics: {err_report}");
        assert_eq!(diags[0]["file"], "game.dm");
        assert!(diags[0]["line"].as_u64().unwrap() > 0);
        assert!(!diags[0]["message"].as_str().unwrap().is_empty());
        assert!(diags[0]["timestamp_ms"].as_u64().unwrap() > 0);
        // Existing world bytecode must stay intact at v2!
        assert_eq!(eval_val(&mut vm), "v2");
        let status = runtime.admin.hot_reload_status();
        assert_eq!(status["failed_reload_count"], 1);
        assert!(!status["errors"].as_array().unwrap().is_empty());

        // 3. Fix syntax error -> reloads cleanly and clears active errors in status.
        std::fs::write(dir.path().join("game.dm"), make_src("v3", "")).unwrap();
        let fixed = run_action(&mut runtime, &mut vm, Action::Scan(Some(vec!["game.dm".into()])));
        assert_eq!(fixed["ok"], true, "{fixed}");
        assert_eq!(eval_val(&mut vm), "v3");
        let status = runtime.admin.hot_reload_status();
        assert_eq!(status["reload_count"], 2);
        assert_eq!(status["errors"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn media_reload_bumps_revision_and_broadcasts_rsc_reload_and_reload_assets() {
        let src = "/world\n    maxx = 2\n    maxy = 2\n    maxz = 1\n/turf/icon = 'art.dmi'\n";
        let (dir, _dme, mut vm, mut runtime, sockets) = setup_world(src);
        let rx = sockets.values().next().unwrap();
        while rx.try_recv().is_ok() {}

        std::fs::write(
            dir.path().join("art.dmi"),
            include_bytes!("../../tests/native/equipment.dmi"),
        )
        .unwrap();
        let report = run_action(&mut runtime, &mut vm, Action::Scan(Some(vec!["art.dmi".into()])));
        assert_eq!(report["ok"], true, "{report}");
        assert_eq!(report["assets_reloaded"], 1);
        assert_eq!(runtime.admin.hot_reload_status()["rsc_rev"], 1);

        let frames: Vec<Value> = rx
            .try_iter()
            .filter_map(|s| serde_json::from_str(&s).ok())
            .collect();
        assert!(
            frames.iter().any(|f| {
                f["t"] == "reload_assets"
                    && f["rev"] == 1
                    && f["paths"] == json!(["art.dmi"])
            }),
            "expected reload_assets frame, got {frames:?}"
        );
        assert!(
            frames.iter().any(|f| {
                f["t"] == "rsc_reload"
                    && f["rev"] == 1
                    && f["files"] == json!(["art.dmi"])
            }),
            "expected rsc_reload frame, got {frames:?}"
        );
    }

    #[test]
    fn http_hot_reload_manual_trigger_and_status_endpoint() {
        let make_src = |ver: &str| {
            format!("/world\n    maxx = 2\n    maxy = 2\n    maxz = 1\n/proc/val()\n    return \"{ver}\"\n")
        };
        let (dir, _dme, mut vm, mut runtime, _sockets) = setup_world(&make_src("v1"));
        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let admin = runtime.admin.clone();
        let http = std::thread::spawn(move || {
            for req in listener.incoming_requests().take(3) {
                crate::net::admin_serve_for_test(req, Some(admin.clone()));
            }
        });

        let bearer = crate::settings::env_var("DMRUN_ADMIN_TOKEN")
            .ok()
            .filter(|s| !s.is_empty())
            .map(|t| format!("Bearer {t}"));
        let get_status = |addr: std::net::SocketAddr, bearer: Option<&str>| -> Value {
            let mut req = ureq::get(&format!("http://{addr}/admin/hot-reload/status"));
            if let Some(auth) = bearer {
                req = req.set("Authorization", auth);
            }
            let body = req.call().unwrap().into_string().unwrap();
            serde_json::from_str(&body).unwrap()
        };

        // 1. Initial GET /admin/hot-reload/status
        let st1 = get_status(addr, bearer.as_deref());
        assert_eq!(st1["ok"], true);
        assert_eq!(st1["enabled"], true);
        assert!(st1["watched_files"].as_u64().unwrap() >= 2);
        assert_eq!(st1["reload_count"], 0);

        // 2. Edit file and POST /admin/hot-reload while world thread ticks.
        std::fs::write(dir.path().join("game.dm"), make_src("v2")).unwrap();
        let post_bearer = bearer.clone();
        let post_thread = std::thread::spawn(move || -> Value {
            let mut req = ureq::post(&format!("http://{addr}/admin/hot-reload"));
            if let Some(auth) = post_bearer.as_deref() {
                req = req.set("Authorization", auth);
            }
            let body = req
                .send_string(r#"{"paths":["game.dm"]}"#)
                .unwrap()
                .into_string()
                .unwrap();
            serde_json::from_str(&body).unwrap()
        });
        let conns = crate::fast::HashMap::default();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !post_thread.is_finished() {
            runtime.tick(&mut vm, &conns);
            assert!(Instant::now() < deadline, "timed out ticking for POST /admin/hot-reload");
            std::thread::sleep(Duration::from_millis(5));
        }
        let report = post_thread.join().unwrap();
        assert_eq!(report["ok"], true, "{report}");
        assert_eq!(report["procs_reloaded"], 1);
        assert_eq!(eval_val(&mut vm), "v2");

        // 3. GET /admin/hot-reload/status reflects updated reload_count and recompiled_procs.
        let st2 = get_status(addr, bearer.as_deref());
        assert_eq!(st2["reload_count"], 1);
        assert_eq!(st2["last_changed_files"], json!(["game.dm"]));
        assert_eq!(st2["recompiled_procs"], json!(["/proc/val"]));
        assert_eq!(st2["errors"], json!([]));

        http.join().unwrap();
    }

    #[test]
    fn needs_reboot_pending_latches_true_after_structural_change() {
        let base_src = |ver: &str, extra: &str| {
            format!(
                "/world\n    maxx = 2\n    maxy = 2\n    maxz = 1\n/proc/val()\n    return \"{ver}\"\n{extra}\n"
            )
        };
        let (dir, _dme, mut vm, mut runtime, _sockets) = setup_world(&base_src("v1", ""));
        assert!(!runtime.needs_reboot_pending());

        // 1. Ordinary proc-body hot reload leaves needs_reboot_pending false.
        std::fs::write(dir.path().join("game.dm"), base_src("v2", "")).unwrap();
        let clean = run_action(&mut runtime, &mut vm, Action::Scan(Some(vec!["game.dm".into()])));
        assert_eq!(clean["ok"], true, "{clean}");
        assert!(clean["needs_reboot"].as_array().unwrap().is_empty());
        assert!(!runtime.needs_reboot_pending());

        // 2. Structural change (adding a new type) reports needs_reboot and latches true.
        std::fs::write(
            dir.path().join("game.dm"),
            base_src("v2", "/datum/added_after_boot\n    var/x = 1"),
        )
        .unwrap();
        let structural = run_action(&mut runtime, &mut vm, Action::Scan(Some(vec!["game.dm".into()])));
        assert_eq!(structural["ok"], true, "{structural}");
        assert!(
            !structural["needs_reboot"].as_array().unwrap().is_empty(),
            "expected structural needs_reboot warning: {structural}"
        );
        assert!(runtime.needs_reboot_pending());

        // 3. Reloading an unrelated asset while the structural change is still on disk
        //    must keep needs_reboot_pending latched true (no full-tree verification).
        std::fs::write(
            dir.path().join("art.dmi"),
            include_bytes!("../../tests/native/equipment.dmi"),
        )
        .unwrap();
        let asset = run_action(&mut runtime, &mut vm, Action::Scan(Some(vec!["art.dmi".into()])));
        assert_eq!(asset["ok"], true, "{asset}");
        assert_eq!(asset["assets_reloaded"], 1);
        assert!(
            runtime.needs_reboot_pending(),
            "unrelated asset reload must not clear needs_reboot_pending"
        );

        // 4. Reverting the structural change triggers full-tree verification and clears needs_reboot_pending.
        std::fs::write(dir.path().join("game.dm"), base_src("v3", "")).unwrap();
        let after = run_action(&mut runtime, &mut vm, Action::Scan(Some(vec!["game.dm".into()])));
        assert_eq!(after["ok"], true, "{after}");
        assert!(after["needs_reboot"].as_array().unwrap().is_empty());
        assert_eq!(eval_val(&mut vm), "v3");
        assert!(
            !runtime.needs_reboot_pending(),
            "clean full-tree reload after reverting structural change should clear needs_reboot_pending"
        );
    }

    fn eval_global(vm: &mut Vm, proc_name: &str) -> String {
        let mut frame = crate::interp::Frame::new(crate::value::Value::Null, crate::value::Value::Null);
        let res = vm.call_global_pub(&mut frame, proc_name, vec![]).unwrap();
        vm.flat(&res).to_string()
    }

    #[test]
    fn structural_hot_reload_new_file_define_and_global_proc() {
        let base_game = "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
/datum/helper
    var/datum/untouched = new /datum()
/proc/val()
    return \"v1\"
";
        let (dir, dme, mut vm, mut runtime, _sockets) = setup_world(base_game);
        assert_eq!(eval_val(&mut vm), "v1");

        // 1. Add brand-new .dm file BEFORE game.dm in .dme (testing FileId shift +
        // untouched complex var!), define a new #define macro, and add a new global proc.
        let geom_path = dir.path().join("pixel_geometry.dm");
        std::fs::write(
            &geom_path,
            "#define PIXEL_SCALE 32\n/proc/pixel_dist(x, y)\n    return (x + y) * PIXEL_SCALE\n",
        )
        .unwrap();
        std::fs::write(&dme, "#include \"pixel_geometry.dm\"\n#include \"game.dm\"\n").unwrap();
        std::fs::write(
            dir.path().join("game.dm"),
            "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
/datum/helper
    var/datum/untouched = new /datum()
/proc/val()
    return \"[pixel_dist(2, 3)]:[PIXEL_SCALE]\"
",
        )
        .unwrap();

        let report = run_action(&mut runtime, &mut vm, Action::Scan(None));
        assert_eq!(report["ok"], true, "{report}");
        assert_eq!(report["structural_reload"], true, "{report}");
        assert!(
            report["needs_reboot"].as_array().unwrap().is_empty(),
            "unexpected needs_reboot: {report}"
        );
        assert!(!runtime.needs_reboot_pending());
        assert_eq!(eval_val(&mut vm), "160:32");

        // 2. Follow-up edit to the newly enrolled pixel_geometry.dm stays on the fast path.
        std::fs::write(
            &geom_path,
            "#define PIXEL_SCALE 32\n/proc/pixel_dist(x, y)\n    return (x + y) * PIXEL_SCALE + 1\n",
        )
        .unwrap();
        let fast = run_action(&mut runtime, &mut vm, Action::Scan(None));
        assert_eq!(fast["ok"], true, "{fast}");
        assert_eq!(fast["structural_reload"], false, "{fast}");
        assert!(fast["needs_reboot"].as_array().unwrap().is_empty(), "{fast}");
        assert_eq!(eval_val(&mut vm), "161:32");

        // 3. Reverting the fast-patched proc during a subsequent structural reload
        // (adding a new #define) must not be missed by baseline diffing.
        std::fs::write(
            &geom_path,
            "#define PIXEL_SCALE 32\n#define PIXEL_BONUS 7\n/proc/pixel_dist(x, y)\n    return (x + y) * PIXEL_SCALE\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("game.dm"),
            "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
/datum/helper
    var/datum/untouched = new /datum()
/proc/val()
    return \"[pixel_dist(2, 3) + PIXEL_BONUS]\"
",
        )
        .unwrap();
        let revert_struct = run_action(&mut runtime, &mut vm, Action::Scan(None));
        assert_eq!(revert_struct["ok"], true, "{revert_struct}");
        assert_eq!(revert_struct["structural_reload"], true, "{revert_struct}");
        assert!(revert_struct["needs_reboot"].as_array().unwrap().is_empty());
        assert_eq!(eval_val(&mut vm), "167");
        assert!(!runtime.needs_reboot_pending());
    }

    #[test]
    fn structural_hot_reload_new_vars_on_live_heap_instances() {
        let initial = "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
/datum/timed_action
    var/label = \"base\"
var/datum/timed_action/live_inst
/world/New()
    ..()
    live_inst = new /datum/timed_action()
/proc/inspect_live()
    return live_inst.label
/proc/inspect_new()
    var/datum/timed_action/fresh = new /datum/timed_action()
    return fresh.label
";
        let (dir, _dme, mut vm, mut runtime, _sockets) = setup_world(initial);
        assert_eq!(eval_global(&mut vm, "inspect_live"), "base");

        // Add new scalar, string, empty list(), static, and global vars while
        // `live_inst` is already allocated on the heap.
        let updated = "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
/datum/timed_action
    var/label = \"base\"
    var/duration = 25
    var/tag_name = \"steady\"
    var/list/callbacks = list()
    var/static/active_count = 7
var/datum/timed_action/live_inst
var/global_bonus = 10
/world/New()
    ..()
    live_inst = new /datum/timed_action()
/proc/inspect_live()
    var/before = live_inst.duration
    live_inst.duration = 99
    live_inst.callbacks += \"cb1\"
    return \"[before]->[live_inst.duration]:[live_inst.tag_name]:[live_inst.callbacks.len]:[live_inst.active_count]:[global_bonus]\"
/proc/check_live_persisted()
    return \"[live_inst.duration]:[live_inst.callbacks.len]\"
/proc/inspect_new()
    var/datum/timed_action/fresh = new /datum/timed_action()
    return \"[fresh.duration]:[fresh.tag_name]:[fresh.callbacks.len]\"
";
        std::fs::write(dir.path().join("game.dm"), updated).unwrap();
        let report = run_action(&mut runtime, &mut vm, Action::Scan(Some(vec!["game.dm".into()])));
        assert_eq!(report["ok"], true, "{report}");
        assert_eq!(report["structural_reload"], true, "{report}");
        assert!(
            report["vars_reloaded"].as_u64().unwrap() >= 5,
            "expected >=5 vars reloaded: {report}"
        );
        assert!(
            report["needs_reboot"].as_array().unwrap().is_empty(),
            "unexpected needs_reboot: {report}"
        );
        assert!(!runtime.needs_reboot_pending());

        // Existing heap instance reads defaults and mutates independently.
        assert_eq!(eval_global(&mut vm, "inspect_live"), "25->99:steady:1:7:10");
        assert_eq!(eval_global(&mut vm, "check_live_persisted"), "99:1");
        // Newly allocated instance gets fresh defaults & its own empty list.
        assert_eq!(eval_global(&mut vm, "inspect_new"), "25:steady:0");
    }

    #[test]
    fn structural_hot_reload_new_member_proc_and_subclass_override_invalidates_call_ic() {
        let initial = "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
/datum/animal
/datum/animal/proc/speak()
    return \"base\"
/datum/animal/dog
var/datum/animal/base_pet
var/datum/animal/dog/dog_pet
/world/New()
    ..()
    base_pet = new /datum/animal()
    dog_pet = new /datum/animal/dog()
/proc/dispatch_loop()
    var/out = \"\"
    for(var/i = 1 to 4)
        out = \"[base_pet.speak()]:[dog_pet.speak()]\"
    return out
/proc/call_greet()
    return \"none\"
";
        let (dir, _dme, mut vm, mut runtime, _sockets) = setup_world(initial);
        vm.vm_enabled = true;
        // Warm compiled bytecode & CallIC inline caches before hot reload.
        assert_eq!(eval_global(&mut vm, "dispatch_loop"), "base:base");
        assert_eq!(eval_global(&mut vm, "dispatch_loop"), "base:base");

        // Add a brand-new member proc AND a brand-new subclass override calling ..()
        // WITHOUT modifying `dispatch_loop()` so its compiled CallIC must be invalidated.
        let updated = "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
/datum/animal
/datum/animal/proc/speak()
    return \"base\"
/datum/animal/proc/greet(who)
    return \"hi [who]\"
/datum/animal/dog
/datum/animal/dog/speak()
    return \"[..()]-woof\"
var/datum/animal/base_pet
var/datum/animal/dog/dog_pet
/world/New()
    ..()
    base_pet = new /datum/animal()
    dog_pet = new /datum/animal/dog()
/proc/dispatch_loop()
    var/out = \"\"
    for(var/i = 1 to 4)
        out = \"[base_pet.speak()]:[dog_pet.speak()]\"
    return out
/proc/call_greet()
    return dog_pet.greet(\"world\")
";
        std::fs::write(dir.path().join("game.dm"), updated).unwrap();
        let report = run_action(&mut runtime, &mut vm, Action::Scan(Some(vec!["game.dm".into()])));
        assert_eq!(report["ok"], true, "{report}");
        assert_eq!(report["structural_reload"], true, "{report}");
        assert!(report["needs_reboot"].as_array().unwrap().is_empty(), "{report}");
        assert!(!runtime.needs_reboot_pending());

        // Unmodified dispatch_loop() must hit the new /datum/animal/dog/speak() override.
        assert_eq!(eval_global(&mut vm, "dispatch_loop"), "base:base-woof");
        assert_eq!(eval_global(&mut vm, "call_greet"), "hi world");
    }

    #[test]
    fn lenient_mode_atomically_skips_all_installs_on_unreloadable_structural_change() {
        let make_src = |ver: &str, child_parent: &str, extra: &str| {
            format!(
                "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
/datum/base
/datum/other
/datum/child
    parent_type = {child_parent}
/proc/val()
    return \"{ver}\"
{extra}
"
            )
        };
        let (dir, dme, mut vm, mut runtime, _sockets) =
            setup_world(&make_src("v1", "/datum/base", ""));
        vm.lenient = true;
        assert_eq!(eval_val(&mut vm), "v1");

        // 1. New /datum type + valid new var + edited proc -> MUST atomically skip ALL installs.
        std::fs::write(
            dir.path().join("game.dm"),
            make_src(
                "v2_should_not_apply",
                "/datum/base",
                "/datum/base/var/safe_var = 1\n/datum/unloaded\n    var/x = 1",
            ),
        )
        .unwrap();
        let r1 = run_action(&mut runtime, &mut vm, Action::Scan(Some(vec!["game.dm".into()])));
        assert_eq!(r1["ok"], true, "{r1}");
        assert_eq!(r1["procs_reloaded"], 0, "{r1}");
        assert_eq!(r1["vars_reloaded"], 0, "{r1}");
        assert!(!r1["needs_reboot"].as_array().unwrap().is_empty(), "{r1}");
        assert!(runtime.needs_reboot_pending());
        assert_eq!(eval_val(&mut vm), "v1");

        // 2. Changed parent_type + edited proc -> MUST atomically skip proc install.
        std::fs::write(
            dir.path().join("game.dm"),
            make_src("v3_should_not_apply", "/datum/other", ""),
        )
        .unwrap();
        let r2 = run_action(&mut runtime, &mut vm, Action::Scan(Some(vec!["game.dm".into()])));
        assert_eq!(r2["ok"], true, "{r2}");
        assert_eq!(r2["procs_reloaded"], 0, "{r2}");
        assert!(
            r2["needs_reboot"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s.as_str().is_some_and(|s| s.contains("parent_type"))),
            "{r2}"
        );
        assert_eq!(eval_val(&mut vm), "v1");

        // 3. Impure non-constant new var initializer + edited proc -> MUST atomically skip ALL.
        std::fs::write(
            dir.path().join("game.dm"),
            make_src(
                "v4_should_not_apply",
                "/datum/base",
                "/datum/base/var/impure = new /datum/other()",
            ),
        )
        .unwrap();
        let r3 = run_action(&mut runtime, &mut vm, Action::Scan(Some(vec!["game.dm".into()])));
        assert_eq!(r3["ok"], true, "{r3}");
        assert_eq!(r3["procs_reloaded"], 0, "{r3}");
        assert_eq!(r3["vars_reloaded"], 0, "{r3}");
        assert!(
            r3["needs_reboot"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s.as_str().is_some_and(|s| s.contains("impure"))),
            "{r3}"
        );
        assert_eq!(eval_val(&mut vm), "v1");

        // 4. Missing #include in .dme under --lenient -> hard compile error, atomic skip.
        std::fs::write(&dme, "#include \"does_not_exist.dm\"\n#include \"game.dm\"\n").unwrap();
        std::fs::write(
            dir.path().join("game.dm"),
            make_src("v5_should_not_apply", "/datum/base", ""),
        )
        .unwrap();
        let r4 = run_action(&mut runtime, &mut vm, Action::Scan(None));
        assert_eq!(r4["ok"], false, "{r4}");
        assert_eq!(r4["procs_reloaded"], 0, "{r4}");
        assert!(!r4["errors"].as_array().unwrap().is_empty(), "{r4}");
        assert_eq!(eval_val(&mut vm), "v1");

        // 5. Fix .dme and make a clean edit -> reloads cleanly and clears needs_reboot_pending.
        std::fs::write(&dme, "#include \"game.dm\"\n").unwrap();
        std::fs::write(
            dir.path().join("game.dm"),
            make_src("v_clean", "/datum/base", ""),
        )
        .unwrap();
        let r5 = run_action(&mut runtime, &mut vm, Action::Scan(None));
        assert_eq!(r5["ok"], true, "{r5}");
        assert!(r5["needs_reboot"].as_array().unwrap().is_empty(), "{r5}");
        assert_eq!(eval_val(&mut vm), "v_clean");
        assert!(!runtime.needs_reboot_pending());
    }

    fn eval_global_args(vm: &mut Vm, proc_name: &str, args: Vec<crate::value::Value>) -> String {
        let mut frame =
            crate::interp::Frame::new(crate::value::Value::Null, crate::value::Value::Null);
        let mapped = args.into_iter().map(|v| (None, v)).collect();
        let res = vm.call_global_pub(&mut frame, proc_name, mapped).unwrap();
        vm.flat(&res).to_string()
    }

    #[test]
    fn hot_reload_new_proc_with_static_preserves_state_across_reloads_vm_and_ast() {
        for vm_enabled in [true, false] {
            let base_game = "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
/datum/box
    var/label = \"boxed\"
/datum/radio
    var/static/prefix = \"HUD\"
var/datum/radio/live_radio
/world/New()
    ..()
    live_radio = new /datum/radio()
/proc/val()
    return \"v1\"
";
            let (dir, dme, mut vm, mut runtime, _sockets) = setup_world(base_game);
            vm.vm_enabled = vm_enabled;
            assert_eq!(eval_val(&mut vm), "v1");

            // 1. Structural reload: add a brand-new .dm file defining a global proc
            // and a member proc with `var/static` (list cache, class static read, implied new()).
            let hud_path = dir.path().join("radio_job_hud.dm");
            std::fs::write(
                &hud_path,
                "\
/proc/cached_sprite(key)
    var/static/list/sprite_cache = list()
    var/cached = sprite_cache[key]
    if(!cached)
        cached = \"id-[key]-[sprite_cache.len + 1]\"
        sprite_cache[key] = cached
    return \"[cached]:[sprite_cache.len]\"
/datum/radio/proc/describe(prefix)
    var/static/tag = prefix
    var/static/src_check = src ? \"BAD_SRC\" : \"NULL\"
    var/static/datum/box/holder = new()
    var/static/calls = 0
    calls += 1
    return \"[tag]:[src_check]:[holder.label]:[calls]\"
",
            )
            .unwrap();
            std::fs::write(
                &dme,
                "#include \"game.dm\"\n#include \"radio_job_hud.dm\"\n",
            )
            .unwrap();
            std::fs::write(
                dir.path().join("game.dm"),
                "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
/datum/box
    var/label = \"boxed\"
/datum/radio
    var/static/prefix = \"HUD\"
var/datum/radio/live_radio
/world/New()
    ..()
    live_radio = new /datum/radio()
/proc/val()
    return \"[cached_sprite(\"cap\")]|[live_radio.describe(\"ARG_WRONG\")]\"
",
            )
            .unwrap();

            let r1 = run_action(&mut runtime, &mut vm, Action::Scan(None));
            assert_eq!(r1["ok"], true, "vm={vm_enabled}: {r1}");
            assert_eq!(r1["structural_reload"], true, "vm={vm_enabled}: {r1}");
            assert!(
                r1["needs_reboot"].as_array().unwrap().is_empty(),
                "vm={vm_enabled}: unexpected needs_reboot: {r1}"
            );
            assert!(!runtime.needs_reboot_pending());
            assert_eq!(eval_val(&mut vm), "id-cap-1:1|HUD:NULL:boxed:1");
            assert_eq!(eval_val(&mut vm), "id-cap-1:1|HUD:NULL:boxed:2");

            // 2. Fast-path reload of the newly added file: preserve existing `var/static`
            // state AND add a brand-new `var/static` before an existing one.
            std::fs::write(
                &hud_path,
                "\
/proc/cached_sprite(key)
    var/static/list/sprite_cache = list()
    var/cached = sprite_cache[key]
    if(!cached)
        cached = \"new-[key]-[sprite_cache.len + 1]\"
        sprite_cache[key] = cached
    return \"v2:[cached]:[sprite_cache.len]\"
/datum/radio/proc/describe(prefix)
    var/static/extra = 10
    var/static/tag = prefix
    var/static/src_check = src ? \"BAD_SRC\" : \"NULL\"
    var/static/datum/box/holder = new()
    var/static/calls = 0
    extra += 1
    calls += 1
    return \"[tag]:[src_check]:[holder.label]:[calls]:[extra]\"
",
            )
            .unwrap();
            let r2 = run_action(&mut runtime, &mut vm, Action::Scan(None));
            assert_eq!(r2["ok"], true, "vm={vm_enabled}: {r2}");
            assert_eq!(r2["structural_reload"], false, "vm={vm_enabled}: {r2}");
            assert!(
                r2["needs_reboot"].as_array().unwrap().is_empty(),
                "vm={vm_enabled}: {r2}"
            );
            assert_eq!(eval_val(&mut vm), "v2:id-cap-1:1|HUD:NULL:boxed:3:11");
            assert_eq!(
                eval_global_args(&mut vm, "cached_sprite", vec![crate::value::Value::str("ai")]),
                "v2:new-ai-2:2"
            );

            // 3. Structural reload adding a #define and changing `extra`'s var_type
            // from untyped numeric to `/list` must allocate a fresh list slot while
            // still preserving `sprite_cache`, `tag`, `holder`, and `calls`.
            std::fs::write(
                &hud_path,
                "\
#define HUD_VER 3
/proc/cached_sprite(key)
    var/static/list/sprite_cache = list()
    var/cached = sprite_cache[key]
    if(!cached)
        cached = \"v3-[key]-[sprite_cache.len + 1]\"
        sprite_cache[key] = cached
    return \"v[HUD_VER]:[cached]:[sprite_cache.len]\"
/datum/radio/proc/describe(prefix)
    var/static/list/extra = list()
    var/static/tag = prefix
    var/static/src_check = src ? \"BAD_SRC\" : \"NULL\"
    var/static/datum/box/holder = new()
    var/static/calls = 0
    extra += \"hit\"
    calls += 1
    return \"[tag]:[src_check]:[holder.label]:[calls]:list([extra.len])\"
",
            )
            .unwrap();
            let r3 = run_action(&mut runtime, &mut vm, Action::Scan(None));
            assert_eq!(r3["ok"], true, "vm={vm_enabled}: {r3}");
            assert_eq!(r3["structural_reload"], true, "vm={vm_enabled}: {r3}");
            assert!(
                r3["needs_reboot"].as_array().unwrap().is_empty(),
                "vm={vm_enabled}: {r3}"
            );
            assert_eq!(eval_val(&mut vm), "v3:id-cap-1:2|HUD:NULL:boxed:4:list(1)");
            assert_eq!(eval_val(&mut vm), "v3:id-cap-1:2|HUD:NULL:boxed:5:list(2)");
        }
    }

    #[test]
    fn hot_reload_existing_boot_proc_static_layout_changes_and_branch_statics() {
        for vm_enabled in [true, false] {
            let initial = "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
/proc/counter()
    var/static/count = 0
    count += 1
    return \"[count]\"
/proc/branchy(flag)
    if(flag)
        var/static/x = 10
        x += 1
        return \"[x]\"
    else
        var/static/x = 100
        x += 1
        return \"[x]\"
";
            let (dir, _dme, mut vm, mut runtime, _sockets) = setup_world(initial);
            vm.vm_enabled = vm_enabled;
            assert_eq!(eval_global(&mut vm, "counter"), "1");
            assert_eq!(
                eval_global_args(&mut vm, "branchy", vec![crate::value::Value::Num(1.0)]),
                "11"
            );
            assert_eq!(
                eval_global_args(&mut vm, "branchy", vec![crate::value::Value::Num(0.0)]),
                "101"
            );

            // 1. Insert new var/static before an existing boot static, and add a
            // new static alongside duplicate-named branch statics.
            let v2 = "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
/proc/counter()
    var/static/list/log = list()
    var/static/count = 0
    count += 1
    log += count
    return \"[count]:[log.len]\"
/proc/branchy(flag)
    var/static/total = 0
    total += 1
    if(flag)
        var/static/x = 10
        x += 1
        return \"[x]:[total]\"
    else
        var/static/x = 100
        x += 1
        return \"[x]:[total]\"
";
            std::fs::write(dir.path().join("game.dm"), v2).unwrap();
            let r1 = run_action(&mut runtime, &mut vm, Action::Scan(Some(vec!["game.dm".into()])));
            assert_eq!(r1["ok"], true, "vm={vm_enabled}: {r1}");
            assert!(r1["needs_reboot"].as_array().unwrap().is_empty(), "vm={vm_enabled}: {r1}");
            assert_eq!(eval_global(&mut vm, "counter"), "2:1");
            assert_eq!(
                eval_global_args(&mut vm, "branchy", vec![crate::value::Value::Num(1.0)]),
                "12:1"
            );
            assert_eq!(
                eval_global_args(&mut vm, "branchy", vec![crate::value::Value::Num(0.0)]),
                "102:2"
            );

            // 2. Follow-up reload keeps BOTH boot-era `count` AND hot-added `log`.
            let v3 = v2.replace("\"[count]:[log.len]\"", "\"v3:[count]:[log.len]\"");
            std::fs::write(dir.path().join("game.dm"), &v3).unwrap();
            let r2 = run_action(&mut runtime, &mut vm, Action::Scan(Some(vec!["game.dm".into()])));
            assert_eq!(r2["ok"], true, "vm={vm_enabled}: {r2}");
            assert!(r2["needs_reboot"].as_array().unwrap().is_empty(), "vm={vm_enabled}: {r2}");
            assert_eq!(eval_global(&mut vm, "counter"), "v3:3:2");

            // 3. Removing hot-added `log` still preserves boot-era `count`.
            let v4 = "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
/proc/counter()
    var/static/count = 0
    count += 1
    return \"v4:[count]\"
/proc/branchy(flag)
    if(flag)
        var/static/x = 10
        x += 1
        return \"[x]\"
    else
        var/static/x = 100
        x += 1
        return \"[x]\"
";
            std::fs::write(dir.path().join("game.dm"), v4).unwrap();
            let r3 = run_action(&mut runtime, &mut vm, Action::Scan(Some(vec!["game.dm".into()])));
            assert_eq!(r3["ok"], true, "vm={vm_enabled}: {r3}");
            assert!(r3["needs_reboot"].as_array().unwrap().is_empty(), "vm={vm_enabled}: {r3}");
            assert_eq!(eval_global(&mut vm, "counter"), "v4:4");
            assert_eq!(
                eval_global_args(&mut vm, "branchy", vec![crate::value::Value::Num(1.0)]),
                "13"
            );
            assert_eq!(
                eval_global_args(&mut vm, "branchy", vec![crate::value::Value::Num(0.0)]),
                "103"
            );
        }
    }

    #[test]
    fn hot_reload_reentrant_static_initializer_does_not_recurse_infinitely() {
        for vm_enabled in [true, false] {
            let initial = "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
/proc/val()
    return \"v1\"
";
            let (dir, _dme, mut vm, mut runtime, _sockets) = setup_world(initial);
            vm.vm_enabled = vm_enabled;
            assert_eq!(eval_val(&mut vm), "v1");

            let updated = "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
/proc/helper_reenter()
    return \"[reentrant(1)]+done\"
/proc/reentrant(depth)
    var/static/cached = helper_reenter()
    if(depth > 0)
        return isnull(cached) ? \"null\" : cached
    return cached
/proc/val()
    return reentrant(0)
";
            std::fs::write(dir.path().join("game.dm"), updated).unwrap();
            let r = run_action(&mut runtime, &mut vm, Action::Scan(None));
            assert_eq!(r["ok"], true, "vm={vm_enabled}: {r}");
            assert!(r["needs_reboot"].as_array().unwrap().is_empty(), "vm={vm_enabled}: {r}");
            assert_eq!(eval_val(&mut vm), "null+done");
            assert_eq!(eval_val(&mut vm), "null+done");
        }
    }
}
