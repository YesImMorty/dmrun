//! Live DMRun process supervisor, 2000-line ring buffer + SSE log broadcaster,
//! prewarm runner, round-end deploy coordinator, and live telemetry poller.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context};
use serde::Serialize;

use crate::now_ms;

use super::store::{InstanceConfig, InstanceRecord, LiveTelemetry, Store};
use super::{lock_checkout, WorkspaceLock};
use dmrun_core::deployment::{
    join_world, DRAINED, PROTOCOL, REBOOT_CHANNEL, REBOOT_PROTOCOL, REBOOT_REQUESTED,
    WORLD_LEASE, WORLD_TICKET,
};

mod build;
mod release;
#[cfg(target_os = "linux")]
mod prewarm;
use release::{Binary, Plan};

const MAX_LOG_LINES: usize = 2_000;
const STOP_GRACE_MS: u64 = 12_000;
const ENGINE_PREWARM_GATE_TIMEOUT: Duration = Duration::from_secs(300);

/// Identity of an engine executable passed across the Supervisor <-> PlatformUpdater boundary.
#[derive(Clone, Debug)]
pub struct EngineBinaryInfo {
    pub path: PathBuf,
    pub sha256: String,
}

/// Outcome returned when a cold-start rollback to Last-Known-Good succeeds.
#[derive(Clone, Debug)]
pub struct EngineRollbackOutcome {
    pub binary_path: PathBuf,
    pub release_dir: PathBuf,
    pub message: String,
}

/// Callback hook wired by `PlatformUpdater` into `Supervisor` to record Last-Known-Good (LKG)
/// engine binaries once a managed instance reaches `ready: true`, and to automatically roll back
/// to LKG when a cold-started instance hits crash-limit on a broken binary.
pub trait EngineLkgHook: Send + Sync {
    /// Record that `instance_id` reached `ready: true` while running `binary`.
    fn record_healthy_engine(&self, instance_id: &str, binary: &EngineBinaryInfo);

    /// True if `sha256` matches the persisted `last_known_good_engine` binary digest.
    fn is_known_good_binary_sha256(&self, sha256: &str) -> bool;

    /// Attempt automatic rollback from `broken` to `last_known_good_engine`.
    /// The caller already holds `deployment_lock(instance_id)` and supplies `prewarm_candidate`
    /// to validate the LKG binary without re-acquiring `deployment_lock`.
    fn try_cold_start_rollback(
        &self,
        instance_id: &str,
        broken: &EngineBinaryInfo,
        prewarm_candidate: &dyn Fn(&Path) -> anyhow::Result<()>,
    ) -> anyhow::Result<Option<EngineRollbackOutcome>>;
}

/// One log line stored in an instance's ring buffer and broadcast over SSE.
#[derive(Clone, Debug, Serialize)]
pub struct LogLine {
    pub seq: u64,
    pub ts_ms: u64,
    pub stream: String,
    pub text: String,
}

/// Result of compiling the parser cache without starting a world.
#[derive(Clone, Debug, Serialize)]
pub struct PrewarmResult {
    pub ok: bool,
    pub exit_code: i32,
    pub elapsed_ms: u64,
    pub message: String,
}

/// Result of preparing a cooperative deployment on a running instance.
#[derive(Clone, Debug, Serialize)]
pub struct ArmUpgradeResult {
    pub ok: bool,
    pub armed_on_server: bool,
    pub pending_deploy: bool,
    pub message: String,
}

struct LogHubInner {
    next_seq: u64,
    lines: VecDeque<LogLine>,
    subscribers: Vec<mpsc::Sender<LogLine>>,
}

/// Thread-safe bounded log ring buffer with fan-out to live SSE subscribers.
pub struct LogHub {
    inner: Mutex<LogHubInner>,
}

impl Default for LogHub {
    fn default() -> Self {
        Self::new()
    }
}

impl LogHub {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(LogHubInner {
                next_seq: 1,
                lines: VecDeque::with_capacity(MAX_LOG_LINES),
                subscribers: Vec::new(),
            }),
        }
    }

    pub fn push(&self, stream: &str, text: String) -> LogLine {
        let mut inner = self.inner.lock().unwrap();
        let line = LogLine {
            seq: inner.next_seq,
            ts_ms: now_ms(),
            stream: stream.to_string(),
            text,
        };
        inner.next_seq += 1;
        if inner.lines.len() >= MAX_LOG_LINES {
            inner.lines.pop_front();
        }
        inner.lines.push_back(line.clone());
        inner
            .subscribers
            .retain(|tx| tx.send(line.clone()).is_ok());
        line
    }

    pub fn snapshot(&self, tail: usize, since_seq: u64) -> Vec<LogLine> {
        let inner = self.inner.lock().unwrap();
        let filtered: Vec<LogLine> = inner
            .lines
            .iter()
            .filter(|l| l.seq > since_seq)
            .cloned()
            .collect();
        if tail > 0 && filtered.len() > tail {
            filtered[filtered.len() - tail..].to_vec()
        } else {
            filtered
        }
    }

    /// Atomically take a backlog snapshot and subscribe to all subsequent lines.
    pub fn subscribe(&self, tail: usize, since_seq: u64) -> (Vec<LogLine>, mpsc::Receiver<LogLine>) {
        let mut inner = self.inner.lock().unwrap();
        let filtered: Vec<LogLine> = inner
            .lines
            .iter()
            .filter(|l| l.seq > since_seq)
            .cloned()
            .collect();
        let backlog = if tail > 0 && filtered.len() > tail {
            filtered[filtered.len() - tail..].to_vec()
        } else {
            filtered
        };
        let (tx, rx) = mpsc::channel();
        inner.subscribers.push(tx);
        (backlog, rx)
    }
}

struct ManagedChild {
    #[cfg(windows)]
    job: Mutex<Option<crate::job::Job>>,
    generation: u64,
    pid: u32,
    stop_requested: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    binary: Binary,
    // The monitor may outlive an explicit stop. Detach its copy only
    // after the supervised process has exited, or transfer it directly
    // through activation and rollback.
    workspace: Mutex<Option<Arc<WorkspaceLock>>>,
    plan: Mutex<Option<Plan>>,
    accepted: AtomicBool,
    /// True once this process generation has confirmed `ready: true` at least once.
    ever_ready: AtomicBool,
    /// Ensures `EngineLkgHook::record_healthy_engine` is invoked at most once per generation.
    lkg_recorded: AtomicBool,
}

// Never treat the Windows handoff as a crash, a successful drain, or
// permission to relaunch a held/uncertain candidate with admission open.
fn can_resume_reboot(code: Option<i32>, supervised: bool, stopped: bool, accepted: bool) -> bool {
    supervised && code == Some(REBOOT_REQUESTED) && !stopped && accepted
}

/// Manages live child processes, log buffers, telemetry polling, and lifecycle actions.
pub struct Supervisor {
    store: Arc<Store>,
    dmrun_bin: RwLock<Option<PathBuf>>,
    processes: Mutex<HashMap<String, Arc<ManagedChild>>>,
    deployments: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    logs: Mutex<HashMap<String, Arc<LogHub>>>,
    crashes: Mutex<HashMap<String, VecDeque<Instant>>>,
    lkg_hook: RwLock<Option<Arc<dyn EngineLkgHook>>>,
    verified_engine_sha256s: RwLock<HashSet<String>>,
    boot_rollback_attempted: Mutex<HashMap<String, HashSet<String>>>,
    next_gen: AtomicU64,
    shutdown: Arc<AtomicBool>,
}

impl Supervisor {
    pub fn new(
        store: Arc<Store>,
        dmrun_bin: Option<PathBuf>,
        shutdown: Arc<AtomicBool>,
    ) -> Self {
        Self {
            store,
            dmrun_bin: RwLock::new(dmrun_bin),
            processes: Mutex::new(HashMap::new()),
            deployments: Mutex::new(HashMap::new()),
            logs: Mutex::new(HashMap::new()),
            crashes: Mutex::default(),
            lkg_hook: RwLock::new(None),
            verified_engine_sha256s: RwLock::new(HashSet::new()),
            boot_rollback_attempted: Mutex::new(HashMap::new()),
            next_gen: AtomicU64::new(1),
            shutdown,
        }
    }

    pub fn set_lkg_hook(&self, hook: Arc<dyn EngineLkgHook>) {
        *self.lkg_hook.write().unwrap() = Some(hook);
    }

    pub(crate) fn pin_binary_sha256(path: &Path) -> anyhow::Result<String> {
        Ok(Binary::pin(path)?.sha256)
    }

    pub(crate) fn record_verified_engine_binary(&self, sha256: &str) {
        let lower = sha256.trim().to_ascii_lowercase();
        if !lower.is_empty() {
            self.verified_engine_sha256s.write().unwrap().insert(lower);
        }
    }

