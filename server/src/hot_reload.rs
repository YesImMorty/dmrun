//! The worker observes and parses files. Only the world thread publishes a
//! generation, between ticks, while suspended coroutines retain their frames.
mod sources;
mod watch;

use crate::compiled_cache::BootHistory;
use crate::{interp::Vm, net, value::ObjId};
use anyhow::Context as _;
use dm::objtree::NodeIndex;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    mpsc::{self, Receiver, SyncSender},
    Arc, RwLock,
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub(crate) use dmrun_core::shutdown::{ARM_SIGNAL, SCAN_SIGNAL};

pub(crate) const DEFAULT_POST_RELOAD_PROC: &str = "dmrun_on_hot_reload";
pub(crate) const DEFAULT_ROLLBACK_WINDOW_MS: u64 = 30_000;
pub(crate) const DEFAULT_ROLLBACK_ERROR_THRESHOLD: u32 = 50;
pub(crate) const DEFAULT_ROLLBACK_BURST_MS: u64 = 3_000;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct Diagnostic {
    pub file: String,
    pub line: u32,
    pub column: u16,
    pub message: String,
    pub timestamp_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct RollbackSummary {
    pub timestamp_ms: u64,
    pub triggering_proc: String,
    pub error_count: usize,
    pub burst_ms: u64,
    pub threshold: u32,
    pub error_sample: String,
    pub rolled_back_procs: usize,
    pub rolled_back_targets: Vec<String>,
    pub changed_files: Vec<String>,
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
    rollback_count: u64,
    last_reload_ms: Option<f64>,
    last_reload_at_ms: Option<u64>,
    last_changed_files: Vec<String>,
    recompiled_procs: Vec<String>,
    total_procs_reloaded: u64,
    total_vars_reloaded: u64,
    total_assets_reloaded: u64,
    errors: Vec<Diagnostic>,
    last_rollback: Option<RollbackSummary>,
    last_post_reload_hook_error: Option<String>,
}

fn deserialize_opt_opt_string<'de, D>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(serde::Deserialize::deserialize(deserializer)?))
}

fn normalize_post_reload_proc(raw: Option<String>) -> Option<String> {
    raw.and_then(|s| {
        let trimmed = s.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    })
}

fn normalize_type_patterns(types: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for raw in types {
        for part in raw.split(',') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let normalized = if trimmed == "/" {
                "/".to_owned()
            } else {
                let no_trail = trimmed.trim_end_matches('/');
                if no_trail.is_empty() {
                    "/".to_owned()
                } else if no_trail.starts_with('/') {
                    no_trail.to_owned()
                } else {
                    format!("/{no_trail}")
                }
            };
            if !out.contains(&normalized) {
                out.push(normalized);
            }
        }
    }
    out
}

fn matches_reboot_type_pattern(raw_type_path: &str, patterns: &[String]) -> bool {
    if patterns.is_empty() {
        return false;
    }
    let normalized = if raw_type_path.is_empty() || raw_type_path == "/" {
        "/"
    } else {
        raw_type_path.trim_end_matches('/')
    };
    patterns.iter().any(|pat| {
        if pat == "/" {
            normalized == "/"
        } else {
            normalized == pat.as_str()
                || normalized
                    .strip_prefix(pat.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
        }
    })
}

fn parse_cli_value_allowing_empty(args: &[String], flag: &str) -> anyhow::Result<Option<String>> {
    let prefix = format!("{flag}=");
    let mut found = None;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == flag {
            let val = args
                .get(i + 1)
                .filter(|v| !v.starts_with("--"))
                .with_context(|| format!("{flag} requires a value"))?;
            found = Some(val.clone());
            i += 2;
            continue;
        }
        if let Some(val) = arg.strip_prefix(&prefix) {
            found = Some(val.to_owned());
        }
        i += 1;
    }
    Ok(found)
}

fn parse_cli_list_allowing_empty(
    args: &[String],
    flag: &str,
) -> anyhow::Result<Option<Vec<String>>> {
    let prefix = format!("{flag}=");
    let mut found = false;
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == flag {
            let val = args
                .get(i + 1)
                .filter(|v| !v.starts_with("--"))
                .with_context(|| format!("{flag} requires a value"))?;
            found = true;
            out.push(val.clone());
            i += 2;
            continue;
        }
        if let Some(val) = arg.strip_prefix(&prefix) {
            found = true;
            out.push(val.to_owned());
        }
        i += 1;
    }
    Ok(found.then_some(out))
}

fn parse_bool_str(name: &str, raw: &str) -> anyhow::Result<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" | "" => Ok(false),
        other => anyhow::bail!("{name} requires a boolean value (got '{other}')"),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct HotReloadConfig {
    pub watch: bool,
    pub interval_ms: u64,
    pub watch_client: bool,
    #[serde(default)]
    pub reboot_on_new_vars_in: Vec<String>,
    #[serde(default)]
    pub reboot_on_structural_vars: bool,
    #[serde(default = "default_post_reload_proc")]
    pub post_reload_proc: Option<String>,
    #[serde(default = "default_rollback_window_ms")]
    pub rollback_window_ms: u64,
    #[serde(default = "default_rollback_error_threshold")]
    pub rollback_error_threshold: u32,
    #[serde(default = "default_rollback_burst_ms")]
    pub rollback_burst_ms: u64,
}

fn default_post_reload_proc() -> Option<String> {
    Some(DEFAULT_POST_RELOAD_PROC.to_owned())
}

fn default_rollback_window_ms() -> u64 {
    DEFAULT_ROLLBACK_WINDOW_MS
}

fn default_rollback_error_threshold() -> u32 {
    DEFAULT_ROLLBACK_ERROR_THRESHOLD
}

fn default_rollback_burst_ms() -> u64 {
    DEFAULT_ROLLBACK_BURST_MS
}

impl Default for HotReloadConfig {
    fn default() -> Self {
        Self {
            watch: false,
            interval_ms: 1000,
            watch_client: true,
            reboot_on_new_vars_in: Vec::new(),
            reboot_on_structural_vars: false,
            post_reload_proc: default_post_reload_proc(),
            rollback_window_ms: DEFAULT_ROLLBACK_WINDOW_MS,
            rollback_error_threshold: DEFAULT_ROLLBACK_ERROR_THRESHOLD,
            rollback_burst_ms: DEFAULT_ROLLBACK_BURST_MS,
        }
    }
}

