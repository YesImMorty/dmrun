//! Embedded/local DMRun Studio (Atelier + Operator Native-TGS + Developer) bridge for Native Launcher.
//!
//! Manages an automatic background local `dmrun studio` daemon (zero terminal required),
//! probes local or remote VPS Studio instances over `/api/v1/instances`, computes direct
//! persona URLs for `studio/dist`, and performs bounded local workspace asset scans.

use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashSet, VecDeque};
use std::io::Read;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

static STUDIO_SESSION_SEQ: AtomicU64 = AtomicU64::new(1);

const MAX_SCAN_DURATION: Duration = Duration::from_millis(400);
const MAX_SCAN_ENTRIES: usize = 8_000;
const LOCAL_BOOT_TIMEOUT: Duration = Duration::from_secs(8);
const LOCAL_POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Active local or remote `dmrun studio` endpoint details.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioEndpoint {
    pub base_url: String,
    pub token: String,
    pub is_local: bool,
}

/// Summary of a managed SS13 server instance returned by `GET /api/v1/instances`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StudioInstanceSummary {
    pub id: String,
    pub name: String,
    pub state: String,
    pub online: bool,
    pub branch: String,
    pub commit: Option<String>,
    pub players: u64,
    pub http_port: u16,
    pub bind_addr: String,
    pub public_url: String,
    /// Ready-to-connect URL for the Launcher's 1-click Play action.
    pub connect_url: String,
    pub pending_deploy: bool,
    pub active_test_merges: usize,
}

/// Bounded asset census for a local DM / SS13 project directory.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorkspaceAssetCounts {
    pub dmi_files: usize,
    pub dmm_files: usize,
    pub dme_files: usize,
    pub gags_json_files: usize,
    pub scanned_entries: usize,
    pub truncated: bool,
    /// True only when GAGS greyscale config scanning itself hit an entry/time cap.
    pub gags_capped: bool,
}

/// Candidate local DM / SS13 project directory offered as a quick-pick chip in Atelier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedWorkspace {
    pub label: String,
    pub path: String,
    pub has_dme: bool,
}

/// Structured local DMRun Studio readiness check for Launcher UI & diagnostics.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioAvailability {
    pub ready: bool,
    pub engine_ready: bool,
    pub web_ready: bool,
    pub engine_path: Option<String>,
    pub web_dir: Option<String>,
    pub message_zh: String,
    pub message_en: String,
}

impl StudioAvailability {
    pub fn friendly_error(&self, is_zh: bool) -> String {
        if is_zh {
            self.message_zh.clone()
        } else {
            self.message_en.clone()
        }
    }
}

/// Probe whether local DMRun Studio has both the `dmrun` engine binary and compiled `studio/dist` UI.
pub fn probe_studio_availability() -> StudioAvailability {
    let engine = discover_dmrun_binary();
    let web = discover_studio_web_dir().filter(|p| p.join("index.html").is_file());
    build_studio_availability(engine, web)
}

fn build_studio_availability(engine: Option<PathBuf>, web: Option<PathBuf>) -> StudioAvailability {
    let engine_ready = engine.is_some();
    let web_ready = web.is_some();
    let ready = engine_ready && web_ready;
    let bin_name = dmrun_bin_name();

    let (message_zh, message_en) = match (engine_ready, web_ready) {
        (true, true) => (
            "本地 DMRun 引擎与工坊资源已就绪。".to_string(),
            "Local DMRun engine and Studio web assets are ready.".to_string(),
        ),
        (false, false) => (
            format!(
                "未找到本地 DMRun 引擎（{bin_name}）和工坊界面资源（studio/dist）。请重新运行安装包并勾选「DMRun 引擎与工坊」组件，或将 {bin_name} 放入客户端安装目录 / 设置环境变量 DMRUN_BIN 与 DMRUN_STUDIO_WEB_DIR。"
            ),
            format!(
                "Could not locate local DMRun engine ('{bin_name}') or Studio web assets ('studio/dist'). Re-run the installer with 'DMRun Engine & Studio' selected, place '{bin_name}' beside dmrun-client, or set DMRUN_BIN and DMRUN_STUDIO_WEB_DIR."
            ),
        ),
        (false, true) => (
            format!(
                "未找到本地 DMRun 引擎（{bin_name}）。已检索 DMRUN_BIN、DMRUN、客户端目录、默认安装目录、工作区 target/ 与 PATH。请重新运行安装包勾选「DMRun 引擎与工坊」，或设置 DMRUN_BIN 指向 {bin_name}。"
            ),
            format!(
                "Could not locate '{bin_name}' executable (checked DMRUN_BIN, DMRUN, client directory, standard install paths, workspace target/, and PATH). Re-run the installer with 'DMRun Engine & Studio' enabled or set DMRUN_BIN."
            ),
        ),
        (true, false) => (
            "已找到 DMRun 引擎，但缺少工坊前端资源（studio/dist/index.html）。请重新安装客户端工坊组件，或在源码目录运行 `node studio/build.mjs` / 设置 DMRUN_STUDIO_WEB_DIR。".to_string(),
            "Found DMRun engine, but Studio web assets ('studio/dist/index.html') are missing. Re-install the Studio component, run `node studio/build.mjs`, or set DMRUN_STUDIO_WEB_DIR.".to_string(),
        ),
    };

    StudioAvailability {
        ready,
        engine_ready,
        web_ready,
        engine_path: engine.map(|p| p.display().to_string()),
        web_dir: web.map(|p| p.display().to_string()),
        message_zh,
        message_en,
    }
}

#[cfg(windows)]
type StudioJob = std::os::windows::io::OwnedHandle;
#[cfg(not(windows))]
type StudioJob = ();

#[cfg(windows)]
fn studio_job(child: &Child) -> windows::core::Result<StudioJob> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use windows::Win32::{Foundation::HANDLE, System::JobObjects::*};
    // OwnedHandle closes the last job handle on stop, startup failure or client exit.
    unsafe {
        let handle = CreateJobObjectW(None, windows::core::PCWSTR::null())?;
        let owned = StudioJob::from_raw_handle(handle.0);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            std::mem::size_of_val(&limits) as u32,
        )?;
        AssignProcessToJobObject(handle, HANDLE(child.as_raw_handle()))?;
        Ok(owned)
    }
}

/// Manages an automatic background local `dmrun studio` child process and reaps it on `Drop`.
pub struct StudioBridge {
    child: Option<Child>,
    job: Option<StudioJob>,
    endpoint: Option<StudioEndpoint>,
    active_workspace: Option<PathBuf>,
    data_dir: PathBuf,
    ephemeral_data_dir: Option<PathBuf>,
}

impl Default for StudioBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for StudioBridge {
    fn drop(&mut self) {
        self.stop();
    }
}

impl StudioBridge {
    pub fn new() -> Self {
        Self {
            child: None,
            job: None,
            endpoint: None,
            active_workspace: None,
            data_dir: Self::default_data_dir(),
            ephemeral_data_dir: None,
        }
    }

    pub fn with_data_dir(data_dir: PathBuf) -> Self {
        Self {
            child: None,
            job: None,
            endpoint: None,
            active_workspace: None,
            data_dir,
            ephemeral_data_dir: None,
        }
    }

    /// Persistent data directory for managed Operator instances when launched locally.
    pub fn default_data_dir() -> PathBuf {
        dirs::data_local_dir()
            .or_else(dirs::config_dir)
            .map(|d| d.join("dmrun-client").join("studio-data"))
            .unwrap_or_else(|| PathBuf::from("data/dmrun-studio"))
    }

    pub fn endpoint(&self) -> Option<&StudioEndpoint> {
        self.endpoint.as_ref()
    }

    pub fn active_workspace(&self) -> Option<&Path> {
        self.active_workspace.as_deref()
    }

    /// Check whether the managed local `dmrun studio` daemon is still running.
    pub fn is_running(&mut self) -> bool {
        let Some(child) = self.child.as_mut() else {
            return false;
        };
        match child.try_wait() {
            Ok(None) => true,
            Ok(Some(_)) | Err(_) => {
                self.child = None;
                self.job = None;
                self.endpoint = None;
                self.active_workspace = None;
                false
            }
        }
    }

    /// Terminate and reap any managed local `dmrun studio` child process (zero orphans).
    pub fn stop(&mut self) {
        self.job = None;
        let managed_pid = self.child.as_ref().map(|c| c.id());
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(pid) = managed_pid {
            clear_launcher_studio_meta_if_owned(&self.data_dir, pid);
        }
        if let Some(ephemeral) = self.ephemeral_data_dir.take() {
            let _ = std::fs::remove_dir_all(ephemeral);
        }
        self.endpoint = None;
        self.active_workspace = None;
    }

    /// Ensure a local `dmrun studio` daemon is running for `workspace`, starting one on a
    /// free loopback port with a fresh random 32-hex auth token if needed.
    pub fn ensure_local_started(&mut self, workspace: &str) -> Result<StudioEndpoint, String> {
        self.ensure_local_started_localized(workspace, false)
    }

    /// Like [`Self::ensure_local_started`], returning localized guidance when engine or web assets are missing.
    pub fn ensure_local_started_localized(
        &mut self,
        workspace: &str,
        is_zh: bool,
    ) -> Result<StudioEndpoint, String> {
        let ws_path = normalize_workspace_path(workspace);
        if !ws_path.is_dir() {
            return Err(if is_zh {
                format!("工作区目录不存在：{}", ws_path.display())
            } else {
                format!("Workspace directory does not exist: {}", ws_path.display())
            });
        }

        if self.is_running() && self.active_workspace.as_deref() == Some(ws_path.as_path()) {
            if let Some(ep) = self.endpoint.clone() {
                return Ok(ep);
            }
        }

        self.stop();

        let avail = probe_studio_availability();
        let dmrun_bin = discover_dmrun_binary().ok_or_else(|| avail.friendly_error(is_zh))?;
        let web_dir = match discover_studio_web_dir() {
            Some(dir) => {
                if !dir.join("index.html").is_file() {
                    tracing::warn!(
                        "Discovered Studio web dir {} without index.html; Studio UI may fall back to placeholder",
                        dir.display()
                    );
                }
                dir
            }
            None => {
                tracing::warn!(
                    "Studio web assets (studio/dist) not found; Studio UI will show backend placeholder"
                );
                PathBuf::from("studio/dist")
            }
        };

        let mut attempt_data_dir = self.data_dir.clone();
        let mut using_ephemeral = false;
        let mut reclaimed_orphan = false;

        for attempt in 0..3u8 {
            if let Err(err) = std::fs::create_dir_all(&attempt_data_dir) {
                tracing::warn!(
                    "Could not pre-create studio data dir {}: {err}",
                    attempt_data_dir.display()
                );
            }

            match spawn_and_wait_local_studio(&dmrun_bin, &ws_path, &attempt_data_dir, &web_dir) {
                Ok((child, ep, job)) => {
                    if !using_ephemeral {
                        write_launcher_studio_meta(&self.data_dir, child.id(), &ep.base_url);
                    }
                    self.child = Some(child);
                    self.job = job;
                    self.endpoint = Some(ep.clone());
                    self.active_workspace = Some(ws_path);
                    self.ephemeral_data_dir = if using_ephemeral {
                        Some(attempt_data_dir)
                    } else {
                        None
                    };
                    return Ok(ep);
                }
                Err(StudioBootError::LockHeld(detail)) if attempt < 2 => {
                    if !using_ephemeral && !reclaimed_orphan {
                        reclaimed_orphan = true;
                        let killed = reclaim_orphaned_local_studio(&self.data_dir);
                        if killed > 0 {
                            tracing::info!(
                                "Reclaimed {killed} orphaned dmrun studio process(es) holding {}; retrying launch",
                                self.data_dir.display()
                            );
                            continue;
                        }
                    }
                    if !using_ephemeral {
                        let seq = STUDIO_SESSION_SEQ.fetch_add(1, Ordering::Relaxed);
                        let fallback_dir = self
                            .data_dir
                            .join("sessions")
                            .join(format!("pid-{}-{seq}", std::process::id()));
                        tracing::info!(
                            "Primary studio data dir {} is locked by another live instance ({detail}); starting isolated session in {}",
                            self.data_dir.display(),
                            fallback_dir.display()
                        );
                        attempt_data_dir = fallback_dir;
                        using_ephemeral = true;
                        continue;
                    }
                    return Err(format_studio_boot_error(
                        StudioBootError::LockHeld(detail),
                        is_zh,
                    ));
                }
                Err(err) => {
                    if using_ephemeral {
                        let _ = std::fs::remove_dir_all(&attempt_data_dir);
                    }
                    return Err(format_studio_boot_error(err, is_zh));
                }
            }
        }

        Err(if is_zh {
            "本地 DMRun Studio 多次尝试后仍无法启动。".to_string()
        } else {
            "Local dmrun studio failed to start after retries.".to_string()
        })
    }
}

