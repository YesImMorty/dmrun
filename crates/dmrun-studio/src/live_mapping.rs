//! Managed Live Mapping Mode session supervisor & authenticated admin proxy
//! for DMRun World Studio 2.0.
//!
//! Supports two modes (at most one active live mapping session per Studio instance):
//! - **Managed launch**: discovers or validates a sandboxed `.dme`, allocates a free
//!   loopback port, generates a 48-hex-char `DMRUN_ADMIN_TOKEN`, spawns `dmrun run`
//!   with `--lenient --bind 127.0.0.1 --http <port> --auth-mode legacy`, optional
//!   `--start-paused`, and validated `-D` defines (including `dmrun.json` defines),
//!   captures the last 80 stdout/stderr lines for live boot diagnostics, and cleanly
//!   kills + waits the child on stop or `Drop`.
//! - **Attach mode**: attaches to an already-running loopback `dmrun` server
//!   (`http://127.0.0.1:<port>` or `http://localhost:<port>`) without spawning or
//!   killing a child process.
//!
//! All `/api/v1/atelier/live/*` admin proxy endpoints inject `Authorization: Bearer <admin_token>`
//! strictly server-side and never expose `admin_token` to the browser.

use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{bail, Context};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::generate_hex_token;
use crate::{detect_dmrun_bin, StudioResponse};

const MAX_BOOT_LOG_LINES: usize = 80;
const MAX_BOOT_LOG_LINE_BYTES: usize = 4096;
const MAX_DEFINES: usize = 64;
const STATUS_PROBE_TIMEOUT: Duration = Duration::from_millis(1500);
const DEFAULT_PROXY_TIMEOUT: Duration = Duration::from_secs(10);
const PATCH_CAPTURE_TIMEOUT: Duration = Duration::from_secs(15);
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_PROXY_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const MAX_PATCH_BODY: usize = 4 << 20;

#[derive(Clone, Debug)]
pub struct StudioLiveTarget {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub public_url: Option<String>,
    pub admin_token: Option<String>,
    pub external_managed: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct LiveStartRequest {
    #[serde(default)]
    pub dme: Option<String>,
    #[serde(default)]
    pub map_path: Option<String>,
    #[serde(default)]
    pub start_paused: Option<bool>,
    #[serde(default)]
    pub defines: Option<Vec<String>>,
    #[serde(default)]
    pub instance_id: Option<String>,
    #[serde(default)]
    pub target_url: Option<String>,
    #[serde(default)]
    pub admin_token: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveMode {
    Managed,
    Attached,
}

impl LiveMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            LiveMode::Managed => "managed",
            LiveMode::Attached => "attached",
        }
    }
}

struct BootLogs {
    lines: Mutex<VecDeque<String>>,
}

impl BootLogs {
    fn new() -> Self {
        Self {
            lines: Mutex::new(VecDeque::with_capacity(MAX_BOOT_LOG_LINES)),
        }
    }

    fn push(&self, line: String) {
        let mut guard = self.lines.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() >= MAX_BOOT_LOG_LINES {
            guard.pop_front();
        }
        guard.push_back(line);
    }

    fn snapshot(&self) -> Vec<String> {
        let guard = self.lines.lock().unwrap_or_else(|e| e.into_inner());
        guard.iter().cloned().collect()
    }
}

struct ManagedChild {
    child: Child,
    #[cfg(windows)]
    job: Option<crate::job::Job>,
    #[cfg(unix)]
    pid: u32,
    exit_code: Option<i32>,
    exited: bool,
    stdout_thread: Option<JoinHandle<()>>,
    stderr_thread: Option<JoinHandle<()>>,
}

impl ManagedChild {
    fn poll_exit(&mut self) -> Option<Option<i32>> {
        if self.exited {
            return Some(self.exit_code);
        }
        match self.child.try_wait() {
            Ok(Some(status)) => {
                self.exited = true;
                self.exit_code = status.code();
                #[cfg(windows)]
                self.job.take();
                Some(self.exit_code)
            }
            Ok(None) => None,
            Err(_) => {
                self.exited = true;
                Some(self.exit_code)
            }
        }
    }

    fn kill_and_wait(&mut self) {
        if self.poll_exit().is_none() {
            #[cfg(unix)]
            unsafe {
                // Child was spawned with `setpgid(0, 0)` and has not been reaped yet,
                // so its process group ID is guaranteed valid and unrecycled.
                libc::kill(-(self.pid as libc::pid_t), libc::SIGKILL);
            }
            let _ = self.child.kill();
            if let Ok(status) = self.child.wait() {
                self.exit_code = status.code();
            }
            self.exited = true;
        }
        #[cfg(windows)]
        self.job.take();
        if let Some(handle) = self.stdout_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr_thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        self.kill_and_wait();
    }
}

struct LiveSession {
    session_id: String,
    mode: LiveMode,
    dme: Option<String>,
    map_path: Option<String>,
    /// Linked Studio Operator instance ID (when attached via Studio auth linkage).
    instance_id: Option<String>,
    /// Linked Studio Operator instance display name.
    instance_name: Option<String>,
    /// Canonical base URL without trailing slash (e.g. `http://127.0.0.1:8380`).
    base_url: String,
    /// Display HTTP URL with trailing slash (e.g. `http://127.0.0.1:8380/`).
    http_url: String,
    /// Optional public player URL (e.g. `https://spacestation14cn.com/play/`) for browser views.
    public_url: Option<String>,
    /// Server-side admin token injected as `Authorization: Bearer <token>`, never exposed.
    admin_token: Option<String>,
    /// Managed child process (`None` in attach mode).
    child: Option<ManagedChild>,
    /// Last 80 lines of managed child stdout/stderr.
    boot_logs: Arc<BootLogs>,
    /// Timestamp when this session started.
    started_at: Instant,
}

fn studio_targets_json(targets: &[StudioLiveTarget]) -> Value {
    Value::Array(
        targets
            .iter()
            .map(|t| {
                json!({
                    "id": t.id,
                    "name": t.name,
                    "base_url": t.base_url,
                    "public_url": t.public_url,
                    "has_admin_token": t.admin_token.as_deref().is_some_and(|s| !s.trim().is_empty()),
                    "external_managed": t.external_managed,
                })
            })
            .collect(),
    )
}

fn find_matching_studio_target<'a>(
    targets: &'a [StudioLiveTarget],
    raw_target: &str,
) -> Option<&'a StudioLiveTarget> {
    let trimmed = raw_target.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    if let Ok((canon_base, _)) = validate_loopback_target_url(trimmed) {
        if let Some(found) = targets
            .iter()
            .find(|t| t.base_url.trim_end_matches('/').eq_ignore_ascii_case(&canon_base))
        {
            return Some(found);
        }
    }
    targets.iter().find(|t| {
        t.public_url
            .as_deref()
            .is_some_and(|pu| pu.trim().trim_end_matches('/').eq_ignore_ascii_case(trimmed))
    })
}

/// Manages at most one active Live Mapping Mode session per Studio instance.
#[derive(Default)]
pub struct LiveMappingManager(Mutex<Option<LiveSession>>);

impl Drop for LiveMappingManager {
    fn drop(&mut self) {
        self.stop();
    }
}

