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
mod handoff;
mod release;
#[cfg(target_os = "linux")]
mod prewarm;
pub use build::{BuildOutcome, BuildResult};
use release::{Binary, Plan};

const MAX_LOG_LINES: usize = 2_000;
const STOP_GRACE_MS: u64 = 12_000;
const ENGINE_PREWARM_GATE_TIMEOUT: Duration = Duration::from_secs(300);
const ENGINE_SHADOW_BOOT_TIMEOUT_SECS: u64 = 120;
const ENGINE_SHADOW_BOOT_KILL_GRACE: Duration = Duration::from_secs(15);

/// Returned when the pre-flip shadow-boot gate sees DM runtime errors on BOTH
/// the newly staged engine and the currently running engine for the same live
/// checkout. Studio defers the engine swap (never draining the live server)
/// without permanently blacklisting an innocent engine binary.
#[derive(Debug)]
pub struct LiveCheckoutShadowDeferral(pub String);

impl std::fmt::Display for LiveCheckoutShadowDeferral {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LiveCheckoutShadowDeferral {}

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

    /// Return the persisted Last-Known-Good engine binary if it still exists on disk.
    /// Used as a secondary rollback fallback if the previously running binary directory
    /// vanished from disk during a long round.
    fn last_known_good_binary(&self) -> Option<EngineBinaryInfo> {
        None
    }

    /// Invoked after an engine-only activation rollback succeeds cleanly (`runtime_errors == 0`
    /// on the restored previous engine), confirming that `broken` regressed relative to `restored`.
    /// Reverts active engine links back to `restored` and blacklists `broken` so subsequent
    /// restarts or Studio updates do not relaunch the broken engine.
    fn record_activation_regression(
        &self,
        _instance_id: &str,
        _broken: &EngineBinaryInfo,
        _restored: &EngineBinaryInfo,
    ) -> anyhow::Result<Option<String>> {
        Ok(None)
    }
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
    exited: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    binary: Binary,
    // The monitor may outlive an explicit stop. Detach its copy only
    // after the supervised process has exited, or transfer it directly
    // through activation and rollback.
    workspace: Mutex<Option<Arc<WorkspaceLock>>>,
    plan: Mutex<Option<Plan>>,
    // Held outside the deployment lock, so cancellation can wait for
    // a telemetry sample without queueing behind a real deployment.
    polling: Mutex<()>,
    accepted: AtomicBool,
    /// True once this process generation has confirmed `ready: true` at least once.
    ever_ready: AtomicBool,
    /// Ensures `EngineLkgHook::record_healthy_engine` is invoked at most once per generation.
    lkg_recorded: AtomicBool,
    #[cfg(unix)]
    handoff: Mutex<Option<handoff::HandoffRuntime>>,
    #[cfg(unix)]
    control_sock: Mutex<Option<std::os::unix::net::UnixStream>>,
}

impl ManagedChild {
    pub(super) fn is_alive(&self) -> bool {
        if self.exited.load(Ordering::Acquire) {
            return false;
        }
        let mut guard = self.child.lock().unwrap();
        match guard.as_mut() {
            Some(ch) => matches!(ch.try_wait(), Ok(None)),
            None => {
                #[cfg(unix)]
                {
                    self.handoff.lock().unwrap().is_some()
                        && handoff::try_reap_pid(self.pid).is_none()
                }
                #[cfg(not(unix))]
                {
                    false
                }
            }
        }
    }
}

// Never treat the Windows handoff as a crash, a successful drain, or
// permission to relaunch a held/uncertain candidate with admission open.
fn can_resume_reboot(code: Option<i32>, supervised: bool, stopped: bool, accepted: bool) -> bool {
    supervised && code == Some(REBOOT_REQUESTED) && !stopped && accepted
}

/// Hook allowing `Supervisor` to hand off to Studio self-replacement right at the
/// round boundary (after an exiting managed child has stopped and BEFORE spawning the
/// next round), avoiding a redundant cold boot that would immediately be killed when
/// Studio replaces itself.
pub trait RoundSwapHandoffHook: Send + Sync {
    fn can_handoff(&self, exiting_id: &str) -> bool;
    fn trigger_handoff(&self, exiting_id: &str);
}