    pub(crate) fn is_engine_binary_verified_globally(&self, sha256: &str) -> bool {
        let lower = sha256.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return false;
        }
        if self.verified_engine_sha256s.read().unwrap().contains(&lower) {
            return true;
        }
        self.lkg_hook
            .read()
            .unwrap()
            .as_ref()
            .is_some_and(|hook| hook.is_known_good_binary_sha256(&lower))
    }

    pub(crate) fn is_engine_binary_verified_for_instance(
        &self,
        rec: &InstanceRecord,
        sha256: &str,
    ) -> bool {
        if self.is_engine_binary_verified_globally(sha256) {
            return true;
        }
        let d = &rec.runtime.deployment;
        if d.active_sha256
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case(sha256))
        {
            return true;
        }
        if d.candidate_sha256
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case(sha256))
            && d.blocked.as_deref() != Some("prewarm_failed")
        {
            return true;
        }
        false
    }

    pub(super) fn notify_engine_healthy(&self, instance_id: &str, binary: &Binary) {
        self.record_verified_engine_binary(&binary.sha256);
        if let Some(hook) = self.lkg_hook.read().unwrap().clone() {
            hook.record_healthy_engine(
                instance_id,
                &EngineBinaryInfo {
                    path: binary.path.clone(),
                    sha256: binary.sha256.clone(),
                },
            );
        }
    }

    fn reset_crashes(&self, id: &str) {
        self.crashes.lock().unwrap().remove(id);
    }

    fn claim_boot_rollback_once(&self, id: &str, broken_sha256: &str) -> bool {
        let mut map = self.boot_rollback_attempted.lock().unwrap();
        let set = map.entry(id.to_owned()).or_default();
        set.insert(broken_sha256.to_ascii_lowercase())
    }

    fn try_cold_start_lkg_rollback(
        &self,
        id: &str,
        broken: &Binary,
        workspace: &WorkspaceLock,
        hub: &LogHub,
    ) -> Option<Binary> {
        let hook = self.lkg_hook.read().unwrap().clone()?;
        if !self.claim_boot_rollback_once(id, &broken.sha256) {
            return None;
        }
        let broken_info = EngineBinaryInfo {
            path: broken.path.clone(),
            sha256: broken.sha256.clone(),
        };
        let prewarm_check = |candidate_bin: &Path| -> anyhow::Result<()> {
            self.validate_engine_binary_for_instance_locked(
                id,
                candidate_bin,
                "last_known_good",
                Some(workspace),
            )
        };
        match hook.try_cold_start_rollback(id, &broken_info, &prewarm_check) {
            Ok(Some(outcome)) => match Binary::pin(&outcome.binary_path) {
                Ok(lkg_binary) => {
                    self.reset_crashes(id);
                    let _ = self.store.mutate_record(id, true, |r| {
                        r.runtime.deployment.rollback_count =
                            r.runtime.deployment.rollback_count.saturating_add(1);
                        r.runtime
                            .deployment
                            .transition("rolled_back", Some("engine_boot_rollback"));
                    });
                    let msg = format!(
                        "[studio][rollback] instance '{id}' rolled back to last_known_good_engine ({}) after cold-start crash limit: {}",
                        outcome.release_dir.display(),
                        outcome.message
                    );
                    eprintln!("{msg}");
                    hub.push("studio", msg);
                    Some(lkg_binary)
                }
                Err(err) => {
                    let msg = format!(
                        "[studio][rollback] failed to pin last_known_good_engine binary {} for '{id}': {err:#}",
                        outcome.binary_path.display()
                    );
                    eprintln!("{msg}");
                    hub.push("studio", msg);
                    None
                }
            },
            Ok(None) => None,
            Err(err) => {
                let msg = format!(
                    "[studio][rollback] automatic LKG rollback failed for '{id}': {err:#}"
                );
                eprintln!("{msg}");
                hub.push("studio", msg);
                None
            }
        }
    }

    pub fn dmrun_bin(&self) -> Option<PathBuf> {
        self.dmrun_bin.read().unwrap().clone()
    }

    pub fn set_dmrun_bin(&self, bin: PathBuf) {
        *self.dmrun_bin.write().unwrap() = Some(bin);
    }

    // Serialize changes to one checkout with both consumers of its pending
    // restart. Never keep the global map or the store locked across I/O.
    pub(crate) fn deployment_lock(&self, id: &str) -> Arc<Mutex<()>> {
        self.deployments.lock().unwrap().entry(id.to_owned()).or_default().clone()
    }

    /// Called under the deployment lock before submitting a drain.
    pub(crate) fn running_binary_sha256(&self, id: &str) -> Option<String> {
        self.processes
            .lock()
            .unwrap()
            .get(id)
            .map(|m| m.binary.sha256.clone())
    }

    pub(crate) fn cancel_pending(&self, id: &str) -> anyhow::Result<()> {
        self.require_mutable(id)?;
        let old_plan = self
            .processes
            .lock()
            .unwrap()
            .get(id)
            .and_then(|child| child.plan.lock().unwrap().take());
        if let Some(plan) = old_plan {
            self.best_effort_cancel_round_end(id, &plan);
        }
        if self.store.get(id).is_some_and(|rec| rec.runtime.pending_deploy || rec.runtime.deployment.phase == "prepared_offline") {
            self.store.mutate_record(id, true, |r| {
                r.runtime.pending_deploy = false;
                if r.runtime.deployment.phase == "prepared_offline" {
                    r.runtime.deployment.candidate_commit = None;
                    r.runtime.deployment.candidate_sha256 = None;
                    r.runtime.deployment.base_commit = None;
                }
                r.runtime.deployment.transition("cancelled", None);
                if let Some(t) = &mut r.runtime.telemetry {
                    t.idle_verified = false;
                }
            })?;
            self.push_studio_log(id, "previous deployment cancelled");
        }
        Ok(())
    }

    pub fn log_hub(&self, instance_id: &str) -> Arc<LogHub> {
        let mut map = self.logs.lock().unwrap();
        map.entry(instance_id.to_string())
            .or_insert_with(|| Arc::new(LogHub::new()))
            .clone()
    }

    pub fn push_studio_log(&self, instance_id: &str, message: impl Into<String>) {
        self.log_hub(instance_id).push("studio", message.into());
    }

    pub fn is_running(&self, instance_id: &str) -> bool {
        self.processes.lock().unwrap().contains_key(instance_id)
    }

    /// Number of direct child game processes owned by this Studio process.
    /// External-managed instances (e.g. systemd services) are not counted here.
    pub fn managed_child_count(&self) -> usize {
        self.processes.lock().unwrap().len()
    }

    /// True if any running managed child process has connected players, pending saves,
    /// an active deploy, or lacks fresh idle telemetry (making a Studio self-restart unsafe).
    pub fn managed_children_busy(&self) -> bool {
        let ids: Vec<String> = self.processes.lock().unwrap().keys().cloned().collect();
        if ids.is_empty() {
            return false;
        }
        let now = now_ms();
        for id in ids {
            let Some(rec) = self.store.get(&id) else {
                return true;
            };
            if rec.runtime.pending_deploy {
                return true;
            }
            let Some(tele) = rec.runtime.telemetry.as_ref() else {
                return true;
            };
            if !tele.online
                || !tele.ready
                || tele.players > 0
                || tele.admission_idle == Some(false)
                || tele.save_warnings.unwrap_or(0) > 0
                || now.saturating_sub(tele.sampled_at_ms) > 20_000
            {
                return true;
            }
        }
        false
    }

    /// Start all non-external instances configured with `auto_start: true` on Studio boot.
    pub fn start_auto_start_instances(self: &Arc<Self>) {
        for rec in self.store.list_records() {
            if self.shutdown.load(Ordering::Relaxed) {
                break;
            }
            if rec.config.external_managed || !rec.config.auto_start {
                continue;
            }
            let phase = rec.runtime.deployment.phase.as_str();
            if phase == "interrupted"
                || phase == "prepared_offline"
                || rec.runtime.deployment.blocked.as_deref() == Some("rollback_blocked")
            {
                self.push_studio_log(
                    &rec.config.id,
                    format!("auto-start skipped: deployment state '{phase}' requires operator review"),
                );
                continue;
            }
            if self.is_running(&rec.config.id) {
                continue;
            }
            match self.start(&rec.config.id) {
                Ok(pid) => {
                    eprintln!("[studio] auto-started instance '{}' (pid={pid})", rec.config.id);
                }
                Err(err) => {
                    eprintln!("[studio] auto-start failed for '{}': {err:#}", rec.config.id);
                    self.push_studio_log(&rec.config.id, format!("auto-start failed: {err:#}"));
                }
            }
        }
    }

    /// True if any instance currently has an active git-sync, prewarm, or deployment job.
    pub fn has_active_deployment_lock(&self) -> bool {
        let locks: Vec<Arc<Mutex<()>>> = self.deployments.lock().unwrap().values().cloned().collect();
        locks.iter().any(|m| m.try_lock().is_err())
    }

    pub(crate) fn live_workspace(&self, config: &InstanceConfig) -> anyhow::Result<Arc<WorkspaceLock>> {
        let path = self.store.resolve_worktree_dir(config);
        let child = self.processes.lock().unwrap().get(&config.id).cloned();
        if let Some(child) = child {
            let lock = child.workspace.lock().unwrap().clone().context("world lock unavailable")?;
            lock.verify(&path).context("managed checkout changed")?;
            Ok(lock)
        } else {
            lock_checkout(&path, false)
        }
    }

    /// Start the managed `dmrun` process for `instance_id`.
    pub fn start(self: &Arc<Self>, instance_id: &str) -> anyhow::Result<u32> {
        let lock = self.deployment_lock(instance_id);
        let _guard = lock.lock().unwrap();
        self.start_requested(instance_id)
    }

    fn start_requested(self: &Arc<Self>, instance_id: &str) -> anyhow::Result<u32> {
        let rec = self.store.get(instance_id).context("missing instance")?;
        if rec.config.external_managed {
            bail!(
                "instance '{instance_id}' is externally managed{}; use Reboot or your external service manager",
                rec.config
                    .systemd_unit
                    .as_deref()
                    .map(|u| format!(" ({u})"))
                    .unwrap_or_default()
            );
        }
        let d = rec.runtime.deployment;
        if d.phase == "prepared_offline" {
            return self.start_prepared(instance_id);
        }
        if d.retry_held && !self.is_running(instance_id) {
            // Validate the currently selected checkout again, even after a
            // manual rollback, cancellation or supervisor restart.
            self.check_unmanaged(&rec.config)?;
            let binary = self.resolve_binary()?;
            self.store.mutate_record(instance_id, true, |r| {
                let d = &mut r.runtime.deployment;
                d.candidate_commit = None;
                d.base_commit = None;
                d.candidate_sha256 = Some(binary.sha256);
                d.transition("prepared_offline", None);
            })?;
            return self.start_prepared(instance_id);
        }
        if self.is_running(instance_id) { bail!("instance '{instance_id}' is already running"); }
        self.check_unmanaged(&rec.config)?;
        let workspace = self.live_workspace(&rec.config)?;
        self.start_claimed(instance_id, None, None, workspace)
    }

    fn start_claimed(
        self: &Arc<Self>, instance_id: &str, selected: Option<Binary>, hold: Option<u64>,
        workspace: Arc<WorkspaceLock>,
    ) -> anyhow::Result<u32> {
        self.start_generation(instance_id, selected, hold, workspace, None)
    }

    fn start_generation(
        self: &Arc<Self>, instance_id: &str, selected: Option<Binary>, hold: Option<u64>,
        workspace: Arc<WorkspaceLock>, resume: Option<InstanceConfig>,
    ) -> anyhow::Result<u32> {
        if self.shutdown.load(Ordering::Relaxed) { bail!("supervisor is stopping"); }
        let rec = self
            .store
            .get(instance_id)
            .with_context(|| format!("instance '{instance_id}' not found"))?;
        if self.is_running(instance_id) {
            bail!("instance '{instance_id}' is already running");
        }
        self.check_unmanaged(&rec.config)?;
        let binary = match selected {
            Some(binary) => { binary.verify()?; binary }
            None => self.resolve_binary()?,
        };
        let dmrun_bin = &binary.path;
        let worktree = self.store.resolve_worktree_dir(&rec.config);
        if !worktree.exists() {
            bail!(
                "worktree directory does not exist: {} (sync git first or set worktree_dir)",
                worktree.display()
            );
        }
        workspace.verify(&worktree).context("managed checkout changed before build")?;
        let effective_cfg = resume.as_ref().unwrap_or(&rec.config);
        if worktree.join(".git").exists() {
            super::git::prepare_layout(&worktree, &super::git::Layout::of(effective_cfg), false)
                .context("prepare checkout layout before build")?;
        }
        self.build_live(effective_cfg, &worktree)?;

        let ticket = format!("{:032x}", rand::random::<u128>());
        let lease = self.store.reserve_world(&rec.config, Some(&ticket))?;
        let _reservation = join_world(&lease, &ticket)?;
        // Continue with the effective settings of this generation. Edits
        // intended for a later deployment must not become live on reboot.
        let launch = resume.unwrap_or(rec.config);
        let mut cmd = build_run_command(dmrun_bin, &worktree, &launch);
        cmd.env_remove(REBOOT_CHANNEL);
        if cfg!(windows) { cmd.env(REBOOT_CHANNEL, REBOOT_PROTOCOL); }
        // Never accept a staged cache path from the per-instance environment.
        cmd.env_remove(dmrun_core::deployment::PREPARED_CACHE)
            .env_remove("DMRUN_STUDIO_PREWARM_BWRAP");
        #[cfg(target_os = "linux")]
        if hold.is_some() && rec.runtime.deployment.candidate_commit.is_some() && prewarm::enabled(&launch) {
            if let Ok(dir) = self.store.prepared_cache_dir(&launch, false) {
                cmd.env(dmrun_core::deployment::PREPARED_CACHE, dir);
            }
        }
        cmd.env(WORLD_LEASE, &lease).env(WORLD_TICKET, &ticket)
            .env("DMRUN_STUDIO_ORPHAN_POLICY", if launch.auto_restart { "serve" } else { "drain" });
        // Pin natural reboots to the managed version. A role symlink changing
        // under a running Studio child must not bypass its verification gate.
        // Remove DMRUN_REBOOT_EXIT_CODE so Unix `world.Reboot()` uses clean `exec()`
        // rather than exiting with a supervisor-only code.
        cmd.env("DMRUN_REBOOT_EXE", dmrun_bin)
            .env_remove("DMRUN_REBOOT_EXIT_CODE")
            .env("DMRUN_DEPLOY_CHANNEL", PROTOCOL)
            .env_remove("DMRUN_DEPLOY_HOLD");
        if let Some(plan) = hold { cmd.env("DMRUN_DEPLOY_HOLD", plan.to_string()); }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let hub = self.log_hub(instance_id);
        hub.push(
            "studio",
            format!(
                "starting {} (dme={}, http={}:{})",
                launch.id, launch.dme_path, launch.bind_addr, launch.http_port
            ),
        );

        workspace.verify(&worktree).context("managed checkout changed before startup")?;
        workspace.pass_to(&mut cmd)?;
        #[cfg(windows)]
        let (mut child, job) = crate::job::spawn(&mut cmd)
            .with_context(|| format!("failed to spawn {}", dmrun_bin.display()))?;
        #[cfg(not(windows))]
        let mut child = cmd
            .spawn()
            .with_context(|| format!("failed to spawn {}", dmrun_bin.display()))?;
        drop(cmd);
        let pid = child.id();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let generation = self.next_gen.fetch_add(1, Ordering::Relaxed);
        let stop_requested = Arc::new(AtomicBool::new(false));
        let child_slot = Arc::new(Mutex::new(Some(child)));

        let managed = Arc::new(ManagedChild {
            #[cfg(windows)]
            job: Mutex::new(Some(job)),
            generation,
            pid,
            stop_requested: stop_requested.clone(),
            child: child_slot.clone(),
            binary: binary.clone(),
            workspace: Mutex::new(Some(workspace)),
            plan: Mutex::default(),
            accepted: AtomicBool::new(hold.is_none()),
            ever_ready: AtomicBool::new(false),
            lkg_recorded: AtomicBool::new(false),
        });

        {
            let mut map = self.processes.lock().unwrap();
            map.insert(instance_id.to_string(), managed.clone());
        }

        let started_at = now_ms();
        let _ = self.store.mutate_record(instance_id, false, |r| {
            r.runtime.state = "starting".to_string();
            r.runtime.pid = Some(pid);
            r.runtime.started_at_ms = Some(started_at);
            if hold.is_none() {
                r.runtime.deployment.active_sha256 = Some(binary.sha256.clone());
                if r.runtime.deployment.phase == "interrupted"
                    || r.runtime.deployment.blocked.as_deref() == Some("rollback_blocked") {
                    r.runtime.deployment.transition("recovering", None);
                }
            }
            r.runtime.telemetry = None;
        });

        if let Some(out) = stdout {
            let hub_out = hub.clone();
            let name = format!("studio-out-{instance_id}");
            let _ = thread::Builder::new().name(name).spawn(move || {
                let reader = BufReader::new(out);
                for line in reader.lines().map_while(Result::ok) {
                    hub_out.push("stdout", line);
                }
            });
        }

        if let Some(err) = stderr {
            let hub_err = hub.clone();
            let name = format!("studio-err-{instance_id}");
            let _ = thread::Builder::new().name(name).spawn(move || {
                let reader = BufReader::new(err);
                for line in reader.lines().map_while(Result::ok) {
                    hub_err.push("stderr", line);
                }
            });
        }

        // Spawn process exit monitor & auto-restart watchdog for this child.
        let sup = Arc::clone(self);
        let id_owned = instance_id.to_string();
        let hub_watch = hub;
        let reboot_config = cfg!(windows).then_some(launch);
        let _ = thread::Builder::new()
            .name(format!("studio-watch-{instance_id}"))
            .spawn(move || {
                let exit_status = loop {
                    let polled = {
                        let mut guard = child_slot.lock().unwrap();
                        match guard.as_mut() {
                            Some(ch) => ch.try_wait().ok().flatten(),
                            None => break None,
                        }
                    };
                    if let Some(st) = polled {
                        *child_slot.lock().unwrap() = None;
                        break Some(st);
                    }
                    thread::sleep(Duration::from_millis(75));
                };

                #[cfg(windows)]
                managed.job.lock().unwrap().take();
                // Do not take a pending restart from a checkout being replaced.
                let deployment = sup.deployment_lock(&id_owned);
                let _guard = deployment.lock().unwrap();
                // Remove from active table only if we are still the active generation.
                let removed_self = {
                    let mut map = sup.processes.lock().unwrap();
                    let matches_gen = map
                        .get(&id_owned)
                        .is_some_and(|m| m.generation == generation);
                    if matches_gen {
                        map.remove(&id_owned);
                        true
                    } else {
                        false
                    }
                };
                if !removed_self {
                    return;
                }

                let Some(workspace) = managed.workspace.lock().unwrap().take() else { return };
                let was_stopped = stop_requested.load(Ordering::Relaxed)
                    || sup.shutdown.load(Ordering::Relaxed);
                let code = exit_status.and_then(|s| s.code());
                let mut plan = managed.plan.lock().unwrap().take();
                let authorized = !was_stopped && code == Some(DRAINED)
                    && plan.as_ref().is_some_and(|p| p.sent.is_some() || p.round_end_armed);
                let accepted = managed.accepted.load(Ordering::Acquire);
                let ever_ready = managed.ever_ready.load(Ordering::Acquire);
                let reboot = can_resume_reboot(code, reboot_config.is_some(), was_stopped, accepted);
                let crashed = !was_stopped && !authorized && !reboot && code != Some(0);
                let auto_restart = sup.store.mutate_record(&id_owned, true, |r| {
                    let runtime = &mut r.runtime;
                    runtime.pid = None;
                    runtime.telemetry = None;
                    runtime.pending_deploy = false;
                    if authorized {
                        runtime.state = "deploying".into();
                        runtime.deployment.transition("switching", None);
                    } else {
                        runtime.state = if crashed { "crashed" } else { "stopped" }.into();
                        if crashed { runtime.crash_count = runtime.crash_count.saturating_add(1); }
                        if plan.is_some() && !reboot {
                            runtime.deployment.transition("failed", Some("unconfirmed_exit"));
                        }
                    }
                    r.config.auto_restart && accepted
                });
                hub_watch.push("studio", format!(
                    "process exited (pid={pid}, code={}, drained={authorized})",
                    code.map(|c| c.to_string()).unwrap_or_else(|| "signal".into())
                ));
                if was_stopped || sup.shutdown.load(Ordering::Relaxed) { return; }
                if reboot {
                    // This is a game-requested new round even when automatic
                    // crash recovery is disabled. Only the old image may run.
                    let result = (|| -> anyhow::Result<()> {
                        auto_restart?;
                        anyhow::ensure!(sup.allow_restart(&id_owned), "reboot limit reached");
                        let pid = sup.start_generation(&id_owned, Some(managed.binary.clone()),
                            None, workspace, reboot_config)?;
                        if let Some(mut pending) = plan {
                            // No drain was confirmed. Discard its timestamp and
                            // require two *new* idle samples before another attempt.
                            pending.sent = None;
                            let next = sup.processes.lock().unwrap().get(&id_owned).cloned()
                                .context("missing replacement process")?;
                            anyhow::ensure!(next.pid == pid, "replacement process changed");
                            sup.store.mutate_record(&id_owned, true, |r| {
                                r.runtime.pending_deploy = true;
                                r.runtime.deployment.transition("waiting", Some("confirming"));
                            })?;
                            *next.plan.lock().unwrap() = Some(pending);
                        }
                        Ok(())
                    })();
                    if let Err(e) = result {
                        let _ = sup.store.mutate_record(&id_owned, true, |r| {
                            r.runtime.pending_deploy = false;
                            r.runtime.deployment.transition("interrupted", Some("reboot_failed"));
                        });
                        hub_watch.push("studio", format!("managed reboot failed: {e:#}"));
                    }
                } else if authorized && auto_restart.is_ok() {
                    let plan = plan.take().unwrap();
                    if let Err(e) = sup.activate(&id_owned, &plan, Some(&managed.binary), workspace) {
                        hub_watch.push("studio", format!("activation failed: {e:#}"));
                    }
                } else if authorized || (crashed && auto_restart.unwrap_or(false)) {
                    if !sup.allow_restart(&id_owned) {
                        if crashed && !ever_ready {
                            if let Some(lkg_binary) = sup.try_cold_start_lkg_rollback(
                                &id_owned,
                                &managed.binary,
                                &workspace,
                                &hub_watch,
                            ) {
                                if let Err(e) = sup.start_claimed(
                                    &id_owned,
                                    Some(lkg_binary),
                                    None,
                                    workspace,
                                ) {
                                    let msg = format!(
                                        "[studio][rollback] failed to restart '{}' on last_known_good_engine: {e:#}",
                                        id_owned
                                    );
                                    eprintln!("{msg}");
                                    hub_watch.push("studio", msg);
                                }
                                return;
                            }
                        }
                        hub_watch.push("studio", "auto restart blocked by crash limit".into());
                        return;
                    }
                    for _ in 0..20 {
                        if sup.shutdown.load(Ordering::Relaxed) { return; }
                        thread::sleep(Duration::from_millis(100));
                    }
                    if let Err(e) = sup.start_claimed(&id_owned, Some(managed.binary.clone()), None, workspace) {
                        hub_watch.push("studio", format!("restart of previous version failed: {e:#}"));
                    }
                }
            });

        Ok(pid)
    }

    /// Gracefully stop a managed instance (`SIGTERM`, then `SIGKILL` after grace period).
    pub fn stop(&self, instance_id: &str) -> anyhow::Result<bool> {
        if let Some(rec) = self.store.get(instance_id) {
            if rec.config.external_managed {
                bail!(
                    "instance '{instance_id}' is externally managed{}; use Reboot or your external service manager",
                    rec.config
                        .systemd_unit
                        .as_deref()
                        .map(|u| format!(" ({u})"))
                        .unwrap_or_default()
                );
            }
        }
        let lock = self.deployment_lock(instance_id);
        let _guard = lock.lock().unwrap();
        self.cancel_pending(instance_id)?;
        self.stop_locked(instance_id)
    }

    pub(super) fn stop_locked(&self, instance_id: &str) -> anyhow::Result<bool> {
        // Retain the handle and checkout on any uncertain wait. Callers
        // must not treat a failed wait as authority to roll back Git.
        let managed = { self.processes.lock().unwrap().get(instance_id).cloned() };
        let Some(managed) = managed else {
            let _ = self.store.mutate_record(instance_id, false, |r| {
                r.runtime.state = "stopped".to_string();
                r.runtime.pid = None;
                r.runtime.telemetry = None;
            });
            return Ok(false);
        };

        managed.stop_requested.store(true, Ordering::Relaxed);
        self.push_studio_log(instance_id, format!("stopping pid {}...", managed.pid));

        // Hold the child slot until the signal is sent so a concurrent waiter
        // cannot reap the process and allow reuse of this PID in between.
        #[cfg(unix)]
        {
            let mut guard = managed.child.lock().unwrap();
            if let Some(c) = guard.as_mut() {
                if matches!(c.try_wait(), Ok(None)) {
                    unsafe { libc::kill(managed.pid as libc::pid_t, libc::SIGTERM); }
                }
            }
        }

        #[cfg(windows)]
        let signalled = {
            use std::io::Write;
            let mut slot = managed.child.lock().unwrap();
            slot.as_mut().and_then(|c| c.stdin.as_mut())
                .is_some_and(|pipe| pipe.write_all(b"stop\n").is_ok())
        };
        #[cfg(not(windows))]
        let signalled = true;
        let deadline = Instant::now() + Duration::from_millis(if signalled { STOP_GRACE_MS } else { 0 });
        loop {
            let done = {
                let mut guard = managed.child.lock().unwrap();
                match guard.as_mut() {
                    Some(ch) => match ch.try_wait() {
                        Ok(Some(_)) => {
                            *guard = None;
                            true
                        }
                        Ok(None) => false,
                        Err(e) => return Err(e).context("cannot confirm managed process exit"),
                    },
                    None => true,
                }
            };
            if done {
                break;
            }
            if Instant::now() >= deadline {
                let mut guard = managed.child.lock().unwrap();
                if let Some(ch) = guard.as_mut() {
                    if let Err(e) = ch.kill() {
                        if ch.try_wait()?.is_none() {
                            return Err(e).context("cannot stop managed process");
                        }
                    }
                    ch.wait().context("cannot confirm managed process exit")?;
                }
                *guard = None;
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }

        let _ = self.store.mutate_record(instance_id, false, |r| {
            r.runtime.state = "stopped".to_string();
            r.runtime.pid = None;
            r.runtime.telemetry = None;
        });
        self.processes.lock().unwrap().remove(instance_id);
        #[cfg(windows)]
        managed.job.lock().unwrap().take();
        managed.workspace.lock().unwrap().take();
        self.push_studio_log(instance_id, format!("stopped pid {}", managed.pid));
        Ok(true)
    }

    pub fn restart(self: &Arc<Self>, instance_id: &str) -> anyhow::Result<u32> {
        if let Some(rec) = self.store.get(instance_id) {
            if rec.config.external_managed {
                bail!(
                    "instance '{instance_id}' is externally managed{}; use Reboot (/admin/reboot) instead of process restart",
                    rec.config
                        .systemd_unit
                        .as_deref()
                        .map(|u| format!(" ({u})"))
                        .unwrap_or_default()
                );
            }
        }
        let lock = self.deployment_lock(instance_id);
        let _guard = lock.lock().unwrap();
        if self.store.get(instance_id).is_some_and(|r| r.runtime.deployment.phase == "prepared_offline") {
            return self.start_prepared(instance_id);
        }
        self.cancel_pending(instance_id)?;
        if self.is_running(instance_id) {
            let rec = self.store.get(instance_id).context("missing instance")?;
            let workspace = self.live_workspace(&rec.config)?;
            self.stop_locked(instance_id)?;
            return self.start_claimed(instance_id, None, None, workspace);
        }
        self.start_requested(instance_id)
    }

    pub fn stop_all(&self) {
        let ids: Vec<String> = self.processes.lock().unwrap().keys().cloned().collect();
        for id in ids {
            let lock = self.deployment_lock(&id);
            let _guard = lock.lock().unwrap();
            let _ = self.stop_locked(&id);
        }
    }

    /// Never fall back to run --ticks 0. That invokes world/New on the live worktree.
    pub fn prewarm(&self, instance_id: &str) -> anyhow::Result<PrewarmResult> {
        let lock = self.deployment_lock(instance_id);
        let _guard = lock.lock().unwrap();
        self.require_mutable(instance_id)?;
        self.prewarm_locked(instance_id, &self.resolve_binary()?)
    }

    fn prewarm_locked(&self, instance_id: &str, binary: &Binary) -> anyhow::Result<PrewarmResult> {
        let rec = self
            .store
            .get(instance_id)
            .with_context(|| format!("instance '{instance_id}' not found"))?;
        let dmrun_bin = &binary.path;
        let worktree = if rec.runtime.deployment.candidate_commit.is_some() {
            self.store.candidate_dir(&rec.config)?
        } else {
            self.store.resolve_worktree_dir(&rec.config)
        };
        if !worktree.exists() {
            bail!("worktree directory does not exist: {}", worktree.display());
        }

        let _lock = if rec.runtime.deployment.candidate_commit.is_some() {
            lock_checkout(&worktree, false)?
        } else {
            self.live_workspace(&rec.config)?
        };
        let hub = self.log_hub(instance_id);
        let mut cmd = build_prewarm_command(dmrun_bin, &worktree, &rec.config)?;
        #[cfg(target_os = "linux")]
        if rec.runtime.deployment.candidate_commit.is_some() && prewarm::enabled(&rec.config) {
            cmd = prewarm::project(&self.store, &rec.config, dmrun_bin, &worktree)?;
            hub.push("studio", "preparing parser image at the live path in a private namespace".into());
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        hub.push(
            "studio",
            format!("prewarming cache for {} ({})", rec.config.id, rec.config.dme_path),
        );
        let t0 = Instant::now();
        #[cfg(windows)]
        let output = crate::job::output(&mut cmd)?;
        #[cfg(not(windows))]
        let output = cmd
            .output()
            .with_context(|| format!("spawn prewarm {}", dmrun_bin.display()))?;
        let elapsed_ms = t0.elapsed().as_millis() as u64;
        let code = output.status.code().unwrap_or(1);

        for line in String::from_utf8_lossy(&output.stdout).lines() {
            hub.push("stdout", line.to_string());
        }
        for line in String::from_utf8_lossy(&output.stderr).lines() {
            hub.push("stderr", line.to_string());
        }

        let ok = code == 0;
        let message = if ok {
            format!("prewarm completed in {elapsed_ms} ms")
        } else {
            format!("prewarm exited with code {code} after {elapsed_ms} ms")
        };
        hub.push("studio", message.clone());
        Ok(PrewarmResult {
            ok,
            exit_code: code,
            elapsed_ms,
            message,
        })
    }

    pub(crate) fn cancel_upgrade(&self, id: &str) -> anyhow::Result<()> {
        let lock = self.deployment_lock(id);
        let _guard = lock.try_lock().map_err(|_| anyhow::anyhow!("deployment in progress"))?;
        self.cancel_pending(id)
    }

    /// A pending plan is local to this child. No public endpoint can request
    /// the privileged drain and no legacy HTTP poll is a stop instruction.
    pub fn arm_upgrade(&self, instance_id: &str) -> anyhow::Result<ArmUpgradeResult> {
        let deployment = self.deployment_lock(instance_id);
        let _guard = deployment.lock().unwrap();
        self.cancel_pending(instance_id)?;
        self.prewarm_checked(instance_id)?;
        self.arm_upgrade_locked(instance_id)
    }

    /// Validate a staged or candidate `dmrun` binary against `instance_id`'s live worktree
    /// without mutating the worktree or disturbing any running world.
    ///
    /// Runs `dmrun prewarm` against the live DME using the instance's parser inputs (`-D`,
    /// `--config`, `--lenient`, etc.). When caching is disabled on the instance (`no_cache`,
    /// `--no-cache`, or `DMRUN_CACHE=0`), uses a temporary `DMRUN_CACHE_DIR` with `DMRUN_CACHE=1`
    /// so parse/preflight/map/skin validation still runs cleanly without leaving cache files on disk.
    ///
    /// Caller MUST hold `deployment_lock(instance_id)`. Pass `held_workspace` when the caller
    /// already owns the instance's `WorkspaceLock` (e.g. inside the exit monitor).
    pub(crate) fn validate_engine_binary_for_instance_locked(
        &self,
        instance_id: &str,
        staged_bin: &Path,
        release_label: &str,
        held_workspace: Option<&WorkspaceLock>,
    ) -> anyhow::Result<()> {
        let Some(rec) = self.store.get(instance_id) else {
            return Ok(());
        };
        if rec.config.external_managed {
            return Ok(());
        }
        let worktree = self.store.resolve_worktree_dir(&rec.config);
        let dme = resolve_dme_arg(&worktree, &rec.config.dme_path);
        if !worktree.is_dir() || !dme.is_file() {
            return Ok(());
        }
        let _owned_lock = match held_workspace {
            Some(ws) => {
                ws.verify(&worktree)
                    .context("managed checkout changed during engine compile gate")?;
                None
            }
            None => Some(self.live_workspace(&rec.config)?),
        };
        let _temp_cache = if cache_enabled(&rec.config) {
            None
        } else {
            Some(
                tempfile::Builder::new()
                    .prefix("dmrun-prewarm-gate-")
                    .tempdir()
                    .context("create temporary cache dir for no_cache compile gate")?,
            )
        };
        let mut cmd = build_prewarm_command_inner(
            staged_bin,
            &worktree,
            &rec.config,
            _temp_cache.as_ref().map(|d| d.path()),
        )?;
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let hub = self.log_hub(instance_id);
        hub.push(
            "studio",
            format!(
                "[engine-gate] validating engine '{release_label}' via prewarm for {} ({})",
                rec.config.id, rec.config.dme_path
            ),
        );
        let t0 = Instant::now();
        let (code, stdout, stderr) =
            run_prewarm_command_with_timeout(&mut cmd, staged_bin, ENGINE_PREWARM_GATE_TIMEOUT)?;
        let elapsed_ms = t0.elapsed().as_millis() as u64;
        for line in stdout.lines() {
            hub.push("stdout", line.to_string());
        }
        for line in stderr.lines() {
            hub.push("stderr", line.to_string());
        }
        if code != 0 {
            let snippet = format_diagnostic_snippet(&stderr, &stdout);
            let msg = format!(
                "[engine-gate] pre-flip compile gate FAILED for instance '{}' (release={release_label}, exit={code}, {elapsed_ms} ms): {snippet}",
                rec.config.id
            );
            hub.push("studio", msg.clone());
            bail!("{msg}");
        }
        hub.push(
            "studio",
            format!(
                "[engine-gate] pre-flip compile gate passed for '{}' (release={release_label}, {elapsed_ms} ms)",
                rec.config.id
            ),
        );
        Ok(())
    }

    pub fn poll_telemetry_tick(self: &Arc<Self>) {
        let managed_ids: Vec<_> = self.processes.lock().unwrap().keys().cloned().collect();
        let external_ids: Vec<_> = self
            .store
            .list_records()
            .into_iter()
            .filter(|r| r.config.external_managed && !managed_ids.contains(&r.config.id))
            .map(|r| r.config.id)
            .collect();
        if managed_ids.is_empty() && external_ids.is_empty() {
            return;
        }
        let agent = ureq::AgentBuilder::new().redirects(0)
            .timeout(Duration::from_millis(1200)).build();
        for id in managed_ids {
            let lock = self.deployment_lock(&id);
            let Ok(_guard) = lock.try_lock() else { continue };
            let Some(rec) = self.store.get(&id) else { continue };
            let base = instance_http_base(&rec.config);
            let mut current = poll_instance_telemetry(&agent, &base, rec.runtime.pid);
            if let Some(sample) = current.as_mut() {
                supplement_standby(&agent, &rec.config, sample);
            }
            let recovered = rec.runtime.deployment.phase == "recovering"
                && rec.runtime.telemetry.as_ref().zip(current.as_ref())
                    .is_some_and(|(prev, next)| confirmed_recovery(prev, next));
            let is_ready = current.as_ref().is_some_and(|t| t.ready);
            let _ = self.store.mutate_record(&id, recovered, |r| {
                if r.runtime.pid != rec.runtime.pid { return; }
                if recovered {
                    r.runtime.deployment.transition("active", None);
                }
                if r.runtime.state == "starting" && is_ready {
                    r.runtime.state = "running".into();
                }
                r.runtime.telemetry.clone_from(&current);
            });
            if is_ready {
                let managed = self.processes.lock().unwrap().get(&id).cloned();
                if let Some(child) = managed.filter(|c| Some(c.pid) == rec.runtime.pid) {
                    if child.accepted.load(Ordering::Acquire) {
                        child.ever_ready.store(true, Ordering::Release);
                        if !child.lkg_recorded.swap(true, Ordering::AcqRel) {
                            self.notify_engine_healthy(&id, &child.binary);
                        }
                    }
                }
            }
            if rec.runtime.pending_deploy && !self.shutdown.load(Ordering::Relaxed) {
                if let Err(error) = self.try_drain(&rec, current.as_ref()) {
                    self.push_studio_log(&id, format!("deployment deferred: {error:#}"));
                }
            }
        }
        for id in external_ids {
            if self.shutdown.load(Ordering::Relaxed) {
                break;
            }
            let Some(rec) = self.store.get(&id) else { continue };
            let Some(base) = round_http_base(&rec.config) else { continue };
            let mut current = poll_instance_telemetry(&agent, &base, None);
            if let Some(sample) = current.as_mut() {
                supplement_standby(&agent, &rec.config, sample);
            }
            let _ = self.store.mutate_record(&id, false, |r| {
                if !r.config.external_managed {
                    return;
                }
                match current.as_ref() {
                    Some(sample) => {
                        r.runtime.state = if sample.ready { "running" } else { "starting" }.into();
                        r.runtime.telemetry = Some(sample.clone());
                    }
                    None => {
                        r.runtime.state = "stopped".into();
                        r.runtime.telemetry = None;
                    }
                }
            });
        }
    }

    /// Read lines from `<worktree>/data/logs/runtime.log` (or the latest `runtime*.log`
    /// under `data/logs/`).
    pub fn read_runtime_log(&self, instance_id: &str, tail: usize) -> anyhow::Result<Vec<LogLine>> {
        let rec = self
            .store
            .get(instance_id)
            .with_context(|| format!("instance '{instance_id}' not found"))?;
        let worktree = self.store.resolve_worktree_dir(&rec.config);
        let direct = worktree.join("data/logs/runtime.log");
        let target = if direct.is_file() {
            Some(direct)
        } else {
            find_latest_runtime_log(&worktree.join("data/logs"))
        };
        let Some(log_file) = target else {
            return Ok(Vec::new());
        };
        let raw = std::fs::read_to_string(&log_file)
            .with_context(|| format!("read {}", log_file.display()))?;
        let all: Vec<&str> = raw.lines().collect();
        let start = if tail > 0 && all.len() > tail {
            all.len() - tail
        } else {
            0
        };
        let ts = now_ms();
        Ok(all[start..]
            .iter()
            .enumerate()
            .map(|(i, line)| LogLine {
                seq: (start + i + 1) as u64,
                ts_ms: ts,
                stream: "runtime".to_string(),
                text: (*line).to_string(),
            })
            .collect())
    }
}

pub(super) fn cache_enabled(config: &InstanceConfig) -> bool {
    let cache = config.extra_env.iter().rev()
        .find(|(key, _)| key.trim() == "DMRUN_CACHE")
        .map(|(_, value)| std::ffi::OsString::from(value))
        .or_else(|| std::env::var_os("DMRUN_CACHE"));
    !config.no_cache && !config.extra_args.iter().any(|arg| arg == "--no-cache")
        && cache.as_deref() != Some(std::ffi::OsStr::new("0"))
}

fn build_prewarm_command(
    dmrun_bin: &Path,
    worktree: &Path,
    config: &InstanceConfig,
) -> anyhow::Result<Command> {
    if !cache_enabled(config) {
        bail!("cache disabled for this instance");
    }
    build_prewarm_command_inner(dmrun_bin, worktree, config, None)
}

fn build_prewarm_command_inner(
    dmrun_bin: &Path,
    worktree: &Path,
    config: &InstanceConfig,
    temp_cache_dir: Option<&Path>,
) -> anyhow::Result<Command> {
    // Project the normal launch onto the parser's inputs. Preserve repeated
    // definitions and config overrides without forwarding credentials or
    // run-only options such as replay, snapshot and network flags.
    let run = build_run_command(dmrun_bin, worktree, config);
    let mut cmd = Command::new(dmrun_bin);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    cmd.current_dir(worktree).arg("prewarm").arg(resolve_dme_arg(worktree, &config.dme_path));
    let mut args = run.get_args().skip(2);
    while let Some(arg) = args.next() {
        let flag = arg.to_str().context("invalid parser argument")?;
        match flag {
            "-D" | "--config" => {
                let value = args.next().filter(|v| !v.to_string_lossy().starts_with("--"))
                    .with_context(|| format!("{flag} requires a value"))?;
                cmd.arg(arg).arg(value);
            }
            "--lenient" | "--no-lenient" | "--allow-parse-errors" => { cmd.arg(arg); }
            _ if flag.starts_with("-D") || flag.starts_with("--config=") => { cmd.arg(arg); }
            _ => {}
        }
    }
    for (key, value) in run.get_envs() {
        if matches!(key.to_str(), Some("DMRUN_CACHE" | "DMRUN_CACHE_DIR" | "DMRUN_LENIENT" | "DMRUN_READY_WHEN")) {
            if let Some(value) = value {
                cmd.env(key, value);
            }
        }
    }
    if let Some(cache_dir) = temp_cache_dir {
        cmd.env("DMRUN_CACHE", "1").env("DMRUN_CACHE_DIR", cache_dir);
    }
    Ok(cmd)
}

fn run_prewarm_command_with_timeout(
    cmd: &mut Command,
    bin: &Path,
    timeout: Duration,
) -> anyhow::Result<(i32, String, String)> {
    #[cfg(windows)]
    let (mut child, job) = crate::job::spawn(cmd)
        .with_context(|| format!("spawn prewarm {}", bin.display()))?;
    #[cfg(not(windows))]
    let mut child = {
        let spawn_deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match cmd.spawn() {
                Err(e)
                    if e.kind() == std::io::ErrorKind::ExecutableFileBusy
                        && Instant::now() < spawn_deadline =>
                {
                    thread::sleep(Duration::from_millis(25));
                }
                other => {
                    break other.with_context(|| format!("spawn prewarm {}", bin.display()))?;
                }
            }
        }
    };

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let deadline = Instant::now() + timeout;

    let read_pipe = |pipe: Option<std::process::ChildStdout>| -> String {
        let mut buf = Vec::new();
        if let Some(mut p) = pipe {
            let _ = p.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    };
    let read_err_pipe = |pipe: Option<std::process::ChildStderr>| -> String {
        let mut buf = Vec::new();
        if let Some(mut p) = pipe {
            let _ = p.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    };

    let mut timed_out = false;
    let mut exit_code = 1i32;
    let (stdout_str, stderr_str) = thread::scope(|scope| {
        let out_t = scope.spawn(move || read_pipe(stdout_pipe));
        let err_t = scope.spawn(move || read_err_pipe(stderr_pipe));
        loop {
            match child.try_wait() {
                Ok(Some(st)) => {
                    exit_code = st.code().unwrap_or(1);
                    break;
                }
                Ok(None) => {
                    if Instant::now() >= deadline {
                        timed_out = true;
                        let _ = child.kill();
                        let _ = child.wait();
                        break;
                    }
                    thread::sleep(Duration::from_millis(25));
                }
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
            }
        }
        #[cfg(windows)]
        drop(job);
        let out = out_t.join().unwrap_or_default();
        let err = err_t.join().unwrap_or_default();
        (out, err)
    });

    if timed_out {
        bail!(
            "prewarm timed out after {}s ({})",
            timeout.as_secs(),
            format_diagnostic_snippet(&stderr_str, &stdout_str)
        );
    }
    Ok((exit_code, stdout_str, stderr_str))
}

fn format_diagnostic_snippet(stderr: &str, stdout: &str) -> String {
    let source = if !stderr.trim().is_empty() {
        stderr
    } else {
        stdout
    };
    let lines: Vec<&str> = source
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return "(no stderr output)".to_string();
    }
    let tail_start = lines.len().saturating_sub(6);
    let joined = lines[tail_start..].join(" | ");
    let clipped: String = joined.chars().take(400).collect();
    clipped
}

/// Build the `Command` used to spawn a managed `dmrun` instance.
pub fn build_run_command(
    dmrun_bin: &Path,
    worktree_dir: &Path,
    config: &InstanceConfig,
) -> Command {
    let dme_arg = resolve_dme_arg(worktree_dir, &config.dme_path);
    let mut cmd = Command::new(dmrun_bin);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    cmd.arg("run")
        .arg(&dme_arg)
        .arg("--http")
        .arg(config.http_port.to_string());

    if let Some(native_port) = config.byond_native_port.filter(|&p| p > 0) {
        cmd.arg("--byond-native").arg(native_port.to_string());
    }
    if let Some(topic_port) = config.byond_topic_port.filter(|&p| p > 0) {
        cmd.arg("--byond-topic").arg(topic_port.to_string());
    }
    if config.lenient {
        cmd.arg("--lenient");
    }
    if config.fast_init {
        cmd.arg("--fast-init");
    } else {
        cmd.arg("--no-fast-init");
    }
    if config.no_cache {
        cmd.arg("--no-cache");
    }
    if config.hot_reload_watch {
        cmd.arg("--watch");
        cmd.arg("--hot-reload-interval")
            .arg(config.hot_reload_interval_ms.clamp(250, 10_000).to_string());
    } else if config.hot_reload {
        cmd.arg("--hot-reload");
        cmd.arg("--hot-reload-interval")
            .arg(config.hot_reload_interval_ms.clamp(250, 10_000).to_string());
    }
    for def in &config.defines {
        let trimmed = def.trim();
        if !trimmed.is_empty() {
            cmd.arg("-D").arg(trimmed);
        }
    }
    let cli_auth_mode = match config.auth_mode.as_str() {
        "pubkey" => "pubkey",
        "email" => "email",
        "email-verify" => "email-verify",
        _ => "legacy",
    };
    cmd.arg("--auth-mode").arg(cli_auth_mode);

    for arg in &config.extra_args {
        cmd.arg(arg);
    }

    cmd.current_dir(worktree_dir);

    if !config.server_name.trim().is_empty() {
        cmd.env("DMRUN_SERVER_NAME", config.server_name.trim());
    }
    if !config.server_desc.trim().is_empty() {
        cmd.env("DMRUN_SERVER_TAGLINE", config.server_desc.trim());
        cmd.env("DMRUN_SERVER_DESC", config.server_desc.trim());
    }
    if !config.server_region.trim().is_empty() {
        cmd.env("DMRUN_SERVER_REGION", config.server_region.trim());
    }
    if !config.server_tags.is_empty() {
        let tags = config
            .server_tags
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(",");
        if !tags.is_empty() {
            cmd.env("DMRUN_SERVER_TAGS", tags);
        }
    }
    if !config.public_url.trim().is_empty() {
        cmd.env("DMRUN_PUBLIC_URL", config.public_url.trim());
    }
    if !config.hub_url.trim().is_empty() {
        cmd.env("DMRUN_HUB_URL", config.hub_url.trim());
    }
    if !config.hub_public_key.trim().is_empty() {
        cmd.env("DMRUN_HUB_PUBLIC_KEY", config.hub_public_key.trim());
    }
    if !config.admin_token.trim().is_empty() {
        cmd.env("DMRUN_ADMIN_TOKEN", config.admin_token.trim());
    }
    if !config.bind_addr.trim().is_empty() {
        cmd.env("DMRUN_BIND", config.bind_addr.trim());
    }
    cmd.env("DMRUN_REPLAY_ENABLED", if config.replay_enabled { "1" } else { "0" });
    cmd.env("DMRUN_REPLAY_PUBLISH", if config.replay_publish { "1" } else { "0" });
    cmd.env("DMRUN_REPLAY_CHAT", if config.replay_include_chat { "1" } else { "0" });
    cmd.env("DMRUN_REPLAY_STATPANEL", if config.replay_include_statpanel { "1" } else { "0" });
    if config.replay_include_inputs {
        cmd.env("DMRUN_REPLAY_INPUTS", "1");
    }
    cmd.env("DMRUN_REPLAY_HZ", config.replay_record_hz.clamp(1, 100).to_string());
    cmd.env("DMRUN_REPLAY_KEYFRAME_SECS", config.replay_keyframe_secs.max(1).to_string());
    cmd.env("DMRUN_REPLAY_MAX_DISK_MIB", config.replay_max_disk_mib.to_string());
    cmd.env("DMRUN_REPLAY_MAX_ROUNDS", config.replay_max_rounds.to_string());
    for (k, v) in &config.extra_env {
        if !k.trim().is_empty() {
            cmd.env(k.trim(), v);
        }
    }

    cmd
}

pub fn instance_http_base(config: &InstanceConfig) -> String {
    let host = match config.bind_addr.trim() {
        "" | "0.0.0.0" | "*" => "127.0.0.1".to_string(),
        "::" | "[::]" => "[::1]".to_string(),
        ip if ip.contains(':') && !ip.starts_with('[') => format!("[{ip}]"),
        other => other.to_string(),
    };
    format!("http://{host}:{}", config.http_port)
}

/// A managed round request must never forward credentials to an arbitrary host.
pub(super) fn round_http_base(config: &InstanceConfig) -> Option<String> {
    let base = instance_http_base(config);
    let authority = base.strip_prefix("http://")?;
    if authority == format!("localhost:{}", config.http_port) {
        return Some(format!("http://127.0.0.1:{}", config.http_port));
    }
    let addr = authority.parse::<std::net::SocketAddr>().ok()?;
    addr.ip().is_loopback().then_some(base)
}

pub(crate) fn resolve_dme_arg(worktree_dir: &Path, dme_path: &str) -> PathBuf {
    let p = Path::new(dme_path);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        worktree_dir.join(p)
    }
}