enum StudioBootError {
    LockHeld(String),
    ExitedEarly { status: String, stderr: String },
    Timeout { health_url: String, stderr: String },
    Spawn(String),
}

fn is_studio_lock_conflict(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("still holds this lock")
        || lower.contains("lock acquisition failed")
        || lower.contains(".studio.lock")
}

fn format_studio_boot_error(err: StudioBootError, is_zh: bool) -> String {
    match err {
        StudioBootError::LockHeld(detail) => {
            if is_zh {
                format!("另一个 DMRun Studio 实例正在占用数据目录锁：{detail}")
            } else {
                format!("Another DMRun Studio instance holds the data lock: {detail}")
            }
        }
        StudioBootError::ExitedEarly { status, stderr } => {
            let trimmed = stderr.trim();
            if trimmed.is_empty() {
                format!("Local dmrun studio exited prematurely with status {status}")
            } else {
                format!("Local dmrun studio exited prematurely with status {status}: {trimmed}")
            }
        }
        StudioBootError::Timeout { health_url, stderr } => {
            let trimmed = stderr.trim();
            if trimmed.is_empty() {
                format!("Timed out waiting for local dmrun studio health check at {health_url}")
            } else {
                format!(
                    "Timed out waiting for local dmrun studio health check at {health_url}: {trimmed}"
                )
            }
        }
        StudioBootError::Spawn(msg) => msg,
    }
}

fn spawn_and_wait_local_studio(
    dmrun_bin: &Path,
    ws_path: &Path,
    data_dir: &Path,
    web_dir: &Path,
) -> Result<(Child, StudioEndpoint, Option<StudioJob>), StudioBootError> {
    let port = pick_free_loopback_port().map_err(StudioBootError::Spawn)?;
    let token = generate_hex_token_32().map_err(StudioBootError::Spawn)?;
    let base_url = format!("http://127.0.0.1:{port}");

    let clean_bin = strip_windows_verbatim_prefix(dmrun_bin.to_path_buf());
    let clean_ws = strip_windows_verbatim_prefix(ws_path.to_path_buf());
    let clean_data = strip_windows_verbatim_prefix(data_dir.to_path_buf());
    let clean_web = strip_windows_verbatim_prefix(web_dir.to_path_buf());

    let mut cmd = Command::new(&clean_bin);
    cmd.arg("studio")
        .arg("--bind")
        .arg("127.0.0.1")
        .arg("--port")
        .arg(port.to_string())
        .arg("--workspace")
        .arg(&clean_ws)
        .arg("--data")
        .arg(&clean_data)
        .arg("--web")
        .arg(&clean_web)
        .arg("--token")
        .arg(&token)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| StudioBootError::Spawn(format!("Failed to spawn {}: {e}", dmrun_bin.display())))?;

    #[cfg(windows)]
    let job = studio_job(&child)
        .map_err(|e| tracing::warn!("Could not assign Studio job: {e}"))
        .ok();
    #[cfg(not(windows))]
    let job = None;
    // Drain stderr continuously in the background so the pipe never blocks while still
    // preserving the latest diagnostic lines if `dmrun studio` exits during startup.
    let stderr_tail: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
    let stderr_handle = child.stderr.take().map(|mut pipe| {
        let buf_ref = Arc::clone(&stderr_tail);
        std::thread::spawn(move || {
            const MAX_CAPTURE_BYTES: usize = 4096;
            let mut chunk = [0u8; 512];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let text = String::from_utf8_lossy(&chunk[..n]);
                        if let Ok(mut guard) = buf_ref.lock() {
                            guard.push_str(&text);
                            if guard.len() > MAX_CAPTURE_BYTES {
                                let drain_to = guard.len() - MAX_CAPTURE_BYTES;
                                let mut cut = drain_to;
                                while cut < guard.len() && !guard.is_char_boundary(cut) {
                                    cut += 1;
                                }
                                guard.drain(..cut);
                            }
                        }
                    }
                }
            }
        })
    });

    let read_stderr_now = |wait_thread: Option<std::thread::JoinHandle<()>>| -> String {
        if let Some(h) = wait_thread {
            let _ = h.join();
        }
        stderr_tail
            .lock()
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };

    let health_url = format!("{base_url}/api/v1/health");
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_millis(250))
        .timeout(Duration::from_millis(350))
        .build();

    let deadline = Instant::now() + LOCAL_BOOT_TIMEOUT;
    let mut ready = false;
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            let stderr = read_stderr_now(stderr_handle);
            if is_studio_lock_conflict(&stderr) {
                return Err(StudioBootError::LockHeld(stderr));
            }
            return Err(StudioBootError::ExitedEarly {
                status: status.to_string(),
                stderr,
            });
        }
        if let Ok(resp) = agent.get(&health_url).call() {
            if resp.status() == 200 {
                ready = true;
                break;
            }
        }
        std::thread::sleep(LOCAL_POLL_INTERVAL);
    }

    if !ready {
        let _ = child.kill();
        let _ = child.wait();
        let stderr = read_stderr_now(stderr_handle);
        if is_studio_lock_conflict(&stderr) {
            return Err(StudioBootError::LockHeld(stderr));
        }
        return Err(StudioBootError::Timeout { health_url, stderr });
    }

    let ep = StudioEndpoint {
        base_url,
        token,
        is_local: true,
    };
    Ok((child, ep, job))
}

const LAUNCHER_STUDIO_META_FILE: &str = ".launcher-studio.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LauncherStudioMeta {
    pid: u32,
    parent_pid: u32,
    base_url: String,
}

fn write_launcher_studio_meta(data_dir: &Path, pid: u32, base_url: &str) {
    let meta = LauncherStudioMeta {
        pid,
        parent_pid: std::process::id(),
        base_url: base_url.to_string(),
    };
    if let Ok(json) = serde_json::to_vec(&meta) {
        let _ = std::fs::write(data_dir.join(LAUNCHER_STUDIO_META_FILE), json);
    }
}

fn clear_launcher_studio_meta_if_owned(data_dir: &Path, pid: u32) {
    let path = data_dir.join(LAUNCHER_STUDIO_META_FILE);
    let owned = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<LauncherStudioMeta>(&b).ok())
        .is_some_and(|m| m.pid == pid);
    if owned {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(target_os = "linux")]