impl LiveMappingManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_active(&self) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// Return the currently attached Operator instance ID (or base URL) for audit logging.
    pub fn active_audit_target(&self) -> Option<String> {
        let guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .as_ref()
            .map(|s| s.instance_id.clone().unwrap_or_else(|| s.base_url.clone()))
    }

    /// Cleanly stop any active session (kills+waits managed child, or detaches if attached).
    /// Returns `true` if a session was active.
    pub fn stop(&self) -> bool {
        let old = {
            let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
            guard.take()
        };
        if let Some(mut session) = old {
            if let Some(mut child) = session.child.take() {
                child.kill_and_wait();
            }
            true
        } else {
            false
        }
    }

    /// Dispatch any `/api/v1/atelier/live/*` HTTP request (without linked Operator targets).
    pub fn dispatch_http(
        &self,
        method: &str,
        path: &str,
        query: &str,
        body: &[u8],
        workspace_root: &Path,
        dmrun_bin: Option<&Path>,
    ) -> StudioResponse {
        self.dispatch_http_with_targets(method, path, query, body, workspace_root, dmrun_bin, &[])
    }

    /// Dispatch any `/api/v1/atelier/live/*` HTTP request with authenticated Studio Operator targets.
    pub fn dispatch_http_with_targets(
        &self,
        method: &str,
        path: &str,
        query: &str,
        body: &[u8],
        workspace_root: &Path,
        dmrun_bin: Option<&Path>,
        studio_targets: &[StudioLiveTarget],
    ) -> StudioResponse {
        let clean = path.trim_end_matches('/');
        let Some(sub) = clean.strip_prefix("/api/v1/atelier/live/") else {
            return StudioResponse::error(404, format!("unknown live mapping endpoint: {path}"));
        };

        match (method, sub) {
            ("POST", "start") => {
                let req: LiveStartRequest = if body.iter().all(|b| b.is_ascii_whitespace()) {
                    LiveStartRequest::default()
                } else {
                    match serde_json::from_slice(body) {
                        Ok(v) => v,
                        Err(e) => {
                            return StudioResponse::error(400, format!("invalid JSON body: {e}"));
                        }
                    }
                };
                self.start_with_targets(&req, workspace_root, dmrun_bin, studio_targets)
            }
            ("GET", "status") => self.status_with_targets(studio_targets),
            ("POST", "stop") => {
                self.stop();
                StudioResponse::json(200, json!({ "ok": true, "stopped": true }))
            }
            ("POST", "pause") => {
                self.proxy("POST", "/admin/map/pause", query, body, DEFAULT_PROXY_TIMEOUT)
            }
            ("POST", "resume") => {
                self.proxy("POST", "/admin/map/resume", query, body, DEFAULT_PROXY_TIMEOUT)
            }
            ("POST", "step") => {
                self.proxy("POST", "/admin/map/step", query, body, DEFAULT_PROXY_TIMEOUT)
            }
            ("POST", "snapshot/save") => {
                self.proxy("POST", "/admin/map/snapshot/save", query, body, SNAPSHOT_TIMEOUT)
            }
            ("POST", "snapshot/restore") => self.proxy(
                "POST",
                "/admin/map/snapshot/restore",
                query,
                body,
                SNAPSHOT_TIMEOUT,
            ),
            ("POST", "patch") => {
                self.proxy("POST", "/admin/map/patch", query, body, PATCH_CAPTURE_TIMEOUT)
            }
            ("POST", "capture") => {
                self.proxy("POST", "/admin/map/capture", query, body, PATCH_CAPTURE_TIMEOUT)
            }
            ("GET", "areas") => {
                self.proxy("GET", "/admin/map/areas", query, &[], DEFAULT_PROXY_TIMEOUT)
            }
            ("GET", "clients") => {
                self.proxy("GET", "/admin/map/clients", query, &[], DEFAULT_PROXY_TIMEOUT)
            }
            ("POST", "control") => {
                self.proxy("POST", "/admin/map/control", query, body, DEFAULT_PROXY_TIMEOUT)
            }
            ("GET", "vv/tile") => {
                self.proxy("GET", "/admin/vv/tile", query, &[], DEFAULT_PROXY_TIMEOUT)
            }
            ("GET", "vv/obj") => {
                self.proxy("GET", "/admin/vv/obj", query, &[], DEFAULT_PROXY_TIMEOUT)
            }
            ("POST", "vv/set") => {
                self.proxy("POST", "/admin/vv/set", query, body, DEFAULT_PROXY_TIMEOUT)
            }
            ("POST", "vv/spawn") => {
                self.proxy("POST", "/admin/vv/spawn", query, body, DEFAULT_PROXY_TIMEOUT)
            }
            ("POST", "vv/delete") => {
                self.proxy("POST", "/admin/vv/delete", query, body, DEFAULT_PROXY_TIMEOUT)
            }
            (
                _,
                "start"
                | "stop"
                | "pause"
                | "resume"
                | "step"
                | "snapshot/save"
                | "snapshot/restore"
                | "patch"
                | "capture"
                | "control"
                | "vv/set"
                | "vv/spawn"
                | "vv/delete",
            ) => StudioResponse::error(405, "POST required"),
            (_, "status" | "areas" | "clients" | "vv/tile" | "vv/obj") => {
                StudioResponse::error(405, "GET required")
            }
            _ => StudioResponse::error(404, format!("unknown live mapping endpoint: {path}")),
        }
    }

    /// Start a managed live mapping `dmrun` session or attach to a running loopback `dmrun` instance.
    pub fn start(
        &self,
        req: &LiveStartRequest,
        workspace_root: &Path,
        dmrun_bin: Option<&Path>,
    ) -> StudioResponse {
        self.start_with_targets(req, workspace_root, dmrun_bin, &[])
    }

    /// Start a managed live mapping session, attach by URL, or attach directly to an authenticated
    /// Studio Operator instance (`instance_id`, or matching `target_url`) inheriting its server-side
    /// `admin_token` and `public_url`.
    pub fn start_with_targets(
        &self,
        req: &LiveStartRequest,
        workspace_root: &Path,
        dmrun_bin: Option<&Path>,
        studio_targets: &[StudioLiveTarget],
    ) -> StudioResponse {
        let map_path = req
            .map_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        // 1. Direct authenticated Studio Operator instance linkage (`instance_id`).
        if let Some(inst_id) = req
            .instance_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let Some(target) = studio_targets.iter().find(|t| t.id == inst_id) else {
                return StudioResponse::error(
                    404,
                    format!("studio instance '{inst_id}' not found or not authorized for live mapping"),
                );
            };
            let (base_url, http_url) = match validate_loopback_target_url(&target.base_url) {
                Ok(urls) => urls,
                Err(e) => return StudioResponse::error(400, e.to_string()),
            };
            let explicit_tok = match validate_optional_admin_token(req.admin_token.as_deref()) {
                Ok(tok) => tok,
                Err(e) => return StudioResponse::error(400, e.to_string()),
            };
            let admin_token = explicit_tok.or_else(|| target.admin_token.clone());
            let initial_status = match probe_server_readiness(&base_url, admin_token.as_deref()) {
                true => "ready",
                false => "booting",
            };
            let session_id = generate_hex_token(16);
            let dme_opt = req
                .dme
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);

            let new_session = LiveSession {
                session_id: session_id.clone(),
                mode: LiveMode::Attached,
                dme: dme_opt.clone(),
                map_path,
                instance_id: Some(target.id.clone()),
                instance_name: Some(target.name.clone()),
                base_url,
                http_url: http_url.clone(),
                public_url: target.public_url.clone(),
                admin_token,
                child: None,
                boot_logs: Arc::new(BootLogs::new()),
                started_at: Instant::now(),
            };
            let old = {
                let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
                guard.replace(new_session)
            };
            drop(old);

            let mut out = serde_json::Map::new();
            out.insert("ok".into(), json!(true));
            out.insert("session_id".into(), json!(session_id));
            out.insert("mode".into(), json!(LiveMode::Attached.as_str()));
            out.insert("instance_id".into(), json!(target.id));
            out.insert("instance_name".into(), json!(target.name));
            if let Some(d) = dme_opt {
                out.insert("dme".into(), json!(d));
            }
            out.insert("http_url".into(), json!(http_url));
            if let Some(pu) = target.public_url.as_ref() {
                out.insert("public_url".into(), json!(pu));
            }
            out.insert("status".into(), json!(initial_status));
            out.insert("studio_instances".into(), studio_targets_json(studio_targets));
            return StudioResponse::json(200, Value::Object(out));
        }

        // 2. Attach mode when `target_url` is provided (auto-links matching Studio Operator instance).
        if let Some(raw_target) = req
            .target_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let matched_target = find_matching_studio_target(studio_targets, raw_target);
            let effective_loopback = matched_target
                .map(|t| t.base_url.as_str())
                .unwrap_or(raw_target);
            let (base_url, http_url) = match validate_loopback_target_url(effective_loopback) {
                Ok(urls) => urls,
                Err(e) => return StudioResponse::error(400, e.to_string()),
            };
            let explicit_tok = match validate_optional_admin_token(req.admin_token.as_deref()) {
                Ok(tok) => tok,
                Err(e) => return StudioResponse::error(400, e.to_string()),
            };
            let admin_token = explicit_tok
                .or_else(|| matched_target.and_then(|t| t.admin_token.clone()));

            let initial_status = match probe_server_readiness(&base_url, admin_token.as_deref()) {
                true => "ready",
                false => "booting",
            };

            let session_id = generate_hex_token(16);
            let dme_opt = req
                .dme
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let public_url = matched_target.and_then(|t| t.public_url.clone());
            let instance_id = matched_target.map(|t| t.id.clone());
            let instance_name = matched_target.map(|t| t.name.clone());

            let new_session = LiveSession {
                session_id: session_id.clone(),
                mode: LiveMode::Attached,
                dme: dme_opt.clone(),
                map_path,
                instance_id: instance_id.clone(),
                instance_name: instance_name.clone(),
                base_url,
                http_url: http_url.clone(),
                public_url: public_url.clone(),
                admin_token,
                child: None,
                boot_logs: Arc::new(BootLogs::new()),
                started_at: Instant::now(),
            };

            // Swap session and cleanly stop any displaced previous managed session outside the lock.
            let old = {
                let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
                guard.replace(new_session)
            };
            drop(old);

            let mut out = serde_json::Map::new();
            out.insert("ok".into(), json!(true));
            out.insert("session_id".into(), json!(session_id));
            out.insert("mode".into(), json!(LiveMode::Attached.as_str()));
            if let Some(id) = instance_id {
                out.insert("instance_id".into(), json!(id));
            }
            if let Some(name) = instance_name {
                out.insert("instance_name".into(), json!(name));
            }
            if let Some(d) = dme_opt {
                out.insert("dme".into(), json!(d));
            }
            out.insert("http_url".into(), json!(http_url));
            if let Some(pu) = public_url {
                out.insert("public_url".into(), json!(pu));
            }
            out.insert("status".into(), json!(initial_status));
            out.insert("studio_instances".into(), studio_targets_json(studio_targets));
            return StudioResponse::json(200, Value::Object(out));
        }

        // Managed launch mode.
        let (dme_rel, dme_abs) = match resolve_dme_file(workspace_root, req.dme.as_deref(), dmrun_bin) {
            Ok(v) => v,
            Err(resp) => return resp,
        };
        let dme_parent = dme_abs.parent().unwrap_or(workspace_root);

        let all_defines = match collect_validated_defines(dme_parent, req.defines.as_deref()) {
            Ok(defs) => defs,
            Err(e) => return StudioResponse::error(400, e.to_string()),
        };

        let Some(bin) = detect_dmrun_bin(dmrun_bin, workspace_root) else {
            return StudioResponse::error(
                503,
                "dmrun binary not found; build dmrun or pass --dmrun-bin",
            );
        };

        let port = match allocate_loopback_port() {
            Ok(p) => p,
            Err(e) => return StudioResponse::error(500, format!("{e:#}")),
        };

        let admin_token = generate_hex_token(24);
        let start_paused = req.start_paused.unwrap_or(true);
        let map_override = resolve_launch_map_override(workspace_root, map_path.as_deref());

        // Stop any existing managed session before spawning the new one.
        self.stop();

        let boot_logs = Arc::new(BootLogs::new());
        let managed_child = match spawn_managed_dmrun(
            &bin,
            &dme_abs,
            dme_parent,
            workspace_root,
            port,
            start_paused,
            &all_defines,
            &map_override,
            &admin_token,
            Arc::clone(&boot_logs),
        ) {
            Ok(child) => child,
            Err(e) => return StudioResponse::error(500, format!("failed to launch dmrun: {e:#}")),
        };

        let session_id = generate_hex_token(16);
        let base_url = format!("http://127.0.0.1:{port}");
        let http_url = format!("{base_url}/");

        let new_session = LiveSession {
            session_id: session_id.clone(),
            mode: LiveMode::Managed,
            dme: Some(dme_rel.clone()),
            map_path,
            instance_id: None,
            instance_name: None,
            base_url,
            http_url: http_url.clone(),
            public_url: None,
            admin_token: Some(admin_token),
            child: Some(managed_child),
            boot_logs,
            started_at: Instant::now(),
        };

        // Store session; drop any concurrently installed session outside the lock.
        let displaced = {
            let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
            guard.replace(new_session)
        };
        drop(displaced);

        StudioResponse::json(
            200,
            json!({
                "ok": true,
                "session_id": session_id,
                "mode": LiveMode::Managed.as_str(),
                "dme": dme_rel,
                "http_url": http_url,
                "status": "booting",
            }),
        )
    }

    /// Return current Live Mapping session state, live probes (`/admin/map/status` + `/status`),
    /// and captured boot logs.
    pub fn status(&self) -> StudioResponse {
        self.status_with_targets(&[])
    }

    /// Return current Live Mapping session state enriched with authorized Studio Operator targets.
    pub fn status_with_targets(&self, studio_targets: &[StudioLiveTarget]) -> StudioResponse {
        struct StatusSnapshot {
            session_id: String,
            mode: LiveMode,
            dme: Option<String>,
            map_path: Option<String>,
            instance_id: Option<String>,
            instance_name: Option<String>,
            base_url: String,
            http_url: String,
            public_url: Option<String>,
            admin_token: Option<String>,
            boot_logs: Arc<BootLogs>,
            started_at: Instant,
            exited: Option<Option<i32>>,
        }

        let snap = {
            let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
            let Some(session) = guard.as_mut() else {
                return StudioResponse::json(
                    200,
                    json!({
                        "ok": true,
                        "active": false,
                        "status": "idle",
                        "boot_logs": [],
                        "studio_instances": studio_targets_json(studio_targets),
                    }),
                );
            };
            let exited = session.child.as_mut().and_then(ManagedChild::poll_exit);
            StatusSnapshot {
                session_id: session.session_id.clone(),
                mode: session.mode,
                dme: session.dme.clone(),
                map_path: session.map_path.clone(),
                instance_id: session.instance_id.clone(),
                instance_name: session.instance_name.clone(),
                base_url: session.base_url.clone(),
                http_url: session.http_url.clone(),
                public_url: session.public_url.clone(),
                admin_token: session.admin_token.clone(),
                boot_logs: Arc::clone(&session.boot_logs),
                started_at: session.started_at,
                exited,
            }
        };

        let resolved_public_url = snap.public_url.clone().or_else(|| {
            studio_targets
                .iter()
                .find(|t| {
                    snap.instance_id.as_deref() == Some(t.id.as_str())
                        || t.base_url
                            .trim_end_matches('/')
                            .eq_ignore_ascii_case(snap.base_url.trim_end_matches('/'))
                })
                .and_then(|t| t.public_url.clone())
        });

        let elapsed_ms = snap.started_at.elapsed().as_millis().min(u64::MAX as u128) as u64;

        if let Some(exit_code) = snap.exited {
            let logs = snap.boot_logs.snapshot();
            let mut obj = serde_json::Map::new();
            obj.insert("ok".into(), json!(true));
            obj.insert("active".into(), json!(false));
            obj.insert("session_id".into(), json!(snap.session_id));
            obj.insert("mode".into(), json!(snap.mode.as_str()));
            if let Some(id) = snap.instance_id {
                obj.insert("instance_id".into(), json!(id));
            }
            if let Some(name) = snap.instance_name {
                obj.insert("instance_name".into(), json!(name));
            }
            if let Some(dme) = snap.dme {
                obj.insert("dme".into(), json!(dme));
            }
            if let Some(mp) = snap.map_path {
                obj.insert("map_path".into(), json!(mp));
            }
            obj.insert("http_url".into(), json!(snap.http_url));
            if let Some(pu) = resolved_public_url.as_ref() {
                obj.insert("public_url".into(), json!(pu));
            }
            obj.insert("status".into(), json!("exited"));
            obj.insert("elapsed_ms".into(), json!(elapsed_ms));
            if let Some(code) = exit_code {
                obj.insert("exit_code".into(), json!(code));
            }
            obj.insert("error".into(), json!(format_exit_error(exit_code, &logs)));
            obj.insert("boot_logs".into(), json!(logs));
            obj.insert("studio_instances".into(), studio_targets_json(studio_targets));
            return StudioResponse::json(200, Value::Object(obj));
        }

        let map_probe = probe_json(
            &format!("{}/admin/map/status", snap.base_url),
            STATUS_PROBE_TIMEOUT,
            snap.admin_token.as_deref(),
        );

        let mut obj = serde_json::Map::new();
        obj.insert("ok".into(), json!(true));
        obj.insert("session_id".into(), json!(snap.session_id));
        obj.insert("mode".into(), json!(snap.mode.as_str()));
        if let Some(id) = snap.instance_id {
            obj.insert("instance_id".into(), json!(id));
        }
        if let Some(name) = snap.instance_name {
            obj.insert("instance_name".into(), json!(name));
        }
        if let Some(dme) = snap.dme {
            obj.insert("dme".into(), json!(dme));
        }
        if let Some(mp) = snap.map_path {
            obj.insert("map_path".into(), json!(mp));
        }
        obj.insert("http_url".into(), json!(snap.http_url));
        if let Some(pu) = resolved_public_url.as_ref() {
            obj.insert("public_url".into(), json!(pu));
        }
        obj.insert("studio_instances".into(), studio_targets_json(studio_targets));
        obj.insert(
            "elapsed_ms".into(),
            json!(snap.started_at.elapsed().as_millis().min(u64::MAX as u128) as u64),
        );

        if let ProbeResult::TransportError = map_probe {
            // Re-check whether a managed child exited while we were probing.
            let late_exit = {
                let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
                guard
                    .as_mut()
                    .filter(|s| s.session_id == snap.session_id)
                    .and_then(|s| s.child.as_mut())
                    .and_then(ManagedChild::poll_exit)
            };
            let logs = snap.boot_logs.snapshot();
            if let Some(exit_code) = late_exit {
                obj.insert("active".into(), json!(false));
                obj.insert("status".into(), json!("exited"));
                if let Some(code) = exit_code {
                    obj.insert("exit_code".into(), json!(code));
                }
                obj.insert("error".into(), json!(format_exit_error(exit_code, &logs)));
            } else {
                obj.insert("active".into(), json!(true));
                obj.insert("status".into(), json!("booting"));
            }
            obj.insert("boot_logs".into(), json!(logs));
            return StudioResponse::json(200, Value::Object(obj));
        }

        let public_probe = probe_json(
            &format!("{}/status", snap.base_url),
            STATUS_PROBE_TIMEOUT,
            None,
        );

        let map_json = match &map_probe {
            ProbeResult::Ok(v) => Some(v),
            _ => None,
        };
        let pub_json = match &public_probe {
            ProbeResult::Ok(v) => Some(v),
            _ => None,
        };

        let is_initializing = map_json
            .and_then(|m| m.get("initializing"))
            .and_then(Value::as_bool)
            == Some(true);

        let status_str = match &map_probe {
            ProbeResult::Ok(_) if is_initializing => "booting",
            ProbeResult::Ok(_) => "ready",
            ProbeResult::HttpStatus(404) if pub_json.is_some() => "ready",
            ProbeResult::HttpStatus(code @ (401 | 403)) => {
                obj.insert("auth_error".into(), json!(true));
                obj.insert(
                    "error".into(),
                    json!(format!("live admin authentication failed (HTTP {code})")),
                );
                "error"
            }
            _ => "booting",
        };

        obj.insert("active".into(), json!(true));
        obj.insert("status".into(), json!(status_str));

        if let Some(v) = map_json.and_then(|m| m.get("paused")) {
            obj.insert("paused".into(), v.clone());
        }
        if let Some(v) = map_json.and_then(|m| m.get("initializing")) {
            obj.insert("initializing".into(), v.clone());
        }
        if let Some(v) = map_json.and_then(|m| m.get("station_z_levels")) {
            obj.insert("station_z_levels".into(), v.clone());
        }
        if let Some(v) = map_json.and_then(|m| m.get("current_map")) {
            obj.insert("current_map".into(), v.clone());
        }
        if let Some(v) = map_json.and_then(|m| m.get("z_levels")) {
            obj.insert("z_levels".into(), v.clone());
        }
        if let Some(v) = first_field(map_json, pub_json, &["ticks", "tick", "tick_count"]) {
            obj.insert("ticks".into(), v.clone());
            obj.insert("tick".into(), v.clone());
        }
        if let Some(v) = first_field(map_json, pub_json, &["maxx"]) {
            obj.insert("maxx".into(), v.clone());
        }
        if let Some(v) = first_field(map_json, pub_json, &["maxy"]) {
            obj.insert("maxy".into(), v.clone());
        }
        if let Some(v) = first_field(map_json, pub_json, &["maxz"]) {
            obj.insert("maxz".into(), v.clone());
        }
        if let Some(v) = map_json.and_then(|m| m.get("snapshots")) {
            obj.insert("snapshots".into(), v.clone());
        }
        if let Some(v) = first_field(pub_json, map_json, &["players"]) {
            obj.insert("players".into(), v.clone());
        }

        obj.insert("boot_logs".into(), json!(snap.boot_logs.snapshot()));
        StudioResponse::json(200, Value::Object(obj))
    }

    /// Forward an authenticated admin request to the active live `dmrun` instance,
    /// injecting `Authorization: Bearer <admin_token>` server-side and returning
    /// the exact HTTP status and body from the target instance.
    fn proxy(
        &self,
        method: &str,
        admin_path: &str,
        raw_query: &str,
        body: &[u8],
        timeout: Duration,
    ) -> StudioResponse {
        let (base_url, admin_token) = {
            let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
            let Some(session) = guard.as_mut() else {
                return StudioResponse::error(409, "live_mapping_not_active");
            };
            if let Some(child) = session.child.as_mut() {
                if child.poll_exit().is_some() {
                    return StudioResponse::error(409, "live_mapping_not_active");
                }
            }
            (session.base_url.clone(), session.admin_token.clone())
        };

        let fwd_query = sanitize_forward_query(raw_query);
        let url = if fwd_query.is_empty() {
            format!("{base_url}{admin_path}")
        } else {
            format!("{base_url}{admin_path}?{fwd_query}")
        };

        let agent = ureq::AgentBuilder::new().timeout(timeout).build();
        let mut req = agent.request(method, &url);
        if let Some(tok) = admin_token.as_deref() {
            req = req.set("Authorization", &format!("Bearer {tok}"));
        }

        let result = if !body.is_empty() {
            req.set("Content-Type", "application/json").send_bytes(body)
        } else {
            req.call()
        };

        match result {
            Ok(resp) | Err(ureq::Error::Status(_, resp)) => {
                let status = resp.status();
                let ctype = resp
                    .header("Content-Type")
                    .unwrap_or("application/json; charset=utf-8")
                    .to_string();
                let mut bytes = Vec::new();
                let _ = resp
                    .into_reader()
                    .take(MAX_PROXY_RESPONSE_BYTES as u64)
                    .read_to_end(&mut bytes);
                StudioResponse::bytes(status, ctype, bytes)
            }
            Err(e) => StudioResponse::error(502, format!("failed to reach live server {url}: {e}")),
        }
    }
}