fn confirmed_idle(prev: &LiveTelemetry, next: &LiveTelemetry) -> bool {
    prev.idle_verified && next.idle_verified && fresh_progress(prev, next)
}

// Recovery can restore a world with players. It needs progress from the
// managed child, never an empty player list or a legacy display fallback.
fn confirmed_recovery(prev: &LiveTelemetry, next: &LiveTelemetry) -> bool {
    let healthy = |t: &LiveTelemetry| t.readiness_verified && t.epoch.is_some_and(|v| v != 0)
        && t.save_warnings == Some(0) && t.runtime_errors == Some(0);
    healthy(prev) && healthy(next) && prev.epoch == next.epoch && fresh_progress(prev, next)
}

fn fresh_progress(prev: &LiveTelemetry, next: &LiveTelemetry) -> bool {
    next.boot == prev.boot
        && next.tick > prev.tick
        && next.sampled_at_ms > prev.sampled_at_ms
        && next.sampled_at_ms - prev.sampled_at_ms <= 15_000
}

fn poll_instance_telemetry(agent: &ureq::Agent, base: &str, pid: Option<u32>) -> Option<LiveTelemetry> {
    let health = get_json_opt(agent, &format!("{base}/healthz"));
    let ready = get_json_opt(agent, &format!("{base}/readyz"));
    let status = get_json_opt(agent, &format!("{base}/status"));
    decode_telemetry(health, ready, status, pid)
}