fn reclaim_orphaned_local_studio(data_dir: &Path) -> usize {
    use std::os::unix::fs::MetadataExt;

    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    const SIGTERM: i32 = 15;
    const SIGKILL: i32 = 9;

    let Ok(my_uid) = std::fs::metadata("/proc/self").map(|m| m.uid()) else {
        return 0;
    };
    let my_pid = std::process::id();
    let canonical_data = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let data_dir_str = data_dir.to_string_lossy().into_owned();
    let canonical_str = canonical_data.to_string_lossy().into_owned();

    let recorded_meta = std::fs::read(data_dir.join(LAUNCHER_STUDIO_META_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<LauncherStudioMeta>(&b).ok());

    let mut targets = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return 0;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        if pid == my_pid || pid <= 1 {
            continue;
        }
        let proc_dir = entry.path();
        let Ok(meta) = std::fs::metadata(&proc_dir) else {
            continue;
        };
        if meta.uid() != my_uid {
            continue;
        }
        let Ok(raw_cmd) = std::fs::read(proc_dir.join("cmdline")) else {
            continue;
        };
        let args: Vec<String> = raw_cmd
            .split(|&b| b == 0)
            .filter(|s| !s.is_empty())
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect();
        if !cmdline_matches_managed_studio(&args, &data_dir_str, &canonical_str) {
            continue;
        }

        let ppid = read_linux_ppid(&proc_dir);
        let reparented_orphan = is_linux_orphan_ppid(ppid);
        let dead_recorded_parent = recorded_meta.as_ref().is_some_and(|m| {
            m.pid == pid && m.parent_pid != my_pid && !Path::new(&format!("/proc/{}", m.parent_pid)).exists()
        });
        if reparented_orphan || dead_recorded_parent {
            targets.push(pid);
        }
    }

    let mut reclaimed = 0usize;
    for pid in targets {
        // SAFETY: verified same-UID orphaned `dmrun studio` holding our own `data_dir`.
        if unsafe { kill(pid as i32, SIGTERM) } == 0 {
            let wait_until = Instant::now() + Duration::from_millis(1500);
            while Instant::now() < wait_until {
                if !Path::new(&format!("/proc/{pid}")).exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            if Path::new(&format!("/proc/{pid}")).exists() {
                let _ = unsafe { kill(pid as i32, SIGKILL) };
                std::thread::sleep(Duration::from_millis(80));
            }
            reclaimed += 1;
        }
    }
    if reclaimed > 0 {
        let _ = std::fs::remove_file(data_dir.join(LAUNCHER_STUDIO_META_FILE));
    }
    reclaimed
}

#[cfg(not(target_os = "linux"))]
fn reclaim_orphaned_local_studio(_data_dir: &Path) -> usize {
    0
}

#[cfg(any(target_os = "linux", test))]
fn cmdline_matches_managed_studio(args: &[String], data_dir: &str, canonical_data_dir: &str) -> bool {
    let Some(exe) = args.first() else {
        return false;
    };
    let exe_name = Path::new(exe)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if !exe_name.eq_ignore_ascii_case("dmrun") {
        return false;
    }
    let has_studio_subcmd = args.get(1).is_some_and(|s| s == "studio");
    if !has_studio_subcmd {
        return false;
    }
    args.windows(2).any(|w| {
        w[0] == "--data" && (w[1] == data_dir || w[1] == canonical_data_dir)
    })
}

#[cfg(target_os = "linux")]
fn read_linux_ppid(proc_dir: &Path) -> Option<u32> {
    let status = std::fs::read_to_string(proc_dir.join("status")).ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("PPid:") {
            return rest.trim().parse::<u32>().ok();
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn is_linux_orphan_ppid(ppid: Option<u32>) -> bool {
    let Some(parent) = ppid else {
        return false;
    };
    if parent <= 1 {
        return true;
    }
    // Modern systemd user sessions reparent orphaned processes to `systemd --user` (subreaper).
    let comm = std::fs::read_to_string(format!("/proc/{parent}/comm"))
        .unwrap_or_default();
    comm.trim() == "systemd"
}

/// Build the direct Studio SPA URL for a target persona, matching `studio/src/main.ts`
/// routing (`?token=<token>` + exact `#overview|#operator|#developer|#atelier` hash).
///
/// Sub-personas like `"atelier-dmi"`, `"atelier-gags"`, `"atelier-dmm"`, and `"atelier-world"` resolve to
/// `#atelier` (which `studio/src/main.ts` recognizes in its `views` table) while carrying
/// `&tool=dmi|gags|dmm|world` in the query string.
pub fn build_studio_view_url(base_url: &str, token: &str, persona: &str) -> String {
    let (route_hash, sub_tool) = resolve_persona_route(persona);
    let trimmed_base = base_url.trim();
    let candidate = if trimmed_base.is_empty() {
        "http://127.0.0.1:8400/".to_string()
    } else if trimmed_base.contains("://") {
        trimmed_base.to_string()
    } else {
        format!("http://{trimmed_base}")
    };

    if let Ok(mut parsed) = url::Url::parse(&candidate) {
        if parsed.path().is_empty() {
            parsed.set_path("/");
        }
        parsed.set_query(None);
        let tok = token.trim();
        if !tok.is_empty() || sub_tool.is_some() {
            let mut qp = parsed.query_pairs_mut();
            if !tok.is_empty() {
                qp.append_pair("token", tok);
            }
            if let Some(tool) = sub_tool {
                qp.append_pair("tool", tool);
            }
        }
        parsed.set_fragment(Some(route_hash));
        return parsed.to_string();
    }

    // Fallback formatting if caller passed an unusual non-standard base string.
    let base_clean = trimmed_base.trim_end_matches('/');
    let tok = token.trim();
    match (tok.is_empty(), sub_tool) {
        (true, None) => format!("{base_clean}/#{route_hash}"),
        (true, Some(tool)) => format!("{base_clean}/?tool={tool}#{route_hash}"),
        (false, None) => format!("{base_clean}/?token={tok}#{route_hash}"),
        (false, Some(tool)) => format!("{base_clean}/?token={tok}&tool={tool}#{route_hash}"),
    }
}

/// Build the in-app loopback proxy URL (`<bridge_base>/studio-proxy/?embed=1&persona=...[&tool=...]#<hash>`)
/// used to embed DMRun Studio inside the Native App without leaking the upstream Studio token
/// into the DOM URL (upstream Bearer auth is injected server-side by `ui_bridge.rs`).
pub fn build_studio_proxy_url(bridge_base_url: &str, persona: &str) -> String {
    build_studio_proxy_url_with_auth(bridge_base_url, persona, None)
}

/// Build an authenticated in-app loopback proxy URL carrying `?embed=1` (native-app shell mode)
/// and an optional loopback UI bridge token (`dmrun_tok=<bridge_token>`) so the embedded tool
/// never fails bridge auth even if WebView2/WebKitGTK withholds or clobbers `127.0.0.1` cookies.
///
/// Note: `ui_bridge.rs` strips `dmrun_tok` before forwarding upstream, so this loopback token is
/// NEVER sent to any local or remote Studio server and NEVER collides with Studio's `?token=`.
pub fn build_studio_proxy_url_with_auth(
    bridge_base_url: &str,
    persona: &str,
    bridge_token: Option<&str>,
) -> String {
    let (route_hash, sub_tool) = resolve_persona_route(persona);
    let clean_persona = persona.trim().trim_start_matches('#');
    let canonical_persona = if clean_persona.is_empty() {
        route_hash
    } else {
        clean_persona
    };
    let trimmed_base = bridge_base_url.trim().trim_end_matches('/');
    let candidate = if trimmed_base.is_empty() {
        "http://127.0.0.1/studio-proxy/".to_string()
    } else if trimmed_base.contains("://") {
        format!("{trimmed_base}/studio-proxy/")
    } else {
        format!("http://{trimmed_base}/studio-proxy/")
    };
    let bridge_tok = bridge_token.map(str::trim).filter(|t| !t.is_empty());

    if let Ok(mut parsed) = url::Url::parse(&candidate) {
        parsed.set_query(None);
        {
            let mut qp = parsed.query_pairs_mut();
            qp.append_pair("embed", "1");
            qp.append_pair("persona", canonical_persona);
            if let Some(tool) = sub_tool {
                qp.append_pair("tool", tool);
            }
            if let Some(tok) = bridge_tok {
                qp.append_pair("dmrun_tok", tok);
            }
        }
        parsed.set_fragment(Some(route_hash));
        return parsed.to_string();
    }

    let mut q = format!("embed=1&persona={canonical_persona}");
    if let Some(tool) = sub_tool {
        q.push_str(&format!("&tool={tool}"));
    }
    if let Some(tok) = bridge_tok {
        q.push_str(&format!("&dmrun_tok={tok}"));
    }
    format!("{trimmed_base}/studio-proxy/?{q}#{route_hash}")
}

/// Human-friendly native tool title for hosting a Studio persona inside the DMRun app.
pub fn studio_window_title(persona: &str, is_zh: bool) -> String {
    let norm = persona.trim().trim_start_matches('#').to_ascii_lowercase();
    match norm.as_str() {
        "atelier-dmi" | "dmi" => {
            if is_zh {
                "DMI 像素工坊".to_string()
            } else {
                "DMI Sprite Atelier".to_string()
            }
        }
        "atelier-gags" | "gags" => {
            if is_zh {
                "GAGS 配色工坊".to_string()
            } else {
                "GAGS Palette Atelier".to_string()
            }
        }
        "atelier-world" | "world" => {
            if is_zh { "世界建造" } else { "World Builder" }.to_string()
        }
        "atelier-dmm" | "dmm" => {
            if is_zh {
                "DMM 地图工坊".to_string()
            } else {
                "DMM Map Atelier".to_string()
            }
        }
        "atelier" => {
            if is_zh {
                "创作者工坊".to_string()
            } else {
                "Creator Atelier".to_string()
            }
        }
        "operator" => {
            if is_zh {
                "服主控制台".to_string()
            } else {
                "Operator Console".to_string()
            }
        }
        "developer" | "dev" => {
            if is_zh {
                "开发者工作台".to_string()
            } else {
                "Developer Studio".to_string()
            }
        }
        _ => "DMRun Studio".to_string(),
    }
}

/// Query `GET <base_url>/api/v1/instances` with optional `Authorization: Bearer <token>`
/// to retrieve live managed SS13 server instances from a local or remote `dmrun studio`.
pub fn probe_studio_instances(
    base_url: &str,
    token: &str,
) -> Result<Vec<StudioInstanceSummary>, String> {
    let (base, effective_token) = normalize_studio_url_and_token(base_url, token)?;
    let url = format!("{base}/api/v1/instances");
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .build();

    let mut req = agent.get(&url);
    if !effective_token.is_empty() {
        req = req.set("Authorization", &format!("Bearer {effective_token}"));
    }

    let resp = match req.call() {
        Ok(r) => r,
        Err(ureq::Error::Status(401, _)) => {
            return Err(
                "Studio authentication required (HTTP 401): please enter a valid Studio Token from Access & Tokens"
                    .to_string(),
            );
        }
        Err(ureq::Error::Status(403, _)) => {
            return Err(
                "Studio token lacks permission to list instances (HTTP 403)".to_string(),
            );
        }
        Err(ureq::Error::Status(404, _)) => {
            return Err(format!(
                "Not a DMRun Studio endpoint (HTTP 404 at {url}) — enter the Studio URL (e.g. https://studio.example.org), not the game server URL"
            ));
        }
        Err(ureq::Error::Status(code, _)) => {
            return Err(format!("Studio API returned HTTP {code}"));
        }
        Err(ureq::Error::Transport(err)) => {
            return Err(format!("Unable to reach Studio at {base}: {err}"));
        }
    };

    let content_type = resp
        .header("Content-Type")
        .unwrap_or("")
        .to_ascii_lowercase();
    if content_type.contains("text/html") {
        return Err(format!(
            "{base} returned an HTML page instead of Studio API JSON — verify you entered the DMRun Studio URL (not the game server URL)"
        ));
    }
    let body: Value = resp.into_json().map_err(|e| {
        format!(
            "Invalid JSON from {url} ({e}) — verify you entered the DMRun Studio URL (not the game server URL)"
        )
    })?;
    parse_studio_instances_json(&base, &body)
}

/// Parse the JSON payload returned by `GET /api/v1/instances` into [`StudioInstanceSummary`] rows.
pub fn parse_studio_instances_json(
    base_url: &str,
    body: &Value,
) -> Result<Vec<StudioInstanceSummary>, String> {
    let arr = body
        .get("instances")
        .and_then(Value::as_array)
        .or_else(|| body.as_array())
        .ok_or_else(|| "Studio instances response missing 'instances' array".to_string())?;

    let studio_host = extract_studio_host(base_url);
    let mut out = Vec::with_capacity(arr.len());

    for item in arr {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&id)
            .to_string();
        let branch = obj
            .get("runtime")
            .and_then(|r| r.get("git_branch"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| obj.get("branch").and_then(Value::as_str))
            .unwrap_or("master")
            .to_string();
        let commit = obj
            .get("runtime")
            .and_then(|r| r.get("git_commit"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|sha| sha.chars().take(8).collect::<String>());
        let state = obj
            .get("runtime")
            .and_then(|r| r.get("state"))
            .and_then(Value::as_str)
            .unwrap_or("stopped")
            .to_string();
        let telemetry = obj.get("runtime").and_then(|r| r.get("telemetry"));
        let players = telemetry
            .and_then(|t| t.get("players"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let online = telemetry
            .and_then(|t| t.get("online"))
            .and_then(Value::as_bool)
            .unwrap_or_else(|| state.eq_ignore_ascii_case("running"));
        let pending_deploy = obj
            .get("runtime")
            .and_then(|r| r.get("pending_deploy"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let http_port = obj
            .get("http_port")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
            .unwrap_or(8380);
        let bind_addr = obj
            .get("bind_addr")
            .and_then(Value::as_str)
            .unwrap_or("127.0.0.1")
            .to_string();
        let public_url = obj
            .get("public_url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let active_test_merges = obj
            .get("test_merges")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter(|tm| tm.get("enabled").and_then(Value::as_bool).unwrap_or(true))
                    .count()
            })
            .unwrap_or(0);

        let connect_url = derive_instance_connect_url(
            &public_url,
            studio_host.as_deref(),
            &bind_addr,
            http_port,
        );

        out.push(StudioInstanceSummary {
            id,
            name,
            state,
            online,
            branch,
            commit,
            players,
            http_port,
            bind_addr,
            public_url,
            connect_url,
            pending_deploy,
            active_test_merges,
        });
    }

    Ok(out)
}

/// Fast bounded asset scan counting `.dmi`, `.dmm`, `.dme`, and GAGS greyscale `.json` files.
///
/// Priority-scans root `.dme` files and known SS13 subdirectories (`code/datums/greyscale`,
/// `code/modules/greyscale`, `modular_nova/modules/GAGS`, `_maps`, `icons`, etc.) BEFORE general
/// breadth-first traversal so large 20,000+ file codebases like TG/NovaSector/SPLURT-zh always
/// report accurate GAGS / map / sprite counts without stalling the UI (strictly capped at 400 ms
/// and 8,000 filesystem entries, skipping `.git`, `target`, `node_modules`, `data`, `.dmrun-cache`,
/// and symlinks).
pub fn scan_workspace_assets(workspace: &str) -> WorkspaceAssetCounts {
    let root = normalize_workspace_path(workspace);
    let mut counts = WorkspaceAssetCounts::default();
    if !root.is_dir() {
        return counts;
    }

    let started = Instant::now();
    let mut visited_dirs: HashSet<PathBuf> = HashSet::new();
    let mut general_queue: VecDeque<PathBuf> = VecDeque::new();

    let canonical_key = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());

    let classify_file = |path: &Path, counts: &mut WorkspaceAssetCounts| {
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            return;
        };
        if ext.eq_ignore_ascii_case("dmi") {
            counts.dmi_files += 1;
        } else if ext.eq_ignore_ascii_case("dmm") {
            counts.dmm_files += 1;
        } else if ext.eq_ignore_ascii_case("dme") {
            counts.dme_files += 1;
        } else if ext.eq_ignore_ascii_case("json") && looks_like_gags_json_path(path) {
            counts.gags_json_files += 1;
        }
    };

    // Helper: BFS scan a single subtree, skipping already-visited directories.
    // Returns `true` if scanning stopped early due to time/entry budget.
    let scan_bfs_queue = |queue: &mut VecDeque<PathBuf>,
                          visited_dirs: &mut HashSet<PathBuf>,
                          counts: &mut WorkspaceAssetCounts|
     -> bool {
        while let Some(dir) = queue.pop_front() {
            if started.elapsed() >= MAX_SCAN_DURATION || counts.scanned_entries >= MAX_SCAN_ENTRIES
            {
                return true;
            }
            let dir_key = canonical_key(&dir);
            if !visited_dirs.insert(dir_key) {
                continue;
            }
            let Ok(read_dir) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in read_dir.flatten() {
                counts.scanned_entries += 1;
                if counts.scanned_entries >= MAX_SCAN_ENTRIES
                    || started.elapsed() >= MAX_SCAN_DURATION
                {
                    return true;
                }
                let Ok(ft) = entry.file_type() else {
                    continue;
                };
                if ft.is_symlink() {
                    continue;
                }
                let path = entry.path();
                if ft.is_dir() {
                    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                        if should_skip_scan_dir(name) {
                            continue;
                        }
                    }
                    queue.push_back(path);
                    continue;
                }
                if ft.is_file() {
                    classify_file(&path, counts);
                }
            }
        }
        false
    };

    // Phase 1: Scan root-level entries immediately (captures `tgstation.dme` etc. and seeds BFS).
    visited_dirs.insert(canonical_key(&root));
    if let Ok(read_dir) = std::fs::read_dir(&root) {
        for entry in read_dir.flatten() {
            counts.scanned_entries += 1;
            if counts.scanned_entries >= MAX_SCAN_ENTRIES || started.elapsed() >= MAX_SCAN_DURATION
            {
                counts.truncated = true;
                counts.gags_capped = true;
                return counts;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let path = entry.path();
            if ft.is_dir() {
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    if should_skip_scan_dir(name) {
                        continue;
                    }
                }
                general_queue.push_back(path);
            } else if ft.is_file() {
                classify_file(&path, &mut counts);
            }
        }
    }

    // Phase 2a: Priority-scan known SS13 GAGS greyscale config directories FIRST so GAGS never
    // starves behind 20,000+ unrelated source files.
    const PRIORITY_GAGS_DIRS: &[&str] = &[
        "code/modules/greyscale",
        "code/datums/greyscale",
        "modular_nova/modules/GAGS",
        "modular_nova/modules/gags",
        "modular_nova/master_files/code/datums/greyscale",
        "modular_zh/modules/GAGS",
        "modular_zh/modules/greyscale",
        "gags",
    ];
    let mut any_priority_gags_dir = false;
    let mut gags_queue = VecDeque::new();
    for rel in PRIORITY_GAGS_DIRS {
        let candidate = root.join(rel);
        if candidate.is_dir() {
            any_priority_gags_dir = true;
            gags_queue.push_back(candidate);
        }
    }
    if scan_bfs_queue(&mut gags_queue, &mut visited_dirs, &mut counts) {
        counts.truncated = true;
        counts.gags_capped = true;
        return counts;
    }

    // Phase 2b: Priority-scan known SS13 map and icon asset roots.
    const PRIORITY_ASSET_DIRS: &[&str] = &[
        "_maps",
        "icons",
        "modular_nova/master_files/icons",
    ];
    let mut asset_queue = VecDeque::new();
    for rel in PRIORITY_ASSET_DIRS {
        let candidate = root.join(rel);
        if candidate.is_dir() {
            asset_queue.push_back(candidate);
        }
    }
    if scan_bfs_queue(&mut asset_queue, &mut visited_dirs, &mut counts) {
        counts.truncated = true;
        counts.gags_capped = !any_priority_gags_dir;
        return counts;
    }

    // Phase 3: General BFS over any remaining directories within the remaining scan budget.
    if scan_bfs_queue(&mut general_queue, &mut visited_dirs, &mut counts) {
        counts.truncated = true;
        if !any_priority_gags_dir {
            counts.gags_capped = true;
        }
    }

    counts
}

/// Persistent lightweight empty fallback workspace used when no explicit or starter workspace exists.
/// Avoids ever falling back to `dirs::home_dir()`, which would stall scanning the user's home tree.
pub fn default_studio_workspace_dir() -> PathBuf {
    let dir = StudioBridge::default_data_dir().join("default-workspace");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Auto-discover the bundled `examples/station-starter` starter workspace across `cwd`,
/// `cwd.parent()`, `current_exe` dir/ancestors, `DMRUN_CLIENT_HOME`, standard install dirs,
/// and the Cargo workspace root.
pub fn discover_starter_workspace() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let cwd = std::env::current_dir().ok();
    discover_starter_workspace_with(
        |k| std::env::var(k).ok(),
        exe_dir.as_deref(),
        cwd.as_deref(),
        Some(Path::new(env!("CARGO_MANIFEST_DIR"))),
        dirs::data_local_dir().as_deref(),
        dirs::home_dir().as_deref(),
    )
}

fn collect_workspace_search_roots(
    mut env_lookup: impl FnMut(&str) -> Option<String>,
    exe_dir: Option<&Path>,
    cwd: Option<&Path>,
    manifest_dir: Option<&Path>,
    data_local_dir: Option<&Path>,
    home_dir: Option<&Path>,
) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(dir) = cwd {
        roots.push(dir.to_path_buf());
        if let Some(parent) = dir.parent() {
            roots.push(parent.to_path_buf());
        }
    }
    if let Some(dir) = exe_dir {
        for ancestor in dir.ancestors().take(5) {
            roots.push(ancestor.to_path_buf());
        }
    }
    if let Some(client_home) = env_lookup("DMRUN_CLIENT_HOME").filter(|s| !s.trim().is_empty()) {
        roots.push(PathBuf::from(client_home.trim()));
    }
    if let Some(local_app_data) = env_lookup("LOCALAPPDATA")
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| data_local_dir.map(Path::to_path_buf))
    {
        roots.push(local_app_data.join("DMRunClient"));
        roots.push(local_app_data.join("dmrun-client"));
    }
    if let Some(xdg_data) = env_lookup("XDG_DATA_HOME").filter(|s| !s.trim().is_empty()) {
        roots.push(PathBuf::from(xdg_data).join("dmrun-client"));
    }
    if let Some(home) = home_dir {
        roots.push(home.join(".local").join("share").join("dmrun-client"));
    }
    #[cfg(unix)]
    {
        roots.push(PathBuf::from("/opt/dmrun-client"));
    }
    if let Some(manifest_parent) = manifest_dir.and_then(Path::parent) {
        roots.push(manifest_parent.to_path_buf());
    }
    roots
}

fn discover_starter_workspace_with(
    env_lookup: impl FnMut(&str) -> Option<String>,
    exe_dir: Option<&Path>,
    cwd: Option<&Path>,
    manifest_dir: Option<&Path>,
    data_local_dir: Option<&Path>,
    home_dir: Option<&Path>,
) -> Option<PathBuf> {
    let roots = collect_workspace_search_roots(
        env_lookup,
        exe_dir,
        cwd,
        manifest_dir,
        data_local_dir,
        home_dir,
    );
    for root in roots {
        for rel in [
            Path::new("examples").join("station-starter"),
            PathBuf::from("station-starter"),
        ] {
            let candidate = root.join(&rel);
            if candidate.is_dir() {
                return Some(canonicalize_clean(&candidate));
            }
        }
    }
    None
}

/// Auto-detect nearby local DM / SS13 project directories for quick selection in Atelier.
/// Always checks `examples/station-starter` across cwd, cwd.parent(), executable ancestors,
/// and `DMRUN_CLIENT_HOME` BEFORE `examples/hello`.
pub fn detect_local_workspaces() -> Vec<DetectedWorkspace> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    detect_local_workspaces_with(
        |k| std::env::var(k).ok(),
        exe_dir.as_deref(),
        &cwd,
        Some(Path::new(env!("CARGO_MANIFEST_DIR"))),
        dirs::data_local_dir().as_deref(),
        dirs::home_dir().as_deref(),
    )
}

fn detect_local_workspaces_with(
    env_lookup: impl FnMut(&str) -> Option<String>,
    exe_dir: Option<&Path>,
    cwd: &Path,
    manifest_dir: Option<&Path>,
    data_local_dir: Option<&Path>,
    home_dir: Option<&Path>,
) -> Vec<DetectedWorkspace> {
    let mut out = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let home_canon = home_dir.map(canonicalize_clean);

    let search_roots = collect_workspace_search_roots(
        env_lookup,
        exe_dir,
        Some(cwd),
        manifest_dir,
        data_local_dir,
        home_dir,
    );

    let mut candidates: Vec<(String, PathBuf)> = Vec::new();

    // If launched directly inside a DM project folder, keep it first.
    if dir_has_top_level_dme(cwd) {
        candidates.push((".".to_string(), cwd.to_path_buf()));
    }

    // Prioritize bundled `examples/station-starter` BEFORE `examples/hello` and generic parent dirs.
    for root in &search_roots {
        candidates.push((
            "examples/station-starter".to_string(),
            root.join("examples").join("station-starter"),
        ));
        candidates.push((
            "examples/station-starter".to_string(),
            root.join("station-starter"),
        ));
    }

    candidates.push((".".to_string(), cwd.to_path_buf()));
    if let Some(parent) = cwd.parent() {
        candidates.push((
            parent
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "..".to_string()),
            parent.to_path_buf(),
        ));
    }

    for root in &search_roots {
        candidates.push((
            "examples/hello".to_string(),
            root.join("examples").join("hello"),
        ));
    }

    for (hint_label, raw_path) in candidates {
        if !raw_path.is_dir() {
            continue;
        }
        let canon = canonicalize_clean(&raw_path);
        // Never suggest the user's entire home directory as a Studio workspace chip unless it actually contains a .dme.
        let has_dme = dir_has_top_level_dme(&canon);
        if !has_dme && home_canon.as_ref().is_some_and(|h| h == &canon) {
            continue;
        }
        if !seen.insert(canon.clone()) {
            continue;
        }
        let label = if hint_label == "." {
            canon
                .file_name()
                .map(|n| format!(". ({})", n.to_string_lossy()))
                .unwrap_or_else(|| ".".to_string())
        } else {
            hint_label
        };
        out.push(DetectedWorkspace {
            label,
            path: canon.display().to_string(),
            has_dme,
        });
    }

    // Prioritize real DM projects containing `.dme` files (stable sort keeps `station-starter` before `hello`).
    out.sort_by(|a, b| b.has_dme.cmp(&a.has_dme));
    out.truncate(5);
    out
}