enum ProbeResult {
    Ok(Value),
    HttpStatus(u16),
    TransportError,
}

fn probe_json(url: &str, timeout: Duration, bearer_token: Option<&str>) -> ProbeResult {
    let agent = ureq::AgentBuilder::new().timeout(timeout).build();
    let mut req = agent.get(url);
    if let Some(tok) = bearer_token {
        req = req.set("Authorization", &format!("Bearer {tok}"));
    }
    match req.call() {
        Ok(resp) => {
            let mut bytes = Vec::new();
            let _ = resp.into_reader().take(2 * 1024 * 1024).read_to_end(&mut bytes);
            match serde_json::from_slice::<Value>(&bytes) {
                Ok(v) => ProbeResult::Ok(v),
                Err(_) => ProbeResult::Ok(json!({})),
            }
        }
        Err(ureq::Error::Status(code, _)) => ProbeResult::HttpStatus(code),
        Err(_) => ProbeResult::TransportError,
    }
}

fn probe_server_readiness(base_url: &str, admin_token: Option<&str>) -> bool {
    match probe_json(
        &format!("{base_url}/admin/map/status"),
        STATUS_PROBE_TIMEOUT,
        admin_token,
    ) {
        ProbeResult::Ok(v) => v.get("initializing").and_then(Value::as_bool) != Some(true),
        ProbeResult::HttpStatus(404) => matches!(
            probe_json(&format!("{base_url}/status"), STATUS_PROBE_TIMEOUT, None),
            ProbeResult::Ok(_)
        ),
        _ => false,
    }
}

fn first_field<'a>(
    primary: Option<&'a Value>,
    secondary: Option<&'a Value>,
    keys: &[&str],
) -> Option<&'a Value> {
    for src in [primary, secondary].into_iter().flatten() {
        for key in keys {
            if let Some(v) = src.get(*key) {
                return Some(v);
            }
        }
    }
    None
}

/// Strip Studio's own `?token=` query auth parameter before forwarding query parameters
/// to the target `dmrun` instance.
fn sanitize_forward_query(query: &str) -> String {
    let trimmed = query.trim_start_matches('?');
    if trimmed.is_empty() {
        return String::new();
    }
    let mut ser = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in url::form_urlencoded::parse(trimmed.as_bytes()) {
        if k.eq_ignore_ascii_case("token") {
            continue;
        }
        ser.append_pair(&k, &v);
    }
    ser.finish()
}

/// Validate an attach target URL: strictly `http://127.0.0.1:<port>` or `http://localhost:<port>`.
/// Returns `(base_url_without_slash, http_url_with_trailing_slash)`.
pub fn validate_loopback_target_url(raw: &str) -> anyhow::Result<(String, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("target_url must not be empty");
    }
    let parsed = url::Url::parse(trimmed)
        .with_context(|| format!("invalid target_url '{trimmed}'"))?;
    if parsed.scheme() != "http" {
        bail!("target_url must use http:// scheme");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        bail!("target_url must not include credentials");
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        bail!("target_url must not include query parameters or fragments");
    }
    if !matches!(parsed.path(), "" | "/") {
        bail!("target_url must not include a path");
    }

    let host_str = match parsed.host() {
        Some(url::Host::Ipv4(ip)) if ip == Ipv4Addr::LOCALHOST => "127.0.0.1",
        Some(url::Host::Domain(d)) if d.eq_ignore_ascii_case("localhost") => "localhost",
        _ => bail!("target_url must target loopback host 127.0.0.1 or localhost"),
    };

    let port = match parsed.port() {
        Some(p) if p > 0 => p,
        _ => {
            // `url::Url::port()` omits default HTTP port 80 even if explicitly written as `:80`.
            let authority_end = trimmed["http://".len()..]
                .find('/')
                .map(|i| "http://".len() + i)
                .unwrap_or(trimmed.len());
            let authority = &trimmed["http://".len()..authority_end];
            if authority.ends_with(":80") && parsed.port_or_known_default() == Some(80) {
                80
            } else {
                bail!("target_url must include an explicit loopback port (e.g. http://127.0.0.1:8380)");
            }
        }
    };

    let base_url = format!("http://{host_str}:{port}");
    let http_url = format!("{base_url}/");
    Ok((base_url, http_url))
}

fn validate_optional_admin_token(raw: Option<&str>) -> anyhow::Result<Option<String>> {
    let Some(tok) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if tok.len() > 1024 {
        bail!("admin_token exceeds maximum length");
    }
    if tok.chars().any(|c| c.is_control()) {
        bail!("admin_token must not contain control characters");
    }
    Ok(Some(tok.to_string()))
}

fn format_exit_error(exit_code: Option<i32>, logs: &[String]) -> String {
    let last_log = logs
        .iter()
        .rev()
        .map(String::as_str)
        .map(str::trim)
        .find(|s| !s.is_empty());
    let code_label = match exit_code {
        Some(c) => format!("code {c}"),
        None => "terminated by signal".to_string(),
    };
    match last_log {
        Some(tail) => format!("live dmrun exited ({code_label}): {tail}"),
        None => format!("live dmrun exited ({code_label})"),
    }
}

fn find_bundled_starter_dme(
    workspace_root: &Path,
    dmrun_bin: Option<&Path>,
    allow_env_and_exe_probe: bool,
) -> Option<(String, PathBuf)> {
    const STARTER_REL: &str = "examples/station-starter/station.dme";
    let mut candidate_roots: Vec<PathBuf> = vec![workspace_root.to_path_buf()];

    if let Some(bin) = dmrun_bin {
        let resolved_bin = fs::canonicalize(bin).unwrap_or_else(|_| bin.to_path_buf());
        for ancestor in resolved_bin.ancestors().skip(1).take(4) {
            candidate_roots.push(ancestor.to_path_buf());
        }
    }

    if allow_env_and_exe_probe {
        if let Ok(client_home) = std::env::var("DMRUN_CLIENT_HOME") {
            let trimmed = client_home.trim();
            if !trimmed.is_empty() {
                let home_path = PathBuf::from(trimmed);
                candidate_roots.push(home_path.clone());
                if let Some(parent) = home_path.parent() {
                    candidate_roots.push(parent.to_path_buf());
                }
            }
        }

        if let Ok(exe) = std::env::current_exe() {
            let resolved_exe = fs::canonicalize(&exe).unwrap_or(exe);
            for ancestor in resolved_exe.ancestors().skip(1).take(4) {
                candidate_roots.push(ancestor.to_path_buf());
            }
        }
    }

    for root in candidate_roots {
        for rel in [STARTER_REL, "station-starter/station.dme"] {
            let cand = root.join(rel);
            if cand.is_file() {
                let canon = crate::canonicalize_clean(&cand);
                return Some((STARTER_REL.to_string(), canon));
            }
        }
    }
    None
}