// Dashboard data only. Keep optional metrics out of the deployment probes
// and never use them as evidence of readiness, idleness or a successful swap.
fn supplement_standby(agent: &ureq::Agent, config: &InstanceConfig, sample: &mut LiveTelemetry) {
    use std::io::Read;
    let status = sample.raw_status.get_or_insert_with(|| serde_json::json!({}));
    if !status.is_object() || ["warm_standby", "warm_standby_state", "warmStandby", "next_round_standby"]
        .iter().any(|key| !status[*key].is_null()) {
        return;
    }
    let Some(base) = round_http_base(config) else { return };
    let mut request = agent.get(&format!("{base}/metrics")).timeout(Duration::from_millis(300));
    if let Some(token) = config.extra_env.get("DMRUN_METRICS_TOKEN").filter(|s| !s.is_empty()) {
        request = request.set("Authorization", &format!("Bearer {token}"));
    }
    let Ok(response) = request.call() else { return };
    if response.status() != 200 { return; }
    let mut text = String::new();
    if response.into_reader().take(64 * 1024).read_to_string(&mut text).is_err() { return; }
    for line in text.lines() {
        let Some((key, value)) = line.split_once(' ') else { continue };
        if let ("dmrun_warm_standby_state" | "dmrun_warm_standby_bytes", Ok(value)) =
            (key, value.parse::<u64>())
        {
            status[&key["dmrun_".len()..]] = value.into();
        }
    }
}