/// Open a native OS folder or file picker dialog without blocking the UI thread (call from `spawn_blocking`).
///
/// Supported `kind` values: `"folder"`, `"dme"`, `"dmm"`, `"file"`.
/// Returns `Ok(None)` when the user cancels the dialog, `Ok(Some(path))` on selection,
/// or `Err(reason)` if no native dialog backend is available.
pub fn pick_native_path(
    kind: &str,
    initial_dir: Option<&Path>,
    title: Option<&str>,
) -> Result<Option<PathBuf>, String> {
    let norm_kind = match kind.trim().to_ascii_lowercase().as_str() {
        "folder" | "dir" | "directory" => "folder",
        "dme" => "dme",
        "dmm" => "dmm",
        _ => "file",
    };
    let resolved_dir: Option<PathBuf> = initial_dir.and_then(|p| {
        if p.is_dir() {
            Some(p.to_path_buf())
        } else if p.is_file() {
            p.parent().map(Path::to_path_buf)
        } else {
            None
        }
    });

    #[cfg(all(windows, feature = "webview"))]
    {
        let kind_owned = norm_kind.to_string();
        let dir_owned = resolved_dir;
        let title_owned = title.map(str::to_string);
        // Run COM IFileOpenDialog on a fresh STA thread so we never collide with MTA worker threads.
        return std::thread::spawn(move || {
            pick_native_path_windows_com(
                &kind_owned,
                dir_owned.as_deref(),
                title_owned.as_deref(),
            )
        })
        .join()
        .map_err(|_| "Native file dialog worker thread panicked".to_string())?;
    }

    #[cfg(all(windows, not(feature = "webview")))]
    {
        return pick_native_path_windows_powershell(norm_kind, resolved_dir.as_deref(), title);
    }

    #[cfg(target_os = "linux")]
    {
        return pick_native_path_linux(norm_kind, resolved_dir.as_deref(), title);
    }

    #[cfg(target_os = "macos")]
    {
        return pick_native_path_macos(norm_kind, resolved_dir.as_deref(), title);
    }

    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = (norm_kind, resolved_dir, title);
        Err("Native file picker is not supported on this platform.".to_string())
    }
}