fn resolve_dme_file(
    workspace_root: &Path,
    requested_dme: Option<&str>,
    dmrun_bin: Option<&Path>,
) -> Result<(String, PathBuf), StudioResponse> {
    let rel = match requested_dme.map(str::trim).filter(|s| !s.is_empty()) {
        Some(explicit) => explicit.replace('\\', "/"),
        None => {
            let discovered = dmrun_atelier::project_index::discover_dmes(workspace_root);
            if let Some(default_rel) = discovered.default {
                default_rel
            } else if let Some(fallback) =
                find_bundled_starter_dme(workspace_root, dmrun_bin, !cfg!(test))
            {
                return Ok(fallback);
            } else {
                return Err(StudioResponse::error(
                    400,
                    "no .dme project file found in workspace",
                ));
            }
        }
    };

    let resolved = match dmrun_atelier::resolve_sandboxed_path(workspace_root, &rel) {
        Ok(p) => p,
        Err(e) => {
            let status = if e.downcast_ref::<dmrun_atelier::SandboxViolation>().is_some() {
                403
            } else {
                400
            };
            return Err(StudioResponse::error(status, e.to_string()));
        }
    };

    let is_dme = resolved
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("dme"));
    if !is_dme {
        return Err(StudioResponse::error(400, "dme path must end with .dme"));
    }
    if !resolved.is_file() {
        return Err(StudioResponse::error(
            404,
            format!("dme file not found: '{rel}'"),
        ));
    }

    Ok((rel, resolved))
}

/// Validate a `-D` preprocessor macro define (`NAME` or `NAME=value`),
/// rejecting control characters, whitespace, flag prefixes, and shell metacharacters.
pub fn validate_define(raw: &str) -> anyhow::Result<String> {
    if raw.is_empty() {
        bail!("define flag must not be empty");
    }
    if raw.len() > 256 {
        bail!("define flag exceeds 256 characters");
    }
    if raw.starts_with('-') {
        bail!("define flag must not start with '-'");
    }
    for ch in raw.chars() {
        if ch.is_control() || ch.is_whitespace() || is_forbidden_shell_char(ch) {
            bail!("invalid character {ch:?} in define flag");
        }
    }
    let name = match raw.split_once('=') {
        Some((n, _)) => n,
        None => raw,
    };
    let mut name_chars = name.chars();
    let Some(first) = name_chars.next() else {
        bail!("define name must not be empty");
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        bail!("define name '{name}' must start with an ASCII letter or '_'");
    }
    if !name_chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        bail!("define name '{name}' must contain only ASCII alphanumeric characters or '_'");
    }
    Ok(raw.to_string())
}

fn is_forbidden_shell_char(ch: char) -> bool {
    matches!(
        ch,
        ';' | '&'
            | '|'
            | '$'
            | '`'
            | '('
            | ')'
            | '{'
            | '}'
            | '['
            | ']'
            | '<'
            | '>'
            | '\\'
            | '\''
            | '"'
            | '*'
            | '?'
            | '~'
            | '!'
            | '#'
            | '^'
    )
}

/// Auto-load `defines` from `dmrun.json` in `dme_dir` (supporting both array and object forms).
fn load_dmrun_json_defines(dme_dir: &Path) -> anyhow::Result<Vec<String>> {
    let cfg_path = dme_dir.join("dmrun.json");
    let raw = match fs::read_to_string(&cfg_path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("read {}", cfg_path.display())),
    };
    let parsed: Value = serde_json::from_str(&raw)
        .with_context(|| format!("parse {}", cfg_path.display()))?;
    let mut out = Vec::new();
    match parsed.get("defines") {
        Some(Value::Array(items)) => {
            for item in items {
                if let Some(s) = item.as_str() {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        out.push(validate_define(trimmed).with_context(|| {
                            format!("invalid define in {}", cfg_path.display())
                        })?);
                    }
                }
            }
        }
        Some(Value::Object(map)) => {
            for (k, v) in map {
                let key = k.trim();
                if key.is_empty() {
                    continue;
                }
                let combined = match v {
                    Value::Null => key.to_string(),
                    Value::Bool(b) => format!("{key}={}", if *b { "1" } else { "0" }),
                    Value::Number(n) => format!("{key}={n}"),
                    Value::String(s) if s.trim().is_empty() => key.to_string(),
                    Value::String(s) => format!("{key}={}", s.trim()),
                    _ => continue,
                };
                out.push(validate_define(&combined).with_context(|| {
                    format!("invalid define in {}", cfg_path.display())
                })?);
            }
        }
        _ => {}
    }
    Ok(out)
}

fn collect_validated_defines(
    dme_dir: &Path,
    extra: Option<&[String]>,
) -> anyhow::Result<Vec<String>> {
    let mut out = Vec::new();
    let mut push_unique = |def: String| -> anyhow::Result<()> {
        if !out.contains(&def) {
            if out.len() >= MAX_DEFINES {
                bail!("too many -D defines (maximum {MAX_DEFINES})");
            }
            out.push(def);
        }
        Ok(())
    };

    for def in load_dmrun_json_defines(dme_dir)? {
        push_unique(def)?;
    }
    if let Some(list) = extra {
        for raw in list {
            let valid = validate_define(raw)?;
            push_unique(valid)?;
        }
    }
    Ok(out)
}

fn allocate_loopback_port() -> anyhow::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0").context("allocate free loopback port")?;
    let port = listener
        .local_addr()
        .context("read allocated loopback port")?
        .port();
    drop(listener);
    Ok(port)
}

