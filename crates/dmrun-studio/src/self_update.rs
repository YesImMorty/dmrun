//! Self-replacement & staged-binary watcher for DMRun Studio.
//!
//! Detects when the Studio executable (or symlink target such as `/opt/dmrun/studio-active/dmrun`)
//! has been replaced on disk and can cleanly restart Studio:
//! - Automatically when idle for `--auto-restart-idle <secs>` with zero active jobs/sessions
//! - Automatically when a monitored game instance completes a round swap (`boot` epoch advances)
//! - Explicitly via `POST /api/v1/studio/restart` (owner role)
//!
//! External-managed instances (e.g. systemd `dmrun-tianguan.service`) are completely independent
//! of Studio's PID, so Studio can replace itself in < 1s with zero player disruption.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::live_mapping::LiveMappingManager;
use crate::operator::OperatorManager;
use crate::preview::Worlds;

/// Configuration for Studio self-replacement.
#[derive(Clone, Debug, Default)]
pub struct SelfUpdateConfig {
    /// Target executable path (may be a symlink such as `/opt/dmrun/studio-active/dmrun`).
    pub reboot_exe: Option<PathBuf>,
    /// Auto-replace after being idle (no interactive API calls, jobs, or editor sessions)
    /// for at least this many seconds when a staged binary is pending. `0` disables idle auto-replace.
    pub auto_restart_idle_secs: u64,
    /// Auto-replace as soon as any attached/managed game instance completes a round swap
    /// (`boot` epoch advances) while Studio has no active jobs/sessions.
    pub auto_restart_on_round_swap: bool,
    /// Optional non-zero exit code (`1..=125`) used to hand restart over to an external supervisor
    /// such as systemd (`Restart=always` / `Restart=on-failure`) so fresh CLI flags & env take effect.
    pub reboot_exit_code: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct BinaryFingerprint {
    canonical: PathBuf,
    len: u64,
    modified_ns: u128,
    #[cfg(unix)]
    dev_ino: (u64, u64),
}

impl BinaryFingerprint {
    pub(crate) fn capture(path: &Path) -> Option<Self> {
        let canonical = std::fs::canonicalize(path).ok()?;
        let meta = std::fs::metadata(&canonical).ok()?;
        if !meta.is_file() {
            return None;
        }
        let modified_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        #[cfg(unix)]
        let dev_ino = {
            use std::os::unix::fs::MetadataExt;
            (meta.dev(), meta.ino())
        };
        Some(Self {
            canonical,
            len: meta.len(),
            modified_ns,
            #[cfg(unix)]
            dev_ino,
        })
    }
}

/// Resolve the path to monitor / execute on restart, preserving symlinks like
/// `/opt/dmrun/studio-active/dmrun` so symlink swaps are detected immediately.
pub(crate) fn resolve_target_exe(
    explicit: Option<&Path>,
    argv0: Option<&std::ffi::OsStr>,
    start_dir: Option<&Path>,
    current_exe: Option<PathBuf>,
) -> Option<PathBuf> {
    let resolve = |raw: &Path| -> Option<PathBuf> {
        if raw.as_os_str().is_empty() {
            return None;
        }
        let candidate = if raw.is_absolute() {
            raw.to_path_buf()
        } else if let Some(dir) = start_dir {
            dir.join(raw)
        } else {
            raw.to_path_buf()
        };
        candidate.exists().then_some(candidate)
    };
    if let Some(p) = explicit.and_then(resolve) {
        return Some(p);
    }
    if let Some(env_p) = std::env::var_os("DMRUN_STUDIO_REBOOT_EXE") {
        if let Some(p) = resolve(Path::new(&env_p)) {
            return Some(p);
        }
    }
    if let Some(a0) = argv0 {
        let p = Path::new(a0);
        if p.components().count() > 1 {
            if let Some(found) = resolve(p) {
                return Some(found);
            }
        }
    }
    current_exe.filter(|p| p.exists())
}

struct WatcherState {
    last_check: Instant,
    staged_pending: bool,
    seen_boots: HashMap<String, u64>,
    round_swap_pending: bool,
    restart_reason: Option<String>,
    sha_cache: HashMap<BinaryFingerprint, String>,
}

pub(crate) struct SelfUpdater {
    config: SelfUpdateConfig,
    target_exe: Option<PathBuf>,
    boot_fp: Option<BinaryFingerprint>,
    started_at: Instant,
    last_activity_secs: AtomicU64,
    active_interactive_reqs: AtomicUsize,
    restart_requested: AtomicBool,
    watcher: Mutex<WatcherState>,
}

impl SelfUpdater {
    pub(crate) fn new(config: SelfUpdateConfig) -> Self {
        let start_dir = std::env::current_dir().ok();
        let argv0 = std::env::args_os().next();
        let current_exe = std::env::current_exe().ok();
        let target_exe = resolve_target_exe(
            config.reboot_exe.as_deref(),
            argv0.as_deref(),
            start_dir.as_deref(),
            current_exe.clone(),
        );
        let boot_fp = target_exe
            .as_deref()
            .and_then(BinaryFingerprint::capture)
            .or_else(|| current_exe.as_deref().and_then(BinaryFingerprint::capture));
        Self::with_target_and_fp(config, target_exe, boot_fp)
    }

