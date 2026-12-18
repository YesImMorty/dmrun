//! Unified DMRun Studio & Native TGS Control Plane.
//!
//! Provides a clean, self-contained Rust backend serving:
//! - Server Operator Native-TGS instance management (git sync, PR test-merge,
//!   rollback, visual config editor with atomic backups, process supervisor,
//!   live SSE log streaming, round-end deploy, auto-pull scheduler & crash watchdog)
//! - Developer Studio tooling (toolchain detection, hot-reload & profiler proxy,
//!   isolated inline DM / Stock BYOND repro runner)
//! - Pluggable `/api/v1/atelier/*` route hook for DMRun Atelier visual editors
//! - Static SPA hosting from `web_dir`

pub mod auth;
pub mod developer;
#[cfg(windows)]
mod job;
pub mod fs_picker;
pub mod live_mapping;
pub mod operator;
pub mod platform_update;
mod preview;
pub mod rbac;
pub mod self_update;
pub mod server;
#[cfg(target_os = "linux")]
pub use dmrun_core::xdg_portal;

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// Generic HTTP response returned by pluggable handlers such as Atelier.
#[derive(Debug, Clone)]
pub struct StudioResponse {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
    pub extra_headers: Vec<(String, String)>,
}

impl StudioResponse {
    pub fn json(status: u16, value: serde_json::Value) -> Self {
        Self {
            status,
            content_type: "application/json; charset=utf-8".to_string(),
            body: value.to_string().into_bytes(),
            extra_headers: Vec::new(),
        }
    }

    pub fn bytes(status: u16, content_type: impl Into<String>, body: Vec<u8>) -> Self {
        Self {
            status,
            content_type: content_type.into(),
            body,
            extra_headers: Vec::new(),
        }
    }

    pub fn text(status: u16, content_type: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            status,
            content_type: content_type.into(),
            body: body.into().into_bytes(),
            extra_headers: Vec::new(),
        }
    }

    pub fn error(status: u16, message: impl Into<String>) -> Self {
        Self::json(
            status,
            serde_json::json!({
                "ok": false,
                "error": message.into(),
            }),
        )
    }

    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.extra_headers.push((name.into(), value.into()));
        self
    }
}

/// Pluggable HTTP handler for `/api/v1/atelier/*` routes.
/// Arguments: `(method, path, query, body, workspace_root)`.
pub type AtelierHandler =
    Arc<dyn Fn(&str, &str, &str, &[u8], &Path) -> Option<StudioResponse> + Send + Sync>;

/// Alias for [`AtelierHandler`].
pub type AtelierRouter = AtelierHandler;

/// Configuration for the DMRun Studio & Control Plane server.
#[derive(Clone)]
pub struct StudioConfig {
    pub bind: IpAddr,
    pub http_port: u16,
    pub data_dir: PathBuf,
    pub workspace_root: PathBuf,
    pub workspace_readonly: bool,
    pub web_dir: PathBuf,
    pub token: Option<String>,
    pub no_auth: bool,
    pub dmrun_bin: Option<PathBuf>,
    pub atelier_handler: Option<AtelierHandler>,
    pub self_update: self_update::SelfUpdateConfig,
    pub platform_update: platform_update::PlatformUpdateConfig,
}

impl Default for StudioConfig {
    fn default() -> Self {
        Self {
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
            http_port: 8400,
            data_dir: PathBuf::from("data/dmrun-studio"),
            workspace_root: PathBuf::from("."),
            workspace_readonly: false,
            web_dir: PathBuf::from("studio/dist"),
            token: None,
            no_auth: false,
            dmrun_bin: None,
            atelier_handler: None,
            self_update: self_update::SelfUpdateConfig::default(),
            platform_update: platform_update::PlatformUpdateConfig::default(),
        }
    }
}

impl fmt::Debug for StudioConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StudioConfig")
            .field("bind", &self.bind)
            .field("http_port", &self.http_port)
            .field("data_dir", &self.data_dir)
            .field("workspace_root", &self.workspace_root)
            .field("workspace_readonly", &self.workspace_readonly)
            .field("web_dir", &self.web_dir)
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .field("no_auth", &self.no_auth)
            .field("dmrun_bin", &self.dmrun_bin)
            .field("has_atelier_handler", &self.atelier_handler.is_some())
            .finish()
    }
}