fn detect_live_web_client_dir(dmrun_bin: &Path, workspace_root: &Path) -> Option<PathBuf> {
    if std::env::var_os("DMRUN_CLIENT_DIR")
        .is_some_and(|v| !v.to_string_lossy().trim().is_empty())
    {
        return None;
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    let resolved_bin = crate::canonicalize_clean(dmrun_bin);
    for ancestor in resolved_bin.ancestors().skip(1).take(4) {
        roots.push(ancestor.to_path_buf());
    }
    if let Ok(client_home) = std::env::var("DMRUN_CLIENT_HOME") {
        let trimmed = client_home.trim();
        if !trimmed.is_empty() {
            roots.push(PathBuf::from(trimmed));
        }
    }
    roots.push(workspace_root.to_path_buf());
    for root in roots {
        let cand = root.join("client");
        if cand.join("index.html").is_file() {
            return Some(crate::canonicalize_clean(&cand));
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum LaunchMapOverride {
    None,
    /// Trusted internal `-D FORCE_MAP="<stem>"` generated from a validated `_maps/<stem>.json` preset.
    ForceMapDefine(String),
    /// Explicit `--map <resolved_dmm>` flag for classic workspaces without `_maps/*.json` presets.
    MapFile(PathBuf),
}

fn is_safe_preset_stem(stem: &str) -> bool {
    !stem.is_empty()
        && stem.len() <= 128
        && stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn resolve_launch_map_override(
    workspace_root: &Path,
    map_path: Option<&str>,
) -> LaunchMapOverride {
    let Some(raw) = map_path.map(str::trim).filter(|s| !s.is_empty()) else {
        return LaunchMapOverride::None;
    };
    let Ok(resolved_abs) = dmrun_atelier::resolve_sandboxed_path(workspace_root, raw) else {
        return LaunchMapOverride::None;
    };

    let rel_norm = fs::canonicalize(workspace_root)
        .ok()
        .and_then(|canon_root| {
            resolved_abs
                .strip_prefix(&canon_root)
                .ok()
                .map(Path::to_path_buf)
        })
        .map(|p| {
            p.components()
                .filter_map(|c| c.as_os_str().to_str())
                .collect::<Vec<_>>()
                .join("/")
        })
        .unwrap_or_else(|| {
            raw.replace('\\', "/")
                .trim_start_matches("./")
                .to_string()
        });

    let stations = dmrun_atelier::list_dmm_stations(workspace_root).stations;
    let underscore_presets: Vec<&dmrun_atelier::DmmStationPreset> = stations
        .iter()
        .filter(|preset| preset.json_path.starts_with("_maps/"))
        .collect();

    if !underscore_presets.is_empty() {
        for preset in &underscore_presets {
            let matches_file = preset.files.iter().any(|f| {
                let norm = f.replace('\\', "/");
                let norm = norm.trim_start_matches("./");
                norm == rel_norm
                    || dmrun_atelier::resolve_sandboxed_path(workspace_root, f)
                        .ok()
                        .as_deref()
                        == Some(resolved_abs.as_path())
            });
            if matches_file {
                if let Some(stem) = Path::new(&preset.json_path)
                    .file_stem()
                    .and_then(|s| s.to_str())
                {
                    if is_safe_preset_stem(stem) {
                        return LaunchMapOverride::ForceMapDefine(format!("FORCE_MAP=\"{stem}\""));
                    }
                }
            }
        }
        return LaunchMapOverride::None;
    }

    let is_dmm = resolved_abs
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("dmm"));
    if is_dmm && resolved_abs.is_file() {
        LaunchMapOverride::MapFile(resolved_abs)
    } else {
        LaunchMapOverride::None
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_managed_dmrun(
    dmrun_bin: &Path,
    dme_abs: &Path,
    dme_parent: &Path,
    workspace_root: &Path,
    port: u16,
    start_paused: bool,
    defines: &[String],
    map_override: &LaunchMapOverride,
    admin_token: &str,
    boot_logs: Arc<BootLogs>,
) -> anyhow::Result<ManagedChild> {
    let clean_bin = crate::strip_windows_verbatim_prefix(dmrun_bin.to_path_buf());
    let clean_dme = crate::strip_windows_verbatim_prefix(dme_abs.to_path_buf());
    let clean_parent = crate::strip_windows_verbatim_prefix(dme_parent.to_path_buf());

    let mut cmd = Command::new(&clean_bin);
    cmd.arg("run")
        .arg(&clean_dme)
        .arg("--lenient")
        .arg("--bind")
        .arg("127.0.0.1")
        .arg("--http")
        .arg(port.to_string())
        .arg("--auth-mode")
        .arg("legacy");
    if start_paused {
        cmd.arg("--start-paused");
    }
    for def in defines {
        cmd.arg("-D").arg(def);
    }
    match map_override {
        LaunchMapOverride::None => {}
        LaunchMapOverride::ForceMapDefine(def) => {
            cmd.arg("-D").arg(def);
        }
        LaunchMapOverride::MapFile(path) => {
            let clean_map = crate::strip_windows_verbatim_prefix(path.clone());
            cmd.arg("--map").arg(clean_map);
        }
    }
    cmd.current_dir(&clean_parent)
        .env("DMRUN_ADMIN_TOKEN", admin_token)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(client_dir) = detect_live_web_client_dir(&clean_bin, workspace_root) {
        cmd.env("DMRUN_CLIENT_DIR", client_dir);
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: `setpgid(0, 0)` is async-signal-safe and isolates child into its own process group.
        unsafe {
            cmd.pre_exec(|| {
                libc::setpgid(0, 0);
                Ok(())
            });
        }
    }

    #[cfg(windows)]
    let (mut child, job) = crate::job::spawn(&mut cmd)?;
    #[cfg(not(windows))]
    let mut child = cmd
        .spawn()
        .with_context(|| format!("spawn {}", dmrun_bin.display()))?;
    #[cfg(unix)]
    let pid = child.id();

    let stdout_thread = child
        .stdout
        .take()
        .and_then(|out| spawn_log_reader("studio-live-stdout", out, Arc::clone(&boot_logs)));
    let stderr_thread = child
        .stderr
        .take()
        .and_then(|err| spawn_log_reader("studio-live-stderr", err, boot_logs));

    Ok(ManagedChild {
        child,
        #[cfg(windows)]
        job: Some(job),
        #[cfg(unix)]
        pid,
        exit_code: None,
        exited: false,
        stdout_thread,
        stderr_thread,
    })
}

fn spawn_log_reader<R: Read + Send + 'static>(
    name: &'static str,
    reader: R,
    logs: Arc<BootLogs>,
) -> Option<JoinHandle<()>> {
    thread::Builder::new()
        .name(name.to_string())
        .spawn(move || {
            let mut br = BufReader::new(reader);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match br.read_until(b'\n', &mut buf) {
                    Ok(0) => break,
                    Ok(_) => {
                        while matches!(buf.last(), Some(b'\n' | b'\r')) {
                            buf.pop();
                        }
                        if buf.len() > MAX_BOOT_LOG_LINE_BYTES {
                            buf.truncate(MAX_BOOT_LOG_LINE_BYTES);
                        }
                        let text = String::from_utf8_lossy(&buf).into_owned();
                        logs.push(text);
                    }
                    Err(_) => break,
                }
            }
        })
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use tiny_http::{Header, Response, Server};

    struct MockLiveServer {
        port: u16,
        stop: Arc<AtomicBool>,
        server: Arc<Server>,
        hits: Arc<AtomicUsize>,
        handle: Option<JoinHandle<()>>,
    }

    impl MockLiveServer {
        fn start(expected_token: &'static str) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock live listener");
            let port = listener.local_addr().unwrap().port();
            let server = Arc::new(
                Server::from_listener_with_body_limit(listener, None, |_, _| Some(8 << 20))
                    .expect("create mock live server"),
            );
            let stop = Arc::new(AtomicBool::new(false));
            let hits = Arc::new(AtomicUsize::new(0));

            let srv = Arc::clone(&server);
            let stop_flag = Arc::clone(&stop);
            let hits_counter = Arc::clone(&hits);
            let handle = thread::spawn(move || {
                while !stop_flag.load(Ordering::Relaxed) {
                    let Ok(Some(mut req)) = srv.recv_timeout(Duration::from_millis(50)) else {
                        continue;
                    };
                    hits_counter.fetch_add(1, Ordering::Relaxed);
                    let method = req.method().as_str().to_string();
                    let raw_url = req.url().to_string();
                    let (path, query) = match raw_url.split_once('?') {
                        Some((p, q)) => (p.to_string(), q.to_string()),
                        None => (raw_url, String::new()),
                    };

                    let auth_header = req
                        .headers()
                        .iter()
                        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case("Authorization"))
                        .map(|h| h.value.as_str().to_string());

                    let mut body_bytes = Vec::new();
                    let _ = req.as_reader().read_to_end(&mut body_bytes);
                    let body_json: Value = serde_json::from_slice(&body_bytes).unwrap_or(json!({}));

                    let respond_json = |r: tiny_http::Request, status: u16, val: Value| {
                        let resp = Response::from_string(val.to_string())
                            .with_status_code(status)
                            .with_header(
                                Header::from_bytes(
                                    b"Content-Type",
                                    b"application/json; charset=utf-8",
                                )
                                .unwrap(),
                            );
                        let _ = r.respond(resp);
                    };

                    if path == "/status" && method == "GET" {
                        respond_json(
                            req,
                            200,
                            json!({
                                "name": "Mock Live World",
                                "players": 3,
                            }),
                        );
                        continue;
                    }

                    if path.starts_with("/admin/") {
                        let expected_hdr = format!("Bearer {expected_token}");
                        if auth_header.as_deref() != Some(expected_hdr.as_str()) {
                            respond_json(req, 401, json!({ "ok": false, "error": "unauthorized" }));
                            continue;
                        }
                    }

                    match (method.as_str(), path.as_str()) {
                        ("GET", "/admin/map/status") => respond_json(
                            req,
                            200,
                            json!({
                                "ok": true,
                                "paused": true,
                                "ticks": 42,
                                "maxx": 128,
                                "maxy": 96,
                                "maxz": 3,
                                "snapshots": ["baseline", "after-medbay"],
                            }),
                        ),
                        ("POST", "/admin/map/pause") => {
                            respond_json(req, 200, json!({ "ok": true, "paused": true }))
                        }
                        ("POST", "/admin/map/resume") => {
                            respond_json(req, 200, json!({ "ok": true, "paused": false }))
                        }
                        ("POST", "/admin/map/step") => respond_json(
                            req,
                            200,
                            json!({
                                "ok": true,
                                "ticks": body_json.get("ticks").cloned().unwrap_or(json!(1)),
                            }),
                        ),
                        ("POST", "/admin/map/snapshot/save") => respond_json(
                            req,
                            200,
                            json!({
                                "ok": true,
                                "saved": body_json.get("name").cloned().unwrap_or(json!("default")),
                            }),
                        ),
                        ("POST", "/admin/map/snapshot/restore") => respond_json(
                            req,
                            200,
                            json!({
                                "ok": true,
                                "restored": body_json.get("name").cloned().unwrap_or(json!("default")),
                            }),
                        ),
                        ("POST", "/admin/map/patch") => respond_json(
                            req,
                            200,
                            json!({
                                "ok": true,
                                "patch_bytes": body_bytes.len(),
                                "edits": body_json.get("edits").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0),
                            }),
                        ),
                        ("POST", "/admin/map/capture") => respond_json(
                            req,
                            200,
                            json!({
                                "ok": true,
                                "captured": true,
                                "region": body_json.get("region").cloned().unwrap_or(json!(null)),
                            }),
                        ),
                        ("GET", "/admin/map/clients") => respond_json(
                            req,
                            200,
                            json!({
                                "ok": true,
                                "paused": true,
                                "tick": 42,
                                "clients": [{
                                    "ckey": "mapper",
                                    "key": "Mapper",
                                    "mob_id": 101,
                                    "mob_path": "/mob/living/carbon/human",
                                    "mob_name": "Mapper",
                                    "x": 10,
                                    "y": 12,
                                    "z": 1,
                                    "is_ghost": false,
                                }],
                            }),
                        ),
                        ("POST", "/admin/map/control") => {
                            if body_json.get("ckey").and_then(Value::as_str) == Some("missing") {
                                respond_json(
                                    req,
                                    409,
                                    json!({
                                        "ok": false,
                                        "error": "no_connected_client",
                                        "message": "No live client connected yet.",
                                    }),
                                );
                            } else {
                                respond_json(
                                    req,
                                    200,
                                    json!({
                                        "ok": true,
                                        "action": body_json.get("action").cloned().unwrap_or(json!("")),
                                        "ckey": "mapper",
                                        "mob_id": body_json.get("mob_id").cloned().unwrap_or(json!(202)),
                                        "x": body_json.get("x").cloned().unwrap_or(json!(10)),
                                        "y": body_json.get("y").cloned().unwrap_or(json!(12)),
                                        "z": body_json.get("z").cloned().unwrap_or(json!(1)),
                                        "paused": !body_json.get("resume").and_then(Value::as_bool).unwrap_or(false),
                                    }),
                                );
                            }
                        }
                        ("GET", "/admin/vv/tile") => respond_json(
                            req,
                            200,
                            json!({
                                "ok": true,
                                "query": query,
                                "atoms": [{ "id": "0x01000001", "type": "/turf/open/floor" }],
                            }),
                        ),
                        ("GET", "/admin/vv/obj") => respond_json(
                            req,
                            200,
                            json!({
                                "ok": true,
                                "query": query,
                                "vars": { "name": "floor", "density": 0 },
                            }),
                        ),
                        ("POST", "/admin/vv/set") => respond_json(
                            req,
                            200,
                            json!({
                                "ok": true,
                                "id": body_json.get("id").cloned().unwrap_or(json!(null)),
                                "var": body_json.get("var").cloned().unwrap_or(json!(null)),
                            }),
                        ),
                        ("POST", "/admin/vv/spawn") => respond_json(
                            req,
                            201,
                            json!({
                                "ok": true,
                                "spawned": body_json.get("type").cloned().unwrap_or(json!("")),
                            }),
                        ),
                        ("POST", "/admin/vv/delete") => respond_json(
                            req,
                            404,
                            json!({
                                "ok": false,
                                "error": "atom_not_found",
                            }),
                        ),
                        _ => respond_json(req, 404, json!({ "ok": false, "error": "not_found" })),
                    }
                }
            });

            Self {
                port,
                stop,
                server,
                hits,
                handle: Some(handle),
            }
        }

        fn url(&self) -> String {
            format!("http://127.0.0.1:{}", self.port)
        }
    }

    impl Drop for MockLiveServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            self.server.unblock();
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }

    fn resp_json(resp: &StudioResponse) -> Value {
        serde_json::from_slice(&resp.body).expect("response body is valid JSON")
    }

    #[test]
    fn idle_status_and_409_on_all_proxy_routes() {
        let mgr = LiveMappingManager::new();
        let ws = tempfile::tempdir().unwrap();

        let status = mgr.dispatch_http("GET", "/api/v1/atelier/live/status", "", b"", ws.path(), None);
        assert_eq!(status.status, 200);
        let sj = resp_json(&status);
        assert_eq!(sj["ok"], true);
        assert_eq!(sj["active"], false);
        assert_eq!(sj["status"], "idle");
        assert_eq!(sj["boot_logs"], json!([]));

        let proxy_routes = [
            ("POST", "/api/v1/atelier/live/pause", ""),
            ("POST", "/api/v1/atelier/live/resume", ""),
            ("POST", "/api/v1/atelier/live/step", ""),
            ("POST", "/api/v1/atelier/live/snapshot/save", ""),
            ("POST", "/api/v1/atelier/live/snapshot/restore", ""),
            ("POST", "/api/v1/atelier/live/patch", ""),
            ("POST", "/api/v1/atelier/live/capture", ""),
            ("GET", "/api/v1/atelier/live/clients", ""),
            ("POST", "/api/v1/atelier/live/control", ""),
            ("GET", "/api/v1/atelier/live/vv/tile", "x=1&y=2&z=1"),
            ("GET", "/api/v1/atelier/live/vv/obj", "id=0x1"),
            ("POST", "/api/v1/atelier/live/vv/set", ""),
            ("POST", "/api/v1/atelier/live/vv/spawn", ""),
            ("POST", "/api/v1/atelier/live/vv/delete", ""),
        ];
        for (method, path, query) in proxy_routes {
            let r = mgr.dispatch_http(method, path, query, b"{}", ws.path(), None);
            assert_eq!(r.status, 409, "expected 409 for {method} {path}");
            let j = resp_json(&r);
            assert_eq!(j["ok"], false);
            assert_eq!(j["error"], "live_mapping_not_active");
        }
    }

    #[test]
    fn rejects_non_loopback_and_malformed_target_urls() {
        for valid in [
            "http://127.0.0.1:8380",
            "http://127.0.0.1:8380/",
            "http://localhost:8380",
            "http://LOCALHOST:9100/",
            "http://127.0.0.1:80",
        ] {
            assert!(
                validate_loopback_target_url(valid).is_ok(),
                "expected valid loopback url: {valid}"
            );
        }

        for bad in [
            "",
            "   ",
            "http://example.com:8380",
            "http://192.168.1.50:8380",
            "http://10.0.0.1:8380",
            "http://0.0.0.0:8380",
            "http://127.0.0.2:8380",
            "http://127.0.0.1.evil.com:8380",
            "https://127.0.0.1:8380",
            "file:///etc/passwd",
            "http://127.0.0.1",
            "http://localhost",
            "http://127.0.0.1:0",
            "http://127.0.0.1:8380/admin",
            "http://127.0.0.1:8380?foo=bar",
            "http://127.0.0.1:8380#frag",
            "http://user:pass@127.0.0.1:8380",
            "127.0.0.1:8380",
        ] {
            assert!(
                validate_loopback_target_url(bad).is_err(),
                "expected invalid target_url to be rejected: {bad}"
            );
        }

        let mgr = LiveMappingManager::new();
        let ws = tempfile::tempdir().unwrap();
        let body = serde_json::to_vec(&json!({ "target_url": "http://192.168.1.10:8380" })).unwrap();
        let r = mgr.dispatch_http("POST", "/api/v1/atelier/live/start", "", &body, ws.path(), None);
        assert_eq!(r.status, 400);
        assert_eq!(resp_json(&r)["ok"], false);
    }

    #[test]
    fn validates_defines_and_auto_loads_dmrun_json() {
        for ok in ["CBT", "TGS=1", "MAP_OVERRIDE=boxstation", "FOO_1=1.2.3", "_BAR=-5"] {
            assert!(validate_define(ok).is_ok(), "expected valid define: {ok}");
        }
        for bad in [
            "",
            "--lenient",
            "-DFOO",
            "FOO;rm",
            "FOO && bar",
            "FOO|bar",
            "FOO=$(id)",
            "FOO=`id`",
            "FOO\nBAR",
            " FOO",
            "FOO BAR",
            "1BAD",
            "=1",
            "FOO\"bar\"",
            "FOO'bar'",
        ] {
            assert!(validate_define(bad).is_err(), "expected invalid define: {bad}");
        }

        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("dmrun.json"),
            r#"{"defines":["CBT","TESTING=1"]}"#,
        )
        .unwrap();
        let defs = collect_validated_defines(
            dir.path(),
            Some(&["CBT".to_string(), "EXTRA=yes".to_string()]),
        )
        .unwrap();
        assert_eq!(defs, vec!["CBT", "TESTING=1", "EXTRA=yes"]);

        // Object map form in dmrun.json.
        let dir2 = tempfile::tempdir().unwrap();
        fs::write(
            dir2.path().join("dmrun.json"),
            r#"{"defines":{"ALPHA":true,"BETA":42,"GAMMA":null}}"#,
        )
        .unwrap();
        let defs2 = collect_validated_defines(dir2.path(), None).unwrap();
        assert!(defs2.contains(&"ALPHA=1".to_string()));
        assert!(defs2.contains(&"BETA=42".to_string()));
        assert!(defs2.contains(&"GAMMA".to_string()));
    }

    #[test]
    fn attach_mode_proxies_all_endpoints_with_bearer_injection_and_never_exposes_token() {
        const SECRET: &str = "live-admin-secret-token-999";
        let mock = MockLiveServer::start(SECRET);
        let mgr = LiveMappingManager::new();
        let ws = tempfile::tempdir().unwrap();

        // 1. Attach to mock server.
        let start_body = serde_json::to_vec(&json!({
            "target_url": mock.url(),
            "admin_token": SECRET,
        }))
        .unwrap();
        let start_resp =
            mgr.dispatch_http("POST", "/api/v1/atelier/live/start", "", &start_body, ws.path(), None);
        assert_eq!(start_resp.status, 200);
        assert!(
            !String::from_utf8_lossy(&start_resp.body).contains(SECRET),
            "admin_token must never leak in start response"
        );
        let sj = resp_json(&start_resp);
        assert_eq!(sj["ok"], true);
        assert_eq!(sj["mode"], "attached");
        assert_eq!(sj["status"], "ready");
        assert_eq!(sj["http_url"], format!("{}/", mock.url()));
        assert!(sj["session_id"].as_str().is_some_and(|s| s.len() == 32));

        // 2. Status probes both /admin/map/status (with Bearer) and /status.
        let st_resp =
            mgr.dispatch_http("GET", "/api/v1/atelier/live/status", "", b"", ws.path(), None);
        assert_eq!(st_resp.status, 200);
        assert!(
            !String::from_utf8_lossy(&st_resp.body).contains(SECRET),
            "admin_token must never leak in status response"
        );
        let st = resp_json(&st_resp);
        assert_eq!(st["ok"], true);
        assert_eq!(st["active"], true);
        assert_eq!(st["mode"], "attached");
        assert_eq!(st["status"], "ready");
        assert_eq!(st["paused"], true);
        assert_eq!(st["ticks"], 42);
        assert_eq!(st["tick"], 42);
        assert!(st["elapsed_ms"].as_u64().is_some());
        assert_eq!(st["maxx"], 128);
        assert_eq!(st["maxy"], 96);
        assert_eq!(st["maxz"], 3);
        assert_eq!(st["snapshots"], json!(["baseline", "after-medbay"]));
        assert_eq!(st["players"], 3);
        assert_eq!(st["boot_logs"], json!([]));

        // 3. Pause / Resume / Step.
        let pause = mgr.dispatch_http("POST", "/api/v1/atelier/live/pause", "", b"", ws.path(), None);
        assert_eq!(pause.status, 200);
        assert_eq!(resp_json(&pause)["paused"], true);

        let resume =
            mgr.dispatch_http("POST", "/api/v1/atelier/live/resume", "", b"", ws.path(), None);
        assert_eq!(resume.status, 200);
        assert_eq!(resp_json(&resume)["paused"], false);

        let step_body = serde_json::to_vec(&json!({ "ticks": 5 })).unwrap();
        let step =
            mgr.dispatch_http("POST", "/api/v1/atelier/live/step", "", &step_body, ws.path(), None);
        assert_eq!(step.status, 200);
        assert_eq!(resp_json(&step)["ticks"], 5);

        // 4. Snapshot save / restore.
        let save_body = serde_json::to_vec(&json!({ "name": "checkpoint-1" })).unwrap();
        let snap_save = mgr.dispatch_http(
            "POST",
            "/api/v1/atelier/live/snapshot/save",
            "",
            &save_body,
            ws.path(),
            None,
        );
        assert_eq!(snap_save.status, 200);
        assert_eq!(resp_json(&snap_save)["saved"], "checkpoint-1");

        let snap_restore = mgr.dispatch_http(
            "POST",
            "/api/v1/atelier/live/snapshot/restore",
            "",
            &save_body,
            ws.path(),
            None,
        );
        assert_eq!(snap_restore.status, 200);
        assert_eq!(resp_json(&snap_restore)["restored"], "checkpoint-1");

        // 5. Patch / Capture.
        let patch_body = serde_json::to_vec(&json!({
            "edits": [
                { "x": 10, "y": 12, "z": 1, "turf": "/turf/open/floor/plating" },
                { "x": 11, "y": 12, "z": 1, "turf": "/turf/closed/wall" }
            ]
        }))
        .unwrap();
        let patch =
            mgr.dispatch_http("POST", "/api/v1/atelier/live/patch", "", &patch_body, ws.path(), None);
        assert_eq!(patch.status, 200);
        assert_eq!(resp_json(&patch)["edits"], 2);

        let cap_body = serde_json::to_vec(&json!({ "region": [1, 1, 16, 16, 1] })).unwrap();
        let cap =
            mgr.dispatch_http("POST", "/api/v1/atelier/live/capture", "", &cap_body, ws.path(), None);
        assert_eq!(cap.status, 200);
        assert_eq!(resp_json(&cap)["captured"], true);

        // 5b. Live character clients + control proxy and 405 method guards.
        let clients_resp =
            mgr.dispatch_http("GET", "/api/v1/atelier/live/clients", "", b"", ws.path(), None);
        assert_eq!(clients_resp.status, 200);
        let clients_json = resp_json(&clients_resp);
        assert_eq!(clients_json["ok"], true);
        assert_eq!(clients_json["clients"][0]["ckey"], "mapper");
        assert_eq!(
            mgr.dispatch_http("POST", "/api/v1/atelier/live/clients", "", b"{}", ws.path(), None)
                .status,
            405
        );

        let ctrl_body = serde_json::to_vec(&json!({
            "action": "human",
            "x": 14,
            "y": 18,
            "z": 1,
            "resume": true,
        }))
        .unwrap();
        let ctrl_resp =
            mgr.dispatch_http("POST", "/api/v1/atelier/live/control", "", &ctrl_body, ws.path(), None);
        assert_eq!(ctrl_resp.status, 200);
        let ctrl_json = resp_json(&ctrl_resp);
        assert_eq!(ctrl_json["action"], "human");
        assert_eq!(ctrl_json["x"], 14);
        assert_eq!(ctrl_json["paused"], false);

        let ctrl_409_body =
            serde_json::to_vec(&json!({ "action": "ghost", "ckey": "missing" })).unwrap();
        let ctrl_409 = mgr.dispatch_http(
            "POST",
            "/api/v1/atelier/live/control",
            "",
            &ctrl_409_body,
            ws.path(),
            None,
        );
        assert_eq!(ctrl_409.status, 409);
        assert_eq!(resp_json(&ctrl_409)["error"], "no_connected_client");
        assert_eq!(
            mgr.dispatch_http("GET", "/api/v1/atelier/live/control", "", b"", ws.path(), None)
                .status,
            405
        );

        // 6. VV tile / obj (including verifying `?token=` stripping) + set / spawn / delete.
        let vv_tile = mgr.dispatch_http(
            "GET",
            "/api/v1/atelier/live/vv/tile",
            "x=10&y=20&z=1&token=studio-secret-must-not-forward",
            b"",
            ws.path(),
            None,
        );
        assert_eq!(vv_tile.status, 200);
        assert_eq!(resp_json(&vv_tile)["query"], "x=10&y=20&z=1");

        let vv_obj = mgr.dispatch_http(
            "GET",
            "/api/v1/atelier/live/vv/obj",
            "id=0x01000001",
            b"",
            ws.path(),
            None,
        );
        assert_eq!(vv_obj.status, 200);
        assert_eq!(resp_json(&vv_obj)["query"], "id=0x01000001");

        let vv_set_body = serde_json::to_vec(&json!({ "id": "0x01000001", "var": "name", "value": "metal" })).unwrap();
        let vv_set = mgr.dispatch_http(
            "POST",
            "/api/v1/atelier/live/vv/set",
            "",
            &vv_set_body,
            ws.path(),
            None,
        );
        assert_eq!(vv_set.status, 200);
        assert_eq!(resp_json(&vv_set)["var"], "name");

        let vv_spawn_body = serde_json::to_vec(&json!({ "type": "/obj/item/crowbar", "x": 10, "y": 20, "z": 1 })).unwrap();
        let vv_spawn = mgr.dispatch_http(
            "POST",
            "/api/v1/atelier/live/vv/spawn",
            "",
            &vv_spawn_body,
            ws.path(),
            None,
        );
        assert_eq!(vv_spawn.status, 201);
        assert_eq!(resp_json(&vv_spawn)["spawned"], "/obj/item/crowbar");

        let vv_del_body = serde_json::to_vec(&json!({ "id": "0xdeadbeef" })).unwrap();
        let vv_del = mgr.dispatch_http(
            "POST",
            "/api/v1/atelier/live/vv/delete",
            "",
            &vv_del_body,
            ws.path(),
            None,
        );
        assert_eq!(vv_del.status, 404);
        assert_eq!(resp_json(&vv_del)["error"], "atom_not_found");

        // 7. Wrong admin_token on attach gets exact 401 forwarded from live server.
        let bad_attach = serde_json::to_vec(&json!({
            "target_url": mock.url(),
            "admin_token": "wrong-token",
        }))
        .unwrap();
        let r = mgr.dispatch_http("POST", "/api/v1/atelier/live/start", "", &bad_attach, ws.path(), None);
        assert_eq!(r.status, 200);
        assert_eq!(resp_json(&r)["status"], "booting");
        let bad_st =
            mgr.dispatch_http("GET", "/api/v1/atelier/live/status", "", b"", ws.path(), None);
        assert_eq!(bad_st.status, 200);
        let bad_st_j = resp_json(&bad_st);
        assert_eq!(bad_st_j["status"], "error");
        assert_eq!(bad_st_j["auth_error"], true);
        assert!(
            bad_st_j["error"]
                .as_str()
                .is_some_and(|e| e.contains("401")),
            "expected auth error message, got: {bad_st_j}"
        );
        let p = mgr.dispatch_http("POST", "/api/v1/atelier/live/pause", "", b"", ws.path(), None);
        assert_eq!(p.status, 401);
        assert_eq!(resp_json(&p)["error"], "unauthorized");

        // 8. Stop detaches without harming the external server, and returns to 409/idle.
        let stop = mgr.dispatch_http("POST", "/api/v1/atelier/live/stop", "", b"", ws.path(), None);
        assert_eq!(stop.status, 200);
        assert_eq!(resp_json(&stop), json!({ "ok": true, "stopped": true }));

        let after_stop =
            mgr.dispatch_http("POST", "/api/v1/atelier/live/pause", "", b"", ws.path(), None);
        assert_eq!(after_stop.status, 409);
        assert_eq!(resp_json(&after_stop)["error"], "live_mapping_not_active");

        // External mock server is still reachable directly.
        let hits_before = mock.hits.load(Ordering::Relaxed);
        let direct = ureq::get(&format!("{}/status", mock.url())).call().unwrap();
        assert_eq!(direct.status(), 200);
        assert!(mock.hits.load(Ordering::Relaxed) > hits_before);
    }

    #[cfg(unix)]
    #[test]
    fn managed_mode_auto_discovers_dme_captures_boot_logs_and_stops_cleanly() {
        use std::os::unix::fs::PermissionsExt;

        let ws = tempfile::tempdir().unwrap();
        fs::create_dir_all(ws.path().join("nested/sub")).unwrap();
        fs::write(ws.path().join("nested/sub/deep.dme"), "// deep\n").unwrap();
        fs::write(ws.path().join("station.dme"), "// root\n").unwrap();
        fs::write(ws.path().join("dmrun.json"), r#"{"defines":["CBT"]}"#).unwrap();

        // Fake executable that prints its arguments & admin token length and exits with code 42.
        let fake_exit_bin = ws.path().join("fake-dmrun-exit.sh");
        fs::write(
            &fake_exit_bin,
            "#!/bin/sh\necho \"ARGS:$*\"\necho \"TOK_LEN:${#DMRUN_ADMIN_TOKEN}\" >&2\nexit 42\n",
        )
        .unwrap();
        fs::set_permissions(&fake_exit_bin, fs::Permissions::from_mode(0o755)).unwrap();

        let mgr = LiveMappingManager::new();

        // Sandbox traversal in `dme` is rejected with 403.
        let esc_body = serde_json::to_vec(&json!({ "dme": "../../etc/passwd" })).unwrap();
        let esc = mgr.dispatch_http(
            "POST",
            "/api/v1/atelier/live/start",
            "",
            &esc_body,
            ws.path(),
            Some(&fake_exit_bin),
        );
        assert_eq!(esc.status, 403);

        // Auto-discovers shallowest `station.dme`, loads `CBT` from `dmrun.json`, passes custom define.
        let body = serde_json::to_vec(&json!({
            "defines": ["LIVE_MAP=1"],
            "start_paused": true,
        }))
        .unwrap();
        let start = mgr.dispatch_http(
            "POST",
            "/api/v1/atelier/live/start",
            "",
            &body,
            ws.path(),
            Some(&fake_exit_bin),
        );
        assert_eq!(start.status, 200);
        let sj = resp_json(&start);
        assert_eq!(sj["ok"], true);
        assert_eq!(sj["mode"], "managed");
        assert_eq!(sj["dme"], "station.dme");
        assert_eq!(sj["status"], "booting");

        // Poll status until the short-lived script exits and both stdout/stderr log lines arrive.
        let mut final_st = Value::Null;
        for _ in 0..80 {
            let r = mgr.dispatch_http("GET", "/api/v1/atelier/live/status", "", b"", ws.path(), None);
            let j = resp_json(&r);
            if j["status"] == "exited" {
                let joined = j["boot_logs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("\n");
                final_st = j;
                if joined.contains("--lenient") && joined.contains("TOK_LEN:48") {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(final_st["status"], "exited");
        assert_eq!(final_st["active"], false);
        assert_eq!(final_st["exit_code"], 42);
        assert!(final_st["elapsed_ms"].as_u64().is_some());
        assert!(
            final_st["error"]
                .as_str()
                .is_some_and(|e| e.contains("code 42")),
            "expected helpful exit error, got: {final_st}"
        );
        let logs: Vec<String> = final_st["boot_logs"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        let joined = logs.join("\n");
        assert!(joined.contains("--lenient"), "logs: {joined}");
        assert!(joined.contains("--bind 127.0.0.1"), "logs: {joined}");
        assert!(joined.contains("--auth-mode legacy"), "logs: {joined}");
        assert!(joined.contains("--start-paused"), "logs: {joined}");
        assert!(joined.contains("-D CBT"), "logs: {joined}");
        assert!(joined.contains("-D LIVE_MAP=1"), "logs: {joined}");
        assert!(joined.contains("TOK_LEN:48"), "logs: {joined}");

        // Exited managed session rejects proxy calls with 409.
        let p = mgr.dispatch_http("POST", "/api/v1/atelier/live/pause", "", b"", ws.path(), None);
        assert_eq!(p.status, 409);

        // BootLogs ring buffer retains only the last 80 lines.
        let ring = BootLogs::new();
        for i in 0..120 {
            ring.push(format!("line-{i}"));
        }
        let snap = ring.snapshot();
        assert_eq!(snap.len(), MAX_BOOT_LOG_LINES);
        assert_eq!(snap.first().map(String::as_str), Some("line-40"));
        assert_eq!(snap.last().map(String::as_str), Some("line-119"));

        // `start_paused: false` omits `--start-paused`.
        let unpaused_body = serde_json::to_vec(&json!({ "start_paused": false })).unwrap();
        let start_unpaused = mgr.dispatch_http(
            "POST",
            "/api/v1/atelier/live/start",
            "",
            &unpaused_body,
            ws.path(),
            Some(&fake_exit_bin),
        );
        assert_eq!(start_unpaused.status, 200);
        let mut unpaused_logs = String::new();
        for _ in 0..80 {
            let r = mgr.dispatch_http("GET", "/api/v1/atelier/live/status", "", b"", ws.path(), None);
            let j = resp_json(&r);
            if j["status"] == "exited" {
                unpaused_logs = j["boot_logs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("\n");
                if unpaused_logs.contains("--lenient") && unpaused_logs.contains("TOK_LEN:48") {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(25));
        }
        assert!(unpaused_logs.contains("--lenient"), "logs: {unpaused_logs}");
        assert!(
            !unpaused_logs.contains("--start-paused"),
            "start_paused=false must not pass --start-paused: {unpaused_logs}"
        );

        // Long-running child is cleanly stopped when superseded by another session AND on `stop()`.
        let fake_sleep_bin = ws.path().join("fake-dmrun-sleep.sh");
        fs::write(&fake_sleep_bin, "#!/bin/sh\necho booting\nsleep 30\n").unwrap();
        fs::set_permissions(&fake_sleep_bin, fs::Permissions::from_mode(0o755)).unwrap();

        let start2 = mgr.dispatch_http(
            "POST",
            "/api/v1/atelier/live/start",
            "",
            b"{}",
            ws.path(),
            Some(&fake_sleep_bin),
        );
        assert_eq!(start2.status, 200);
        let first_pid = mgr
            .0
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|s| s.child.as_ref())
            .map(|c| c.pid)
            .unwrap();

        // Starting a second session cleanly kills and reaps the first child.
        let start3 = mgr.dispatch_http(
            "POST",
            "/api/v1/atelier/live/start",
            "",
            b"{}",
            ws.path(),
            Some(&fake_sleep_bin),
        );
        assert_eq!(start3.status, 200);
        let second_pid = mgr
            .0
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|s| s.child.as_ref())
            .map(|c| c.pid)
            .unwrap();
        assert_ne!(first_pid, second_pid);
        let first_alive = unsafe { libc::kill(first_pid as libc::pid_t, 0) } == 0;
        assert!(!first_alive, "previous managed child {first_pid} must be killed on new start");

        let stop2 = mgr.dispatch_http("POST", "/api/v1/atelier/live/stop", "", b"", ws.path(), None);
        assert_eq!(stop2.status, 200);
        assert_eq!(resp_json(&stop2), json!({ "ok": true, "stopped": true }));
        let second_alive = unsafe { libc::kill(second_pid as libc::pid_t, 0) } == 0;
        assert!(!second_alive, "managed child {second_pid} must be killed on stop");
    }

    #[cfg(unix)]
    #[test]
    fn dropping_studio_handle_kills_managed_live_mapping_child() {
        use std::os::unix::fs::PermissionsExt;

        let ws = tempfile::tempdir().unwrap();
        fs::write(ws.path().join("world.dme"), "// test\n").unwrap();
        let pid_file = ws.path().join("child.pid");
        let fake_bin = ws.path().join("fake-dmrun-hold.sh");
        fs::write(
            &fake_bin,
            format!("#!/bin/sh\necho $$ > \"{}\"\nsleep 30\n", pid_file.display()),
        )
        .unwrap();
        fs::set_permissions(&fake_bin, fs::Permissions::from_mode(0o755)).unwrap();

        let data = tempfile::tempdir().unwrap();
        let handle = crate::spawn_for_test(crate::StudioConfig {
            http_port: 0,
            data_dir: data.path().join("studio-drop"),
            workspace_root: ws.path().to_path_buf(),
            dmrun_bin: Some(fake_bin),
            token: Some("drop-test-tok".into()),
            no_auth: false,
            ..Default::default()
        })
        .unwrap();

        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(5)).build();
        let resp = agent
            .post(&format!("{}/api/v1/atelier/live/start", handle.base_url()))
            .set("Authorization", "Bearer drop-test-tok")
            .set("Content-Type", "application/json")
            .send_string("{}")
            .unwrap();
        assert_eq!(resp.status(), 200);

        let mut child_pid: Option<i32> = None;
        for _ in 0..40 {
            if let Ok(s) = fs::read_to_string(&pid_file) {
                if let Ok(pid) = s.trim().parse::<i32>() {
                    child_pid = Some(pid);
                    break;
                }
            }
            thread::sleep(Duration::from_millis(25));
        }
        let pid = child_pid.expect("managed child should write its PID");
        assert_eq!(unsafe { libc::kill(pid, 0) }, 0, "child should be running before drop");

        drop(handle);

        let alive_after_drop = unsafe { libc::kill(pid, 0) } == 0;
        assert!(!alive_after_drop, "managed child {pid} must be terminated when StudioHandle drops");
    }

    #[test]
    fn studio_http_server_enforces_auth_and_allows_4mb_live_patch() {
        const SECRET: &str = "studio-live-e2e-secret";
        let mock = MockLiveServer::start(SECRET);
        let data = tempfile::tempdir().unwrap();
        let handle = crate::spawn_for_test(crate::StudioConfig {
            http_port: 0,
            data_dir: data.path().join("studio-data"),
            workspace_root: data.path().to_path_buf(),
            token: Some("studio-bearer-token-123".into()),
            no_auth: false,
            ..Default::default()
        })
        .unwrap();
        let base = handle.base_url();
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(10)).build();

        // Unauthenticated call rejected with 401.
        let unauth = agent.get(&format!("{base}/api/v1/atelier/live/status")).call();
        match unauth {
            Err(ureq::Error::Status(401, _)) => {}
            other => panic!("expected 401, got {other:?}"),
        }

        // Attach via Studio HTTP API.
        let resp = agent
            .post(&format!("{base}/api/v1/atelier/live/start"))
            .set("Authorization", "Bearer studio-bearer-token-123")
            .set("Content-Type", "application/json")
            .send_string(&json!({ "target_url": mock.url(), "admin_token": SECRET }).to_string())
            .unwrap();
        assert_eq!(resp.status(), 200);
        let sj: Value = serde_json::from_str(&resp.into_string().unwrap()).unwrap();
        assert_eq!(sj["mode"], "attached");
        assert_eq!(sj["status"], "ready");

        // Send a >2 MiB payload to `/api/v1/atelier/live/patch` to verify the 4 MiB body limit.
        let big_pad = "x".repeat(2_500_000);
        let big_payload = json!({ "edits": [{ "pad": big_pad }] }).to_string();
        let patch_resp = agent
            .post(&format!("{base}/api/v1/atelier/live/patch"))
            .set("Authorization", "Bearer studio-bearer-token-123")
            .set("Content-Type", "application/json")
            .send_string(&big_payload)
            .unwrap();
        assert_eq!(patch_resp.status(), 200);
        let pj: Value = serde_json::from_str(&patch_resp.into_string().unwrap()).unwrap();
        assert_eq!(pj["ok"], true);
        assert_eq!(pj["edits"], 1);
        assert!(pj["patch_bytes"].as_u64().unwrap() > 2_500_000);

        // Stop cleanly.
        let stop_resp = agent
            .post(&format!("{base}/api/v1/atelier/live/stop"))
            .set("Authorization", "Bearer studio-bearer-token-123")
            .call()
            .unwrap();
        assert_eq!(stop_resp.status(), 200);
    }

    #[test]
    fn resolve_dme_prefers_station_and_handles_missing_and_starter_fallback() {
        // 1. Smart ranking prefers station-starter over bench/test/hello.
        let ws = tempfile::tempdir().unwrap();
        for rel in [
            "examples/bench/bench.dme",
            "examples/sync/test.dme",
            "examples/hello/hello.dme",
            "examples/station-starter/station.dme",
        ] {
            let full = ws.path().join(rel);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, "// dme\n").unwrap();
        }
        let (rel, abs) = resolve_dme_file(ws.path(), None, None).unwrap();
        assert_eq!(rel, "examples/station-starter/station.dme");
        assert!(abs.is_file());

        // 2. Empty workspace with no bundled starter returns 400.
        let empty = tempfile::tempdir().unwrap();
        let err = resolve_dme_file(empty.path(), None, None).unwrap_err();
        assert_eq!(err.status, 400);
        assert_eq!(resp_json(&err)["error"], "no .dme project file found in workspace");

        // 3. Empty workspace falls back to bundled starter station near `dmrun_bin`.
        let bundle = tempfile::tempdir().unwrap();
        let fake_bin = bundle.path().join("bin/dmrun");
        let starter = bundle.path().join("examples/station-starter/station.dme");
        fs::create_dir_all(fake_bin.parent().unwrap()).unwrap();
        fs::create_dir_all(starter.parent().unwrap()).unwrap();
        fs::write(&fake_bin, b"#!/bin/sh\n").unwrap();
        fs::write(&starter, b"// starter\n").unwrap();

        let (fb_rel, fb_abs) = resolve_dme_file(empty.path(), None, Some(&fake_bin)).unwrap();
        assert_eq!(fb_rel, "examples/station-starter/station.dme");
        assert_eq!(fb_abs, crate::canonicalize_clean(&starter));

        // 4. Live web client directory auto-discovery resolves sibling `client/index.html`.
        let client_dir = bundle.path().join("client");
        fs::create_dir_all(&client_dir).unwrap();
        fs::write(client_dir.join("index.html"), "<!doctype html>").unwrap();
        if std::env::var_os("DMRUN_CLIENT_DIR").is_none() {
            let detected_client = detect_live_web_client_dir(&fake_bin, empty.path());
            assert_eq!(
                detected_client,
                Some(crate::canonicalize_clean(&client_dir))
            );
        }
    }

    #[test]
    fn status_forwards_station_z_levels_and_keeps_booting_while_initializing() {
        const SECRET: &str = "init-probe-secret";
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = Arc::new(
            Server::from_listener_with_body_limit(listener, None, |_, _| Some(1 << 20)).unwrap(),
        );
        let stop = Arc::new(AtomicBool::new(false));
        let initializing = Arc::new(AtomicBool::new(true));

        let srv = Arc::clone(&server);
        let stop_flag = Arc::clone(&stop);
        let init_flag = Arc::clone(&initializing);
        let handle = thread::spawn(move || {
            while !stop_flag.load(Ordering::Relaxed) {
                let Ok(Some(req)) = srv.recv_timeout(Duration::from_millis(50)) else {
                    continue;
                };
                let url = req.url().to_string();
                let is_init = init_flag.load(Ordering::SeqCst);
                let body = if url == "/admin/map/status" {
                    json!({
                        "ok": true,
                        "paused": !is_init,
                        "initializing": is_init,
                        "station_z_levels": if is_init { json!([]) } else { json!([2, 3]) },
                        "ticks": if is_init { 5 } else { 40 },
                        "maxx": 255,
                        "maxy": 255,
                        "maxz": 4,
                        "snapshots": [],
                    })
                } else {
                    json!({ "name": "Station", "players": 0 })
                };
                let resp = Response::from_string(body.to_string())
                    .with_status_code(200)
                    .with_header(
                        Header::from_bytes(b"Content-Type", b"application/json; charset=utf-8")
                            .unwrap(),
                    );
                let _ = req.respond(resp);
            }
        });

        let base_url = format!("http://127.0.0.1:{port}");
        let mgr = LiveMappingManager::new();
        let ws = tempfile::tempdir().unwrap();

        // While initializing == true: start reports "booting", status reports "booting" + initializing=true.
        let start_body = serde_json::to_vec(&json!({
            "target_url": base_url,
            "admin_token": SECRET,
        }))
        .unwrap();
        let start_resp =
            mgr.dispatch_http("POST", "/api/v1/atelier/live/start", "", &start_body, ws.path(), None);
        assert_eq!(start_resp.status, 200);
        assert_eq!(resp_json(&start_resp)["status"], "booting");

        let st_boot =
            mgr.dispatch_http("GET", "/api/v1/atelier/live/status", "", b"", ws.path(), None);
        assert_eq!(st_boot.status, 200);
        let bj = resp_json(&st_boot);
        assert_eq!(bj["status"], "booting");
        assert_eq!(bj["initializing"], true);
        assert_eq!(bj["paused"], false);
        assert_eq!(bj["station_z_levels"], json!([]));

        // Once initializing flips to false: status reports "ready" and forwards station_z_levels!
        initializing.store(false, Ordering::SeqCst);
        let st_ready =
            mgr.dispatch_http("GET", "/api/v1/atelier/live/status", "", b"", ws.path(), None);
        assert_eq!(st_ready.status, 200);
        let rj = resp_json(&st_ready);
        assert_eq!(rj["status"], "ready");
        assert_eq!(rj["initializing"], false);
        assert_eq!(rj["paused"], true);
        assert_eq!(rj["station_z_levels"], json!([2, 3]));

        stop.store(true, Ordering::SeqCst);
        server.unblock();
        let _ = handle.join();
    }

    #[test]
    fn resolve_launch_map_override_selects_force_map_for_presets_and_map_flag_for_classic() {
        // 1. TGStation-style workspace with `_maps/*.json` presets.
        let tg_ws = tempfile::tempdir().unwrap();
        let map_dir = tg_ws.path().join("_maps/map_files/MetaStation");
        let ruin_dir = tg_ws.path().join("_maps/RandomRuins");
        fs::create_dir_all(&map_dir).unwrap();
        fs::create_dir_all(&ruin_dir).unwrap();
        fs::write(map_dir.join("MetaStation.dmm"), "// dmm\n").unwrap();
        fs::write(ruin_dir.join("ruin.dmm"), "// ruin\n").unwrap();
        fs::write(
            tg_ws.path().join("_maps/metastation.json"),
            r#"{"map_name":"MetaStation","map_path":"map_files/MetaStation","map_file":"MetaStation.dmm"}"#,
        )
        .unwrap();
        fs::write(
            tg_ws.path().join("_maps/bad name.json"),
            r#"{"map_name":"Bad","map_path":"RandomRuins","map_file":"ruin.dmm"}"#,
        )
        .unwrap();

        assert_eq!(
            resolve_launch_map_override(
                tg_ws.path(),
                Some("_maps/map_files/MetaStation/MetaStation.dmm")
            ),
            LaunchMapOverride::ForceMapDefine("FORCE_MAP=\"metastation\"".to_string())
        );
        // Backslash / ./ normalized forms also match.
        assert_eq!(
            resolve_launch_map_override(
                tg_ws.path(),
                Some("./_maps\\map_files\\MetaStation\\MetaStation.dmm")
            ),
            LaunchMapOverride::ForceMapDefine("FORCE_MAP=\"metastation\"".to_string())
        );
        // Unsafe preset stem (`bad name`) is rejected and does NOT fall back to `--map`.
        assert_eq!(
            resolve_launch_map_override(tg_ws.path(), Some("_maps/RandomRuins/ruin.dmm")),
            LaunchMapOverride::None
        );
        // Sandbox escape is rejected.
        assert_eq!(
            resolve_launch_map_override(tg_ws.path(), Some("../../etc/passwd")),
            LaunchMapOverride::None
        );

        // 2. Classic / starter-station workspace with NO `_maps/*.json` presets -> uses `--map <resolved_dmm>`.
        let classic_ws = tempfile::tempdir().unwrap();
        let classic_map = classic_ws.path().join("maps/deck1.dmm");
        fs::create_dir_all(classic_map.parent().unwrap()).unwrap();
        fs::write(&classic_map, "// classic dmm\n").unwrap();
        let expected_abs = fs::canonicalize(&classic_map).unwrap();
        assert_eq!(
            resolve_launch_map_override(classic_ws.path(), Some("maps/deck1.dmm")),
            LaunchMapOverride::MapFile(expected_abs)
        );
        // Non-existent or non-.dmm path returns None.
        assert_eq!(
            resolve_launch_map_override(classic_ws.path(), Some("maps/missing.dmm")),
            LaunchMapOverride::None
        );
    }

    #[cfg(unix)]
    #[test]
    fn managed_launch_passes_force_map_or_map_flag_for_edited_map() {
        use std::os::unix::fs::PermissionsExt;

        let poll_logs = |mgr: &LiveMappingManager, ws: &Path| -> String {
            for _ in 0..40 {
                let r = mgr.dispatch_http("GET", "/api/v1/atelier/live/status", "", b"", ws, None);
                let j = resp_json(&r);
                if j["status"] == "exited" && !j["boot_logs"].as_array().unwrap().is_empty() {
                    return j["boot_logs"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join("\n");
                }
                thread::sleep(Duration::from_millis(25));
            }
            String::new()
        };

        // 1. Preset workspace passes `-D FORCE_MAP="boxstation"`.
        let tg_ws = tempfile::tempdir().unwrap();
        fs::write(tg_ws.path().join("tgstation.dme"), "// dme\n").unwrap();
        fs::create_dir_all(tg_ws.path().join("_maps/map_files/BoxStation")).unwrap();
        fs::write(
            tg_ws.path().join("_maps/map_files/BoxStation/BoxStation.dmm"),
            "// box\n",
        )
        .unwrap();
        fs::write(
            tg_ws.path().join("_maps/boxstation.json"),
            r#"{"map_name":"BoxStation","map_path":"map_files/BoxStation","map_file":"BoxStation.dmm"}"#,
        )
        .unwrap();
        let fake_bin = tg_ws.path().join("fake-dmrun.sh");
        fs::write(&fake_bin, "#!/bin/sh\necho \"ARGS:$*\"\nexit 1\n").unwrap();
        fs::set_permissions(&fake_bin, fs::Permissions::from_mode(0o755)).unwrap();

        let mgr = LiveMappingManager::new();
        let body = serde_json::to_vec(&json!({
            "map_path": "_maps/map_files/BoxStation/BoxStation.dmm",
        }))
        .unwrap();
        let resp = mgr.dispatch_http(
            "POST",
            "/api/v1/atelier/live/start",
            "",
            &body,
            tg_ws.path(),
            Some(&fake_bin),
        );
        assert_eq!(resp.status, 200);
        let logs = poll_logs(&mgr, tg_ws.path());
        assert!(
            logs.contains("-D FORCE_MAP=\"boxstation\""),
            "expected internal FORCE_MAP define in launch args, got: {logs}"
        );
        assert!(!logs.contains("--map "), "preset workspace must not pass --map: {logs}");

        // 2. Classic workspace passes `--map <resolved_dmm>`.
        let classic_ws = tempfile::tempdir().unwrap();
        fs::write(classic_ws.path().join("station.dme"), "// classic\n").unwrap();
        let dmm = classic_ws.path().join("arena.dmm");
        fs::write(&dmm, "// arena\n").unwrap();
        let fake_bin2 = classic_ws.path().join("fake-dmrun.sh");
        fs::write(&fake_bin2, "#!/bin/sh\necho \"ARGS:$*\"\nexit 1\n").unwrap();
        fs::set_permissions(&fake_bin2, fs::Permissions::from_mode(0o755)).unwrap();

        let body2 = serde_json::to_vec(&json!({
            "map_path": "arena.dmm",
        }))
        .unwrap();
        let resp2 = mgr.dispatch_http(
            "POST",
            "/api/v1/atelier/live/start",
            "",
            &body2,
            classic_ws.path(),
            Some(&fake_bin2),
        );
        assert_eq!(resp2.status, 200);
        let logs2 = poll_logs(&mgr, classic_ws.path());
        let expected_dmm = fs::canonicalize(&dmm).unwrap();
        assert!(
            logs2.contains(&format!("--map {}", expected_dmm.display())),
            "expected --map <dmm> in classic launch args, got: {logs2}"
        );
        assert!(!logs2.contains("FORCE_MAP"), "classic workspace must not pass FORCE_MAP: {logs2}");
    }

    #[test]
    fn studio_operator_linkage_attaches_with_server_side_token_without_leaking_secret() {
        let secret = "super-secret-operator-admin-token-987654";
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = server.server_addr().to_ip().unwrap();
        let base_url = format!("http://127.0.0.1:{}", addr.port());
        let expected_auth = format!("Bearer {secret}");

        let srv = thread::spawn(move || {
            for _ in 0..4 {
                let Ok(Some(mut req)) = server.recv_timeout(Duration::from_secs(3)) else {
                    break;
                };
                let url = req.url().to_string();
                let auth_ok = req
                    .headers()
                    .iter()
                    .any(|h| h.field.equiv("Authorization") && h.value.as_str() == expected_auth);
                let mut body = String::new();
                let _ = req.as_reader().read_to_string(&mut body);
                let (code, payload) = if url.starts_with("/status") {
                    (200, json!({"ok": true, "players": 2}))
                } else if !auth_ok {
                    (401, json!({"ok": false, "error": "unauthorized"}))
                } else if url.starts_with("/admin/map/status") {
                    (200, json!({"ok": true, "paused": false, "ticks": 42, "station_z_levels": [2]}))
                } else if url.starts_with("/admin/map/patch") {
                    (200, json!({"ok": true, "applied": 1}))
                } else {
                    (404, json!({"ok": false}))
                };
                let resp = tiny_http::Response::from_string(payload.to_string()).with_status_code(code);
                let _ = req.respond(resp);
            }
        });

        let targets = vec![StudioLiveTarget {
            id: "tianguan13-splurt".into(),
            name: "[CN][MRP] TianGuan13-SPLURT".into(),
            base_url: base_url.clone(),
            public_url: Some("https://spacestation14cn.com/play/".into()),
            admin_token: Some(secret.into()),
            external_managed: true,
        }];
        let ws = tempfile::tempdir().unwrap();
        let mgr = LiveMappingManager::new();

        // 1. Idle status lists authorized Studio instances and NEVER leaks admin_token.
        let idle = mgr.dispatch_http_with_targets(
            "GET",
            "/api/v1/atelier/live/status",
            "",
            &[],
            ws.path(),
            None,
            &targets,
        );
        assert_eq!(idle.status, 200);
        let idle_text = String::from_utf8(idle.body).unwrap();
        assert!(!idle_text.contains(secret), "admin_token must NEVER appear in status response");
        let idle_json: Value = serde_json::from_str(&idle_text).unwrap();
        assert_eq!(idle_json["studio_instances"][0]["id"], "tianguan13-splurt");
        assert_eq!(idle_json["studio_instances"][0]["has_admin_token"], true);

        // 2. Attach via instance_id injects admin_token server-side and exposes public_url.
        let start_body = serde_json::to_vec(&json!({ "instance_id": "tianguan13-splurt" })).unwrap();
        let started = mgr.dispatch_http_with_targets(
            "POST",
            "/api/v1/atelier/live/start",
            "",
            &start_body,
            ws.path(),
            None,
            &targets,
        );
        assert_eq!(started.status, 200);
        let start_text = String::from_utf8(started.body).unwrap();
        assert!(!start_text.contains(secret), "admin_token must NEVER appear in start response");
        let start_json: Value = serde_json::from_str(&start_text).unwrap();
        assert_eq!(start_json["status"], "ready");
        assert_eq!(start_json["instance_id"], "tianguan13-splurt");
        assert_eq!(start_json["public_url"], "https://spacestation14cn.com/play/");

        // 3. Patch proxy authenticates with the linked Operator instance's admin_token!
        let patch_body = serde_json::to_vec(&json!({ "edits": [{"x": 10, "y": 10, "z": 2, "stack": []}] })).unwrap();
        let patched = mgr.dispatch_http_with_targets(
            "POST",
            "/api/v1/atelier/live/patch",
            "",
            &patch_body,
            ws.path(),
            None,
            &targets,
        );
        assert_eq!(patched.status, 200);
        let patch_json: Value = serde_json::from_slice(&patched.body).unwrap();
        assert_eq!(patch_json["applied"], 1);

        let _ = srv.join();
    }
}