    pub(crate) fn with_target_and_fp(
        config: SelfUpdateConfig,
        target_exe: Option<PathBuf>,
        boot_fp: Option<BinaryFingerprint>,
    ) -> Self {
        Self {
            config,
            target_exe,
            boot_fp,
            started_at: Instant::now(),
            last_activity_secs: AtomicU64::new(0),
            active_interactive_reqs: AtomicUsize::new(0),
            restart_requested: AtomicBool::new(false),
            watcher: Mutex::new(WatcherState {
                last_check: Instant::now() - Duration::from_secs(60),
                staged_pending: false,
                seen_boots: HashMap::new(),
                round_swap_pending: false,
                restart_reason: None,
                sha_cache: HashMap::new(),
            }),
        }
    }

    pub(crate) fn record_interactive_activity(&self) {
        let secs = self.started_at.elapsed().as_secs();
        self.last_activity_secs.store(secs, Ordering::Release);
    }

    pub(crate) fn begin_interactive_request(&self) -> InteractiveReqGuard<'_> {
        self.record_interactive_activity();
        self.active_interactive_reqs.fetch_add(1, Ordering::AcqRel);
        InteractiveReqGuard(self)
    }

    pub(crate) fn idle_secs(&self) -> u64 {
        let now = self.started_at.elapsed().as_secs();
        let last = self.last_activity_secs.load(Ordering::Acquire);
        now.saturating_sub(last)
    }

    pub(crate) fn restart_requested(&self) -> bool {
        self.restart_requested.load(Ordering::Acquire)
    }

    pub(crate) fn restart_reason(&self) -> Option<String> {
        self.watcher
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .restart_reason
            .clone()
    }

    pub(crate) fn reboot_exit_code(&self) -> Option<i32> {
        self.config.reboot_exit_code
    }

    pub(crate) fn target_exe(&self) -> Option<&Path> {
        self.target_exe.as_deref()
    }

    fn compute_staged_pending(&self) -> bool {
        let (Some(boot), Some(target)) = (self.boot_fp.as_ref(), self.target_exe.as_deref()) else {
            return false;
        };
        let Some(current) = BinaryFingerprint::capture(target) else {
            return false;
        };
        &current != boot
    }

    pub(crate) fn check_staged_now(&self) -> bool {
        let pending = self.compute_staged_pending();
        let mut st = self.watcher.lock().unwrap_or_else(|e| e.into_inner());
        st.last_check = Instant::now();
        st.staged_pending = pending;
        if !pending {
            st.round_swap_pending = false;
        }
        pending
    }

