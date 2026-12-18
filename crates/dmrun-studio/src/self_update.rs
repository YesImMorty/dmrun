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
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde_json::{json, Value};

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

#[derive(Clone, Debug, PartialEq, Eq)]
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

    pub(crate) fn busy_reasons(
        &self,
        operator: &OperatorManager,
        live_mapping: &LiveMappingManager,
        worlds: &Worlds,
        platform_update_busy: bool,
    ) -> Vec<&'static str> {
        let mut reasons = Vec::new();
        if operator.managed_child_count() > 0 {
            reasons.push("managed_children_running");
        }
        if operator.has_active_deployment_job() {
            reasons.push("deployment_job_active");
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
}