/// Running Studio server handle (used by `spawn_for_test` and embedded hosts).
/// Stops the server and managed child processes cleanly on drop.
pub struct StudioHandle {
    inner: server::RunningServer,
}

impl StudioHandle {
    pub fn addr(&self) -> SocketAddr {
        self.inner.addr()
    }

    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr())
    }

    pub fn token(&self) -> Option<&str> {
        self.inner.token()
    }

    pub fn data_dir(&self) -> &Path {
        self.inner.data_dir()
    }

    pub fn stop(&mut self) {
        self.inner.stop();
    }

    pub fn restart_requested(&self) -> bool {
        self.inner.restart_requested()
    }
}

impl Drop for StudioHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Start the Studio HTTP server and block until shutdown signal (Ctrl-C / SIGTERM).
pub fn run(config: StudioConfig) -> anyhow::Result<()> {
    let _ = dmrun_core::shutdown::install();
    let mut handle = server::start_server(config, true)?;
    let addr = handle.addr();
    eprintln!("[studio] listening on http://{addr}/");
    if let Some(token) = handle.token() {
        eprintln!("[studio] auth token: {token}");
        eprintln!("[studio] quick login: http://{addr}/?token={token}");
    } else {
        eprintln!("[studio] auth mode: --no-auth (strict loopback only)");
    }
    while !dmrun_core::shutdown::requested() && !handle.restart_requested() {
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    if handle.restart_requested() && !dmrun_core::shutdown::requested() {
        let reason = handle.restart_reason().unwrap_or_else(|| "auto".to_string());
        let exit_code = handle.reboot_exit_code();
        let target_exe = handle.target_exe().map(Path::to_path_buf);
        eprintln!("[studio] stopping listener for self-replacement (reason={reason})...");
        handle.stop();
        self_update::execute_self_replace(exit_code, target_exe.as_deref(), &reason);
    }
    eprintln!("[studio] shutting down...");
    handle.stop();
    Ok(())
}

/// Spawn a Studio server in the background (binding port 0 if `config.http_port == 0`),
/// returning a RAII handle that shuts down cleanly on drop.
pub fn spawn_for_test(config: StudioConfig) -> anyhow::Result<StudioHandle> {
    let inner = server::start_server(config, false)?;
    Ok(StudioHandle { inner })
}

/// Current Unix epoch timestamp in milliseconds.
pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Strip safe Windows verbatim extended-length prefixes (`\\?\C:\...` -> `C:\...`,
/// `\\?\UNC\host\share\...` -> `\\host\share\...`) so paths passed to child processes,
/// DM compilers, and environment variables (`TEMP`/`TMP`) do not break Windows APIs.
///
/// Keeps verbatim prefixes intact when stripping would exceed legacy `MAX_PATH` safety
/// margins (> 248 chars) or involve trailing-dot/space/DOS-reserved path segments.
pub(crate) fn strip_windows_verbatim_prefix(path: PathBuf) -> PathBuf {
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
        let stem = seg.split('.').next().unwrap_or(seg);
        if is_windows_reserved_device_name(stem) {
            return path;
        }
    }

    PathBuf::from(stripped)
}

fn is_windows_reserved_device_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    matches!(
        upper.as_str(),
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
    )
}

/// Canonicalize `path` when possible and strip safe Windows `\\?\` verbatim prefixes.
pub(crate) fn canonicalize_clean(path: &Path) -> PathBuf {
    strip_windows_verbatim_prefix(
        std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()),
    )
}

/// Check if a path exists and is an executable regular file.
pub(crate) fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        (meta.permissions().mode() & 0o111) != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn resolve_explicit_executable(path: &Path) -> Option<PathBuf> {
    if is_executable_file(path) {
        return Some(canonicalize_clean(path));
    }
    #[cfg(windows)]
    {
        if !path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            let mut with_exe = path.as_os_str().to_os_string();
            with_exe.push(".exe");
            let exe_path = PathBuf::from(with_exe);
            if is_executable_file(&exe_path) {
                return Some(canonicalize_clean(&exe_path));
            }
        }
    }
    None
}