/// Create a durable per-instance temporary directory `<instance_dir>/tmp`
/// outside `/tmp` and prune stale files from prior runs on fresh spawn.
/// Never called during live child re-adoption.
pub(super) fn prepare_child_tmpdir(instance_dir: &Path) -> anyhow::Result<PathBuf> {
    let child_tmp = instance_dir.join("tmp");
    if let Ok(meta) = child_tmp.symlink_metadata() {
        anyhow::ensure!(
            meta.file_type().is_dir() && !meta.file_type().is_symlink(),
            "redirected or non-directory Studio child tmpdir {}",
            child_tmp.display()
        );
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(&child_tmp)
                .with_context(|| format!("create child tmpdir {}", child_tmp.display()))?;
        }
        #[cfg(not(unix))]
        {
            std::fs::create_dir(&child_tmp)
                .with_context(|| format!("create child tmpdir {}", child_tmp.display()))?;
        }
    }
    let canonical = child_tmp
        .canonicalize()
        .with_context(|| format!("canonicalize child tmpdir {}", child_tmp.display()))?;
    anyhow::ensure!(
        canonical.is_dir() && canonical == child_tmp,
        "redirected Studio child tmpdir {}",
        child_tmp.display()
    );
    if let Ok(entries) = std::fs::read_dir(&child_tmp) {
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                let _ = std::fs::remove_dir_all(&path);
            } else {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    Ok(child_tmp)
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
    handoff_hook: RwLock<Option<Arc<dyn RoundSwapHandoffHook>>>,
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
            handoff_hook: RwLock::new(None),
            verified_engine_sha256s: RwLock::new(HashSet::new()),
            boot_rollback_attempted: Mutex::new(HashMap::new()),
            next_gen: AtomicU64::new(1),
            shutdown,
        }
    }

    pub fn set_lkg_hook(&self, hook: Arc<dyn EngineLkgHook>) {
        *self.lkg_hook.write().unwrap() = Some(hook);
    }

    pub fn set_handoff_hook(&self, hook: Arc<dyn RoundSwapHandoffHook>) {
        *self.handoff_hook.write().unwrap() = Some(hook);
    }

    fn can_handoff_to_studio(&self, exiting_id: &str) -> bool {
        let hook = self.handoff_hook.read().unwrap().clone();
        hook.is_some_and(|h| h.can_handoff(exiting_id))
    }

    fn trigger_handoff_to_studio(&self, exiting_id: &str) {
        let hook = self.handoff_hook.read().unwrap().clone();
        if let Some(h) = hook {
            h.trigger_handoff(exiting_id);
        }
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

    pub(super) fn lkg_binary(&self) -> Option<EngineBinaryInfo> {
        self.lkg_hook
            .read()
            .unwrap()
            .as_ref()
            .and_then(|hook| hook.last_known_good_binary())
    }

    pub(super) fn notify_engine_activation_regression(
        &self,
        instance_id: &str,
        broken: &Binary,
        restored: &Binary,
    ) {
        let Some(hook) = self.lkg_hook.read().unwrap().clone() else {
            return;
        };
        let broken_info = EngineBinaryInfo {
            path: broken.path.clone(),
            sha256: broken.sha256.clone(),
        };
        let restored_info = EngineBinaryInfo {
            path: restored.path.clone(),
            sha256: restored.sha256.clone(),
        };
        match hook.record_activation_regression(instance_id, &broken_info, &restored_info) {
            Ok(Some(msg)) => {
                eprintln!("[studio][rollback] {msg}");
                self.push_studio_log(instance_id, msg);
            }
            Ok(None) => {}
            Err(err) => {
                let msg = format!(
                    "[studio][rollback] failed to demote regressed engine for '{instance_id}': {err:#}"
                );
                eprintln!("{msg}");
                self.push_studio_log(instance_id, msg);
            }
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

    pub(crate) fn running_binary_path(&self, id: &str) -> Option<PathBuf> {
        self.processes
            .lock()
            .unwrap()
            .get(id)
            .map(|m| m.binary.path.clone())
    }

    /// Canonicalized release directories for all currently running managed instances.
    /// Used by `PlatformUpdater::prune_old_releases()` so a long-running round never
    /// loses its pinned rollback executable on disk.
    pub(crate) fn running_binary_dirs(&self) -> Vec<PathBuf> {
        self.processes
            .lock()
            .unwrap()
            .values()
            .filter_map(|m| {
                let canon = std::fs::canonicalize(&m.binary.path)
                    .unwrap_or_else(|_| m.binary.path.clone());
                canon
                    .parent()
                    .map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()))
            })
            .collect()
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

    #[cfg(test)]
    pub(crate) fn register_test_running(&self, id: &str, worktree: &Path) {
        let workspace = lock_checkout(worktree, false).unwrap();
        let managed = Arc::new(ManagedChild {
            #[cfg(windows)]
            job: Mutex::new(None),
            generation: self.next_gen.fetch_add(1, Ordering::Relaxed),
            pid: 4242,
            stop_requested: Arc::new(AtomicBool::new(false)),
            exited: Arc::new(AtomicBool::new(false)),
            child: Arc::new(Mutex::new(None)),
            binary: Binary {
                path: PathBuf::from("test-dmrun"),
                sha256: "active-engine-sha".to_string(),
            },
            workspace: Mutex::new(Some(workspace)),
            plan: Mutex::default(),
            polling: Mutex::default(),
            accepted: AtomicBool::new(true),
            ever_ready: AtomicBool::new(true),
            lkg_recorded: AtomicBool::new(true),
            #[cfg(unix)]
            handoff: Mutex::new(None),
            #[cfg(unix)]
            control_sock: Mutex::new(None),
        });
        self.processes.lock().unwrap().insert(id.to_string(), managed);
    }

    #[cfg(test)]
    pub(crate) fn register_test_running_with_binary(&self, id: &str, worktree: &Path, bin: &Path) {
        let workspace = lock_checkout(worktree, false).unwrap();
        let binary = Binary::pin(bin).unwrap();
        let managed = Arc::new(ManagedChild {
            #[cfg(windows)]
            job: Mutex::new(None),
            generation: self.next_gen.fetch_add(1, Ordering::Relaxed),
            pid: 4242,
            stop_requested: Arc::new(AtomicBool::new(false)),
            exited: Arc::new(AtomicBool::new(false)),
            child: Arc::new(Mutex::new(None)),
            binary,
            workspace: Mutex::new(Some(workspace)),
            plan: Mutex::default(),
            polling: Mutex::default(),
            accepted: AtomicBool::new(true),
            ever_ready: AtomicBool::new(true),
            lkg_recorded: AtomicBool::new(true),
            #[cfg(unix)]
            handoff: Mutex::new(None),
            #[cfg(unix)]
            control_sock: Mutex::new(None),
        });
        self.processes.lock().unwrap().insert(id.to_string(), managed);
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

    /// True if any instance OTHER than `exclude_id` holds an active deployment lock.
    pub fn has_other_active_deployment_lock(&self, exclude_id: &str) -> bool {
        let locks: Vec<Arc<Mutex<()>>> = self
            .deployments
            .lock()
            .unwrap()
            .iter()
            .filter(|(id, _)| id.as_str() != exclude_id)
            .map(|(_, lock)| Arc::clone(lock))
            .collect();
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
        self.wait_unmanaged(&rec.config, Duration::from_millis(500))?;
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
        super::store::validate_ss14_ports(&launch)?;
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
            .env_remove("DMRUN_INHERITED_NATIVE_LISTENER")
            .env("DMRUN_DEPLOY_CHANNEL", PROTOCOL)
            .env_remove(dmrun_core::deployment::DEPLOY_SOCKET)
            .env_remove("DMRUN_DEPLOY_HOLD");
        if let Some(plan) = hold { cmd.env("DMRUN_DEPLOY_HOLD", plan.to_string()); }

        // Isolate managed game child temporary files in Studio's durable per-instance
        // state directory (`<instance_dir>/tmp`) so children never inherit Studio's
        // systemd `PrivateTmp` mount and survive zero-downtime Studio restarts.
        let inst_dir = self.store.instance_dir(instance_id).ok();
        let child_tmp = inst_dir
            .as_deref()
            .and_then(|dir| match prepare_child_tmpdir(dir) {
                Ok(tmp) => Some(tmp),
                Err(err) => {
                    eprintln!(
                        "[studio] failed to prepare isolated tmpdir for '{instance_id}': {err:#}"
                    );
                    None
                }
            });
        if let Some(ref tmp) = child_tmp {
            #[cfg(unix)]
            cmd.env("TMPDIR", tmp);
            #[cfg(windows)]
            cmd.env("TEMP", tmp).env("TMP", tmp);
        }
        #[cfg(unix)]
        let isolated_tmpdir = child_tmp
            .as_deref()
            .is_some_and(handoff::is_isolated_tmpdir_path);

        #[cfg(unix)]
        let unix_handoff_setup = (|| -> Option<(PathBuf, PathBuf, PathBuf)> {
            let inst_dir = inst_dir.as_deref()?;
            let sock_path = handoff::socket_path_for_ticket(inst_dir, &ticket)?;
            let stdout_log = inst_dir.join("console-stdout.log");
            let stderr_log = inst_dir.join("console-stderr.log");
            let out_file = handoff::open_console_log(&stdout_log).ok()?;
            let err_file = handoff::open_console_log(&stderr_log).ok()?;
            cmd.env(dmrun_core::deployment::DEPLOY_SOCKET, &sock_path)
                .stdin(Stdio::piped())
                .stdout(Stdio::from(out_file))
                .stderr(Stdio::from(err_file));
            Some((sock_path, stdout_log, stderr_log))
        })();
        #[cfg(unix)]
        if unix_handoff_setup.is_none() {
            cmd.stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
        }
        #[cfg(not(unix))]
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let hub = self.log_hub(instance_id);
        hub.push(
            "studio",
            format!(
                "starting {} (dme={}, http={}:{}{})",
                launch.id,
                launch.dme_path,
                launch.bind_addr,
                launch.http_port,
                launch
                    .ss14_port
                    .filter(|&p| p > 0)
                    .map(|p| format!(", ss14={p}"))
                    .unwrap_or_default()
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
        let exited = Arc::new(AtomicBool::new(false));
        let child_slot = Arc::new(Mutex::new(Some(child)));
        let started_at = now_ms();

        #[cfg(unix)]
        let (handoff_runtime, tail_logs) = match unix_handoff_setup {
            Some((socket_path, stdout_log, stderr_log)) => {
                let out_off = Arc::new(AtomicU64::new(0));
                let err_off = Arc::new(AtomicU64::new(0));
                let rt = handoff::HandoffRuntime {
                    ticket: ticket.clone(),
                    socket_path,
                    started_at_ms: started_at,
                    stdout_log: stdout_log.clone(),
                    stdout_offset: Arc::clone(&out_off),
                    stderr_log: stderr_log.clone(),
                    stderr_offset: Arc::clone(&err_off),
                    control_socket_ready: AtomicBool::new(false),
                    isolated_tmpdir,
                    private_tmp_warned: AtomicBool::new(false),
                    monitor_connected: Arc::new(AtomicBool::new(false)),
                    pong: Arc::new((Mutex::new(0), std::sync::Condvar::new())),
                };
                (Some(rt), Some((stdout_log, out_off, stderr_log, err_off)))
            }
            None => (None, None),
        };

        let managed = Arc::new(ManagedChild {
            #[cfg(windows)]
            job: Mutex::new(Some(job)),
            generation,
            pid,
            stop_requested: stop_requested.clone(),
            exited: Arc::clone(&exited),
            child: child_slot.clone(),
            binary: binary.clone(),
            workspace: Mutex::new(Some(workspace)),
            plan: Mutex::default(),
            polling: Mutex::default(),
            accepted: AtomicBool::new(hold.is_none()),
            ever_ready: AtomicBool::new(false),
            lkg_recorded: AtomicBool::new(false),
            #[cfg(unix)]
            handoff: Mutex::new(handoff_runtime),
            #[cfg(unix)]
            control_sock: Mutex::new(None),
        });

        {
            let mut map = self.processes.lock().unwrap();
            map.insert(instance_id.to_string(), managed.clone());
        }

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

        #[cfg(unix)]
        if let Some((stdout_log, out_off, stderr_log, err_off)) = tail_logs {
            handoff::spawn_log_tailer(
                stdout_log,
                "stdout",
                Arc::clone(&hub),
                out_off,
                Arc::clone(&exited),
                Arc::clone(&self.shutdown),
                instance_id,
            );
            handoff::spawn_log_tailer(
                stderr_log,
                "stderr",
                Arc::clone(&hub),
                err_off,
                Arc::clone(&exited),
                Arc::clone(&self.shutdown),
                instance_id,
            );
        }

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
                    if exited.load(Ordering::Acquire) {
                        return;
                    }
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

                exited.store(true, Ordering::Release);
                #[cfg(windows)]
                managed.job.lock().unwrap().take();
                #[cfg(unix)]
                {
                    *managed.control_sock.lock().unwrap() = None;
                    if let Some(rt) = managed.handoff.lock().unwrap().as_ref() {
                        let _ = std::fs::remove_file(&rt.socket_path);
                    }
                }
                let code = exit_status.and_then(|s| s.code());
                sup.handle_child_exit(&id_owned, &managed, &hub_watch, code, reboot_config);
            });

        Ok(pid)
    }

    fn handle_child_exit(
        self: &Arc<Self>,
        id_owned: &str,
        managed: &Arc<ManagedChild>,
        hub_watch: &Arc<LogHub>,
        code: Option<i32>,
        reboot_config: Option<InstanceConfig>,
    ) {
        let generation = managed.generation;
        let pid = managed.pid;
        // Do not take a pending restart from a checkout being replaced.
        let deployment = self.deployment_lock(id_owned);
        let _guard = deployment.lock().unwrap();
        // Remove from active table only if we are still the active generation.
        let removed_self = {
            let mut map = self.processes.lock().unwrap();
            let matches_gen = map
                .get(id_owned)
                .is_some_and(|m| m.generation == generation);
            if matches_gen {
                map.remove(id_owned);
                true
            } else {
                false
            }
        };
        if !removed_self {
            return;
        }

        let Some(workspace) = managed.workspace.lock().unwrap().take() else { return };
        let was_stopped = managed.stop_requested.load(Ordering::Relaxed)
            || self.shutdown.load(Ordering::Relaxed);
        let mut plan = managed.plan.lock().unwrap().take();
        let authorized = !was_stopped && code == Some(DRAINED)
            && plan.as_ref().is_some_and(|p| p.sent.is_some() || p.round_end_armed);
        let accepted = managed.accepted.load(Ordering::Acquire);
        let ever_ready = managed.ever_ready.load(Ordering::Acquire);
        let reboot = can_resume_reboot(code, reboot_config.is_some(), was_stopped, accepted);
        let crashed = !was_stopped && !authorized && !reboot && code != Some(0);
        let auto_restart = self.store.mutate_record(id_owned, true, |r| {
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
        if was_stopped || self.shutdown.load(Ordering::Relaxed) { return; }
        if reboot {
            // This is a game-requested new round even when automatic
            // crash recovery is disabled. Only the old image may run.
            let result = (|| -> anyhow::Result<()> {
                auto_restart?;
                anyhow::ensure!(self.allow_restart(id_owned), "reboot limit reached");
                let pid = self.start_generation(id_owned, Some(managed.binary.clone()),
                    None, workspace, reboot_config)?;
                if let Some(mut pending) = plan {
                    // No drain was confirmed. Discard its timestamp and
                    // require two *new* idle samples before another attempt.
                    pending.sent = None;
                    let next = self.processes.lock().unwrap().get(id_owned).cloned()
                        .context("missing replacement process")?;
                    anyhow::ensure!(next.pid == pid, "replacement process changed");
                    self.store.mutate_record(id_owned, true, |r| {
                        r.runtime.pending_deploy = true;
                        r.runtime.deployment.transition("waiting", Some("confirming"));
                    })?;
                    *next.plan.lock().unwrap() = Some(pending);
                }
                Ok(())
            })();
            if let Err(e) = result {
                let _ = self.store.mutate_record(id_owned, true, |r| {
                    r.runtime.pending_deploy = false;
                    r.runtime.deployment.transition("interrupted", Some("reboot_failed"));
                });
                hub_watch.push("studio", format!("managed reboot failed: {e:#}"));
            }
        } else if authorized && auto_restart.is_ok() {
            let plan = plan.take().unwrap();
            let can_defer_to_studio_self_replace = plan.is_engine_only()
                && self
                    .store
                    .get(id_owned)
                    .is_some_and(|r| r.config.auto_start && !r.config.external_managed)
                && self.can_handoff_to_studio(id_owned);
            if can_defer_to_studio_self_replace {
                let persisted = self.store.mutate_record(id_owned, true, |r| {
                    r.runtime.state = "stopped".into();
                    r.runtime.pending_deploy = false;
                    let d = &mut r.runtime.deployment;
                    d.previous_sha256 = Some(managed.binary.sha256.clone());
                    d.plan = None;
                    d.candidate_sha256 = None;
                    d.failed_prewarm_sha256 = None;
                    d.candidate_commit = None;
                    d.base_commit = None;
                    d.retry_held = false;
                    d.transition("active", None);
                });
                if persisted.is_ok() {
                    // Release the workspace lock BEFORE triggering Studio self-replacement
                    // so the restarted Studio can immediately auto-start this instance
                    // once on the newly staged binary with zero wasted rounds.
                    drop(workspace);
                    let msg = format!(
                        "deferring launch of '{id_owned}' until Studio self-replacement completes (reason=round_swap_handoff)"
                    );
                    eprintln!("[studio] {msg}");
                    hub_watch.push("studio", msg);
                    self.trigger_handoff_to_studio(id_owned);
                    return;
                }
            }
            if let Err(e) = self.activate(id_owned, &plan, Some(&managed.binary), workspace) {
                hub_watch.push("studio", format!("activation failed: {e:#}"));
            }
        } else if authorized || (crashed && auto_restart.unwrap_or(false)) {
            if !self.allow_restart(id_owned) {
                if crashed && !ever_ready {
                    if let Some(lkg_binary) = self.try_cold_start_lkg_rollback(
                        id_owned,
                        &managed.binary,
                        &workspace,
                        hub_watch,
                    ) {
                        if let Err(e) = self.start_claimed(
                            id_owned,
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
                if self.shutdown.load(Ordering::Relaxed) { return; }
                thread::sleep(Duration::from_millis(100));
            }
            if let Err(e) = self.start_claimed(id_owned, Some(managed.binary.clone()), None, workspace) {
                hub_watch.push("studio", format!("restart of previous version failed: {e:#}"));
            }
        }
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
        let is_adopted = {
            let mut guard = managed.child.lock().unwrap();
            if let Some(c) = guard.as_mut() {
                if matches!(c.try_wait(), Ok(None)) {
                    unsafe { libc::kill(managed.pid as libc::pid_t, libc::SIGTERM); }
                }
                false
            } else {
                let adopted = managed.handoff.lock().unwrap().is_some();
                if adopted {
                    let _ = handoff::send_socket_stop(&managed);
                    if handoff::try_reap_pid(managed.pid).is_none() {
                        unsafe { libc::kill(managed.pid as libc::pid_t, libc::SIGTERM); }
                    }
                }
                adopted
            }
        };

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
                    None => {
                        #[cfg(unix)]
                        {
                            !is_adopted || handoff::try_reap_pid(managed.pid).is_some()
                        }
                        #[cfg(not(unix))]
                        {
                            true
                        }
                    }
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
                    *guard = None;
                } else {
                    #[cfg(unix)]
                    if is_adopted && handoff::try_reap_pid(managed.pid).is_none() {
                        unsafe { libc::kill(managed.pid as libc::pid_t, libc::SIGKILL); }
                        let kill_deadline = Instant::now() + Duration::from_secs(3);
                        while Instant::now() < kill_deadline
                            && handoff::try_reap_pid(managed.pid).is_none()
                        {
                            thread::sleep(Duration::from_millis(40));
                        }
                    }
                }
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }

        managed.exited.store(true, Ordering::Release);
        #[cfg(unix)]
        {
            if let Some(stream) = managed.control_sock.lock().unwrap().take() {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
            if let Some(rt) = managed.handoff.lock().unwrap().as_ref() {
                rt.monitor_connected.store(false, Ordering::Release);
                rt.pong.1.notify_all();
                let _ = std::fs::remove_file(&rt.socket_path);
            }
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
        let _guard = match lock.try_lock() {
            Ok(guard) => guard,
            Err(_) => {
                const BUSY: &str = "deployment in progress";
                let child = self.processes.lock().unwrap().get(id).cloned().context(BUSY)?;
                let pending = || self.store.get(id)
                    .filter(|r| r.runtime.pid == Some(child.pid) && r.runtime.pending_deploy)
                    .and_then(|r| r.runtime.deployment.plan);
                let plan = pending().context(BUSY)?;
                // A concurrent poll may have published its sample but still
                // be checking the candidate. Never cancel a replacement plan.
                let _poll = child.polling.lock().map_err(|_| anyhow::anyhow!(BUSY))?;
                let guard = lock.try_lock().map_err(|_| anyhow::anyhow!(BUSY))?;
                anyhow::ensure!(pending() == Some(plan), "deployment changed during cancellation");
                guard
            }
        };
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

        // Layer 2: isolated shadow-boot gate (`dmrun shadow-boot`). Runs `world/New()`
        // inside a disposable Copy-on-Write filesystem & read-only SQL overlay before
        // flipping active links or ever draining the running world. Skipped for emergency
        // LKG rollbacks, when explicitly disabled, or for older binaries without `shadow-boot`.
        if release_label != "last_known_good"
            && shadow_boot_enabled()
            && binary_supports_shadow_boot(staged_bin)
        {
            self.run_shadow_boot_gate_for_instance_locked(
                &rec.config,
                &worktree,
                staged_bin,
                release_label,
                _temp_cache.as_ref().map(|d| d.path()),
                &hub,
            )?;
        }
        Ok(())
    }

    fn run_shadow_boot_gate_for_instance_locked(
        &self,
        config: &InstanceConfig,
        worktree: &Path,
        staged_bin: &Path,
        release_label: &str,
        temp_cache: Option<&Path>,
        hub: &LogHub,
    ) -> anyhow::Result<()> {
        hub.push(
            "studio",
            format!(
                "[engine-gate] validating engine '{release_label}' via shadow-boot for {} ({})",
                config.id, config.dme_path
            ),
        );
        let outcome = run_shadow_boot_command(
            staged_bin,
            worktree,
            config,
            temp_cache,
            ENGINE_SHADOW_BOOT_TIMEOUT_SECS,
            hub,
        )?;
        match outcome {
            ShadowBootOutcome::Passed { elapsed_ms } => {
                hub.push(
                    "studio",
                    format!(
                        "[engine-gate] pre-flip shadow-boot passed for '{}' (release={release_label}, {elapsed_ms} ms)",
                        config.id
                    ),
                );
                Ok(())
            }
            ShadowBootOutcome::SkippedSandboxBoundary { elapsed_ms, detail } => {
                hub.push(
                    "studio",
                    format!(
                        "[engine-gate] pre-flip shadow-boot reached sandbox boundary for '{}' (release={release_label}, {elapsed_ms} ms): {detail}; relying on compile-gate + held rollback",
                        config.id
                    ),
                );
                Ok(())
            }
            ShadowBootOutcome::Failed {
                exit_code,
                elapsed_ms,
                is_runtime_error,
                detail,
            } => {
                // Distinguish a genuine engine regression from a pre-existing DM bug in the
                // live checkout (e.g. introduced via live hot-reload). If the currently running
                // binary also hits DM runtime errors on the exact same checkout, defer without
                // blacklisting the innocent staged engine.
                if is_runtime_error {
                    if let Some(running_bin) = self.running_binary_path(&config.id) {
                        let same_bin = std::fs::canonicalize(&running_bin).ok()
                            == std::fs::canonicalize(staged_bin).ok();
                        if !same_bin && binary_supports_shadow_boot(&running_bin) {
                            if let Ok(ShadowBootOutcome::Failed {
                                is_runtime_error: true,
                                ..
                            }) = run_shadow_boot_command(
                                &running_bin,
                                worktree,
                                config,
                                temp_cache,
                                ENGINE_SHADOW_BOOT_TIMEOUT_SECS,
                                hub,
                            ) {
                                let msg = format!(
                                    "[engine-gate] pre-flip shadow-boot deferred for '{}' (release={release_label}, {elapsed_ms} ms): live checkout already raises DM startup runtime errors on both current and staged engines ({detail}); keeping running world untouched",
                                    config.id
                                );
                                hub.push("studio", msg.clone());
                                return Err(anyhow::Error::new(LiveCheckoutShadowDeferral(msg)));
                            }
                        }
                    }
                }
                let msg = format!(
                    "[engine-gate] pre-flip shadow-boot FAILED for instance '{}' (release={release_label}, exit={exit_code}, {elapsed_ms} ms): {detail}",
                    config.id
                );
                hub.push("studio", msg.clone());
                bail!("{msg}");
            }
        }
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
            let Some(child) = self.processes.lock().unwrap().get(&id).cloned() else { continue };
            let Ok(_poll) = child.polling.try_lock() else { continue };
            let lock = self.deployment_lock(&id);
            let Ok(_guard) = lock.try_lock() else { continue };
            let Some(rec) = self.store.get(&id) else { continue };
            if rec.runtime.pid != Some(child.pid) { continue; }
            let base = instance_http_base(&rec.config);
            let mut current = poll_instance_telemetry(&agent, &base, rec.runtime.pid);
            if let Some(sample) = current.as_mut() {
                supplement_standby(&agent, &rec.config, sample);
            }
            let recovered = rec.runtime.deployment.phase == "recovering"
                && rec.runtime.telemetry.as_ref().zip(current.as_ref())
                    .is_some_and(|(prev, next)| confirmed_recovery(prev, next));
            let is_ready = current.as_ref().is_some_and(|t| t.ready);
            #[cfg(unix)]
            let control_socket_up = current.as_ref().is_some_and(|t| t.control_socket);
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
            #[cfg(unix)]
            if control_socket_up {
                if let Some(rt) = child.handoff.lock().unwrap().as_ref() {
                    rt.control_socket_ready.store(true, Ordering::Release);
                }
            }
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
            "--ss14"
            | "--ss14-client-pack"
            | "--ss14-auth"
            | "--ss14-public-address"
            | "--ss14-hub"
            | "--ss14-tag"
            | "--ss14-desc" => {
                let _ = args.next();
            }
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

fn shadow_boot_enabled() -> bool {
    match std::env::var("DMRUN_STUDIO_SHADOW_BOOT") {
        Ok(v) => !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "off" | "no"
        ),
        Err(_) => true,
    }
}

fn binary_supports_shadow_boot(bin: &Path) -> bool {
    let mut cmd = Command::new(bin);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    cmd.arg("--help")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match run_prewarm_command_with_timeout(&mut cmd, bin, Duration::from_secs(5)) {
        Ok((0, stdout, stderr)) => {
            stdout.contains("shadow-boot") || stderr.contains("shadow-boot")
        }
        _ => false,
    }
}

enum ShadowBootOutcome {
    Passed {
        elapsed_ms: u64,
    },
    SkippedSandboxBoundary {
        elapsed_ms: u64,
        detail: String,
    },
    Failed {
        exit_code: i32,
        elapsed_ms: u64,
        is_runtime_error: bool,
        detail: String,
    },
}

fn build_shadow_boot_command_inner(
    dmrun_bin: &Path,
    worktree: &Path,
    config: &InstanceConfig,
    temp_cache_dir: Option<&Path>,
    timeout_secs: u64,
) -> anyhow::Result<Command> {
    let run = build_run_command(dmrun_bin, worktree, config);
    let mut cmd = Command::new(dmrun_bin);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    cmd.current_dir(worktree)
        .arg("shadow-boot")
        .arg(resolve_dme_arg(worktree, &config.dme_path))
        .arg("--timeout")
        .arg(timeout_secs.to_string())
        .arg("--ticks")
        .arg("2")
        .arg("--max-runtime-errors")
        .arg("0");
    let mut args = run.get_args().skip(2);
    while let Some(arg) = args.next() {
        let flag = arg.to_str().context("invalid shadow-boot argument")?;
        match flag {
            "-D" | "--config" => {
                let value = args
                    .next()
                    .filter(|v| !v.to_string_lossy().starts_with("--"))
                    .with_context(|| format!("{flag} requires a value"))?;
                cmd.arg(arg).arg(value);
            }
            "--lenient" | "--no-lenient" | "--allow-parse-errors" => {
                cmd.arg(arg);
            }
            "--ss14"
            | "--ss14-client-pack"
            | "--ss14-auth"
            | "--ss14-public-address"
            | "--ss14-hub"
            | "--ss14-tag"
            | "--ss14-desc" => {
                let _ = args.next();
            }
            _ if flag.starts_with("-D") || flag.starts_with("--config=") => {
                cmd.arg(arg);
            }
            _ => {}
        }
    }
    for (key, value) in run.get_envs() {
        if matches!(
            key.to_str(),
            Some("DMRUN_CACHE" | "DMRUN_CACHE_DIR" | "DMRUN_LENIENT" | "DMRUN_READY_WHEN")
        ) {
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

fn shadow_boot_reported_runtime_errors(stderr: &str) -> bool {
    stderr.lines().any(|line| {
        if let Some(rest) = line.split("runtime_errors=").nth(1) {
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse::<u64>().is_ok_and(|n| n > 0)
        } else {
            false
        }
    })
}

fn run_shadow_boot_command(
    bin: &Path,
    worktree: &Path,
    config: &InstanceConfig,
    temp_cache: Option<&Path>,
    timeout_secs: u64,
    hub: &LogHub,
) -> anyhow::Result<ShadowBootOutcome> {
    let mut cmd = build_shadow_boot_command_inner(bin, worktree, config, temp_cache, timeout_secs)?;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let t0 = Instant::now();
    let hard_timeout = Duration::from_secs(timeout_secs) + ENGINE_SHADOW_BOOT_KILL_GRACE;
    let (code, stdout, stderr) = run_prewarm_command_with_timeout(&mut cmd, bin, hard_timeout)?;
    let elapsed_ms = t0.elapsed().as_millis() as u64;
    for line in stdout.lines() {
        hub.push("stdout", line.to_string());
    }
    for line in stderr.lines() {
        hub.push("stderr", line.to_string());
    }
    let detail = format_diagnostic_snippet(&stderr, &stdout);
    match code {
        0 => Ok(ShadowBootOutcome::Passed { elapsed_ms }),
        2 => Ok(ShadowBootOutcome::SkippedSandboxBoundary { elapsed_ms, detail }),
        _ => Ok(ShadowBootOutcome::Failed {
            exit_code: code,
            elapsed_ms,
            is_runtime_error: shadow_boot_reported_runtime_errors(&stderr),
            detail,
        }),
    }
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
    if let Some(hub) = config
        .byond_hub
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        cmd.arg("--byond-hub").arg(hub);
    }
    if let Some(vis) = config
        .byond_hub_visibility
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        cmd.arg("--byond-hub-visibility").arg(vis);
    }
    if let Some(addr) = config
        .byond_hub_address
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        cmd.arg("--byond-hub-address").arg(addr);
    }
    if let Some(ss14_port) = config.ss14_port.filter(|&p| p > 0) {
        cmd.arg("--ss14").arg(ss14_port.to_string());
        if let Some(pack) = config
            .ss14_client_pack
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cmd.arg("--ss14-client-pack").arg(pack);
        }
        if let Some(auth) = config
            .ss14_auth
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cmd.arg("--ss14-auth").arg(auth);
        }
        if let Some(addr) = config
            .ss14_public_address
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cmd.arg("--ss14-public-address").arg(addr);
        }
        for hub in &config.ss14_hub_urls {
            let trimmed = hub.trim();
            if !trimmed.is_empty() {
                cmd.arg("--ss14-hub").arg(trimmed);
            }
        }
        for tag in &config.ss14_tags {
            let trimmed = tag.trim();
            if !trimmed.is_empty() {
                cmd.arg("--ss14-tag").arg(trimmed);
            }
        }
        if let Some(desc) = config
            .ss14_desc
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cmd.arg("--ss14-desc").arg(desc);
        }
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
    // Clear any inherited BYOND Hub password from Studio's parent env first.
    cmd.env_remove("DMRUN_BYOND_HUB_PASSWORD");
    for (k, v) in &config.extra_env {
        if !k.trim().is_empty() {
            cmd.env(k.trim(), v);
        }
    }
    // Non-empty structured Studio community fields take precedence over stale `extra_env` keys;
    // when a structured field is empty, any `extra_env` entry still passes through as fallback.
    if !config.server_name.trim().is_empty() {
        cmd.env("DMRUN_SERVER_NAME", config.server_name.trim());
    }
    if !config.server_desc.trim().is_empty() {
        cmd.env("DMRUN_SERVER_TAGLINE", config.server_desc.trim());
        cmd.env("DMRUN_SERVER_DESC", config.server_desc.trim());
    }
    if !config.server_codebase.trim().is_empty() {
        cmd.env("DMRUN_SERVER_CODEBASE", config.server_codebase.trim());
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
    // Pass configured BYOND Hub password EXCLUSIVELY via env var (never argv, never logged).
    if let Some(pw) = config.byond_hub_password.as_deref().filter(|s| !s.is_empty()) {
        cmd.env("DMRUN_BYOND_HUB_PASSWORD", pw);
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
        control_socket: deploy.and_then(|v| v["control_socket"].as_bool()).unwrap_or(false),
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
        byond_hub: status
            .as_ref()
            .and_then(|v| v.get("byond_hub"))
            .filter(|v| v.is_object())
            .cloned(),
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
            byond_hub: Some("Exadv1.SpaceStation13".into()),
            byond_hub_visibility: Some("visible".into()),
            byond_hub_password: Some("SuperSecretHubPw!".into()),
            byond_hub_address: Some("nova.example:8392".into()),
            ss14_port: Some(12121),
            ss14_client_pack: Some("data/ss14/Content.Client.zip".into()),
            ss14_auth: Some("required".into()),
            ss14_public_address: Some("ss14://nova.example:12121".into()),
            ss14_hub_urls: vec![
                "https://hub.spacestation14.com/".into(),
                "https://hub2.example/".into(),
            ],
            ss14_tags: vec!["lang:zh".into(), "region:asia_e".into(), "rp:med".into()],
            ss14_desc: Some("Nova Sector on SS14".into()),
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
            server_codebase: "NovaSector".into(),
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
            build_triggers: Vec::new(),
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
        assert!(args.contains(&"--byond-hub".into()));
        assert!(args.contains(&"Exadv1.SpaceStation13".into()));
        assert!(args.contains(&"--byond-hub-visibility".into()));
        assert!(args.contains(&"visible".into()));
        assert!(args.contains(&"--byond-hub-address".into()));
        assert!(args.contains(&"nova.example:8392".into()));
        assert!(args.windows(2).any(|w| w == ["--ss14", "12121"]));
        assert!(args
            .windows(2)
            .any(|w| w == ["--ss14-client-pack", "data/ss14/Content.Client.zip"]));
        assert!(args.windows(2).any(|w| w == ["--ss14-auth", "required"]));
        assert!(args
            .windows(2)
            .any(|w| w == ["--ss14-public-address", "ss14://nova.example:12121"]));
        assert!(args
            .windows(2)
            .any(|w| w == ["--ss14-hub", "https://hub.spacestation14.com/"]));
        assert!(args
            .windows(2)
            .any(|w| w == ["--ss14-hub", "https://hub2.example/"]));
        assert!(args.windows(2).any(|w| w == ["--ss14-tag", "lang:zh"]));
        assert!(args.windows(2).any(|w| w == ["--ss14-tag", "region:asia_e"]));
        assert!(args.windows(2).any(|w| w == ["--ss14-tag", "rp:med"]));
        assert!(args
            .windows(2)
            .any(|w| w == ["--ss14-desc", "Nova Sector on SS14"]));
        assert!(
            !args.iter().any(|a| a.contains("SuperSecretHubPw!") || a.contains("password")),
            "BYOND Hub password must NEVER be passed in argv: {args:?}"
        );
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
        assert_eq!(envs.get("DMRUN_SERVER_CODEBASE").map(String::as_str), Some("NovaSector"));
        assert_eq!(envs.get("DMRUN_SERVER_TAGS").map(String::as_str), Some("HRP,zh"));
        assert_eq!(envs.get("DMRUN_ADMIN_TOKEN").map(String::as_str), Some("adm-secret"));
        assert_eq!(envs.get("DMRUN_HUB_PUBLIC_KEY").map(String::as_str), Some("abc123"));
        assert_eq!(
            envs.get("DMRUN_BYOND_HUB_PASSWORD").map(String::as_str),
            Some("SuperSecretHubPw!")
        );
        assert_eq!(envs.get("CUSTOM_VAR").map(String::as_str), Some("42"));
        assert_eq!(envs.get("DMRUN_REPLAY_INPUTS"), None);

        let mut opt_in_cfg = cfg;
        opt_in_cfg.replay_include_inputs = true;
        opt_in_cfg.byond_hub_password = None;
        let cmd_in = build_run_command(Path::new("/usr/bin/dmrun"), Path::new("/srv/nova"), &opt_in_cfg);
        let raw_envs_in: HashMap<String, Option<String>> = cmd_in
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|val| val.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert_eq!(
            raw_envs_in.get("DMRUN_REPLAY_INPUTS").and_then(|v| v.as_deref()),
            Some("1")
        );
        // When unset, DMRUN_BYOND_HUB_PASSWORD must be explicitly removed so parent env cannot leak.
        assert_eq!(raw_envs_in.get("DMRUN_BYOND_HUB_PASSWORD"), Some(&None));

        // Verify decode_telemetry extracts byond_hub from /status JSON.
        let tele = decode_telemetry(
            Some(serde_json::json!({"status": "ok", "pid": 1, "boot": 42})),
            Some(serde_json::json!({"ready": true, "players": 3, "tick": 10})),
            Some(serde_json::json!({
                "name": "Nova",
                "players": 3,
                "boot": 42,
                "byond_hub": {
                    "enabled": true,
                    "hub": "Exadv1.SpaceStation13",
                    "visibility": "visible",
                    "address": "nova.example:8392",
                    "registered": true,
                    "password_configured": true,
                    "last_heartbeat_age_secs": 5,
                    "last_error": null,
                    "status_text": "Round Active",
                    "players": 3
                }
            })),
            Some(1),
        )
        .unwrap();
        assert_eq!(tele.byond_hub.as_ref().unwrap()["registered"], true);
        assert_eq!(tele.byond_hub.as_ref().unwrap()["hub"], "Exadv1.SpaceStation13");
    }

    #[test]
    fn build_run_command_omits_ss14_flags_when_port_unset_and_prewarm_skips_ss14_values() {
        let mut cfg: InstanceConfig = serde_json::from_value(serde_json::json!({
            "id": "ss14-off",
            "name": "SS14 Off",
            "http_port": 8390,
            "ss14_port": null,
            "ss14_client_pack": "Content.Client.zip",
            "ss14_auth": "optional",
            "ss14_public_address": "ss14://example.org:12121",
            "ss14_hub_urls": ["https://hub.spacestation14.com/"],
            "ss14_tags": ["rp:med"],
            "ss14_desc": "--no-lenient"
        }))
        .unwrap();
        let cmd = build_run_command(Path::new("/usr/bin/dmrun"), Path::new("/srv/game"), &cfg);
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(
            !args.iter().any(|a| a.starts_with("--ss14")),
            "no --ss14* flags should be emitted when ss14_port is None: {args:?}"
        );

        // When ss14_port is set and ss14_desc looks like a parser flag, prewarm must ignore it.
        cfg.ss14_port = Some(12121);
        let prewarm = build_prewarm_command(Path::new("/usr/bin/dmrun"), Path::new("/srv/game"), &cfg)
            .unwrap();
        let prewarm_args: Vec<String> = prewarm
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(
            !prewarm_args.contains(&"--no-lenient".to_string()),
            "prewarm must not treat --ss14-desc value as a parser flag: {prewarm_args:?}"
        );
    }

    #[test]
    fn build_run_command_community_fields_beat_extra_env_and_fallback_when_empty() {
        let mut cfg: InstanceConfig = serde_json::from_value(serde_json::json!({
            "id": "brand-prec",
            "name": "Brand Precedence",
            "http_port": 8395,
            "server_name": "  Form Name  ",
            "server_desc": "  Form Tagline  ",
            "server_codebase": "  TianGuan13  ",
            "server_region": "  CN  ",
            "server_tags": ["  MRP  ", "zh"],
            "extra_env": {
                "DMRUN_SERVER_NAME": "Stale Env Name",
                "DMRUN_SERVER_TAGLINE": "Stale Env Tagline",
                "DMRUN_SERVER_DESC": "Stale Env Desc",
                "DMRUN_SERVER_CODEBASE": "StaleCodebase",
                "DMRUN_SERVER_REGION": "US",
                "DMRUN_SERVER_TAGS": "stale,old",
                "DMRUN_REPLAY_INPUTS": "1",
                "DMRUN_SERVER_LANGUAGE": "zh-CN"
            }
        }))
        .unwrap();

        let env_map = |c: &InstanceConfig| -> HashMap<String, String> {
            build_run_command(Path::new("/usr/bin/dmrun"), Path::new("/srv/game"), c)
                .get_envs()
                .filter_map(|(k, v)| {
                    Some((
                        k.to_string_lossy().into_owned(),
                        v?.to_string_lossy().into_owned(),
                    ))
                })
                .collect()
        };

        // 1. Non-empty structured community fields ALWAYS beat stale extra_env entries,
        //    while non-community overrides like DMRUN_REPLAY_INPUTS and DMRUN_SERVER_LANGUAGE stay intact.
        let envs = env_map(&cfg);
        assert_eq!(envs.get("DMRUN_SERVER_NAME").map(String::as_str), Some("Form Name"));
        assert_eq!(envs.get("DMRUN_SERVER_TAGLINE").map(String::as_str), Some("Form Tagline"));
        assert_eq!(envs.get("DMRUN_SERVER_DESC").map(String::as_str), Some("Form Tagline"));
        assert_eq!(envs.get("DMRUN_SERVER_CODEBASE").map(String::as_str), Some("TianGuan13"));
        assert_eq!(envs.get("DMRUN_SERVER_REGION").map(String::as_str), Some("CN"));
        assert_eq!(envs.get("DMRUN_SERVER_TAGS").map(String::as_str), Some("MRP,zh"));
        assert_eq!(envs.get("DMRUN_REPLAY_INPUTS").map(String::as_str), Some("1"));
        assert_eq!(envs.get("DMRUN_SERVER_LANGUAGE").map(String::as_str), Some("zh-CN"));

        // 2. When structured community fields are empty, extra_env entries still pass through as fallback.
        cfg.server_name.clear();
        cfg.server_desc.clear();
        cfg.server_codebase.clear();
        cfg.server_region.clear();
        cfg.server_tags.clear();
        let fallback_envs = env_map(&cfg);
        assert_eq!(fallback_envs.get("DMRUN_SERVER_NAME").map(String::as_str), Some("Stale Env Name"));
        assert_eq!(fallback_envs.get("DMRUN_SERVER_TAGLINE").map(String::as_str), Some("Stale Env Tagline"));
        assert_eq!(fallback_envs.get("DMRUN_SERVER_DESC").map(String::as_str), Some("Stale Env Desc"));
        assert_eq!(fallback_envs.get("DMRUN_SERVER_CODEBASE").map(String::as_str), Some("StaleCodebase"));
        assert_eq!(fallback_envs.get("DMRUN_SERVER_REGION").map(String::as_str), Some("US"));
        assert_eq!(fallback_envs.get("DMRUN_SERVER_TAGS").map(String::as_str), Some("stale,old"));
    }
}