fn decode_telemetry(
    health: Option<serde_json::Value>,
    ready: Option<serde_json::Value>,
    status: Option<serde_json::Value>,
    pid: Option<u32>,
) -> Option<LiveTelemetry> {
    if health.is_none() && ready.is_none() && status.is_none() {
        return None;
    }

    let uptime_secs = health
        .as_ref()
        .and_then(|v| v.get("uptime_secs"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let boot = health
        .as_ref()
        .and_then(|v| v.get("boot"))
        .and_then(|v| v.as_u64())
        .or_else(|| status.as_ref().and_then(|v| v.get("boot")).and_then(|v| v.as_u64()))
        .unwrap_or(0);

    // Preserve the status-only display for legacy servers. A deployed
    // world's missing readiness response or explicit closure cannot be
    // overridden by an older, still available status snapshot.
    let deployment = health.as_ref().and_then(|h| h.get("deployment"));
    let holding = deployment.is_some_and(|d| d["holding"] == true);
    let closed = status.as_ref().is_some_and(|s| s["admission_open"] == false);
    let is_ready = !closed && !holding && ready.as_ref()
        .and_then(|r| r["ready"].as_bool())
        .unwrap_or(deployment.is_none() && ready.is_none() && status.is_some());
    let phase = ready
        .as_ref()
        .and_then(|v| v.get("phase"))
        .and_then(|v| v.as_str())
        .filter(|p| is_ready || *p != "ready")
        .unwrap_or(if is_ready { "ready" } else if holding { "verifying" } else { "booting" })
        .to_string();
    let players = ready
        .as_ref()
        .and_then(|v| v.get("players"))
        .and_then(|v| v.as_u64())
        .or_else(|| {
            status
                .as_ref()
                .and_then(|v| v.get("players"))
                .and_then(|v| v.as_u64())
        })
        .unwrap_or(0);
    let tick = ready
        .as_ref()
        .and_then(|v| v.get("tick"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let tick_lag_ms = ready
        .as_ref()
        .and_then(|v| v.get("tick_lag_ms"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let world_name = status
        .as_ref()
        .and_then(|v| v.get("name"))
        .and_then(|v| v.as_str())
        .map(str::to_string);

    // A partial or legacy response can still drive the display. Only a complete
    // set of consistent probes from the managed process can authorize a swap.
    let readiness_verified = match (&health, &ready, &status, pid) {
        (Some(h), Some(r), Some(s), Some(pid)) => {
            h["status"] == "ok" && h["pid"].as_u64() == Some(u64::from(pid))
                && boot > 0 && h["boot"].as_u64() == Some(boot) && s["boot"].as_u64() == Some(boot)
                && is_ready && r["ready"] == true && tick > 0
        }
        _ => false,
    };
    let idle_verified = readiness_verified
        && ready.as_ref().is_some_and(|r| r["players"].as_u64() == Some(0))
        && status.as_ref().is_some_and(|s| s["players"].as_u64() == Some(0));
    let deploy = deployment
        .filter(|v| v["protocol"] == dmrun_core::deployment::PROTOCOL && v["holding"] == false);
    Some(LiveTelemetry {
        readiness_verified,
        idle_verified,
        epoch: deploy.and_then(|v| v["epoch"].as_u64()),
        serial: deploy.and_then(|v| v["serial"].as_u64()),
        admission_idle: deploy.and_then(|v| v["idle"].as_bool()),
        last_drain_result: deploy.and_then(|v| Some((v["plan"].as_u64()?, v["result"].as_str()?.to_owned()))),
        save_warnings: deploy.and_then(|v| v["save_warnings"].as_u64()),
        runtime_errors: deploy.and_then(|v| v["runtime_errors"].as_u64()),
        round: deploy.and_then(|v| v.get("round")).filter(|v| v.is_object()).cloned(),
        online: true,
        ready: is_ready,
        phase,
        players,
        tick,
        tick_lag_ms,
        uptime_secs,
        boot,
        world_name,
        sampled_at_ms: now_ms(),
        raw_status: status,
    })
}

fn get_json_opt(agent: &ureq::Agent, url: &str) -> Option<serde_json::Value> {
    let resp = match agent.get(url).call() {
        Ok(r) if (200..300).contains(&r.status()) => r,
        // The runtime returns 503 while booting or shutting down. Preserve
        // its phase for the UI without trusting error responses for a restart.
        Err(ureq::Error::Status(503, r)) if url.ends_with("/readyz") => {
            let body: serde_json::Value = serde_json::from_str(&r.into_string().ok()?).ok()?;
            return Some(serde_json::json!({"ready": false, "phase": body["phase"],
                "players": body["players"], "tick": body["tick"]}));
        }
        _ => return None,
    };
    let text = resp.into_string().ok()?;
    serde_json::from_str(&text).ok()
}

fn find_latest_runtime_log(logs_dir: &Path) -> Option<PathBuf> {
    if !logs_dir.is_dir() {
        return None;
    }
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    let mut stack = vec![(logs_dir.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > 4 {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let Some(name_s) = name.to_str() else {
                continue;
            };
            if path.is_dir() {
                stack.push((path, depth + 1));
            } else if path.is_file() && name_s.contains("runtime") && name_s.ends_with(".log") {
                if let Ok(mtime) = entry.metadata().and_then(|m| m.modified()) {
                    if best.as_ref().is_none_or(|(t, _)| mtime > *t) {
                        best = Some((mtime, path));
                    }
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn parent_reboot_requires_an_accepted_child_and_a_distinct_exit() {
        let restart = Some(REBOOT_REQUESTED);
        assert!(can_resume_reboot(restart, true, false, true));
        assert!(!can_resume_reboot(restart, false, false, true));
        assert!(!can_resume_reboot(restart, true, true, true));
        assert!(!can_resume_reboot(restart, true, false, false));
        for code in [None, Some(0), Some(1), Some(DRAINED)] {
            assert!(!can_resume_reboot(code, true, false, true));
        }
    }

    #[test]
    fn confirmed_idle_requires_two_fresh_consistent_samples_from_the_managed_world() {
        use serde_json::json;
        let health = json!({"status":"ok","pid":42,"boot":800});
        let ready = json!({"ready":true,"players":0,"tick":51});
        let status = json!({"players":0,"boot":800});
        let sample = |h, r, s| decode_telemetry(h, r, s, Some(42)).unwrap();
        let mut prev = sample(Some(health.clone()), Some(ready.clone()), Some(status.clone()));
        prev.sampled_at_ms = 10_000;
        assert!(prev.idle_verified);
        let mut next = prev.clone();
        next.sampled_at_ms += 3_000;
        assert!(!confirmed_idle(&prev, &next));
        next.tick += 1;
        assert!(confirmed_idle(&prev, &next));
        let saved = serde_json::to_value(&prev).unwrap();
        assert!(saved.get("idle_verified").is_none());
        let restored = serde_json::from_value(saved).unwrap();
        assert!(!confirmed_idle(&restored, &next));
        next.boot += 1;
        assert!(!confirmed_idle(&prev, &next));
        next.boot = prev.boot;
        next.sampled_at_ms += 20_000;
        assert!(!confirmed_idle(&prev, &next));
        for (h, r, s) in [
            (None, Some(ready.clone()), Some(status.clone())),
            (Some(health.clone()), None, Some(status.clone())),
            (Some(health.clone()), Some(ready.clone()), None),
            (Some(json!({"status":"ok","pid":99,"boot":800})), Some(ready.clone()), Some(status.clone())),
            (Some(health.clone()), Some(ready.clone()), Some(json!({"players":0,"boot":801}))),
            (Some(health.clone()), Some(ready.clone()), Some(json!({"players":2,"boot":800}))),
            (Some(health.clone()), Some(ready.clone()), Some(json!({"boot":800}))),
            (Some(health.clone()), Some(json!({"ready":true,"tick":52})), Some(status.clone())),
            (Some(health.clone()), Some(json!({"ready":false,"players":0,"tick":52})), Some(status.clone())),
            (Some(health.clone()), Some(json!({"ready":true,"players":1,"tick":52})), Some(status.clone())),
            (Some(health.clone()), Some(json!({"ready":true,"players":0,"tick":0})), Some(status.clone())),
        ] {
            let current = sample(h, r, s);
            assert!(!current.idle_verified, "{current:?}");
        }
    }

    #[test]
    fn recovery_needs_live_identity_and_progress_even_when_status_looks_ready() {
        use serde_json::json;
        let health = json!({"status":"ok","pid":42,"boot":800,"deployment":{
            "protocol":PROTOCOL,"epoch":9,"holding":false,"runtime_errors":0,"save_warnings":0
        }});
        let status = json!({"boot":800,"players":1});
        let ready = json!({"ready":true,"tick":31,"players":1});
        let sample = |h, r, s| decode_telemetry(h, r, s, Some(42)).unwrap();
        let legacy = sample(None, None, Some(status.clone()));
        assert!(legacy.ready && !legacy.readiness_verified);
        let mut held = health.clone();
        held["deployment"]["holding"] = json!(true);
        let closed = json!({"boot":800,"players":0,"admission_open":false});
        for (h, r, s) in [
            (None, None, closed.clone()),
            (Some(held.clone()), None, status.clone()),
            (Some(held), Some(ready.clone()), status.clone()),
            (Some(health.clone()), None, status.clone()),
            (Some(health.clone()), Some(json!({"ready":true,"players":0,"tick":31})), closed),
        ] {
            let t = sample(h, r, Some(s));
            assert!(!t.ready && !t.readiness_verified && !t.idle_verified && t.phase != "ready");
        }
        let mut prev = sample(Some(health.clone()), Some(ready.clone()), Some(status.clone()));
        prev.sampled_at_ms = 10_000;
        let mut next = prev.clone();
        next.sampled_at_ms += 3_000;
        assert!(!confirmed_recovery(&prev, &next));
        next.tick += 1;
        assert!(confirmed_recovery(&prev, &next));
        assert!(!confirmed_idle(&prev, &next));
        let saved = serde_json::to_value(&prev).unwrap();
        assert!(saved.get("readiness_verified").is_none());
        assert!(!confirmed_recovery(&serde_json::from_value(saved).unwrap(), &next));
        for mut bad in [
            sample(Some(json!({"status":"ok","pid":99,"boot":800,"deployment":health["deployment"]})),
                Some(ready.clone()), Some(status.clone())),
            sample(Some(health.clone()), Some(ready.clone()), Some(json!({"boot":801}))),
            sample(Some(health.clone()), Some(ready.clone()), None),
            sample(Some(json!({"status":"ok","pid":42,"boot":800})), Some(ready), Some(status)),
        ] {
            bad.sampled_at_ms = prev.sampled_at_ms;
            assert!(!confirmed_recovery(&bad, &next));
        }
        let mut bad = next.clone();
        bad.runtime_errors = Some(1);
        assert!(!confirmed_recovery(&prev, &bad));
        next.epoch = Some(10);
        assert!(!confirmed_recovery(&prev, &next));
    }

    #[test]
    fn log_hub_caps_at_2000_and_broadcasts_to_subscribers() {
        let hub = LogHub::new();
        for i in 1..=2050 {
            hub.push("stdout", format!("line-{i}"));
        }
        let snap = hub.snapshot(0, 0);
        assert_eq!(snap.len(), 2000);
        assert_eq!(snap.first().unwrap().text, "line-51");
        assert_eq!(snap.last().unwrap().text, "line-2050");

        let (backlog, rx) = hub.subscribe(5, 0);
        assert_eq!(backlog.len(), 5);
        assert_eq!(backlog.last().unwrap().text, "line-2050");

        hub.push("stderr", "live-event".into());
        let received = rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(received.stream, "stderr");
        assert_eq!(received.text, "live-event");
        assert_eq!(received.seq, 2051);
    }

    #[test]
    fn standby_metrics_are_loopback_only_and_do_not_authorize_readiness() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let mut config: InstanceConfig = serde_json::from_value(serde_json::json!({
            "id":"test", "name":"Test", "http_port":server.server_addr().to_ip().unwrap().port(),
            "extra_env":{"DMRUN_METRICS_TOKEN":"metrics-only"}, "admin_token":"private"
        })).unwrap();
        let worker = thread::spawn(move || {
            let req = server.recv_timeout(Duration::from_secs(3)).unwrap().unwrap();
            assert_eq!(req.url(), "/metrics");
            assert!(req.headers().iter().any(|h|
                h.field.equiv("Authorization") && h.value.as_str() == "Bearer metrics-only"));
            req.respond(tiny_http::Response::from_string(
                "# TYPE dmrun_warm_standby_state gauge\ndmrun_warm_standby_state 2\ndmrun_warm_standby_bytes 500\ndmrun_up 1\n"
            )).unwrap();
        });
        let mut sample = LiveTelemetry::default();
        supplement_standby(&ureq::agent(), &config, &mut sample);
        worker.join().unwrap();
        assert_eq!(sample.raw_status, Some(serde_json::json!({
            "warm_standby_state":2, "warm_standby_bytes":500
        })));
        assert!(!sample.ready && !sample.readiness_verified && !sample.idle_verified);
        config.bind_addr = "example.org".into();
        assert!(round_http_base(&config).is_none());
    }

    #[test]
    fn prewarm_uses_run_parser_inputs_only_and_respects_cache_overrides() {
        let mut cfg: InstanceConfig = serde_json::from_value(serde_json::json!({
            "id":"test", "name":"Test", "lenient":false, "defines":["BASE=1"],
            "extra_args":["--config","first.toml","--config=active.toml","-D","BASE=2","-DBROKEN",
                          "--no-lenient","--allow-parse-errors","--hub-token","private","--watch"],
            "extra_env":{"DMRUN_LENIENT":"0","DMRUN_CACHE":"1","DMRUN_CACHE_DIR":"cache",
                         "DMRUN_READY_WHEN":"Stage.ready=1","CUSTOM":"private"},
            "admin_token":"private"
        })).unwrap();
        let build = |cfg: &InstanceConfig| build_prewarm_command(Path::new("dmrun"), Path::new("game"), cfg);
        let cmd = build(&cfg).unwrap();
        let args: Vec<_> = cmd.get_args().map(|arg| arg.to_str().unwrap()).collect();
        assert_eq!(args[0], "prewarm");
        assert_eq!(Path::new(args[1]), Path::new("game").join("tgstation.dme"));
        assert_eq!(&args[2..], [
            "-D", "BASE=1", "--config", "first.toml", "--config=active.toml",
            "-D", "BASE=2", "-DBROKEN", "--no-lenient", "--allow-parse-errors",
        ]);
        let envs: HashMap<_, _> = cmd.get_envs()
            .map(|(k, v)| (k.to_str().unwrap(), v.unwrap().to_str().unwrap()))
            .collect();
        assert_eq!(envs, HashMap::from([
            ("DMRUN_CACHE", "1"), ("DMRUN_CACHE_DIR", "cache"), ("DMRUN_LENIENT", "0"),
            ("DMRUN_READY_WHEN", "Stage.ready=1")
        ]));
        cfg.extra_args.push("--no-cache".into());
        assert!(!cache_enabled(&cfg));
        assert!(build(&cfg).is_err());
        cfg.extra_args.pop();
        cfg.extra_env.insert("DMRUN_CACHE".into(), "0".into());
        assert!(!cache_enabled(&cfg));
        cfg.extra_env.insert("DMRUN_CACHE".into(), "1".into());
        cfg.extra_args.push("--config".into());
        assert!(build(&cfg).is_err());
    }

    #[test]
    fn build_run_command_wires_flags_defines_and_env() {
        let cfg = InstanceConfig {
            id: "nova".into(),
            name: "Nova Sector".into(),
            repo_url: String::new(),
            branch: "master".into(),
            dme_path: "tgstation.dme".into(),
            worktree_dir: None,
            auto_pull_interval_mins: 0,
            auto_deploy_mode: "round_end".into(),
            webhook_secret: "sec".into(),
            http_port: 8390,
            bind_addr: "0.0.0.0".into(),
            byond_native_port: Some(8392),
            byond_topic_port: Some(8393),
            lenient: true,
            fast_init: true,
            no_cache: true,
            hot_reload: true,
            hot_reload_watch: true,
            hot_reload_interval_ms: 1000,
            replay_enabled: true,
            replay_publish: true,
            replay_include_chat: true,
            replay_include_statpanel: true,
            replay_include_inputs: false,
            replay_record_hz: 5,
            replay_keyframe_secs: 15,
            replay_max_disk_mib: 4096,
            replay_max_rounds: 50,
            defines: vec!["CBT".into(), "UNIT_TESTS=0".into()],
            auth_mode: "pubkey".into(),
            server_name: "Nova HRP".into(),
            server_desc: "Heavy RP".into(),
            server_region: "AP".into(),
            server_tags: vec!["HRP".into(), "zh".into()],
            public_url: "https://nova.example".into(),
            hub_url: "https://hub.dmrun.org".into(),
            hub_public_key: "abc123".into(),
            admin_token: "adm-secret".into(),
            auto_start: false,
            auto_restart: true,
            external_managed: false,
            systemd_unit: None,
            extra_args: vec!["--behind-proxy".into()],
            extra_env: BTreeMap::from([("CUSTOM_VAR".into(), "42".into())]),
            build_command: Vec::new(),
            external_storage: BTreeMap::new(),
            runtime_generated: Vec::new(),
        };

        let cmd = build_run_command(Path::new("/usr/bin/dmrun"), Path::new("/srv/nova"), &cfg);
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args.contains(&"run".into()));
        let expected_dme = Path::new("/srv/nova")
            .join("tgstation.dme")
            .to_string_lossy()
            .into_owned();
        assert!(args.contains(&expected_dme), "missing {expected_dme} in {args:?}");
        assert!(args.contains(&"--http".into()));
        assert!(args.contains(&"8390".into()));
        assert!(args.contains(&"--byond-native".into()));
        assert!(args.contains(&"8392".into()));
        assert!(args.contains(&"--byond-topic".into()));
        assert!(args.contains(&"8393".into()));
        assert!(args.contains(&"--lenient".into()));
        assert!(args.contains(&"--fast-init".into()));
        assert!(args.contains(&"--no-cache".into()));
        assert!(args.contains(&"--watch".into()));
        assert!(args.contains(&"CBT".into()));
        assert!(args.contains(&"--auth-mode".into()));
        assert!(args.contains(&"pubkey".into()));
        assert!(args.contains(&"--behind-proxy".into()));

        let envs: HashMap<String, String> = cmd
            .get_envs()
            .filter_map(|(k, v)| {
                Some((
                    k.to_string_lossy().into_owned(),
                    v?.to_string_lossy().into_owned(),
                ))
            })
            .collect();
        assert_eq!(envs.get("DMRUN_SERVER_NAME").map(String::as_str), Some("Nova HRP"));
        assert_eq!(envs.get("DMRUN_SERVER_TAGS").map(String::as_str), Some("HRP,zh"));
        assert_eq!(envs.get("DMRUN_ADMIN_TOKEN").map(String::as_str), Some("adm-secret"));
        assert_eq!(envs.get("DMRUN_HUB_PUBLIC_KEY").map(String::as_str), Some("abc123"));
        assert_eq!(envs.get("CUSTOM_VAR").map(String::as_str), Some("42"));
        assert_eq!(envs.get("DMRUN_REPLAY_INPUTS"), None);

        let mut opt_in_cfg = cfg;
        opt_in_cfg.replay_include_inputs = true;
        let cmd_in = build_run_command(Path::new("/usr/bin/dmrun"), Path::new("/srv/nova"), &opt_in_cfg);
        let envs_in: HashMap<String, String> = cmd_in
            .get_envs()
            .filter_map(|(k, v)| {
                Some((
                    k.to_string_lossy().into_owned(),
                    v?.to_string_lossy().into_owned(),
                ))
            })
            .collect();
        assert_eq!(envs_in.get("DMRUN_REPLAY_INPUTS").map(String::as_str), Some("1"));
    }
}
