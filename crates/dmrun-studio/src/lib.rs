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
pub mod fs_picker;
pub mod live_mapping;
pub mod operator;
mod preview;
pub mod server;
#[cfg(target_os = "linux")]
pub mod xdg_portal;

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
    pub web_dir: PathBuf,
    pub token: Option<String>,
    pub no_auth: bool,
    pub dmrun_bin: Option<PathBuf>,
    pub atelier_handler: Option<AtelierHandler>,
}

impl Default for StudioConfig {
    fn default() -> Self {
        Self {
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
            http_port: 8400,
            data_dir: PathBuf::from("data/dmrun-studio"),
            workspace_root: PathBuf::from("."),
            web_dir: PathBuf::from("studio/dist"),
            token: None,
            no_auth: false,
            dmrun_bin: None,
            atelier_handler: None,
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
    while !dmrun_core::shutdown::requested() {
        std::thread::sleep(std::time::Duration::from_millis(150));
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

/// Search `PATH` for an executable binary.
pub(crate) fn find_on_path(cmd: &str) -> Option<PathBuf> {
    let p = Path::new(cmd);
    if cmd.contains(std::path::MAIN_SEPARATOR) || cmd.contains('/') {
        return is_executable_file(p).then(|| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()));
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(cmd);
        if is_executable_file(&cand) {
            return Some(cand);
        }
        #[cfg(windows)]
        {
            let exe = dir.join(format!("{cmd}.exe"));
            if is_executable_file(&exe) {
                return Some(exe);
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
        if is_executable_file(p) {
            return Some(std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()));
        }
        let rel = workspace_root.join(p);
        if is_executable_file(&rel) {
            return Some(std::fs::canonicalize(&rel).unwrap_or(rel));
        }
    }
    for var in ["DMRUN", "DMRUN_BIN"] {
        if let Ok(v) = std::env::var(var) {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                if let Some(found) = find_on_path(trimmed) {
                    return Some(found);
                }
                let rel = workspace_root.join(trimmed);
                if is_executable_file(&rel) {
                    return Some(std::fs::canonicalize(&rel).unwrap_or(rel));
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
            return Some(exe);
        }
        if let Some(dir) = exe.parent() {
            for cand in [dir.join(&bin_name), dir.join("bin").join(&bin_name)] {
                if is_executable_file(&cand) {
                    return Some(std::fs::canonicalize(&cand).unwrap_or(cand));
                }
            }
        }
    }
    if let Ok(client_home) = std::env::var("DMRUN_CLIENT_HOME") {
        let base = PathBuf::from(client_home.trim());
        for cand in [base.join(&bin_name), base.join("bin").join(&bin_name)] {
            if is_executable_file(&cand) {
                return Some(std::fs::canonicalize(&cand).unwrap_or(cand));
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
        return Some(std::fs::canonicalize(&p).unwrap_or(p));
    }
    find_on_path(&bin_name).or_else(|| find_on_path("dmrun"))
}

/// Resolve static web SPA directory, checking configured path, env vars, workspace root,
/// `DMRUN_CLIENT_HOME`, and executable directory.
pub fn resolve_web_dir(configured: &Path, workspace_root: &Path) -> PathBuf {
    if configured.is_dir() {
        return std::fs::canonicalize(configured).unwrap_or_else(|_| configured.to_path_buf());
    }
    for var in ["DMRUN_STUDIO_WEB_DIR", "DMRUN_STUDIO_WEB"] {
        if let Ok(v) = std::env::var(var) {
            let p = PathBuf::from(v.trim());
            if p.is_dir() {
                return std::fs::canonicalize(&p).unwrap_or(p);
            }
        }
    }
    let rel = workspace_root.join(configured);
    if rel.is_dir() {
        return std::fs::canonicalize(&rel).unwrap_or(rel);
    }
    if let Ok(client_home) = std::env::var("DMRUN_CLIENT_HOME") {
        let cand = PathBuf::from(client_home.trim()).join("studio/dist");
        if cand.is_dir() {
            return std::fs::canonicalize(&cand).unwrap_or(cand);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for ancestor in [dir, dir.parent().unwrap_or(dir), dir.parent().and_then(Path::parent).unwrap_or(dir)] {
                let cand = ancestor.join("studio/dist");
                if cand.is_dir() {
                    return std::fs::canonicalize(&cand).unwrap_or(cand);
                }
            }
        }
    }
    configured.to_path_buf()
}