/// Search `PATH` for an executable binary.
pub(crate) fn find_on_path(cmd: &str) -> Option<PathBuf> {
    let p = Path::new(cmd);
    if cmd.contains(std::path::MAIN_SEPARATOR) || cmd.contains('/') || cmd.contains('\\') {
        return resolve_explicit_executable(p);
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(cmd);
        if is_executable_file(&cand) {
            return Some(canonicalize_clean(&cand));
        }
        #[cfg(windows)]
        {
            let exe = dir.join(format!("{cmd}.exe"));
            if is_executable_file(&exe) {
                return Some(canonicalize_clean(&exe));
            }
        }
    }
    None
}

/// Append `.exe` on Windows when not already present.
pub(crate) fn platform_bin_name(name: &str) -> String {
    #[cfg(windows)]
    {
        if name.to_ascii_lowercase().ends_with(".exe") {
            name.to_owned()
        } else {
            format!("{name}.exe")
        }
    }
    #[cfg(not(windows))]
    {
        name.to_owned()
    }
}

/// Auto-detect the `dmrun` server executable:
/// 1. Explicit `config.dmrun_bin`
/// 2. `DMRUN` / `DMRUN_BIN` env vars
/// 3. Current executable if its filename is `dmrun` (or sibling `dmrun[.exe]` / `bin/dmrun[.exe]`)
/// 4. `DMRUN_CLIENT_HOME/{,bin/}dmrun[.exe]`
/// 5. Workspace `target/{release,fast-release,dev-fast,debug}/dmrun[.exe]` and `server/target/...`
/// 6. `dmrun[.exe]` on `PATH`
pub fn detect_dmrun_bin(explicit: Option<&Path>, workspace_root: &Path) -> Option<PathBuf> {
    let bin_name = platform_bin_name("dmrun");
    if let Some(p) = explicit {
        if let Some(found) = resolve_explicit_executable(p) {
            return Some(found);
        }
        if p.is_dir() {
            for cand in [p.join(&bin_name), p.join("bin").join(&bin_name)] {
                if is_executable_file(&cand) {
                    return Some(canonicalize_clean(&cand));
                }
            }
        }
        let rel = workspace_root.join(p);
        if let Some(found) = resolve_explicit_executable(&rel) {
            return Some(found);
        }
    }
    for var in ["DMRUN", "DMRUN_BIN"] {
        if let Ok(v) = std::env::var(var) {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                let env_path = Path::new(trimmed);
                if env_path.is_dir() {
                    for cand in [env_path.join(&bin_name), env_path.join("bin").join(&bin_name)] {
                        if is_executable_file(&cand) {
                            return Some(canonicalize_clean(&cand));
                        }
                    }
                }
                if let Some(found) = find_on_path(trimmed) {
                    return Some(found);
                }
                let rel = workspace_root.join(trimmed);
                if let Some(found) = resolve_explicit_executable(&rel) {
                    return Some(found);
                }
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let stem = exe
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if stem.eq_ignore_ascii_case("dmrun") && is_executable_file(&exe) {
            return Some(canonicalize_clean(&exe));
        }
        if let Some(dir) = exe.parent() {
            for cand in [dir.join(&bin_name), dir.join("bin").join(&bin_name)] {
                if is_executable_file(&cand) {
                    return Some(canonicalize_clean(&cand));
                }
            }
        }
    }
    if let Ok(client_home) = std::env::var("DMRUN_CLIENT_HOME") {
        let base = PathBuf::from(client_home.trim());
        for cand in [base.join(&bin_name), base.join("bin").join(&bin_name)] {
            if is_executable_file(&cand) {
                return Some(canonicalize_clean(&cand));
            }
        }
    }
    let candidates = [
        workspace_root.join("target/release").join(&bin_name),
        workspace_root.join("target/fast-release").join(&bin_name),
        workspace_root.join("server/target/release").join(&bin_name),
        workspace_root.join("server/target/fast-release").join(&bin_name),
        workspace_root.join("target/dev-fast").join(&bin_name),
        workspace_root.join("server/target/dev-fast").join(&bin_name),
        workspace_root.join("target/debug").join(&bin_name),
        workspace_root.join("server/target/debug").join(&bin_name),
    ];
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for cand in candidates {
        if is_executable_file(&cand) {
            let mtime = std::fs::metadata(&cand)
                .and_then(|m| m.modified())
                .unwrap_or(UNIX_EPOCH);
            if best.as_ref().is_none_or(|(t, _)| mtime > *t) {
                best = Some((mtime, cand));
            }
        }
    }
    if let Some((_, p)) = best {
        return Some(canonicalize_clean(&p));
    }
    find_on_path(&bin_name).or_else(|| find_on_path("dmrun"))
}

/// Resolve static web SPA directory, checking configured path, env vars, workspace root,
/// `DMRUN_CLIENT_HOME`, and executable directory.
pub fn resolve_web_dir(configured: &Path, workspace_root: &Path) -> PathBuf {
    if configured.is_dir() {
        return canonicalize_clean(configured);
    }
    for var in ["DMRUN_STUDIO_WEB_DIR", "DMRUN_STUDIO_WEB"] {
        if let Ok(v) = std::env::var(var) {
            let p = PathBuf::from(v.trim());
            if p.is_dir() {
                return canonicalize_clean(&p);
            }
        }
    }
    let rel = workspace_root.join(configured);
    if rel.is_dir() {
        return canonicalize_clean(&rel);
    }
    if let Ok(client_home) = std::env::var("DMRUN_CLIENT_HOME") {
        let cand = PathBuf::from(client_home.trim()).join("studio/dist");
        if cand.is_dir() {
            return canonicalize_clean(&cand);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for ancestor in [dir, dir.parent().unwrap_or(dir), dir.parent().and_then(Path::parent).unwrap_or(dir)] {
                let cand = ancestor.join("studio/dist");
                if cand.is_dir() {
                    return canonicalize_clean(&cand);
                }
            }
        }
    }
    configured.to_path_buf()
}

#[cfg(test)]
mod path_tests {
    use super::*;

    #[test]
    fn strips_safe_windows_verbatim_prefixes_and_preserves_edge_cases() {
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from(
                r"\\?\C:\Users\Alice\AppData\Local\DMRunClient\dmrun.exe"
            )),
            PathBuf::from(r"C:\Users\Alice\AppData\Local\DMRunClient\dmrun.exe")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from(
                r"\\?\C:\Users\测试用户\DMRun Client\dmrun.exe"
            )),
            PathBuf::from(r"C:\Users\测试用户\DMRun Client\dmrun.exe")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from(
                r"\\?\UNC\fileserver\share\dmrun\dmrun.exe"
            )),
            PathBuf::from(r"\\fileserver\share\dmrun\dmrun.exe")
        );
        // Preserves non-verbatim Unix and Windows paths.
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from("/usr/local/bin/dmrun")),
            PathBuf::from("/usr/local/bin/dmrun")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from(r"C:\DMRun\dmrun.exe")),
            PathBuf::from(r"C:\DMRun\dmrun.exe")
        );
        // Preserves verbatim prefix when length exceeds MAX_PATH safety margin or uses reserved/trailing-dot names.
        let long_path = format!(r"\\?\C:\{}\dmrun.exe", "a".repeat(250));
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from(&long_path)),
            PathBuf::from(&long_path)
        );
        let reserved = PathBuf::from(r"\\?\C:\temp\NUL.txt");
        assert_eq!(strip_windows_verbatim_prefix(reserved.clone()), reserved);
        let trailing_dot = PathBuf::from(r"\\?\C:\temp\dir.\dmrun.exe");
        assert_eq!(
            strip_windows_verbatim_prefix(trailing_dot.clone()),
            trailing_dot
        );
        let volume_guid = PathBuf::from(r"\\?\Volume{12345678-1234-1234-1234-1234567890ab}\dmrun.exe");
        assert_eq!(
            strip_windows_verbatim_prefix(volume_guid.clone()),
            volume_guid
        );
    }
}