    fn cached_sha256(&self, path: &Path) -> Option<String> {
        let fp = BinaryFingerprint::capture(path)?;
        {
            let st = self.watcher.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(hit) = st.sha_cache.get(&fp) {
                return Some(hit.clone());
            }
        }
        let mut f = std::fs::File::open(&fp.canonical).ok()?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = f.read(&mut buf).ok()?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        let digest = format!("{:x}", hasher.finalize());
        let mut st = self.watcher.lock().unwrap_or_else(|e| e.into_inner());
        if st.sha_cache.len() >= 16 {
            st.sha_cache.clear();
        }
        st.sha_cache.insert(fp, digest.clone());
        Some(digest)
    }

    fn has_unverified_staged_engine(&self, operator: &OperatorManager) -> bool {
        let staged_studio_sha = if self.compute_staged_pending() {
            self.target_exe
                .as_deref()
                .and_then(|p| self.cached_sha256(p))
        } else {
            None
        };
        let game_bin_sha = operator
            .dmrun_bin()
            .as_deref()
            .and_then(|p| self.cached_sha256(p));
        operator.has_unverified_staged_engine(
            staged_studio_sha.as_deref(),
            game_bin_sha.as_deref(),
        )
    }

    pub(crate) fn busy_reasons(
        &self,
        operator: &OperatorManager,
        live_mapping: &LiveMappingManager,
        worlds: &Worlds,
        platform_update_busy: bool,
    ) -> Vec<&'static str> {
        let mut reasons = Vec::new();
        if operator.managed_children_busy() {
            reasons.push("managed_players_online");
        }
        if operator.has_active_deployment_job() {
            reasons.push("deployment_job_active");
        }
        if self.has_unverified_staged_engine(operator) {
            reasons.push("staged_engine_unverified");
        }
        if live_mapping.is_active() {
            reasons.push("live_mapping_active");
        }
        if worlds.active_count() > 0 {
            reasons.push("preview_world_active");
        }
        if platform_update_busy {
            reasons.push("platform_update_active");
        }
        if self.active_interactive_reqs.load(Ordering::Acquire) > 0 {
            reasons.push("active_request");
        }
        reasons
    }

    /// Observe binary status & instance round-swap epochs, arming a graceful self-restart
    /// when policy conditions are satisfied and Studio is completely idle.
    pub(crate) fn poll_tick(
        &self,
        operator: &OperatorManager,
        live_mapping: &LiveMappingManager,
        worlds: &Worlds,
        platform_update_busy: bool,
    ) {
        if self.restart_requested() {
            return;
        }
        let check_needed = {
            let st = self.watcher.lock().unwrap_or_else(|e| e.into_inner());
            st.last_check.elapsed() >= Duration::from_secs(5)
        };
        let staged = if check_needed {
            self.check_staged_now()
        } else {
            self.watcher
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .staged_pending
        };

        // Always track instance boot epochs so we recognize the exact round-swap transition.
        let epochs = operator.instance_boot_epochs();
        let swap_seen = {
            let mut st = self.watcher.lock().unwrap_or_else(|e| e.into_inner());
            for (id, boot) in epochs {
                if boot == 0 {
                    continue;
                }
                match st.seen_boots.get(&id).copied() {
                    Some(prev) if boot > prev => {
                        st.seen_boots.insert(id, boot);
                        if staged {
                            st.round_swap_pending = true;
                        }
                    }
                    Some(_) => {}
                    None => {
                        st.seen_boots.insert(id, boot);
                    }
                }
            }
            st.round_swap_pending
        };

        if !staged {
            return;
        }

        let busy = self.busy_reasons(operator, live_mapping, worlds, platform_update_busy);
        if !busy.is_empty() {
            return;
        }

        if self.config.auto_restart_on_round_swap && swap_seen {
            self.trigger("round_swap");
        } else if self.config.auto_restart_idle_secs > 0
            && self.idle_secs() >= self.config.auto_restart_idle_secs
        {
            self.trigger("idle");
        }
    }

    fn trigger(&self, reason: &str) {
        let mut st = self.watcher.lock().unwrap_or_else(|e| e.into_inner());
        if !self.restart_requested.swap(true, Ordering::AcqRel) {
            st.restart_reason = Some(reason.to_string());
            eprintln!("[studio] self-replacement armed (reason={reason})");
        }
    }

    pub(crate) fn request_manual_restart(
        &self,
        force: bool,
        operator: &OperatorManager,
        live_mapping: &LiveMappingManager,
        worlds: &Worlds,
        platform_update_busy: bool,
    ) -> Result<(), Vec<&'static str>> {
        if !force {
            // Exclude the current manual restart request itself from blocking.
            let mut busy = self.busy_reasons(operator, live_mapping, worlds, platform_update_busy);
            busy.retain(|r| *r != "active_request");
            if !busy.is_empty() {
                return Err(busy);
            }
        }
        self.trigger("manual");
        Ok(())
    }

    pub(crate) fn status_json(
        &self,
        operator: &OperatorManager,
        live_mapping: &LiveMappingManager,
        worlds: &Worlds,
        platform_update_busy: bool,
    ) -> Value {
        let staged = self.check_staged_now();
        let busy = self.busy_reasons(operator, live_mapping, worlds, platform_update_busy);
        let mode = if self.config.reboot_exit_code.is_some() {
            "supervisor_exit"
        } else {
            "exec"
        };
        let reason = self.restart_reason();
        json!({
            "staged_binary_pending": staged,
            "auto_restart_idle_secs": self.config.auto_restart_idle_secs,
            "auto_restart_on_round_swap": self.config.auto_restart_on_round_swap,
            "idle_secs": self.idle_secs(),
            "busy_reasons": busy,
            "restart_requested": self.restart_requested(),
            "restart_reason": reason,
            "mode": mode,
            "reboot_exit_code": self.config.reboot_exit_code,
        })
    }
}