impl HotReloadConfig {
    pub fn from_args_and_env(
        args: &[String],
        env: impl Fn(&str) -> Option<String>,
    ) -> anyhow::Result<Self> {
        let mut cfg = Self::default();
        cfg.watch = args
            .iter()
            .any(|a| matches!(a.as_str(), "--watch" | "--hot-reload"));
        if let Some(raw) = parse_cli_value_allowing_empty(args, "--hot-reload-interval")? {
            let ms = raw
                .trim()
                .parse::<u64>()
                .context("--hot-reload-interval requires milliseconds")?;
            cfg.interval_ms = ms.clamp(250, 10_000);
        }

        if let Some(cli_types) = parse_cli_list_allowing_empty(args, "--hot-reload-reboot-types")? {
            cfg.reboot_on_new_vars_in = normalize_type_patterns(cli_types);
        } else if let Some(env_types) = env("DMRUN_HOT_RELOAD_REBOOT_TYPES") {
            cfg.reboot_on_new_vars_in = normalize_type_patterns(vec![env_types]);
        }

        let mut cli_reboot_on_vars: Option<bool> = None;
        for arg in args {
            if arg == "--hot-reload-reboot-on-new-vars" {
                cli_reboot_on_vars = Some(true);
            } else if arg == "--no-hot-reload-reboot-on-new-vars" {
                cli_reboot_on_vars = Some(false);
            } else if let Some(val) = arg.strip_prefix("--hot-reload-reboot-on-new-vars=") {
                cli_reboot_on_vars =
                    Some(parse_bool_str("--hot-reload-reboot-on-new-vars", val)?);
            }
        }
        if let Some(v) = cli_reboot_on_vars {
            cfg.reboot_on_structural_vars = v;
        } else if let Some(raw) = env("DMRUN_HOT_RELOAD_REBOOT_ON_NEW_VARS") {
            cfg.reboot_on_structural_vars =
                parse_bool_str("DMRUN_HOT_RELOAD_REBOOT_ON_NEW_VARS", &raw)?;
        }

        if let Some(raw) = parse_cli_value_allowing_empty(args, "--hot-reload-post-proc")? {
            cfg.post_reload_proc = normalize_post_reload_proc(Some(raw));
        } else if let Some(raw) = env("DMRUN_HOT_RELOAD_POST_PROC") {
            cfg.post_reload_proc = normalize_post_reload_proc(Some(raw));
        }

        if let Some(raw) = parse_cli_value_allowing_empty(args, "--hot-reload-rollback-window-ms")?
        {
            cfg.rollback_window_ms = raw
                .trim()
                .parse::<u64>()
                .context("--hot-reload-rollback-window-ms requires non-negative milliseconds")?;
        } else if let Some(raw) = env("DMRUN_HOT_RELOAD_ROLLBACK_WINDOW_MS") {
            if !raw.trim().is_empty() {
                cfg.rollback_window_ms = raw
                    .trim()
                    .parse::<u64>()
                    .context("DMRUN_HOT_RELOAD_ROLLBACK_WINDOW_MS requires non-negative milliseconds")?;
            }
        }

        if let Some(raw) = parse_cli_value_allowing_empty(args, "--hot-reload-rollback-threshold")?
        {
            cfg.rollback_error_threshold = raw
                .trim()
                .parse::<u32>()
                .context("--hot-reload-rollback-threshold requires a non-negative integer")?;
        } else if let Some(raw) = env("DMRUN_HOT_RELOAD_ROLLBACK_THRESHOLD") {
            if !raw.trim().is_empty() {
                cfg.rollback_error_threshold = raw
                    .trim()
                    .parse::<u32>()
                    .context("DMRUN_HOT_RELOAD_ROLLBACK_THRESHOLD requires a non-negative integer")?;
            }
        }

        if let Some(raw) = parse_cli_value_allowing_empty(args, "--hot-reload-rollback-burst-ms")? {
            cfg.rollback_burst_ms = raw
                .trim()
                .parse::<u64>()
                .context("--hot-reload-rollback-burst-ms requires non-negative milliseconds")?;
        } else if let Some(raw) = env("DMRUN_HOT_RELOAD_ROLLBACK_BURST_MS") {
            if !raw.trim().is_empty() {
                cfg.rollback_burst_ms = raw
                    .trim()
                    .parse::<u64>()
                    .context("DMRUN_HOT_RELOAD_ROLLBACK_BURST_MS requires non-negative milliseconds")?;
            }
        }

        Ok(cfg)
    }
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct HotReloadConfigPatch {
    pub watch: Option<bool>,
    pub interval_ms: Option<u64>,
    pub watch_client: Option<bool>,
    pub reboot_on_new_vars_in: Option<Vec<String>>,
    pub reboot_on_structural_vars: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_opt_opt_string")]
    pub post_reload_proc: Option<Option<String>>,
    pub rollback_window_ms: Option<u64>,
    pub rollback_error_threshold: Option<u32>,
    pub rollback_burst_ms: Option<u64>,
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
    rollback_guard_active: AtomicBool,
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
            if let Some(types) = patch.reboot_on_new_vars_in {
                cfg.reboot_on_new_vars_in = normalize_type_patterns(types);
            }
            if let Some(v) = patch.reboot_on_structural_vars {
                cfg.reboot_on_structural_vars = v;
            }
            if let Some(proc_opt) = patch.post_reload_proc {
                cfg.post_reload_proc = normalize_post_reload_proc(proc_opt);
            }
            if let Some(ms) = patch.rollback_window_ms {
                cfg.rollback_window_ms = ms;
            }
            if let Some(threshold) = patch.rollback_error_threshold {
                cfg.rollback_error_threshold = threshold;
            }
            if let Some(ms) = patch.rollback_burst_ms {
                cfg.rollback_burst_ms = ms;
            }
            cfg.clone()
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
        let cfg = self.config.read().unwrap().clone();
        let audit = self.audit.read().unwrap();
        let active_errors = audit.errors.len();
        status["hot_reload"] = json!({
            "watch": cfg.watch,
            "interval_ms": if cfg.watch { Some(cfg.interval_ms) } else { None },
            "configured_interval_ms": cfg.interval_ms,
            "watch_client": cfg.watch_client,
            "reboot_on_new_vars_in": cfg.reboot_on_new_vars_in,
            "reboot_on_structural_vars": cfg.reboot_on_structural_vars,
            "post_reload_proc": cfg.post_reload_proc,
            "rollback_window_ms": cfg.rollback_window_ms,
            "rollback_error_threshold": cfg.rollback_error_threshold,
            "rollback_burst_ms": cfg.rollback_burst_ms,
            "needs_reboot_pending": self.needs_reboot_pending(),
            "rollback_guard_active": self.rollback_guard_active.load(Ordering::Relaxed),
            "rollback_count": audit.rollback_count,
            "last_rollback": audit.last_rollback,
            "last_post_reload_hook_error": audit.last_post_reload_hook_error,
            "watched_files": self.watched_files.load(Ordering::Relaxed),
            "active_errors": active_errors,
            "rsc_rev": self.rsc_rev.load(Ordering::Relaxed),
            "skin_rev": self.skin_rev.load(Ordering::Relaxed),
            "client_rev": self.client_rev.load(Ordering::Relaxed),
            "client_watch_silent": true,
        });
    }