#[cfg(all(windows, feature = "webview"))]
fn pick_native_path_windows_com(
    kind: &str,
    initial_dir: Option<&Path>,
    title: Option<&str>,
) -> Result<Option<PathBuf>, String> {
    use std::ffi::c_void;
    use windows::Win32::Foundation::ERROR_CANCELLED;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize, IBindCtx,
    };
    use windows::Win32::UI::Shell::{
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS,
        FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
        SIGDN_FILESYSPATH,
    };
    use windows_core::{HRESULT, HSTRING, IUnknown, Interface, PCWSTR};

    #[repr(C)]
    struct ComDlgFilterSpec {
        psz_name: PCWSTR,
        psz_spec: PCWSTR,
    }

    struct ComStaGuard(bool);
    impl Drop for ComStaGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if hr.is_err() {
        return Err(format!(
            "Failed to initialize Windows COM apartment (0x{:08x})",
            hr.0 as u32
        ));
    }
    let _com = ComStaGuard(true);

    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None::<&IUnknown>, CLSCTX_INPROC_SERVER) }
            .map_err(|e| format!("Failed to create Windows file dialog: {e}"))?;

    unsafe {
        let mut opts = dialog
            .GetOptions()
            .map_err(|e| format!("Failed to query dialog options: {e}"))?;
        opts |= FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
        if kind == "folder" {
            opts |= FOS_PICKFOLDERS;
        } else {
            opts |= FOS_FILEMUSTEXIST;
        }
        dialog
            .SetOptions(opts)
            .map_err(|e| format!("Failed to configure dialog options: {e}"))?;

        if let Some(t) = title.map(str::trim).filter(|s| !s.is_empty()) {
            let title_h = HSTRING::from(t);
            let _ = dialog.SetTitle(&title_h);
        }

        if let Some(dir) = initial_dir.filter(|p| p.is_dir()) {
            let dir_h = HSTRING::from(dir.as_os_str());
            if let Ok(folder_item) =
                SHCreateItemFromParsingName::<_, _, IShellItem>(&dir_h, None::<&IBindCtx>)
            {
                let _ = dialog.SetFolder(&folder_item);
            }
        }

        if kind != "folder" {
            let (n1, s1, ext) = match kind {
                "dme" => (
                    HSTRING::from("DM Project (*.dme)"),
                    HSTRING::from("*.dme"),
                    Some(HSTRING::from("dme")),
                ),
                "dmm" => (
                    HSTRING::from("DM Map (*.dmm)"),
                    HSTRING::from("*.dmm"),
                    Some(HSTRING::from("dmm")),
                ),
                _ => (
                    HSTRING::from("All Files (*.*)"),
                    HSTRING::from("*.*"),
                    None,
                ),
            };
            let n_all = HSTRING::from("All Files (*.*)");
            let s_all = HSTRING::from("*.*");
            let filters: Vec<ComDlgFilterSpec> = if ext.is_some() {
                vec![
                    ComDlgFilterSpec {
                        psz_name: PCWSTR(n1.as_ptr()),
                        psz_spec: PCWSTR(s1.as_ptr()),
                    },
                    ComDlgFilterSpec {
                        psz_name: PCWSTR(n_all.as_ptr()),
                        psz_spec: PCWSTR(s_all.as_ptr()),
                    },
                ]
            } else {
                vec![ComDlgFilterSpec {
                    psz_name: PCWSTR(n1.as_ptr()),
                    psz_spec: PCWSTR(s1.as_ptr()),
                }]
            };
            // IFileDialog::SetFileTypes is COM vtable slot 4 (IUnknown[0..3] + IModalWindow::Show[3]).
            let raw = dialog.as_raw();
            let vtbl = *(raw as *const *const usize);
            let set_file_types: unsafe extern "system" fn(
                *mut c_void,
                u32,
                *const ComDlgFilterSpec,
            ) -> HRESULT = core::mem::transmute(*vtbl.add(4));
            let _ = set_file_types(raw, filters.len() as u32, filters.as_ptr());
            let _ = dialog.SetFileTypeIndex(1);
            if let Some(def_ext) = ext.as_ref() {
                let _ = dialog.SetDefaultExtension(def_ext);
            }
        }

        if let Err(err) = dialog.Show(None) {
            if err.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
                return Ok(None);
            }
            return Err(format!("Native file dialog failed: {err}"));
        }

        let item = dialog
            .GetResult()
            .map_err(|e| format!("Failed to read dialog selection: {e}"))?;
        let raw_path = item
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map_err(|e| format!("Failed to read selected filesystem path: {e}"))?;
        let path_res = raw_path
            .to_string()
            .map_err(|e| format!("Selected path is not valid UTF-8: {e}"));
        CoTaskMemFree(Some(raw_path.0 as *const c_void));
        let path = path_res?;
        if path.trim().is_empty() {
            Ok(None)
        } else {
            Ok(Some(PathBuf::from(path)))
        }
    }
}

#[cfg(all(windows, not(feature = "webview")))]
fn pick_native_path_windows_powershell(
    kind: &str,
    initial_dir: Option<&Path>,
    title: Option<&str>,
) -> Result<Option<PathBuf>, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let script = if kind == "folder" {
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; \
         $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
         if ($env:DMRUN_PICK_TITLE) { $d.Description = $env:DMRUN_PICK_TITLE }; \
         if ($env:DMRUN_PICK_INIT -and (Test-Path $env:DMRUN_PICK_INIT)) { $d.SelectedPath = $env:DMRUN_PICK_INIT }; \
         if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { [Console]::Out.Write($d.SelectedPath) }"
    } else {
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; \
         $d = New-Object System.Windows.Forms.OpenFileDialog; \
         if ($env:DMRUN_PICK_TITLE) { $d.Title = $env:DMRUN_PICK_TITLE }; \
         if ($env:DMRUN_PICK_INIT -and (Test-Path $env:DMRUN_PICK_INIT)) { $d.InitialDirectory = $env:DMRUN_PICK_INIT }; \
         if ($env:DMRUN_PICK_FILTER) { $d.Filter = $env:DMRUN_PICK_FILTER }; \
         if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { [Console]::Out.Write($d.FileName) }"
    };
    let filter = match kind {
        "dme" => "DM Project (*.dme)|*.dme|All Files (*.*)|*.*",
        "dmm" => "DM Map (*.dmm)|*.dmm|All Files (*.*)|*.*",
        _ => "All Files (*.*)|*.*",
    };

    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", script])
        .env("DMRUN_PICK_FILTER", filter)
        .env("DMRUN_PICK_TITLE", title.unwrap_or(""))
        .env(
            "DMRUN_PICK_INIT",
            initial_dir
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
        )
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);

    let out = cmd
        .output()
        .map_err(|e| format!("Failed to launch Windows file picker: {e}"))?;
    if !out.status.success() {
        return Ok(None);
    }
    let picked = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if picked.is_empty() {
        Ok(None)
    } else {
        Ok(Some(PathBuf::from(picked)))
    }
}