pub(crate) struct InteractiveReqGuard<'a>(&'a SelfUpdater);

impl Drop for InteractiveReqGuard<'_> {
    fn drop(&mut self) {
        self.0
            .active_interactive_reqs
            .fetch_sub(1, Ordering::AcqRel);
        self.0.record_interactive_activity();
    }
}

/// Replace the running Studio process after the HTTP server has cleanly stopped.
pub(crate) fn execute_self_replace(
    exit_code: Option<i32>,
    target_exe: Option<&Path>,
    reason: &str,
) -> ! {
    if let Some(code) = exit_code {
        eprintln!(
            "[studio] exiting with code {code} for supervisor restart (reason={reason})"
        );
        std::process::exit(code);
    }

    let exe = target_exe
        .map(Path::to_path_buf)
        .or_else(|| std::env::current_exe().ok());
    let Some(exe) = exe else {
        eprintln!("[studio] self-replace failed: unable to resolve executable path");
        std::process::exit(1);
    };
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    eprintln!(
        "[studio] exec replacing process with {} (reason={reason})",
        exe.display()
    );

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let err = std::process::Command::new(&exe).args(&args).exec();
        eprintln!("[studio] exec {} failed: {err}", exe.display());
        std::process::exit(1);
    }

    #[cfg(not(unix))]
    {
        match std::process::Command::new(&exe).args(&args).spawn() {
            Ok(_) => std::process::exit(0),
            Err(err) => {
                eprintln!("[studio] spawn {} failed: {err}", exe.display());
                std::process::exit(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn fingerprint_detects_in_place_replacement_and_symlink_swap() {
        let dir = tempfile::tempdir().unwrap();
        let v1 = dir.path().join("dmrun-v1");
        let v2 = dir.path().join("dmrun-v2");
        fs::write(&v1, b"binary-v1").unwrap();
        fs::write(&v2, b"binary-v2-longer").unwrap();

        #[cfg(unix)]
        {
            let link = dir.path().join("studio-active");
            std::os::unix::fs::symlink(&v1, &link).unwrap();
            let fp1 = BinaryFingerprint::capture(&link).unwrap();
            let updater = SelfUpdater::with_target_and_fp(
                SelfUpdateConfig::default(),
                Some(link.clone()),
                Some(fp1),
            );
            assert!(!updater.check_staged_now());

            // Flip symlink to v2 -> staged binary immediately detected!
            let tmp_link = dir.path().join("studio-active.new");
            std::os::unix::fs::symlink(&v2, &tmp_link).unwrap();
            fs::rename(&tmp_link, &link).unwrap();
            assert!(updater.check_staged_now());
        }

        // In-place atomic replace of a regular file is also detected.
        let target = dir.path().join("dmrun");
        fs::write(&target, b"old").unwrap();
        let fp_old = BinaryFingerprint::capture(&target).unwrap();
        let updater2 = SelfUpdater::with_target_and_fp(
            SelfUpdateConfig::default(),
            Some(target.clone()),
            Some(fp_old),
        );
        assert!(!updater2.check_staged_now());
        let staged = dir.path().join("dmrun.new");
        fs::write(&staged, b"brand-new-binary").unwrap();
        fs::rename(&staged, &target).unwrap();
        assert!(updater2.check_staged_now());
    }

    #[cfg(unix)]
    #[test]
    fn blocks_round_swap_and_idle_when_staged_engine_unverified_or_prewarm_failed() {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::Arc;
        use crate::operator::store::{CreateInstanceRequest, LiveTelemetry};

        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let wt = dir.path().join("worktree");
        let v1_dir = dir.path().join("v1");
        let v2_dir = dir.path().join("v2");
        for d in [&data_dir, &wt, &v1_dir, &v2_dir] {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(wt.join("tgstation.dme"), "// dme\n").unwrap();

        let v1_bin = v1_dir.join("dmrun");
        let v2_bin = v2_dir.join("dmrun");
        fs::write(&v1_bin, b"#!/bin/sh\necho 'usage: dmrun v1'\n").unwrap();
        fs::write(&v2_bin, b"#!/bin/sh\nif [ \"$1\" = \"prewarm\" ]; then exit 0; fi\necho 'usage: dmrun v2'\n").unwrap();
        fs::set_permissions(&v1_bin, fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(&v2_bin, fs::Permissions::from_mode(0o755)).unwrap();

        let studio_link = dir.path().join("studio-active");
        std::os::unix::fs::symlink(&v1_dir, &studio_link).unwrap();
        let target_exe = studio_link.join("dmrun");
        let fp1 = BinaryFingerprint::capture(&target_exe).unwrap();

        let shutdown = Arc::new(AtomicBool::new(false));
        let operator = OperatorManager::new(
            data_dir,
            Some(v1_bin.clone()),
            shutdown,
            false,
        )
        .unwrap();
        operator
            .store
            .create(CreateInstanceRequest {
                id: Some("managed-game".into()),
                name: "Managed Game".into(),
                worktree_dir: Some(wt.to_string_lossy().into_owned()),
                dme_path: Some("tgstation.dme".into()),
                http_port: Some(18390),
                auto_start: Some(true),
                ..Default::default()
            })
            .unwrap();
        operator
            .store
            .mutate_record("managed-game", false, |r| {
                r.runtime.telemetry = Some(LiveTelemetry {
                    online: true,
                    ready: true,
                    phase: "ready".into(),
                    players: 0,
                    tick: 10,
                    boot: 1000,
                    sampled_at_ms: crate::now_ms(),
                    raw_status: Some(json!({"boot": 1000, "players": 0})),
                    ..Default::default()
                });
            })
            .unwrap();

        let live_mapping = LiveMappingManager::new();
        let worlds = Worlds::default();

        // Start SelfUpdater pointing at studio_link/dmrun (initially v1).
        let self_updater = SelfUpdater::with_target_and_fp(
            SelfUpdateConfig {
                reboot_exe: Some(target_exe.clone()),
                auto_restart_idle_secs: 0,
                auto_restart_on_round_swap: true,
                reboot_exit_code: Some(75),
            },
            Some(target_exe),
            Some(fp1),
        );
        // Observe initial boot epoch 1000.
        self_updater.poll_tick(&operator, &live_mapping, &worlds, false);
        assert!(!self_updater.restart_requested());

        // 1. Operator manually flips studio_active_link to UNVERIFIED v2 (bypassing compile gate)!
        let tmp_link = dir.path().join("studio-active.new");
        std::os::unix::fs::symlink(&v2_dir, &tmp_link).unwrap();
        fs::rename(&tmp_link, &studio_link).unwrap();
        assert!(self_updater.check_staged_now());

        let busy = self_updater.busy_reasons(&operator, &live_mapping, &worlds, false);
        assert!(
            busy.contains(&"staged_engine_unverified"),
            "manual unverified symlink flip must block self-replace: {busy:?}"
        );

        // Advance boot epoch 1000 -> 2000 (simulating round swap!).
        operator
            .store
            .mutate_record("managed-game", false, |r| {
                let t = r.runtime.telemetry.as_mut().unwrap();
                t.boot = 2000;
                t.raw_status = Some(json!({"boot": 2000, "players": 0}));
            })
            .unwrap();
        self_updater.poll_tick(&operator, &live_mapping, &worlds, false);
        assert!(
            !self_updater.restart_requested(),
            "SelfUpdater must REFUSE round-swap replacement when staged engine is unverified"
        );

        // 2. Even if an instance explicitly has `prewarm_failed`, SelfUpdater stays blocked
        // for both round_swap AND idle auto-restart!
        operator
            .store
            .mutate_record("managed-game", false, |r| {
                r.runtime
                    .deployment
                    .transition("failed", Some("prewarm_failed"));
            })
            .unwrap();
        let busy_pf = self_updater.busy_reasons(&operator, &live_mapping, &worlds, false);
        assert!(
            busy_pf.contains(&"staged_engine_unverified"),
            "prewarm_failed must report staged_engine_unverified: {busy_pf:?}"
        );
        self_updater.poll_tick(&operator, &live_mapping, &worlds, false);
        assert!(!self_updater.restart_requested());

        // Also check idle auto-restart is blocked by staged_engine_unverified.
        let idle_updater = SelfUpdater::with_target_and_fp(
            SelfUpdateConfig {
                reboot_exe: Some(studio_link.join("dmrun")),
                auto_restart_idle_secs: 1,
                auto_restart_on_round_swap: false,
                reboot_exit_code: Some(75),
            },
            Some(studio_link.join("dmrun")),
            Some(BinaryFingerprint::capture(&v1_bin).unwrap()),
        );
        assert!(idle_updater.check_staged_now());
        std::thread::sleep(Duration::from_millis(1100));
        idle_updater.poll_tick(&operator, &live_mapping, &worlds, false);
        assert!(
            !idle_updater.restart_requested(),
            "SelfUpdater must REFUSE idle replacement when staged engine is unverified"
        );

        // 3. Once pre-flip compile gate verifies v2 and prewarm failure is cleared,
        // `staged_engine_unverified` clears and round-swap self-replacement arms cleanly!
        operator
            .store
            .mutate_record("managed-game", false, |r| {
                r.runtime.deployment.transition("active", None);
                r.runtime.deployment.last_failure = None;
            })
            .unwrap();
        operator
            .validate_engine_binary_pre_flip(&v2_bin, "v2")
            .unwrap();
        let busy_ok = self_updater.busy_reasons(&operator, &live_mapping, &worlds, false);
        assert!(
            !busy_ok.contains(&"staged_engine_unverified"),
            "verified engine should clear staged_engine_unverified: {busy_ok:?}"
        );
        self_updater.poll_tick(&operator, &live_mapping, &worlds, false);
        assert!(
            self_updater.restart_requested(),
            "SelfUpdater should arm round_swap once staged engine is verified"
        );
        assert_eq!(self_updater.restart_reason().as_deref(), Some("round_swap"));
    }
}