    pub fn hot_reload_status(&self) -> Value {
        let cfg = self.config.read().unwrap().clone();
        let audit = self.audit.read().unwrap();
        json!({
            "ok": true,
            "enabled": true,
            "watch": cfg.watch,
            "interval_ms": if cfg.watch { Some(cfg.interval_ms) } else { None },
            "configured_interval_ms": cfg.interval_ms,
            "watch_client": cfg.watch_client,
            "reboot_on_new_vars_in": cfg.reboot_on_new_vars_in,
            "reboot_on_structural_vars": cfg.reboot_on_structural_vars,
            "post_reload_proc": cfg.post_reload_proc,
            "rollback_window_ms": cfg.rollback_window_ms,
            "rollback_error_threshold": cfg.rollback_error_threshold,
            "rollback_burst_ms": cfg.rollback_burst_ms,
            "needs_reboot_pending": self.needs_reboot_pending(),
            "rollback_guard_active": self.rollback_guard_active.load(Ordering::Relaxed),
            "rollback_count": audit.rollback_count,
            "last_rollback": audit.last_rollback,
            "last_post_reload_hook_error": audit.last_post_reload_hook_error,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    post_reload_hook_error: Option<String>,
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

#[derive(Default)]
struct BlockedRollback {
    procs: HashMap<(NodeIndex, usize, String), &'static dm::objtree::ProcValue>,
    chains: HashMap<(NodeIndex, String), Vec<&'static dm::objtree::ProcValue>>,
}

struct RollbackGuard {
    #[expect(dead_code, reason = "recorded for observability and expiry bounds")]
    applied_at: Instant,
    expires_at: Instant,
    burst_ms: u64,
    threshold: u32,
    watched_procs: crate::fast::HashSet<(NodeIndex, &'static str)>,
    snapshots: Vec<crate::interp::ProcRollbackSnapshot>,
    rolled_back_targets: Vec<String>,
    changed_files: Vec<String>,
    had_hot_vars: bool,
    structural_commit: Option<Arc<std::sync::atomic::AtomicU8>>,
    blocked_rollback: BlockedRollback,
    error_hits: HashMap<(NodeIndex, &'static str), VecDeque<Instant>>,
}

enum PostReloadTarget {
    World(String),
    Global(String),
}

fn format_proc_target(vm: &Vm, ty: NodeIndex, name: &str) -> String {
    let owner = vm.type_path(ty).trim_end_matches('/');
    if owner.is_empty() {
        format!("/proc/{name}")
    } else {
        format!("{owner}/{name}")
    }
}

fn resolve_post_reload_target(vm: &Vm, raw: &str) -> Option<PostReloadTarget> {
    let spec = raw.trim();
    if spec.is_empty() {
        return None;
    }
    let world_has_proc = |name: &str| -> bool {
        let Some(world_ty) = vm.obj(vm.world).map(|o| o.ty) else {
            return false;
        };
        vm.find_proc(world_ty, name).is_some_and(|(owner, idx)| {
            vm.active_proc_at(owner, idx, name)
                .is_some_and(|pv| pv.code.is_some() || !pv.location.is_builtins())
        })
    };
    let global_has_proc = |name: &str| -> bool {
        vm.sym_opt(name)
            .is_some_and(|s| vm.root_user_procs.contains_key(&s))
    };

    if let Some(name) = spec.strip_prefix("/world/proc/") {
        let name = name.trim_matches('/');
        return (!name.is_empty() && world_has_proc(name))
            .then(|| PostReloadTarget::World(name.to_owned()));
    }
    if let Some(name) = spec.strip_prefix("/world/") {
        let name = name.trim_matches('/');
        return (!name.is_empty() && world_has_proc(name))
            .then(|| PostReloadTarget::World(name.to_owned()));
    }
    if let Some(name) = spec.strip_prefix("/proc/") {
        let name = name.trim_matches('/');
        return (!name.is_empty() && global_has_proc(name))
            .then(|| PostReloadTarget::Global(name.to_owned()));
    }
    if let Some(name) = spec.strip_prefix('/') {
        let name = name.trim_matches('/');
        if name.is_empty() || name.contains('/') {
            return None;
        }
        if global_has_proc(name) {
            return Some(PostReloadTarget::Global(name.to_owned()));
        }
        if world_has_proc(name) {
            return Some(PostReloadTarget::World(name.to_owned()));
        }
        return None;
    }
    world_has_proc(spec).then(|| PostReloadTarget::World(spec.to_owned()))
}

fn build_post_reload_info(
    structural_reload: bool,
    changed_files: &[String],
    new_vars: &[String],
    new_procs: &[String],
    reloaded_procs: &[String],
) -> crate::value::Value {
    use crate::value::Value as DmValue;
    let info = DmValue::list(Vec::new());
    if let DmValue::List(cell) = &info {
        let mut list = cell.borrow_mut();
        let mut put = |k: &str, v: DmValue| {
            let key = DmValue::str(k);
            list.put_plain_assoc(&key, v, || {});
        };
        put(
            "structural_reload",
            DmValue::Num(if structural_reload { 1.0 } else { 0.0 }),
        );
        put(
            "changed_files",
            DmValue::list(changed_files.iter().map(|s| DmValue::str(s)).collect()),
        );
        put(
            "new_vars",
            DmValue::list(new_vars.iter().map(|s| DmValue::str(s)).collect()),
        );
        put(
            "new_procs",
            DmValue::list(new_procs.iter().map(|s| DmValue::str(s)).collect()),
        );
        put(
            "reloaded_procs",
            DmValue::list(reloaded_procs.iter().map(|s| DmValue::str(s)).collect()),
        );
    }
    info
}

fn invoke_post_reload_hook(
    vm: &mut Vm,
    proc_spec: &str,
    structural_reload: bool,
    changed_files: &[String],
    new_vars: &[String],
    new_procs: &[String],
    reloaded_procs: &[String],
) -> Option<String> {
    let target = resolve_post_reload_target(vm, proc_spec)?;
    let info = build_post_reload_info(
        structural_reload,
        changed_files,
        new_vars,
        new_procs,
        reloaded_procs,
    );
    let prev_capture = vm.post_reload_hook_error.replace(None);
    let prev_budget = vm.budget;
    vm.budget = 0;
    let roots = crate::gc::TemporaryRoots::new(vm);
    let run_res = vm.run_task(move |vm| {
        let args = vec![(None, info)];
        match target {
            PostReloadTarget::World(name) => {
                let world = crate::value::Value::Ref(vm.world);
                vm.call_proc(world, &name, args, crate::value::Value::Null)
            }
            PostReloadTarget::Global(name) => {
                let mut frame = crate::interp::Frame::new(
                    crate::value::Value::Null,
                    crate::value::Value::Null,
                );
                vm.call_global_pub(&mut frame, &name, args)
            }
        }
    });
    drop(roots);
    vm.budget = prev_budget;
    let captured_runtime_err = vm.post_reload_hook_error.take().flatten();
    vm.post_reload_hook_error = prev_capture;

    match (run_res, captured_runtime_err) {
        (Some(Err(err)), _) => Some(err.msg),
        (_, Some(msg)) => Some(msg),
        _ => None,
    }
}

pub(crate) struct Runtime {
    pub admin: Arc<Admin>,
    incoming: Receiver<(Batch, Option<Reply>)>,
    resumes: HashMap<ObjId, (uuid::Uuid, Instant)>,
    changed_assets: BTreeSet<String>,
    needs_reboot_pending: bool,
    rollback_guard: Option<RollbackGuard>,
    blocked_rollback: Option<BlockedRollback>,
}

impl Runtime {
    pub fn start(
        dme: &Path,
        vm: &Vm,
        history: BootHistory,
        defines: &[(String, String)],
        skins: Vec<PathBuf>,
        skin: Option<&Value>,
        mut initial_cfg: HotReloadConfig,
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
        initial_cfg.interval_ms = initial_cfg.interval_ms.clamp(250, 10_000);
        initial_cfg.reboot_on_new_vars_in =
            normalize_type_patterns(initial_cfg.reboot_on_new_vars_in);
        initial_cfg.post_reload_proc = normalize_post_reload_proc(initial_cfg.post_reload_proc);
        let start_watching = initial_cfg.watch;
        let worker_cfg = initial_cfg.clone();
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
            rollback_guard_active: false.into(),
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
                .run(worker_cfg, requests, world);
        };
        *admin.worker.lock().unwrap() = Some(Box::new(work));
        if start_watching {
            admin.start_worker()?;
        }
        Ok(Self {
            admin,
            incoming,
            resumes: HashMap::new(),
            changed_assets: BTreeSet::new(),
            needs_reboot_pending: false,
            rollback_guard: None,
            blocked_rollback: None,
        })
    }

    pub(crate) fn reset_round(&mut self) {
        self.resumes.clear();
        if let Some(guard) = self.rollback_guard.take() {
            if let Some(commit) = guard.structural_commit {
                commit.store(sources::COMMIT_APPLIED, Ordering::Release);
            }
            self.admin
                .rollback_guard_active
                .store(false, Ordering::Relaxed);
        }
    }

    fn check_rollback_guard(&mut self, vm: &mut Vm) {
        let Some(guard) = self.rollback_guard.as_mut() else {
            return;
        };
        let now = Instant::now();
        let hits = vm.take_rollback_error_hits();
        let burst_window = Duration::from_millis(guard.burst_ms);
        let threshold = guard.threshold as usize;
        let mut tripped: Option<(NodeIndex, &'static str, usize, String)> = None;

        for hit in hits {
            if hit.at > guard.expires_at {
                continue;
            }
            if !guard.watched_procs.contains(&(hit.ty, hit.name)) {
                continue;
            }
            let deque = guard.error_hits.entry((hit.ty, hit.name)).or_default();
            while deque
                .front()
                .is_some_and(|&t| hit.at.saturating_duration_since(t) > burst_window)
            {
                deque.pop_front();
            }
            deque.push_back(hit.at);
            if threshold > 0 && deque.len() >= threshold {
                tripped = Some((hit.ty, hit.name, deque.len(), hit.msg));
                break;
            }
        }

        if let Some((trig_ty, trig_name, error_count, error_sample)) = tripped {
            let guard = self.rollback_guard.take().unwrap();
            vm.clear_rollback_watch();
            self.admin
                .rollback_guard_active
                .store(false, Ordering::Relaxed);

            let rolled_back_procs = vm.rollback_procs(guard.snapshots);
            for id in vm.clients.keys().copied().collect::<Vec<_>>() {
                vm.send_verbs(id);
            }
            if let Some(commit) = guard.structural_commit {
                commit.store(
                    if guard.had_hot_vars {
                        sources::COMMIT_APPLIED
                    } else {
                        sources::COMMIT_REJECTED
                    },
                    Ordering::Release,
                );
            }
            self.blocked_rollback = Some(guard.blocked_rollback);
            self.needs_reboot_pending = true;
            self.admin.set_needs_reboot_pending(true);

            let triggering_proc = format_proc_target(vm, trig_ty, trig_name);
            let summary = RollbackSummary {
                timestamp_ms: now_epoch_ms(),
                triggering_proc: triggering_proc.clone(),
                error_count,
                burst_ms: guard.burst_ms,
                threshold: guard.threshold,
                error_sample: error_sample.clone(),
                rolled_back_procs,
                rolled_back_targets: guard.rolled_back_targets,
                changed_files: guard.changed_files,
            };
            eprintln!(
                "[reload] CIRCUIT BREAKER: rolled back {} proc(s) after {} runtime errors in {} within {}ms (sample: {})",
                summary.rolled_back_procs,
                summary.error_count,
                triggering_proc,
                summary.burst_ms,
                error_sample,
            );
            let mut audit = self.admin.audit.write().unwrap();
            audit.rollback_count += 1;
            audit.last_rollback = Some(summary);
            return;
        }

        if now > guard.expires_at {
            let expired = self.rollback_guard.take().unwrap();
            if let Some(commit) = expired.structural_commit {
                commit.store(sources::COMMIT_APPLIED, Ordering::Release);
            }
            vm.clear_rollback_watch();
            self.admin
                .rollback_guard_active
                .store(false, Ordering::Relaxed);
        }
    }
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
        // Layer 3: Evaluate active circuit-breaker rollback guard every tick.
        self.check_rollback_guard(vm);
        let Ok((mut batch, reply)) = self.incoming.try_recv() else {
            return;
        };
        let cfg = self.admin.config.read().unwrap().clone();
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
            if let Some(blocked) = &self.blocked_rollback {
                for (ty, idx, name, value) in &pending_procs {
                    if blocked
                        .procs
                        .get(&(*ty, *idx, (*name).to_owned()))
                        .is_some_and(|bad| sources::proc_value_eq_no_loc(bad, value))
                    {
                        report.needs_reboot.push(format!(
                            "blocked re-apply of rolled-back proc {}",
                            format_proc_target(vm, *ty, name)
                        ));
                    }
                }
                for chain in &pending_chains {
                    if blocked
                        .chains
                        .get(&(chain.ty, chain.name.clone()))
                        .is_some_and(|bad| {
                            bad.len() == chain.values.len()
                                && bad
                                    .iter()
                                    .zip(&chain.values)
                                    .all(|(a, b)| sources::proc_value_eq_no_loc(a, b))
                        })
                    {
                        report.needs_reboot.push(format!(
                            "blocked re-apply of rolled-back proc {}",
                            format_proc_target(vm, chain.ty, &chain.name)
                        ));
                    }
                }
            }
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
                let raw_path = vm.type_path(var.ty);
                let display_owner = raw_path.trim_end_matches('/');
                if !vm.can_install_hot_var(var) {
                    report.needs_reboot.push(format!(
                        "incompatible hot var {display_owner}/var/{}",
                        var.name
                    ));
                    continue;
                }
                // Layer 2: Config-driven structural var gating.
                if cfg.reboot_on_structural_vars {
                    let kind_label = if var.is_new {
                        "new var"
                    } else {
                        "structural var"
                    };
                    report.needs_reboot.push(format!(
                        "{kind_label} {display_owner}/var/{} blocked by reboot_on_structural_vars",
                        var.name
                    ));
                }
                if var.is_new && matches_reboot_type_pattern(raw_path, &cfg.reboot_on_new_vars_in) {
                    report.needs_reboot.push(format!(
                        "new var {display_owner}/var/{} blocked by reboot_on_new_vars_in",
                        var.name
                    ));
                }
            }
        }

        // Phase 2: Atomic apply — only mutate VM when ZERO errors AND ZERO needs_reboot.
        let can_apply = report.errors.is_empty() && report.needs_reboot.is_empty();
        let had_hot_vars = !batch.hot_vars.is_empty();
        let mut new_vars_for_hook = Vec::new();
        let mut new_procs_for_hook = Vec::new();
        let mut rollback_snapshots = Vec::new();
        let mut watched_procs = crate::fast::HashSet::default();
        let mut rolled_back_targets = Vec::new();
        let mut blocked_rollback_candidate = BlockedRollback::default();

        if can_apply {
            let capture_rollback =
                cfg.rollback_window_ms > 0 && cfg.rollback_error_threshold > 0;
            if capture_rollback {
                let mut seen_snap = crate::fast::HashSet::default();
                for (ty, _, name, _) in &pending_procs {
                    let snap = vm.snapshot_proc_for_rollback(*ty, name);
                    if seen_snap.insert((*ty, snap.name)) {
                        watched_procs.insert((*ty, snap.name));
                        rolled_back_targets.push(format_proc_target(vm, *ty, snap.name));
                        rollback_snapshots.push(snap);
                    }
                }
                for chain in &pending_chains {
                    let snap = vm.snapshot_proc_for_rollback(chain.ty, &chain.name);
                    if seen_snap.insert((chain.ty, snap.name)) {
                        watched_procs.insert((chain.ty, snap.name));
                        rolled_back_targets.push(format_proc_target(vm, chain.ty, snap.name));
                        rollback_snapshots.push(snap);
                    }
                }
            }

            if !batch.hot_vars.is_empty() {
                for var in &batch.hot_vars {
                    let owner = vm.type_path(var.ty).trim_end_matches('/');
                    new_vars_for_hook.push(format!("{owner}/var/{}", var.name));
                }
                report.vars_reloaded = vm.install_hot_vars(batch.hot_vars);
            }
            for (ty, idx, name, value) in pending_procs {
                if vm.install_proc(ty, idx, name, value) {
                    if let Some(installed) = vm.active_proc_at(ty, idx, name) {
                        blocked_rollback_candidate
                            .procs
                            .insert((ty, idx, name.to_owned()), installed);
                    }
                    slot_changed_names.insert(name);
                    report.procs_reloaded += 1;
                    report.recompiled_procs.push(format_proc_target(vm, ty, name));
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
                let new_chain_len = chain.values.len();
                let prev_chain_len = vm.active_proc_chain_len(ty, &name_for_report);
                let is_new_proc = prev_chain_len == 0 || new_chain_len > prev_chain_len;
                if let Some(stable_name) = vm.install_proc_chain(chain) {
                    if is_new_proc {
                        let owner = vm.type_path(ty).trim_end_matches('/');
                        new_procs_for_hook.push(format!("{owner}/proc/{name_for_report}"));
                    }
                    let installed_chain: Vec<&'static dm::objtree::ProcValue> = (0..new_chain_len)
                        .filter_map(|idx| vm.active_proc_at(ty, idx, &name_for_report))
                        .collect();
                    if installed_chain.len() == new_chain_len {
                        blocked_rollback_candidate
                            .chains
                            .insert((ty, name_for_report.clone()), installed_chain);
                    }
                    structural_types.insert(ty);
                    structural_names.insert(stable_name);
                    report.procs_reloaded += 1;
                    report
                        .recompiled_procs
                        .push(format_proc_target(vm, ty, &name_for_report));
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

        if !structural_names.is_empty() {
            vm.invalidate_structural_procs(&structural_types, &structural_names);
        }
        if !slot_changed_names.is_empty() {
            vm.invalidate_proc_settings(&slot_changed_names);
        }
        if !structural_names.is_empty() || !slot_changed_names.is_empty() {
            for id in vm.clients.keys().copied().collect::<Vec<_>>() {
                vm.send_verbs(id);
            }
        }

        let committed_cleanly = can_apply && report.needs_reboot.is_empty();
        if committed_cleanly
            && !rollback_snapshots.is_empty()
            && cfg.rollback_window_ms > 0
            && cfg.rollback_error_threshold > 0
        {
            if let Some(prev_guard) = self.rollback_guard.take() {
                if let Some(commit) = prev_guard.structural_commit {
                    commit.store(sources::COMMIT_APPLIED, Ordering::Release);
                }
            }
            if let Some(commit) = &batch.structural_commit {
                commit.store(
                    if had_hot_vars {
                        sources::COMMIT_APPLIED
                    } else {
                        sources::COMMIT_APPLIED_GUARDED
                    },
                    Ordering::Release,
                );
            }
            let now = Instant::now();
            vm.set_rollback_watch(watched_procs.iter().copied());
            self.rollback_guard = Some(RollbackGuard {
                applied_at: now,
                expires_at: now + Duration::from_millis(cfg.rollback_window_ms),
                burst_ms: cfg.rollback_burst_ms,
                threshold: cfg.rollback_error_threshold,
                watched_procs,
                snapshots: rollback_snapshots,
                rolled_back_targets,
                changed_files: report.changed_files.clone(),
                had_hot_vars,
                structural_commit: batch.structural_commit.take(),
                blocked_rollback: blocked_rollback_candidate,
                error_hits: HashMap::new(),
            });
            self.admin
                .rollback_guard_active
                .store(true, Ordering::Relaxed);
            self.blocked_rollback = None;
        } else {
            if let Some(commit) = batch.structural_commit.take() {
                commit.store(
                    if committed_cleanly {
                        sources::COMMIT_APPLIED
                    } else {
                        sources::COMMIT_REJECTED
                    },
                    Ordering::Release,
                );
            }
            if committed_cleanly && batch.full_tree_verified {
                self.blocked_rollback = None;
            }
        }

        // Layer 1: Standard post-hot-reload callback hook.
        if committed_cleanly && (report.procs_reloaded > 0 || report.vars_reloaded > 0) {
            if let Some(proc_spec) = cfg.post_reload_proc.as_deref() {
                let mut reloaded_procs = Vec::with_capacity(report.recompiled_procs.len());
                for target in &report.recompiled_procs {
                    if !reloaded_procs.contains(target) {
                        reloaded_procs.push(target.clone());
                    }
                }
                if let Some(hook_err) = invoke_post_reload_hook(
                    vm,
                    proc_spec,
                    report.structural_reload,
                    &report.changed_files,
                    &new_vars_for_hook,
                    &new_procs_for_hook,
                    &reloaded_procs,
                ) {
                    eprintln!("[reload] post-reload hook {proc_spec} error: {hook_err}");
                    report
                        .warnings
                        .push(format!("post-reload hook {proc_spec}: {hook_err}"));
                    report.post_reload_hook_error = Some(hook_err);
                }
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
            if report.procs_reloaded > 0 || report.vars_reloaded > 0 {
                audit.last_post_reload_hook_error = report.post_reload_hook_error.clone();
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
            HotReloadConfig::default(),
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
    fn reloaded_procs_resolve_relative_paths() {
        let make_src = |body: &str| {
            format!(
                "/world\n    maxx = 2\n    maxy = 2\n    maxz = 1\n/datum/a/proc/who()\n    return \"a\"\n/datum/a/b/who()\n    return \"b\"\n/datum/a/b/proc/pick_path()\n    return {body}\n/proc/val()\n    var/datum/a/b/D = new\n    return \"[D.pick_path()]\"\n"
            )
        };
        let (dir, _dme, mut vm, mut runtime, _sockets) = setup_world(&make_src("1"));
        for (body, expected) in [
            (".b", "/datum/a/b"),
            ("call(src, .who)()", "b"),
            ("call(src, .a/proc/who)()", "a"),
        ] {
            std::fs::write(dir.path().join("game.dm"), make_src(body)).unwrap();
            let report = run_action(&mut runtime, &mut vm, Action::Scan(Some(vec!["game.dm".into()])));
            assert_eq!(report["ok"], true, "{body}: {report}");
            assert_eq!(eval_val(&mut vm), expected, "{body}");
        }
        std::fs::write(dir.path().join("game.dm"), make_src(".nosuch")).unwrap();
        let report = run_action(&mut runtime, &mut vm, Action::Scan(Some(vec!["game.dm".into()])));
        assert_eq!(report["ok"], false, "{report}");
        assert_eq!(eval_val(&mut vm), "a");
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

    #[test]
    fn layer1_post_reload_hook_receives_info_and_initializes_tg_global_list_empty() {
        for vm_enabled in [true, false] {
            let initial = "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
/datum/controller/global_vars
    var/global/list/existing_cache = list()
var/datum/controller/global_vars/GLOB
var/last_hook_summary = \"none\"
/world/New()
    ..()
    GLOB = new /datum/controller/global_vars()
/world/proc/dmrun_on_hot_reload(list/info)
    var/list/files = info[\"changed_files\"]
    var/list/nvars = info[\"new_vars\"]
    var/list/nprocs = info[\"new_procs\"]
    var/list/rprocs = info[\"reloaded_procs\"]
    var/prefix = \"/datum/controller/global_vars/proc/InitGlobal\"
    for(var/p in nprocs)
        if(findtext(p, prefix) == 1)
            var/pname = copytext(p, length(\"/datum/controller/global_vars/proc/\") + 1)
            call(GLOB, pname)()
    last_hook_summary = \"s=[info[\"structural_reload\"]]|f=[jointext(files, \",\")]|v=[jointext(nvars, \",\")]|np=[jointext(nprocs, \",\")]|rp=[jointext(rprocs, \",\")]\"
/proc/get_summary()
    return last_hook_summary
/proc/use_cache()
    return \"initial\"
";
            let (dir, _dme, mut vm, mut runtime, _sockets) = setup_world(initial);
            vm.vm_enabled = vm_enabled;
            assert_eq!(eval_global(&mut vm, "get_summary"), "none");

            // Structural reload adding a TG-style GLOBAL_LIST_EMPTY (null default var + InitGlobal* proc).
            let updated = "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
/datum/controller/global_vars
    var/global/list/existing_cache = list()
/datum/controller/global_vars/var/global/list/i18n_fallback_html_cache
/datum/controller/global_vars/proc/InitGlobali18n_fallback_html_cache()
    i18n_fallback_html_cache = list()
var/datum/controller/global_vars/GLOB
var/last_hook_summary = \"none\"
/world/New()
    ..()
    GLOB = new /datum/controller/global_vars()
/world/proc/dmrun_on_hot_reload(list/info)
    var/list/files = info[\"changed_files\"]
    var/list/nvars = info[\"new_vars\"]
    var/list/nprocs = info[\"new_procs\"]
    var/list/rprocs = info[\"reloaded_procs\"]
    var/prefix = \"/datum/controller/global_vars/proc/InitGlobal\"
    for(var/p in nprocs)
        if(findtext(p, prefix) == 1)
            var/pname = copytext(p, length(\"/datum/controller/global_vars/proc/\") + 1)
            call(GLOB, pname)()
    last_hook_summary = \"s=[info[\"structural_reload\"]]|f=[jointext(files, \",\")]|v=[jointext(nvars, \",\")]|np=[jointext(nprocs, \",\")]|rp=[jointext(rprocs, \",\")]\"
/proc/get_summary()
    return last_hook_summary
/proc/use_cache()
    GLOB.i18n_fallback_html_cache[\"greeting\"] = \"hello\"
    return \"[GLOB.i18n_fallback_html_cache[\"greeting\"]]:[GLOB.i18n_fallback_html_cache.len]\"
";
            std::fs::write(dir.path().join("game.dm"), updated).unwrap();
            let r = run_action(
                &mut runtime,
                &mut vm,
                Action::Scan(Some(vec!["game.dm".into()])),
            );
            assert_eq!(r["ok"], true, "vm={vm_enabled}: {r}");
            assert_eq!(r["structural_reload"], true, "vm={vm_enabled}: {r}");
            assert!(r["needs_reboot"].as_array().unwrap().is_empty(), "{r}");
            assert!(r.get("post_reload_hook_error").is_none(), "{r}");

            let summary = eval_global(&mut vm, "get_summary");
            assert!(summary.contains("s=1|"), "vm={vm_enabled}: {summary}");
            assert!(summary.contains("f=game.dm|"), "vm={vm_enabled}: {summary}");
            assert!(
                summary.contains("/datum/controller/global_vars/var/i18n_fallback_html_cache"),
                "vm={vm_enabled}: {summary}"
            );
            assert!(
                summary.contains(
                    "/datum/controller/global_vars/proc/InitGlobali18n_fallback_html_cache"
                ),
                "vm={vm_enabled}: {summary}"
            );
            assert!(
                summary.contains("/proc/use_cache"),
                "vm={vm_enabled}: {summary}"
            );
            // Because dmrun_on_hot_reload ran InitGlobali18n_fallback_html_cache(),
            // indexing the newly added list works immediately with zero null errors!
            assert_eq!(eval_global(&mut vm, "use_cache"), "hello:1");
        }

        // Also test global `/proc/...` hook path AND error isolation inside hook.
        let hook_err_src = "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
var/global_hook_ran = 0
/proc/custom_global_hook(list/info)
    global_hook_ran += 1
    var/list/bad = null
    return bad[\"boom\"]
/proc/val()
    return \"v1\"
/proc/hook_runs()
    return \"[global_hook_ran]\"
";
        let (dir, _dme, mut vm, mut runtime, _sockets) = setup_world(hook_err_src);
        runtime
            .admin
            .configure(HotReloadConfigPatch {
                post_reload_proc: Some(Some("/proc/custom_global_hook".into())),
                ..Default::default()
            })
            .unwrap();
        std::fs::write(
            dir.path().join("game.dm"),
            hook_err_src.replace("\"v1\"", "\"v2\""),
        )
        .unwrap();
        let r = run_action(
            &mut runtime,
            &mut vm,
            Action::Scan(Some(vec!["game.dm".into()])),
        );
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(eval_val(&mut vm), "v2");
        assert_eq!(eval_global(&mut vm, "hook_runs"), "1");
        assert!(
            r["post_reload_hook_error"]
                .as_str()
                .is_some_and(|s| !s.is_empty()),
            "expected hook error recorded in report: {r}"
        );
        let status = runtime.admin.hot_reload_status();
        assert!(
            status["last_post_reload_hook_error"]
                .as_str()
                .is_some_and(|s| !s.is_empty()),
            "expected hook error recorded in status: {status}"
        );

        // Disabling via empty string skips the hook cleanly.
        runtime
            .admin
            .configure(HotReloadConfigPatch {
                post_reload_proc: Some(Some("".into())),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(runtime.admin.hot_reload_status()["post_reload_proc"], Value::Null);
        std::fs::write(
            dir.path().join("game.dm"),
            hook_err_src.replace("\"v1\"", "\"v3\""),
        )
        .unwrap();
        let r2 = run_action(
            &mut runtime,
            &mut vm,
            Action::Scan(Some(vec!["game.dm".into()])),
        );
        assert_eq!(r2["ok"], true, "{r2}");
        assert_eq!(eval_val(&mut vm), "v3");
        assert_eq!(eval_global(&mut vm, "hook_runs"), "1");
        assert!(r2.get("post_reload_hook_error").is_none(), "{r2}");
    }

    #[test]
    fn layer2_config_gating_reboot_on_new_vars_in_and_reboot_on_structural_vars() {
        let base_src = |ver: &str, extra: &str| {
            format!(
                "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
/datum/controller/global_vars
    var/global/base_val = 1
/datum/controller/global_vars/sub
/datum/controller/global_vars_other
/datum/safe_box
    var/x = 1
/proc/val()
    return \"{ver}\"
{extra}
"
            )
        };
        let (dir, _dme, mut vm, mut runtime, _sockets) = setup_world(&base_src("v1", ""));
        runtime
            .admin
            .configure(HotReloadConfigPatch {
                reboot_on_new_vars_in: Some(vec!["/datum/controller/global_vars".into()]),
                ..Default::default()
            })
            .unwrap();

        // 1. Adding a new var on `/datum/controller/global_vars` blocks the ENTIRE batch atomically.
        std::fs::write(
            dir.path().join("game.dm"),
            base_src(
                "v2_blocked",
                "/datum/controller/global_vars/var/global/list/new_cache",
            ),
        )
        .unwrap();
        let r1 = run_action(
            &mut runtime,
            &mut vm,
            Action::Scan(Some(vec!["game.dm".into()])),
        );
        assert_eq!(r1["ok"], true, "{r1}");
        assert_eq!(r1["procs_reloaded"], 0, "{r1}");
        assert_eq!(r1["vars_reloaded"], 0, "{r1}");
        assert!(
            r1["needs_reboot"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s.as_str().is_some_and(|m| m.contains("reboot_on_new_vars_in") && m.contains("new_cache"))),
            "expected reboot_on_new_vars_in reason: {r1}"
        );
        assert!(runtime.needs_reboot_pending());
        assert_eq!(eval_val(&mut vm), "v1");

        // 2. Adding a new var on a SUBTYPE `/datum/controller/global_vars/sub` is ALSO blocked.
        std::fs::write(
            dir.path().join("game.dm"),
            base_src(
                "v2_sub_blocked",
                "/datum/controller/global_vars/sub/var/sub_only = 5",
            ),
        )
        .unwrap();
        let r2 = run_action(
            &mut runtime,
            &mut vm,
            Action::Scan(Some(vec!["game.dm".into()])),
        );
        assert_eq!(r2["procs_reloaded"], 0, "{r2}");
        assert_eq!(r2["vars_reloaded"], 0, "{r2}");
        assert!(
            r2["needs_reboot"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s.as_str().is_some_and(|m| m.contains("reboot_on_new_vars_in") && m.contains("sub_only"))),
            "expected subtype match blocked: {r2}"
        );
        assert_eq!(eval_val(&mut vm), "v1");

        // 3. Adding a new var on sibling prefix `/datum/controller/global_vars_other` or `/datum/safe_box` IS allowed!
        std::fs::write(
            dir.path().join("game.dm"),
            base_src(
                "v2_allowed",
                "/datum/controller/global_vars_other/var/sib = 7\n/datum/safe_box/var/y = 2",
            ),
        )
        .unwrap();
        let r3 = run_action(
            &mut runtime,
            &mut vm,
            Action::Scan(Some(vec!["game.dm".into()])),
        );
        assert_eq!(r3["ok"], true, "{r3}");
        assert!(r3["needs_reboot"].as_array().unwrap().is_empty(), "{r3}");
        assert_eq!(r3["vars_reloaded"], 2, "{r3}");
        assert_eq!(eval_val(&mut vm), "v2_allowed");
        assert!(!runtime.needs_reboot_pending());

        // 4. Enabling `reboot_on_structural_vars` blocks ANY new var regardless of type.
        runtime
            .admin
            .configure(HotReloadConfigPatch {
                reboot_on_new_vars_in: Some(vec![]),
                reboot_on_structural_vars: Some(true),
                ..Default::default()
            })
            .unwrap();
        std::fs::write(
            dir.path().join("game.dm"),
            base_src(
                "v3_blocked_all",
                "/datum/controller/global_vars_other/var/sib = 7\n/datum/safe_box/var/y = 2\n/datum/safe_box/var/z = 3",
            ),
        )
        .unwrap();
        let r4 = run_action(
            &mut runtime,
            &mut vm,
            Action::Scan(Some(vec!["game.dm".into()])),
        );
        assert_eq!(r4["procs_reloaded"], 0, "{r4}");
        assert_eq!(r4["vars_reloaded"], 0, "{r4}");
        assert!(
            r4["needs_reboot"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s.as_str().is_some_and(|m| m.contains("reboot_on_structural_vars"))),
            "expected reboot_on_structural_vars reason: {r4}"
        );
        assert!(runtime.needs_reboot_pending());
        assert_eq!(eval_val(&mut vm), "v2_allowed");
    }

    #[test]
    fn layer2_config_cli_env_and_http_admin_patch_roundtrip() {
        // 1. Defaults.
        let def = HotReloadConfig::from_args_and_env(&[], |_| None).unwrap();
        assert_eq!(def.reboot_on_new_vars_in, Vec::<String>::new());
        assert!(!def.reboot_on_structural_vars);
        assert_eq!(def.post_reload_proc.as_deref(), Some("dmrun_on_hot_reload"));
        assert_eq!(def.rollback_window_ms, 30_000);
        assert_eq!(def.rollback_error_threshold, 50);
        assert_eq!(def.rollback_burst_ms, 3_000);

        // 2. Env vars.
        let env_map: HashMap<&str, &str> = [
            ("DMRUN_HOT_RELOAD_REBOOT_TYPES", "/datum/controller/global_vars, /datum/subsystem/"),
            ("DMRUN_HOT_RELOAD_REBOOT_ON_NEW_VARS", "true"),
            ("DMRUN_HOT_RELOAD_POST_PROC", "/proc/my_hook"),
            ("DMRUN_HOT_RELOAD_ROLLBACK_WINDOW_MS", "45000"),
            ("DMRUN_HOT_RELOAD_ROLLBACK_THRESHOLD", "25"),
            ("DMRUN_HOT_RELOAD_ROLLBACK_BURST_MS", "5000"),
        ]
        .into_iter()
        .collect();
        let from_env =
            HotReloadConfig::from_args_and_env(&[], |k| env_map.get(k).map(|s| (*s).to_owned()))
                .unwrap();
        assert_eq!(
            from_env.reboot_on_new_vars_in,
            vec!["/datum/controller/global_vars", "/datum/subsystem"]
        );
        assert!(from_env.reboot_on_structural_vars);
        assert_eq!(from_env.post_reload_proc.as_deref(), Some("/proc/my_hook"));
        assert_eq!(from_env.rollback_window_ms, 45_000);
        assert_eq!(from_env.rollback_error_threshold, 25);
        assert_eq!(from_env.rollback_burst_ms, 5_000);

        // 3. CLI overrides env (including empty `--hot-reload-post-proc ""` disabling hook).
        let cli_args: Vec<String> = vec![
            "--hot-reload",
            "--hot-reload-interval",
            "500",
            "--hot-reload-reboot-types",
            "/datum/a,/datum/b",
            "--no-hot-reload-reboot-on-new-vars",
            "--hot-reload-post-proc",
            "",
            "--hot-reload-rollback-window-ms",
            "0",
            "--hot-reload-rollback-threshold",
            "10",
            "--hot-reload-rollback-burst-ms",
            "1500",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let from_cli = HotReloadConfig::from_args_and_env(&cli_args, |k| {
            env_map.get(k).map(|s| (*s).to_owned())
        })
        .unwrap();
        assert!(from_cli.watch);
        assert_eq!(from_cli.interval_ms, 500);
        assert_eq!(from_cli.reboot_on_new_vars_in, vec!["/datum/a", "/datum/b"]);
        assert!(!from_cli.reboot_on_structural_vars);
        assert_eq!(from_cli.post_reload_proc, None);
        assert_eq!(from_cli.rollback_window_ms, 0);
        assert_eq!(from_cli.rollback_error_threshold, 10);
        assert_eq!(from_cli.rollback_burst_ms, 1500);

        // 4. HTTP POST /admin/hot-reload/config patch roundtrip.
        let src = "/world\n    maxx = 2\n    maxy = 2\n    maxz = 1\n/proc/val()\n    return \"v1\"\n";
        let (_dir, _dme, _vm, runtime, _sockets) = setup_world(src);
        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let admin = runtime.admin.clone();
        let http = std::thread::spawn(move || {
            for req in listener.incoming_requests().take(2) {
                crate::net::admin_serve_for_test(req, Some(admin.clone()));
            }
        });
        let bearer = crate::settings::env_var("DMRUN_ADMIN_TOKEN")
            .ok()
            .filter(|s| !s.is_empty())
            .map(|t| format!("Bearer {t}"));
        let mut req = ureq::post(&format!("http://{addr}/admin/hot-reload/config"));
        if let Some(auth) = bearer.as_deref() {
            req = req.set("Authorization", auth);
        }
        let body = req
            .send_string(
                r#"{
                    "reboot_on_new_vars_in": ["/datum/controller/global_vars"],
                    "reboot_on_structural_vars": true,
                    "post_reload_proc": "custom_hook",
                    "rollback_window_ms": 15000,
                    "rollback_error_threshold": 12,
                    "rollback_burst_ms": 2000
                }"#,
            )
            .unwrap()
            .into_string()
            .unwrap();
        let patched: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            patched["reboot_on_new_vars_in"],
            json!(["/datum/controller/global_vars"])
        );
        assert_eq!(patched["reboot_on_structural_vars"], true);
        assert_eq!(patched["post_reload_proc"], "custom_hook");
        assert_eq!(patched["rollback_window_ms"], 15_000);
        assert_eq!(patched["rollback_error_threshold"], 12);
        assert_eq!(patched["rollback_burst_ms"], 2_000);

        // Partial patch omitting `post_reload_proc` preserves it; setting null clears it.
        let mut req2 = ureq::post(&format!("http://{addr}/admin/hot-reload/config"));
        if let Some(auth) = bearer.as_deref() {
            req2 = req2.set("Authorization", auth);
        }
        let body2 = req2
            .send_string(r#"{"post_reload_proc": null}"#)
            .unwrap()
            .into_string()
            .unwrap();
        let patched2: Value = serde_json::from_str(&body2).unwrap();
        assert_eq!(patched2["post_reload_proc"], Value::Null);
        assert_eq!(patched2["rollback_error_threshold"], 12);
        http.join().unwrap();
    }

    #[test]
    fn layer3_circuit_breaker_rolls_back_broken_proc_and_blocks_reapply_until_edited() {
        for vm_enabled in [true, false] {
            let make_src = |ver: &str, body: &str| {
                format!(
                    "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
var/list/good_cache = list(\"k\" = \"ok-v1\")
/proc/val()
    return \"{ver}\"
/proc/read_cache(key)
{body}
"
                )
            };
            let good_body = "    return good_cache[key]";
            let broken_body = "    var/list/uninit = null\n    return uninit[key]";
            let (dir, _dme, mut vm, mut runtime, _sockets) =
                setup_world(&make_src("v1", good_body));
            vm.vm_enabled = vm_enabled;
            runtime
                .admin
                .configure(HotReloadConfigPatch {
                    rollback_window_ms: Some(30_000),
                    rollback_error_threshold: Some(10),
                    rollback_burst_ms: Some(3_000),
                    ..Default::default()
                })
                .unwrap();

            assert_eq!(eval_val(&mut vm), "v1");
            assert_eq!(
                eval_global_args(&mut vm, "read_cache", vec![crate::value::Value::str("k")]),
                "ok-v1"
            );
            // Establish initial file-stamp baseline (matching `--watch` startup).
            let _ = run_action(&mut runtime, &mut vm, Action::Scan(None));

            // 1. Hot-reload broken `read_cache` alongside edited `val`.
            std::fs::write(
                dir.path().join("game.dm"),
                make_src("v2_broken", broken_body),
            )
            .unwrap();
            let r1 = run_action(
                &mut runtime,
                &mut vm,
                Action::Scan(Some(vec!["game.dm".into()])),
            );
            assert_eq!(r1["ok"], true, "vm={vm_enabled}: {r1}");
            assert_eq!(r1["procs_reloaded"], 2, "vm={vm_enabled}: {r1}");
            assert_eq!(eval_val(&mut vm), "v2_broken");
            assert_eq!(
                runtime.admin.hot_reload_status()["rollback_guard_active"],
                true
            );

            let conns = crate::fast::HashMap::default();
            let call_read_cache = |vm: &mut Vm| {
                let mut frame = crate::interp::Frame::new(
                    crate::value::Value::Null,
                    crate::value::Value::Null,
                );
                let _ = vm.call_global_pub(
                    &mut frame,
                    "read_cache",
                    vec![(None, crate::value::Value::str("k"))],
                );
            };

            // 2. 9 runtime errors (< threshold 10) must NOT trip the circuit breaker yet.
            for _ in 0..9 {
                call_read_cache(&mut vm);
            }
            runtime.tick(&mut vm, &conns);
            assert_eq!(eval_val(&mut vm), "v2_broken");
            assert_eq!(runtime.admin.hot_reload_status()["rollback_count"], 0);

            // 3. 10th runtime error within burst window trips CIRCUIT BREAKER ROLLBACK!
            call_read_cache(&mut vm);
            runtime.tick(&mut vm, &conns);

            // BOTH `read_cache` AND sibling `val` are atomically restored to v1!
            assert_eq!(eval_val(&mut vm), "v1", "vm={vm_enabled}: expected val rolled back");
            assert_eq!(
                eval_global_args(&mut vm, "read_cache", vec![crate::value::Value::str("k")]),
                "ok-v1",
                "vm={vm_enabled}: expected read_cache rolled back"
            );
            assert!(runtime.needs_reboot_pending());

            let status = runtime.admin.hot_reload_status();
            assert_eq!(status["rollback_guard_active"], false);
            assert_eq!(status["rollback_count"], 1);
            assert_eq!(status["needs_reboot_pending"], true);
            let last_rb = &status["last_rollback"];
            assert!(last_rb["timestamp_ms"].as_u64().unwrap() > 0, "{last_rb}");
            assert_eq!(last_rb["triggering_proc"], "/proc/read_cache", "{last_rb}");
            assert_eq!(last_rb["error_count"], 10, "{last_rb}");
            assert_eq!(last_rb["rolled_back_procs"], 2, "{last_rb}");
            assert!(
                !last_rb["error_sample"].as_str().unwrap_or("").is_empty(),
                "{last_rb}"
            );

            // 4. Subsequent scans (automatic watcher poll, manual full scan, AND explicit scan)
            //    WITHOUT modifying the broken file must NOT loop-reapply it!
            let reload_count_after_rb = status["reload_count"].as_u64().unwrap();
            runtime
                .admin
                .configure(HotReloadConfigPatch {
                    watch: Some(true),
                    interval_ms: Some(250),
                    ..Default::default()
                })
                .unwrap();
            let poll_until = Instant::now() + Duration::from_millis(320);
            while Instant::now() < poll_until {
                runtime.tick(&mut vm, &conns);
                std::thread::sleep(Duration::from_millis(15));
            }
            runtime
                .admin
                .configure(HotReloadConfigPatch {
                    watch: Some(false),
                    ..Default::default()
                })
                .unwrap();
            assert_eq!(eval_val(&mut vm), "v1", "vm={vm_enabled}: automatic watcher must not reapply rolled-back file");
            assert_eq!(
                runtime.admin.hot_reload_status()["reload_count"].as_u64().unwrap(),
                reload_count_after_rb
            );
            assert_eq!(runtime.admin.hot_reload_status()["rollback_count"], 1);

            let rescan_full = run_action(&mut runtime, &mut vm, Action::Scan(None));
            assert_eq!(rescan_full["procs_reloaded"], 0, "vm={vm_enabled}: {rescan_full}");
            assert_eq!(eval_val(&mut vm), "v1");

            let rescan_explicit = run_action(
                &mut runtime,
                &mut vm,
                Action::Scan(Some(vec!["game.dm".into()])),
            );
            assert_eq!(
                rescan_explicit["procs_reloaded"], 0,
                "vm={vm_enabled}: {rescan_explicit}"
            );
            assert_eq!(eval_val(&mut vm), "v1");

            // 5. Fixing `game.dm` to working `v3` reloads cleanly and clears `needs_reboot_pending`!
            let v3_body = "    return \"fixed-[good_cache[key]]\"";
            std::fs::write(dir.path().join("game.dm"), make_src("v3", v3_body)).unwrap();
            let fixed = run_action(&mut runtime, &mut vm, Action::Scan(None));
            assert_eq!(fixed["ok"], true, "vm={vm_enabled}: {fixed}");
            assert!(
                fixed["needs_reboot"].as_array().unwrap().is_empty(),
                "vm={vm_enabled}: {fixed}"
            );
            assert_eq!(eval_val(&mut vm), "v3");
            assert_eq!(
                eval_global_args(&mut vm, "read_cache", vec![crate::value::Value::str("k")]),
                "fixed-ok-v1"
            );
            assert!(!runtime.needs_reboot_pending());

            // 6. Rollback guard expires cleanly once `rollback_window_ms` elapses.
            runtime
                .admin
                .configure(HotReloadConfigPatch {
                    rollback_window_ms: Some(40),
                    rollback_error_threshold: Some(3),
                    ..Default::default()
                })
                .unwrap();
            std::fs::write(
                dir.path().join("game.dm"),
                make_src("v4_late_errors", broken_body),
            )
            .unwrap();
            let r4 = run_action(
                &mut runtime,
                &mut vm,
                Action::Scan(Some(vec!["game.dm".into()])),
            );
            assert_eq!(r4["ok"], true, "vm={vm_enabled}: {r4}");
            assert_eq!(
                runtime.admin.hot_reload_status()["rollback_guard_active"],
                true
            );
            std::thread::sleep(Duration::from_millis(60));
            runtime.tick(&mut vm, &conns);
            assert_eq!(
                runtime.admin.hot_reload_status()["rollback_guard_active"],
                false
            );
            for _ in 0..5 {
                call_read_cache(&mut vm);
            }
            runtime.tick(&mut vm, &conns);
            assert_eq!(eval_val(&mut vm), "v4_late_errors");
            assert_eq!(runtime.admin.hot_reload_status()["rollback_count"], 1);
        }
    }

    #[test]
    fn layer3_circuit_breaker_rolls_back_structural_override_with_world_error_and_callstack() {
        let initial = "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
var/world_errors_seen = 0
/world/Error(exception/E)
    world_errors_seen += 1
/datum/animal
/datum/animal/proc/speak()
    return \"base\"
/datum/animal/dog
var/datum/animal/dog/pet
/world/New()
    ..()
    pet = new /datum/animal/dog()
/proc/unmodified_helper(list/L)
    return L[\"key\"]
/proc/dispatch_pet()
    return pet.speak()
/proc/call_via_helper()
    return unmodified_helper(list(\"key\" = \"good\"))
";
        let (dir, _dme, mut vm, mut runtime, _sockets) = setup_world(initial);
        vm.vm_enabled = true;
        runtime
            .admin
            .configure(HotReloadConfigPatch {
                rollback_window_ms: Some(30_000),
                rollback_error_threshold: Some(5),
                rollback_burst_ms: Some(3_000),
                ..Default::default()
            })
            .unwrap();
        // Warm CallIC on dispatch_pet before reload.
        assert_eq!(eval_global(&mut vm, "dispatch_pet"), "base");
        assert_eq!(eval_global(&mut vm, "call_via_helper"), "good");

        // 1. Structural reload adds a brand-new subtype override `/datum/animal/dog/speak()`
        //    that throws runtime errors (even though `/world/Error()` intercepts them!).
        let with_broken_override = format!(
            "{initial}\n/datum/animal/dog/speak()\n    var/list/bad = null\n    return bad[\"x\"]\n"
        );
        std::fs::write(dir.path().join("game.dm"), with_broken_override).unwrap();
        let r1 = run_action(
            &mut runtime,
            &mut vm,
            Action::Scan(Some(vec!["game.dm".into()])),
        );
        assert_eq!(r1["ok"], true, "{r1}");
        assert_eq!(r1["structural_reload"], true, "{r1}");
        assert_eq!(eval_global(&mut vm, "dispatch_pet"), "");
        for _ in 0..4 {
            let _ = eval_global(&mut vm, "dispatch_pet");
        }
        let conns = crate::fast::HashMap::default();
        runtime.tick(&mut vm, &conns);

        // New override must be removed and CallIC/method_layout invalidated back to `/datum/animal/proc/speak()`!
        assert_eq!(eval_global(&mut vm, "dispatch_pet"), "base");
        let st1 = runtime.admin.hot_reload_status();
        assert_eq!(st1["rollback_count"], 1);
        assert_eq!(
            st1["last_rollback"]["triggering_proc"],
            "/datum/animal/dog/speak"
        );

        // 2. Indirect error in unmodified helper attributed via call stack to reloaded `call_via_helper`.
        let with_broken_caller = initial.replace(
            "return unmodified_helper(list(\"key\" = \"good\"))",
            "return unmodified_helper(null)",
        );
        std::fs::write(dir.path().join("game.dm"), with_broken_caller).unwrap();
        let r2 = run_action(&mut runtime, &mut vm, Action::Scan(None));
        assert_eq!(r2["ok"], true, "{r2}");
        assert!(r2["needs_reboot"].as_array().unwrap().is_empty(), "{r2}");
        for _ in 0..5 {
            let _ = eval_global(&mut vm, "call_via_helper");
        }
        runtime.tick(&mut vm, &conns);
        assert_eq!(eval_global(&mut vm, "call_via_helper"), "good");
        let st2 = runtime.admin.hot_reload_status();
        assert_eq!(st2["rollback_count"], 2);
        assert_eq!(
            st2["last_rollback"]["triggering_proc"],
            "/proc/call_via_helper"
        );

        // 3. Disabling rollback (`rollback_window_ms = 0`) leaves rollback_guard_active = false.
        runtime
            .admin
            .configure(HotReloadConfigPatch {
                rollback_window_ms: Some(0),
                ..Default::default()
            })
            .unwrap();
        let clean_edit = initial.replace("return \"base\"", "return \"base-v2\"");
        std::fs::write(dir.path().join("game.dm"), clean_edit).unwrap();
        let r3 = run_action(&mut runtime, &mut vm, Action::Scan(None));
        assert_eq!(r3["ok"], true, "{r3}");
        assert_eq!(eval_global(&mut vm, "dispatch_pet"), "base-v2");
        assert_eq!(
            runtime.admin.hot_reload_status()["rollback_guard_active"],
            false
        );
    }
}