#[cfg(target_os = "linux")]
fn pick_native_path_linux(
    kind: &str,
    initial_dir: Option<&Path>,
    title: Option<&str>,
) -> Result<Option<PathBuf>, String> {
    let dir_with_slash = initial_dir.map(|d| {
        let mut s = d.display().to_string();
        if !s.ends_with('/') {
            s.push('/');
        }
        s
    });
    let title_str = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(match kind {
            "folder" => "Select Folder",
            "dme" => "Select DM Project (.dme)",
            "dmm" => "Select DM Map (.dmm)",
            _ => "Select File",
        });

    // 0. XDG Desktop Portal (native Wayland/X11/GNOME/KDE/niri/Hyprland chooser;
    // works directly over session D-Bus without zenity, kdialog, or yad).
    {
        use crate::xdg_portal::{PortalPickKind, PortalPickOutcome, pick_via_xdg_portal};
        let portal_kind = if kind == "folder" {
            PortalPickKind::OpenFolder
        } else {
            PortalPickKind::OpenFile
        };
        let filters: Vec<(String, Vec<String>)> = match kind {
            "dme" => vec![("DM Project (*.dme)".to_string(), vec!["dme".to_string()])],
            "dmm" => vec![("DM Map (*.dmm)".to_string(), vec!["dmm".to_string()])],
            _ => Vec::new(),
        };
        match pick_via_xdg_portal(portal_kind, title_str, initial_dir, None, &filters) {
            PortalPickOutcome::Selected(p) => return Ok(Some(p)),
            PortalPickOutcome::Cancelled => return Ok(None),
            PortalPickOutcome::Unavailable(reason) => {
                tracing::debug!("xdg-desktop-portal file chooser unavailable ({reason}); falling back to CLI dialogs");
            }
        }
    }

    // 1. zenity (GTK / GNOME / XFCE / universal Linux)
    {
        let mut cmd = Command::new("zenity");
        cmd.arg("--file-selection").arg(format!("--title={title_str}"));
        if kind == "folder" {
            cmd.arg("--directory");
        } else if kind == "dme" {
            cmd.arg("--file-filter=DM Project (*.dme) | *.dme *.DME")
                .arg("--file-filter=All files | *");
        } else if kind == "dmm" {
            cmd.arg("--file-filter=DM Map (*.dmm) | *.dmm *.DMM")
                .arg("--file-filter=All files | *");
        }
        if let Some(ref f) = dir_with_slash {
            cmd.arg(format!("--filename={f}"));
        }
        cmd.stdin(Stdio::null());
        match cmd.output() {
            Ok(out) => {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    return Ok((!s.is_empty()).then(|| PathBuf::from(s)));
                }
                // Exit codes 1 or 5 mean user cancelled / closed dialog.
                if matches!(out.status.code(), Some(1) | Some(5)) {
                    return Ok(None);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {}
        }
    }

    // 2. kdialog (KDE Plasma)
    {
        let start = initial_dir
            .map(|d| d.display().to_string())
            .unwrap_or_else(|| ".".to_string());
        let mut cmd = Command::new("kdialog");
        cmd.arg("--title").arg(title_str);
        if kind == "folder" {
            cmd.arg("--getexistingdirectory").arg(&start);
        } else {
            cmd.arg("--getopenfilename").arg(&start);
            if kind == "dme" {
                cmd.arg("*.dme *.DME|DM Project (*.dme)\n*|All Files");
            } else if kind == "dmm" {
                cmd.arg("*.dmm *.DMM|DM Map (*.dmm)\n*|All Files");
            }
        }
        cmd.stdin(Stdio::null());
        match cmd.output() {
            Ok(out) => {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    return Ok((!s.is_empty()).then(|| PathBuf::from(s)));
                }
                if out.status.code() == Some(1) {
                    return Ok(None);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {}
        }
    }

    // 3. yad (lightweight GTK fallback)
    {
        let mut cmd = Command::new("yad");
        cmd.arg("--file").arg(format!("--title={title_str}"));
        if kind == "folder" {
            cmd.arg("--directory");
        } else if kind == "dme" {
            cmd.arg("--file-filter=DM Project (*.dme) | *.dme *.DME")
                .arg("--file-filter=All files | *");
        } else if kind == "dmm" {
            cmd.arg("--file-filter=DM Map (*.dmm) | *.dmm *.DMM")
                .arg("--file-filter=All files | *");
        }
        if let Some(ref f) = dir_with_slash {
            cmd.arg(format!("--filename={f}"));
        }
        cmd.stdin(Stdio::null());
        match cmd.output() {
            Ok(out) => {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    return Ok((!s.is_empty()).then(|| PathBuf::from(s)));
                }
                if matches!(out.status.code(), Some(1) | Some(252)) {
                    return Ok(None);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {}
        }
    }

    Err(
        "No native file dialog available on Linux (enable xdg-desktop-portal or install zenity, kdialog, or yad)."
            .to_string(),
    )
}

#[cfg(target_os = "macos")]
fn pick_native_path_macos(
    kind: &str,
    initial_dir: Option<&Path>,
    title: Option<&str>,
) -> Result<Option<PathBuf>, String> {
    let prompt = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(match kind {
            "folder" => "Select Folder",
            "dme" => "Select DM Project (.dme)",
            "dmm" => "Select DM Map (.dmm)",
            _ => "Select File",
        });
    let init_str = initial_dir
        .map(|d| d.display().to_string())
        .unwrap_or_default();

    let script = match kind {
        "folder" => {
            "on run argv\n\
             set p to item 1 of argv\n\
             set d to item 2 of argv\n\
             if d is not \"\" then\n\
               return POSIX path of (choose folder with prompt p default location (POSIX file d))\n\
             else\n\
               return POSIX path of (choose folder with prompt p)\n\
             end if\n\
             end run"
        }
        "dme" => {
            "on run argv\n\
             set p to item 1 of argv\n\
             set d to item 2 of argv\n\
             if d is not \"\" then\n\
               return POSIX path of (choose file with prompt p of type {\"dme\"} default location (POSIX file d))\n\
             else\n\
               return POSIX path of (choose file with prompt p of type {\"dme\"})\n\
             end if\n\
             end run"
        }
        "dmm" => {
            "on run argv\n\
             set p to item 1 of argv\n\
             set d to item 2 of argv\n\
             if d is not \"\" then\n\
               return POSIX path of (choose file with prompt p of type {\"dmm\"} default location (POSIX file d))\n\
             else\n\
               return POSIX path of (choose file with prompt p of type {\"dmm\"})\n\
             end if\n\
             end run"
        }
        _ => {
            "on run argv\n\
             set p to item 1 of argv\n\
             set d to item 2 of argv\n\
             if d is not \"\" then\n\
               return POSIX path of (choose file with prompt p default location (POSIX file d))\n\
             else\n\
               return POSIX path of (choose file with prompt p)\n\
             end if\n\
             end run"
        }
    };

    let out = Command::new("osascript")
        .arg("-e")
        .arg(script)
        .arg(prompt)
        .arg(&init_str)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Failed to invoke osascript file picker: {e}"))?;

    if out.status.success() {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return Ok((!s.is_empty()).then(|| PathBuf::from(s)));
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("-128") || stderr.to_ascii_lowercase().contains("cancel") {
        return Ok(None);
    }
    Err(format!("macOS file picker failed: {}", stderr.trim()))
}

fn dmrun_bin_name() -> &'static str {
    if cfg!(windows) {
        "dmrun.exe"
    } else {
        "dmrun"
    }
}

fn check_bin_in_base(base: &Path, bin_name: &str) -> Option<PathBuf> {
    for rel in [Path::new(bin_name), Path::new("bin").join(bin_name).as_path()] {
        let cand = base.join(rel);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

/// Auto-discover the `dmrun` server executable across `DMRUN_BIN`, `DMRUN`,
/// executable sibling (`<exe_dir>/dmrun[.exe]`, `<exe_dir>/bin/dmrun[.exe]`),
/// `DMRUN_CLIENT_HOME`, standard Windows/Linux install paths, Cargo workspace
/// `target/{release,fast-release,dev-fast,debug}`, and `$PATH`.
pub fn discover_dmrun_binary() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let cwd = std::env::current_dir().ok();
    let path_var = std::env::var_os("PATH");
    discover_dmrun_binary_with(
        dmrun_bin_name(),
        |k| std::env::var(k).ok(),
        exe_dir.as_deref(),
        cwd.as_deref(),
        Some(Path::new(env!("CARGO_MANIFEST_DIR"))),
        dirs::data_local_dir().as_deref(),
        dirs::home_dir().as_deref(),
        path_var.as_deref(),
    )
}

#[allow(clippy::too_many_arguments)]
fn discover_dmrun_binary_with(
    bin_name: &str,
    mut env_lookup: impl FnMut(&str) -> Option<String>,
    exe_dir: Option<&Path>,
    cwd: Option<&Path>,
    manifest_dir: Option<&Path>,
    data_local_dir: Option<&Path>,
    home_dir: Option<&Path>,
    path_var: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    // 1. Explicit env overrides: DMRUN_BIN -> DMRUN
    for var in ["DMRUN_BIN", "DMRUN"] {
        if let Some(explicit) = env_lookup(var) {
            let trimmed = explicit.trim();
            if !trimmed.is_empty() {
                let p = PathBuf::from(trimmed);
                if p.is_file() {
                    return Some(p);
                }
                if p.is_dir() {
                    if let Some(found) = check_bin_in_base(&p, bin_name) {
                        return Some(found);
                    }
                }
            }
        }
    }

    // 2. Sibling of current_exe(): <exe_dir>/dmrun[.exe], <exe_dir>/bin/dmrun[.exe], <exe_dir>/../bin/dmrun[.exe]
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(dir) = exe_dir {
        if let Some(found) = check_bin_in_base(dir, bin_name) {
            return Some(found);
        }
        if let Some(parent) = dir.parent() {
            if let Some(found) = check_bin_in_base(parent, bin_name) {
                return Some(found);
            }
        }
        for ancestor in dir.ancestors().take(5) {
            roots.push(ancestor.to_path_buf());
        }
    }

    // 3. DMRUN_CLIENT_HOME/{,bin/}dmrun[.exe]
    if let Some(client_home) = env_lookup("DMRUN_CLIENT_HOME") {
        let trimmed = client_home.trim();
        if !trimmed.is_empty() {
            if let Some(found) = check_bin_in_base(Path::new(trimmed), bin_name) {
                return Some(found);
            }
        }
    }

    // 4. Standard per-user & system install locations (Windows & Linux).
    let mut install_bases: Vec<PathBuf> = Vec::new();
    if let Some(local_app_data) = env_lookup("LOCALAPPDATA")
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| data_local_dir.map(Path::to_path_buf))
    {
        install_bases.push(local_app_data.join("DMRunClient"));
        install_bases.push(local_app_data.join("dmrun-client"));
    }
    if let Some(xdg_data) = env_lookup("XDG_DATA_HOME").filter(|s| !s.trim().is_empty()) {
        install_bases.push(PathBuf::from(xdg_data).join("dmrun-client"));
    }
    if let Some(home) = home_dir {
        install_bases.push(home.join(".local").join("share").join("dmrun-client"));
        install_bases.push(home.join(".local").join("bin"));
    }
    #[cfg(unix)]
    {
        install_bases.push(PathBuf::from("/opt/dmrun-client"));
        install_bases.push(PathBuf::from("/opt/dmrun"));
    }
    for base in &install_bases {
        if let Some(found) = check_bin_in_base(base, bin_name) {
            return Some(found);
        }
    }

    // 5. Cargo workspace target/{release,fast-release,dev-fast,debug} & server/target/...
    if let Some(cwd_dir) = cwd {
        for ancestor in cwd_dir.ancestors().take(4) {
            roots.push(ancestor.to_path_buf());
        }
    }
    if let Some(manifest_parent) = manifest_dir.and_then(Path::parent) {
        roots.push(manifest_parent.to_path_buf());
    }

    const PROFILES: &[&str] = &["release", "fast-release", "dev-fast", "debug"];
    for root in &roots {
        for profile in PROFILES {
            for sub in ["target", "server/target"] {
                let candidate = root.join(sub).join(profile).join(bin_name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    // 6. $PATH
    if let Some(pv) = path_var {
        for dir in std::env::split_paths(pv) {
            let candidate = dir.join(bin_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

/// Auto-discover the compiled `studio/dist` web UI directory across:
/// `DMRUN_STUDIO_WEB_DIR` -> `DMRUN_STUDIO_WEB` -> `<exe_dir>/studio/dist` ->
/// `<exe_dir>/../studio/dist` -> `DMRUN_CLIENT_HOME/studio/dist` ->
/// standard install dirs -> workspace `studio/dist`.
pub fn discover_studio_web_dir() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let cwd = std::env::current_dir().ok();
    discover_studio_web_dir_with(
        |k| std::env::var(k).ok(),
        exe_dir.as_deref(),
        cwd.as_deref(),
        Some(Path::new(env!("CARGO_MANIFEST_DIR"))),
        dirs::data_local_dir().as_deref(),
        dirs::home_dir().as_deref(),
    )
}

fn discover_studio_web_dir_with(
    mut env_lookup: impl FnMut(&str) -> Option<String>,
    exe_dir: Option<&Path>,
    cwd: Option<&Path>,
    manifest_dir: Option<&Path>,
    data_local_dir: Option<&Path>,
    home_dir: Option<&Path>,
) -> Option<PathBuf> {
    for var in ["DMRUN_STUDIO_WEB_DIR", "DMRUN_STUDIO_WEB"] {
        if let Some(explicit) = env_lookup(var) {
            let trimmed = explicit.trim();
            if !trimmed.is_empty() {
                let p = PathBuf::from(trimmed);
                if p.is_dir() {
                    return Some(p);
                }
            }
        }
    }

    let mut search_roots: Vec<PathBuf> = Vec::new();
    if let Some(dir) = exe_dir {
        // Check `<exe_dir>/studio/dist` and `<exe_dir>/../studio/dist` first.
        search_roots.push(dir.to_path_buf());
        if let Some(parent) = dir.parent() {
            search_roots.push(parent.to_path_buf());
        }
    }
    if let Some(client_home) = env_lookup("DMRUN_CLIENT_HOME").filter(|s| !s.trim().is_empty()) {
        search_roots.push(PathBuf::from(client_home.trim()));
    }
    if let Some(local_app_data) = env_lookup("LOCALAPPDATA")
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| data_local_dir.map(Path::to_path_buf))
    {
        search_roots.push(local_app_data.join("DMRunClient"));
        search_roots.push(local_app_data.join("dmrun-client"));
    }
    if let Some(xdg_data) = env_lookup("XDG_DATA_HOME").filter(|s| !s.trim().is_empty()) {
        search_roots.push(PathBuf::from(xdg_data).join("dmrun-client"));
    }
    if let Some(home) = home_dir {
        search_roots.push(home.join(".local").join("share").join("dmrun-client"));
    }
    #[cfg(unix)]
    {
        search_roots.push(PathBuf::from("/opt/dmrun-client"));
    }
    if let Some(dir) = exe_dir {
        for ancestor in dir.ancestors().skip(2).take(3) {
            search_roots.push(ancestor.to_path_buf());
        }
    }
    if let Some(cwd_dir) = cwd {
        for ancestor in cwd_dir.ancestors().take(4) {
            search_roots.push(ancestor.to_path_buf());
        }
    }
    if let Some(manifest_parent) = manifest_dir.and_then(Path::parent) {
        search_roots.push(manifest_parent.to_path_buf());
    }

    let mut fallback_dir: Option<PathBuf> = None;
    for root in search_roots {
        let candidate = root.join("studio").join("dist");
        if candidate.join("index.html").is_file() {
            return Some(candidate);
        }
        if fallback_dir.is_none() && candidate.is_dir() {
            fallback_dir = Some(candidate);
        }
    }

    fallback_dir
}

/// Auto-discover the local `tools/vscode-dmrun` VS Code extension directory for developer hints.
pub fn discover_vscode_extension_path() -> Option<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        for ancestor in cwd.ancestors().take(4) {
            roots.push(ancestor.to_path_buf());
        }
    }
    if let Some(manifest_parent) = Path::new(env!("CARGO_MANIFEST_DIR")).parent() {
        roots.push(manifest_parent.to_path_buf());
    }
    for root in roots {
        let candidate = root.join("tools").join("vscode-dmrun");
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    None
}

// ── Internal Helpers ──────────────────────────────────────────────────────────

fn resolve_persona_route(persona: &str) -> (&'static str, Option<&'static str>) {
    let clean = persona.trim().trim_start_matches('#').to_ascii_lowercase();
    match clean.as_str() {
        "atelier-dmi" | "dmi" => ("atelier", Some("dmi")),
        "atelier-gags" | "gags" => ("atelier", Some("gags")),
        "atelier-world" | "world" => ("atelier", Some("world")),
        "atelier-dmm" | "dmm" => ("atelier", Some("dmm")),
        "atelier" => ("atelier", None),
        "operator" => ("operator", None),
        "developer" | "dev" => ("developer", None),
        "overview" | "" => ("overview", None),
        other if other.starts_with("atelier-") => ("atelier", None),
        _ => ("overview", None),
    }
}

fn strip_windows_verbatim_prefix(path: PathBuf) -> PathBuf {
    let Some(raw) = path.to_str() else {
        return path;
    };
    let stripped = if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        if rest.is_empty() {
            return path;
        }
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        if bytes.len() < 3
            || !bytes[0].is_ascii_alphabetic()
            || bytes[1] != b':'
            || (bytes[2] != b'\\' && bytes[2] != b'/')
        {
            return path;
        }
        rest.to_owned()
    } else {
        return path;
    };
    if stripped.len() > 248 {
        return path;
    }
    let tail: Vec<&str> = if let Some(unc) = stripped.strip_prefix(r"\\") {
        let mut parts = unc.split(['\\', '/']);
        let server = parts.next().unwrap_or("");
        let share = parts.next().unwrap_or("");
        if server.is_empty() || share.is_empty() {
            return path;
        }
        parts.collect()
    } else {
        stripped[3..].split(['\\', '/']).collect()
    };
    for seg in tail {
        if seg.is_empty() {
            continue;
        }
        if seg == "." || seg == ".." || seg.ends_with(' ') || seg.ends_with('.') {
            return path;
        }
        let stem = seg.split('.').next().unwrap_or(seg).to_ascii_uppercase();
        if matches!(
            stem.as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        ) {
            return path;
        }
    }
    PathBuf::from(stripped)
}

fn canonicalize_clean(path: &Path) -> PathBuf {
    strip_windows_verbatim_prefix(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()))
}

fn normalize_workspace_path(workspace: &str) -> PathBuf {
    let trimmed = workspace.trim();
    let raw = if trimmed.is_empty() {
        PathBuf::from(".")
    } else {
        PathBuf::from(trimmed)
    };
    canonicalize_clean(&raw)
}

fn is_local_or_private_host(raw_without_scheme: &str) -> bool {
    let host_part = raw_without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let host = if let Some(rest) = host_part.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host_part.split(':').next().unwrap_or("")
    };
    host == "localhost"
        || host == "127.0.0.1"
        || host == "::1"
        || host.starts_with("10.")
        || host.starts_with("192.168.")
        || host.starts_with("172.16.")
        || host.starts_with("172.17.")
        || host.starts_with("172.18.")
        || host.starts_with("172.19.")
        || host.starts_with("172.2")
        || host.starts_with("172.30.")
        || host.starts_with("172.31.")
}

/// Normalize a user-supplied DMRun Studio URL (stripping `#atelier`/`#operator` hashes,
/// `?query` parameters, `/index.html`, and trailing slashes; inferring `https://` for
/// public domains and `http://` for loopback/LAN hosts) and extract an embedded `?token=`
/// if `raw_token` is blank.
pub fn normalize_studio_url_and_token(
    raw_url: &str,
    raw_token: &str,
) -> Result<(String, String), String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err("Studio URL cannot be empty".to_string());
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else if is_local_or_private_host(trimmed) {
        format!("http://{trimmed}")
    } else {
        format!("https://{trimmed}")
    };
    let mut parsed =
        url::Url::parse(&with_scheme).map_err(|e| format!("Invalid Studio URL '{raw_url}': {e}"))?;
    match parsed.scheme() {
        "http" | "https" => {}
        scheme => {
            return Err(format!(
                "Unsupported Studio URL scheme '{scheme}' (expected http or https)"
            ));
        }
    }
    if parsed.host_str().is_none() {
        return Err(format!("Invalid Studio URL '{raw_url}': missing host"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Studio URL must not contain embedded credentials (use the Token field instead)".to_string());
    }
    let mut effective_token = raw_token.trim().to_string();
    if effective_token.is_empty() {
        if let Some((_, val)) = parsed.query_pairs().find(|(k, _)| k == "token") {
            let trimmed_tok = val.trim();
            if !trimmed_tok.is_empty() {
                effective_token = trimmed_tok.to_string();
            }
        }
    }
    if effective_token
        .bytes()
        .any(|b| b < 0x20 || b == 0x7f)
    {
        return Err("Studio token contains invalid control characters".to_string());
    }
    parsed.set_query(None);
    parsed.set_fragment(None);
    let cleaned_path = parsed
        .path()
        .strip_suffix("/index.html")
        .unwrap_or_else(|| parsed.path())
        .trim_end_matches('/')
        .to_string();
    parsed.set_path(&cleaned_path);
    Ok((
        parsed.as_str().trim_end_matches('/').to_string(),
        effective_token,
    ))
}

fn extract_studio_host(base_url: &str) -> Option<String> {
    let parsed = url::Url::parse(base_url.trim()).ok()?;
    parsed.host_str().map(str::to_string)
}

fn derive_instance_connect_url(
    public_url: &str,
    studio_host: Option<&str>,
    bind_addr: &str,
    http_port: u16,
) -> String {
    let trimmed_pub = public_url.trim();
    if trimmed_pub.starts_with("http://") || trimmed_pub.starts_with("https://") {
        return trimmed_pub.to_string();
    }
    let is_loopback_studio = studio_host.is_none_or(|h| {
        h.eq_ignore_ascii_case("localhost") || h == "127.0.0.1" || h == "::1" || h == "[::1]"
    });
    if !is_loopback_studio {
        if let Some(host) = studio_host {
            return format!("http://{host}:{http_port}");
        }
    }
    let trimmed_bind = bind_addr.trim();
    let host = if trimmed_bind.is_empty()
        || trimmed_bind == "0.0.0.0"
        || trimmed_bind == "::"
        || trimmed_bind == "[::]"
    {
        "127.0.0.1"
    } else {
        trimmed_bind
    };
    format!("http://{host}:{http_port}")
}

fn pick_free_loopback_port() -> Result<u16, String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Failed to allocate free local Studio port: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Failed to read allocated Studio port: {e}"))?
        .port();
    drop(listener);
    Ok(port)
}

fn generate_hex_token_32() -> Result<String, String> {
    let rng = SystemRandom::new();
    let mut bytes = [0u8; 16];
    rng.fill(&mut bytes)
        .map_err(|_| "Failed to generate random Studio token".to_string())?;
    let mut out = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    Ok(out)
}

fn should_skip_scan_dir(name: &str) -> bool {
    matches!(
        name,
        ".git"
            | "target"
            | "node_modules"
            | "data"
            | ".dmrun-cache"
            | "dist"
            | "build"
            | ".cargo"
            | ".venv"
            | "__pycache__"
    )
}

fn looks_like_gags_json_path(path: &Path) -> bool {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    lower.contains("greyscale") || lower.contains("gags")
}

fn dir_has_top_level_dme(dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in rd.flatten().take(256) {
        let p = entry.path();
        if p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dme")) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn build_studio_view_url_maps_personas_and_encodes_token() {
        assert_eq!(
            build_studio_view_url("http://127.0.0.1:8400", "abc123", "operator"),
            "http://127.0.0.1:8400/?token=abc123#operator"
        );
        assert_eq!(
            build_studio_view_url("http://127.0.0.1:8400/", "abc123", "atelier-dmi"),
            "http://127.0.0.1:8400/?token=abc123&tool=dmi#atelier"
        );
        assert_eq!(
            build_studio_view_url("http://127.0.0.1:8400", "abc123", "atelier-gags"),
            "http://127.0.0.1:8400/?token=abc123&tool=gags#atelier"
        );
        assert_eq!(
            build_studio_view_url("http://127.0.0.1:8400", "abc123", "atelier-dmm"),
            "http://127.0.0.1:8400/?token=abc123&tool=dmm#atelier"
        );
        assert_eq!(
            build_studio_view_url("https://ops.example.com/studio", "a+b/c=", "developer"),
            "https://ops.example.com/studio?token=a%2Bb%2Fc%3D#developer"
        );
        assert_eq!(
            build_studio_view_url("http://127.0.0.1:8400", "", "atelier"),
            "http://127.0.0.1:8400/#atelier"
        );
        assert_eq!(
            build_studio_view_url("http://127.0.0.1:8400", "", "unknown-tab"),
            "http://127.0.0.1:8400/#overview"
        );
    }

    #[test]
    fn world_builder_routes_to_the_same_tool_locally_and_through_the_proxy() {
        let base = "http://127.0.0.1:41234";
        for persona in ["world", "atelier-world"] {
            assert_eq!(build_studio_view_url(base, "", persona), format!("{base}/?tool=world#atelier"));
            assert_eq!(
                build_studio_proxy_url(base, persona),
                format!("{base}/studio-proxy/?embed=1&persona={persona}&tool=world#atelier")
            );
            assert_eq!(studio_window_title(persona, true), "世界建造");
            assert_eq!(studio_window_title(persona, false), "World Builder");
        }
    }

    #[test]
    fn scan_workspace_assets_counts_dmi_dmm_dme_and_gags() {
        let unique = format!(
            "dmrun-studio-scan-test-{}-{}",
            std::process::id(),
            generate_hex_token_32().unwrap()
        );
        let root = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(root.join("icons/mob")).unwrap();
        std::fs::create_dir_all(root.join("_maps/station")).unwrap();
        std::fs::create_dir_all(root.join("code/modules/greyscale/json_configs")).unwrap();
        std::fs::create_dir_all(root.join("gags")).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("target")).unwrap();

        std::fs::write(root.join("tgstation.dme"), "#define CBT\n").unwrap();
        std::fs::write(root.join("icons/mob/human.dmi"), b"PNG").unwrap();
        std::fs::write(root.join("icons/turf.dmi"), b"PNG").unwrap();
        std::fs::write(root.join("_maps/station/box.dmm"), "//MAP").unwrap();
        std::fs::write(
            root.join("code/modules/greyscale/json_configs/jumpsuit.json"),
            "{}",
        )
        .unwrap();
        std::fs::write(root.join("gags/visor.json"), "{}").unwrap();
        // Ordinary non-GAGS JSON should not be counted as GAGS.
        std::fs::write(root.join("package.json"), "{}").unwrap();
        // Ignored build/VCS directories must not be scanned.
        std::fs::write(root.join(".git/ignored.dmi"), b"PNG").unwrap();
        std::fs::write(root.join("target/ignored.dmm"), "//MAP").unwrap();

        let counts = scan_workspace_assets(root.to_str().unwrap());
        let _ = std::fs::remove_dir_all(&root);

        assert_eq!(counts.dme_files, 1);
        assert_eq!(counts.dmi_files, 2);
        assert_eq!(counts.dmm_files, 1);
        assert_eq!(counts.gags_json_files, 2);
        assert!(!counts.truncated);
        assert!(!counts.gags_capped);
    }

    #[test]
    fn scan_workspace_assets_prioritizes_gags_and_core_assets_over_large_filler_trees() {
        let unique = format!(
            "dmrun-studio-priority-scan-{}-{}",
            std::process::id(),
            generate_hex_token_32().unwrap()
        );
        let root = std::env::temp_dir().join(unique);
        // Create > MAX_SCAN_ENTRIES filler files in an early subdirectory that would starve naive BFS.
        let filler = root.join("aaa_filler");
        std::fs::create_dir_all(&filler).unwrap();
        for i in 0..8_200 {
            std::fs::write(filler.join(format!("dummy_{i}.txt")), b"").unwrap();
        }
        std::fs::create_dir_all(root.join("code/modules/greyscale/json_configs")).unwrap();
        std::fs::create_dir_all(root.join("code/datums/greyscale/json_configs")).unwrap();
        std::fs::create_dir_all(root.join("icons/mob")).unwrap();
        std::fs::create_dir_all(root.join("_maps/station")).unwrap();

        std::fs::write(root.join("tgstation.dme"), "#define CBT\n").unwrap();
        std::fs::write(
            root.join("code/modules/greyscale/json_configs/shirt.json"),
            "{}",
        )
        .unwrap();
        std::fs::write(
            root.join("code/datums/greyscale/json_configs/hat.json"),
            "{}",
        )
        .unwrap();
        std::fs::write(root.join("icons/mob/human.dmi"), b"PNG").unwrap();
        std::fs::write(root.join("_maps/station/delta.dmm"), "//MAP").unwrap();

        let counts = scan_workspace_assets(root.to_str().unwrap());
        let _ = std::fs::remove_dir_all(&root);

        assert_eq!(counts.dme_files, 1);
        assert_eq!(counts.gags_json_files, 2);
        assert_eq!(counts.dmi_files, 1);
        assert_eq!(counts.dmm_files, 1);
        assert!(counts.truncated, "filler tree exceeds entry cap");
        assert!(
            !counts.gags_capped,
            "priority GAGS scan finished before hitting general BFS cap"
        );
    }

    #[test]
    fn scan_workspace_assets_finds_real_gags_when_configured() {
        let Ok(game_dir) = std::env::var("DMRUN_TEST_GAME_DIR") else {
            return;
        };
        let game_path = Path::new(&game_dir);
        if !game_path.is_dir() {
            return;
        }
        let counts = scan_workspace_assets(game_path.to_str().unwrap());
        assert!(
            counts.gags_json_files > 0,
            "expected > 0 GAGS JSON configs in {}, got {:?}",
            game_path.display(),
            counts
        );
        assert!(
            !counts.gags_capped,
            "expected priority GAGS scan to complete without hitting cap: {:?}",
            counts
        );
        assert!(counts.dme_files >= 1);
        assert!(counts.dmi_files > 0);
        assert!(counts.dmm_files > 0);
    }

    #[test]
    fn normalize_studio_url_and_token_strips_hash_extracts_token_and_infers_scheme() {
        assert_eq!(
            normalize_studio_url_and_token("https://studio.spacestation14cn.com/#atelier", "")
                .unwrap(),
            ("https://studio.spacestation14cn.com".into(), "".into())
        );
        assert_eq!(
            normalize_studio_url_and_token(
                "https://studio.spacestation14cn.com/?token=tok_abc123#operator",
                ""
            )
            .unwrap(),
            ("https://studio.spacestation14cn.com".into(), "tok_abc123".into())
        );
        assert_eq!(
            normalize_studio_url_and_token("studio.spacestation14cn.com/#operator", "explicit_tok")
                .unwrap(),
            ("https://studio.spacestation14cn.com".into(), "explicit_tok".into())
        );
        assert_eq!(
            normalize_studio_url_and_token("127.0.0.1:8400/#atelier", "").unwrap(),
            ("http://127.0.0.1:8400".into(), "".into())
        );
        assert!(normalize_studio_url_and_token("javascript:alert(1)", "").is_err());
    }

    #[test]
    fn parse_studio_instances_json_derives_connect_urls_and_telemetry() {
        let payload = serde_json::json!({
            "ok": true,
            "instances": [
                {
                    "id": "nova-cn",
                    "name": "NovaSector CN",
                    "branch": "master",
                    "http_port": 8390,
                    "bind_addr": "0.0.0.0",
                    "public_url": "",
                    "test_merges": [
                        { "pr_number": 101, "enabled": true },
                        { "pr_number": 102, "enabled": false }
                    ],
                    "runtime": {
                        "state": "running",
                        "git_commit": "abcdef1234567890",
                        "git_branch": "production",
                        "pending_deploy": true,
                        "telemetry": {
                            "online": true,
                            "players": 42
                        }
                    }
                },
                {
                    "id": "public-srv",
                    "name": "Public Station",
                    "branch": "main",
                    "http_port": 8380,
                    "bind_addr": "127.0.0.1",
                    "public_url": "https://play.example.com/",
                    "runtime": {
                        "state": "stopped"
                    }
                }
            ]
        });

        let local = parse_studio_instances_json("http://127.0.0.1:8400", &payload).unwrap();
        assert_eq!(local.len(), 2);
        assert_eq!(local[0].id, "nova-cn");
        assert_eq!(local[0].branch, "production");
        assert_eq!(local[0].commit.as_deref(), Some("abcdef12"));
        assert_eq!(local[0].players, 42);
        assert!(local[0].online);
        assert!(local[0].pending_deploy);
        assert_eq!(local[0].active_test_merges, 1);
        assert_eq!(local[0].connect_url, "http://127.0.0.1:8390");
        assert_eq!(local[1].connect_url, "https://play.example.com/");
        assert!(!local[1].online);

        let remote = parse_studio_instances_json("https://vps.example.org:8400", &payload).unwrap();
        assert_eq!(remote[0].connect_url, "http://vps.example.org:8390");
    }

    #[test]
    fn generate_hex_token_produces_32_random_hex_chars() {
        let a = generate_hex_token_32().unwrap();
        let b = generate_hex_token_32().unwrap();
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn probe_studio_instances_sends_bearer_token_and_parses_response() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            assert!(req.starts_with("GET /api/v1/instances HTTP/"));
            assert!(
                req.to_ascii_lowercase()
                    .contains("authorization: bearer secret-token-123")
            );
            let body = r#"{"ok":true,"instances":[{"id":"test1","name":"Test Station","branch":"master","http_port":8388,"bind_addr":"127.0.0.1","runtime":{"state":"running","git_commit":"1234567890","telemetry":{"online":true,"players":5}}}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(resp.as_bytes()).unwrap();
        });

        let rows = probe_studio_instances(&format!("http://{addr}"), "secret-token-123").unwrap();
        server.join().unwrap();

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "Test Station");
        assert_eq!(rows[0].players, 5);
        assert_eq!(rows[0].connect_url, "http://127.0.0.1:8388");
    }

    #[test]
    fn discover_dmrun_binary_checks_env_sibling_client_home_and_install_dirs() {
        let unique = format!(
            "dmrun-studio-discover-test-{}-{}",
            std::process::id(),
            generate_hex_token_32().unwrap()
        );
        let root = std::env::temp_dir().join(unique);
        let exe_dir = root.join("app/bin");
        let client_home = root.join("client-home");
        let local_app = root.join("local-app");
        let studio_web = client_home.join("studio/dist");
        std::fs::create_dir_all(&exe_dir).unwrap();
        std::fs::create_dir_all(client_home.join("bin")).unwrap();
        std::fs::create_dir_all(local_app.join("DMRunClient")).unwrap();
        std::fs::create_dir_all(&studio_web).unwrap();

        let home_bin = client_home.join("bin/dmrun.exe");
        let local_bin = local_app.join("DMRunClient/dmrun.exe");
        let sibling_bin = exe_dir.join("dmrun.exe");
        std::fs::write(&home_bin, b"PE").unwrap();
        std::fs::write(&local_bin, b"PE").unwrap();
        std::fs::write(studio_web.join("index.html"), b"<html></html>").unwrap();

        // Found via DMRUN_CLIENT_HOME/bin/dmrun.exe when sibling missing.
        let found_home = discover_dmrun_binary_with(
            "dmrun.exe",
            |k| match k {
                "DMRUN_CLIENT_HOME" => Some(client_home.to_string_lossy().into_owned()),
                _ => None,
            },
            Some(&exe_dir),
            None,
            None,
            None,
            None,
            None,
        );
        assert_eq!(found_home.as_deref(), Some(home_bin.as_path()));

        // Found via %LOCALAPPDATA%/DMRunClient/dmrun.exe.
        let found_local = discover_dmrun_binary_with(
            "dmrun.exe",
            |k| match k {
                "LOCALAPPDATA" => Some(local_app.to_string_lossy().into_owned()),
                _ => None,
            },
            Some(&exe_dir),
            None,
            None,
            None,
            None,
            None,
        );
        assert_eq!(found_local.as_deref(), Some(local_bin.as_path()));

        // Sibling takes priority over DMRUN_CLIENT_HOME.
        std::fs::write(&sibling_bin, b"PE").unwrap();
        let found_sib = discover_dmrun_binary_with(
            "dmrun.exe",
            |k| match k {
                "DMRUN_CLIENT_HOME" => Some(client_home.to_string_lossy().into_owned()),
                _ => None,
            },
            Some(&exe_dir),
            None,
            None,
            None,
            None,
            None,
        );
        assert_eq!(found_sib.as_deref(), Some(sibling_bin.as_path()));

        // Studio web dir discovered via DMRUN_CLIENT_HOME and DMRUN_STUDIO_WEB_DIR.
        let found_web = discover_studio_web_dir_with(
            |k| match k {
                "DMRUN_CLIENT_HOME" => Some(client_home.to_string_lossy().into_owned()),
                _ => None,
            },
            Some(&exe_dir),
            None,
            None,
            None,
            None,
        );
        assert_eq!(found_web.as_deref(), Some(studio_web.as_path()));

        let avail_missing = build_studio_availability(None, Some(studio_web.clone()));
        assert!(!avail_missing.ready);
        assert!(!avail_missing.engine_ready);
        assert!(avail_missing.web_ready);
        assert!(avail_missing.friendly_error(true).contains("DMRUN_BIN"));
        assert!(avail_missing.friendly_error(false).contains("DMRUN_BIN"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn build_studio_proxy_url_routes_personas_and_optional_bridge_auth() {
        let base = "http://127.0.0.1:41234";
        assert_eq!(
            build_studio_proxy_url(base, "atelier-dmi"),
            "http://127.0.0.1:41234/studio-proxy/?embed=1&persona=atelier-dmi&tool=dmi#atelier"
        );
        assert_eq!(
            build_studio_proxy_url(base, "dmi"),
            "http://127.0.0.1:41234/studio-proxy/?embed=1&persona=dmi&tool=dmi#atelier"
        );
        assert_eq!(
            build_studio_proxy_url(base, "atelier-gags"),
            "http://127.0.0.1:41234/studio-proxy/?embed=1&persona=atelier-gags&tool=gags#atelier"
        );
        assert_eq!(
            build_studio_proxy_url(base, "atelier-dmm"),
            "http://127.0.0.1:41234/studio-proxy/?embed=1&persona=atelier-dmm&tool=dmm#atelier"
        );
        assert_eq!(
            build_studio_proxy_url(base, "developer"),
            "http://127.0.0.1:41234/studio-proxy/?embed=1&persona=developer#developer"
        );
        assert_eq!(
            build_studio_proxy_url(base, "operator"),
            "http://127.0.0.1:41234/studio-proxy/?embed=1&persona=operator#operator"
        );
        assert_eq!(
            build_studio_proxy_url("http://127.0.0.1:41234/", ""),
            "http://127.0.0.1:41234/studio-proxy/?embed=1&persona=overview#overview"
        );
        assert_eq!(
            build_studio_proxy_url_with_auth(base, "dmi", Some("bridge-secret-123")),
            "http://127.0.0.1:41234/studio-proxy/?embed=1&persona=dmi&tool=dmi&dmrun_tok=bridge-secret-123#atelier"
        );
        assert_eq!(studio_window_title("dmi", true), "DMI 像素工坊");
        assert_eq!(studio_window_title("gags", false), "GAGS Palette Atelier");
        assert_eq!(studio_window_title("dev", true), "开发者工作台");
    }

    #[test]
    fn detect_local_workspaces_prioritizes_station_starter_before_hello_and_skips_home() {
        let unique = format!(
            "dmrun-starter-detect-test-{}-{}",
            std::process::id(),
            generate_hex_token_32().unwrap()
        );
        let root = std::env::temp_dir().join(unique);
        let home_dir = root.join("home");
        let work_dir = home_dir.join("launcher");
        let starter_dir = root.join("client-home/examples/station-starter");
        let hello_dir = work_dir.join("examples/hello");
        std::fs::create_dir_all(&work_dir).unwrap();
        std::fs::create_dir_all(&starter_dir).unwrap();
        std::fs::create_dir_all(&hello_dir).unwrap();
        std::fs::write(starter_dir.join("station.dme"), "// starter\n").unwrap();
        std::fs::write(hello_dir.join("hello.dme"), "// hello\n").unwrap();

        let client_home = root.join("client-home");
        let detected = detect_local_workspaces_with(
            |k| match k {
                "DMRUN_CLIENT_HOME" => Some(client_home.to_string_lossy().into_owned()),
                _ => None,
            },
            None,
            &work_dir,
            None,
            None,
            Some(&home_dir),
        );
        let starter_found = discover_starter_workspace_with(
            |k| match k {
                "DMRUN_CLIENT_HOME" => Some(client_home.to_string_lossy().into_owned()),
                _ => None,
            },
            None,
            Some(work_dir.as_path()),
            None,
            None,
            Some(&home_dir),
        );

        let canon_starter = canonicalize_clean(&starter_dir);
        let canon_hello = canonicalize_clean(&hello_dir);
        let canon_home = canonicalize_clean(&home_dir);

        assert_eq!(starter_found.as_deref(), Some(canon_starter.as_path()));
        assert!(
            detected.len() >= 2,
            "expected at least starter and hello workspaces, got {:?}",
            detected
        );
        assert_eq!(detected[0].label, "examples/station-starter");
        assert_eq!(PathBuf::from(&detected[0].path), canon_starter);
        assert!(detected[0].has_dme);
        let hello_pos = detected
            .iter()
            .position(|w| PathBuf::from(&w.path) == canon_hello)
            .expect("hello workspace should still be detected");
        assert!(
            0 < hello_pos,
            "examples/station-starter must rank ahead of examples/hello: {:?}",
            detected
        );
        assert!(
            !detected.iter().any(|w| PathBuf::from(&w.path) == canon_home),
            "non-dme home directory must never be suggested as a workspace: {:?}",
            detected
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn detects_studio_lock_conflicts_and_managed_cmdline() {
        assert!(is_studio_lock_conflict(
            "Error: another Studio or managed world still holds this lock\nCaused by:\n  lock acquisition failed"
        ));
        assert!(!is_studio_lock_conflict("Error: port already in use"));

        let args = vec![
            "/nix/store/abc-dmrun-client/libexec/dmrun-client/dmrun".to_string(),
            "studio".to_string(),
            "--bind".to_string(),
            "127.0.0.1".to_string(),
            "--data".to_string(),
            "/home/u/.local/share/dmrun-client/studio-data".to_string(),
        ];
        assert!(cmdline_matches_managed_studio(
            &args,
            "/home/u/.local/share/dmrun-client/studio-data",
            "/home/u/.local/share/dmrun-client/studio-data"
        ));
        assert!(!cmdline_matches_managed_studio(
            &args,
            "/tmp/other-studio-data",
            "/tmp/other-studio-data"
        ));
        let non_studio = vec!["dmrun".to_string(), "run".to_string(), "game.dme".to_string()];
        assert!(!cmdline_matches_managed_studio(
            &non_studio,
            "/home/u/.local/share/dmrun-client/studio-data",
            "/home/u/.local/share/dmrun-client/studio-data"
        ));
    }

    #[test]
    fn strip_windows_verbatim_prefix_cleans_standard_paths_and_preserves_long_or_reserved() {
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from(
                r"\\?\C:\Users\Player\AppData\Local\DMRunClient\examples\station-starter"
            )),
            PathBuf::from(r"C:\Users\Player\AppData\Local\DMRunClient\examples\station-starter")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from(r"\\?\UNC\srv\share\studio")),
            PathBuf::from(r"\\srv\share\studio")
        );
        let too_long = format!(r"\\?\C:\{}\ws", "x".repeat(250));
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from(&too_long)),
            PathBuf::from(&too_long)
        );
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from("/home/user/station")),
            PathBuf::from("/home/user/station")
        );
    }
}
