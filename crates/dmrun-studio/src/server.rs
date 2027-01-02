//! Multi-threaded HTTP + SSE server and static SPA host for DMRun Studio & Control Plane.

use std::fs;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::Context;
use serde::Deserialize;
use serde_json::json;
use tiny_http::{Header, Method, Request, Response, Server};

use crate::auth::{client_ip_for_audit, query_param, verify_github_webhook_signature, AuthGuard};
use crate::developer::{self, ReproRequest};
use crate::fs_picker::{self, PickKind, PickPathResponse, PickRequest, PickResult};
use crate::operator::config_files::{self, ConfigEntry};
use crate::operator::store::{CreateInstanceRequest, UpdateInstanceRequest};
use crate::operator::OperatorManager;
use crate::platform_update::{ApplyTarget, PlatformUpdater, PolicyOverrides, RollbackTarget};
use crate::rbac::{
    AccessStore, AuditFilter, CreateTokenRequest, Permission, Principal, Role, UpdateTokenRequest,
};
use crate::self_update::SelfUpdater;
use crate::{detect_dmrun_bin, resolve_web_dir, AtelierHandler, StudioConfig, StudioResponse};

const MAX_JSON_BODY: usize = 2 * 1024 * 1024;
const MAX_CONFIG_UPLOAD: usize = 16 * 1024 * 1024;
const MAX_ATELIER_BODY: usize = 16 * 1024 * 1024;

// The vendored transport checks lengths before routing and clamps overrides at 16 MiB.
// Only bounded, potentially large editor and config-upload payloads need more than its default.
fn editor_body_limit(method: &Method, url: &str) -> Option<usize> {
    let path = url.split_once('?').map_or(url, |(path, _)| path);
    if *method == Method::Put {
        if let Some(rest) = path.strip_prefix("/api/v1/instances/") {
            if let Some(id) = rest.strip_suffix("/configs/upload") {
                if !id.is_empty() && !id.contains('/') {
                    return Some(MAX_CONFIG_UPLOAD);
                }
            }
        }
        return None;
    }
    if *method != Method::Post {
        return None;
    }
    match path {
        "/api/v1/atelier/dmm/export" => Some(4 << 20),
        "/api/v1/atelier/dmi/save"
        | "/api/v1/atelier/dmm/save"
        | "/api/v1/atelier/dmm/export-full"
        | "/api/v1/atelier/dmm/save-merged" => Some(16 << 20),
        "/api/v1/atelier/prefabs/save" => Some(4 << 20),
        "/api/v1/atelier/world" => Some(crate::preview::MAX_BODY),
        "/api/v1/atelier/live/patch" => Some(crate::live_mapping::MAX_PATCH_BODY),
        _ => None,
    }
}

struct SharedState {
    started_at: Instant,
    bind: IpAddr,
    auth: AuthGuard,
    access: Arc<AccessStore>,
    operator: Arc<OperatorManager>,
    workspace_root: RwLock<PathBuf>,
    workspace_readonly: bool,
    web_dir: PathBuf,
    dmrun_bin: Option<PathBuf>,
    atelier_handler: Option<AtelierHandler>,
    worlds: Arc<crate::preview::Worlds>,
    live_mapping: Arc<crate::live_mapping::LiveMappingManager>,
    self_updater: Arc<SelfUpdater>,
    platform_updater: Arc<PlatformUpdater>,
    shutdown: Arc<AtomicBool>,
}

impl SharedState {
    fn workspace_root(&self) -> PathBuf {
        self.workspace_root
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

pub(crate) struct RunningServer {
    addr: SocketAddr,
    token: Option<String>,
    data_dir: PathBuf,
    server: Arc<Server>,
    operator: Arc<OperatorManager>,
    live_mapping: Arc<crate::live_mapping::LiveMappingManager>,
    self_updater: Arc<SelfUpdater>,
    platform_updater: Arc<PlatformUpdater>,
    shutdown: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
    stopped: bool,
}

impl RunningServer {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn restart_requested(&self) -> bool {
        self.self_updater.restart_requested()
    }

    pub fn restart_reason(&self) -> Option<String> {
        self.self_updater.restart_reason()
    }

    pub fn reboot_exit_code(&self) -> Option<i32> {
        self.self_updater.reboot_exit_code()
    }

    pub fn target_exe(&self) -> Option<&Path> {
        self.self_updater.target_exe()
    }

    pub fn stop(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        if !self.shutdown.swap(true, Ordering::SeqCst) {
            self.server.unblock();
        }
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
        self.live_mapping.stop();
        self.platform_updater.stop_and_join();
        self.operator.shutdown_and_join();
    }

    /// Stop Studio for self-replacement, preserving handoff-ready Unix managed
    /// children alive across the restart when `preserve_children_enabled()` is true.
    pub fn stop_for_self_replace(&mut self) -> usize {
        if self.stopped {
            return 0;
        }
        self.stopped = true;
        if !self.shutdown.swap(true, Ordering::SeqCst) {
            self.server.unblock();
        }
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
        self.live_mapping.stop();
        self.platform_updater.stop_and_join();
        if self.self_updater.preserve_children_enabled() {
            self.operator.handoff_and_join()
        } else {
            self.operator.shutdown_and_join();
            0
        }
    }

    /// Re-verify live child handoff readiness BEFORE stopping the HTTP listener
    /// for any non-forced self-replacement. If any running managed child cannot
    /// be handed off right now, cancels the restart request and leaves Studio
    /// (and all live players) completely uninterrupted.
    pub(crate) fn try_stop_for_self_replace(&mut self) -> Result<usize, String> {
        if self.stopped {
            return Ok(0);
        }
        if !self.self_updater.restart_forced() && self.operator.managed_child_count() > 0 {
            if !self.self_updater.preserve_children_enabled() {
                self.self_updater.cancel_restart_request(false);
                return Err(
                    "running managed instance(s) cannot be preserved while child preservation is disabled"
                        .to_string(),
                );
            }
            if let Err(err) = self.operator.verify_managed_children_handoff_ready() {
                self.self_updater.cancel_restart_request(true);
                return Err(err);
            }
        }
        let reason = self
            .self_updater
            .restart_reason()
            .unwrap_or_else(|| "auto".to_string());
        eprintln!("[studio] stopping listener for self-replacement (reason={reason})...");
        Ok(self.stop_for_self_replace())
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        self.stop();
    }
}

pub(crate) fn start_server(
    config: StudioConfig,
    enable_background_loops: bool,
) -> anyhow::Result<RunningServer> {
    let auth = AuthGuard::from_config(config.bind, config.token, config.no_auth)?;
    let workspace_root = crate::canonicalize_clean(&config.workspace_root);
    let web_dir = resolve_web_dir(&config.web_dir, &workspace_root);
    let dmrun_bin = if config.dmrun_bin.is_none() {
        config
            .platform_update
            .game_active_link
            .as_deref()
            .map(|link| link.join(crate::platform_bin_name("dmrun")))
            .filter(|p| crate::is_executable_file(p))
            .or_else(|| detect_dmrun_bin(None, &workspace_root))
    } else {
        detect_dmrun_bin(config.dmrun_bin.as_deref(), &workspace_root)
    };

    let shutdown = Arc::new(AtomicBool::new(false));
    let access = Arc::new(AccessStore::open(&config.data_dir)?);
    // Construct OperatorManager with background loops deferred until PlatformUpdater wires
    // the Last-Known-Good (LKG) rollback hook into Supervisor, so auto-started instances are
    // protected on cold boot from the very first launch.
    let operator = OperatorManager::new(
        config.data_dir.clone(),
        dmrun_bin.clone(),
        Arc::clone(&shutdown),
        false,
    )?;

    let listener = TcpListener::bind(SocketAddr::new(config.bind, config.http_port))
        .with_context(|| format!("bind studio HTTP listener on {}:{}", config.bind, config.http_port))?;
    let addr = listener.local_addr().context("read bound studio addr")?;
    let server = Arc::new(
        Server::from_listener_with_body_limit(listener, None, editor_body_limit)
            .map_err(|e| anyhow::anyhow!("create tiny_http server: {e}"))?,
    );

    let token_copy = auth.token().map(str::to_string);
    let live_mapping = Arc::new(crate::live_mapping::LiveMappingManager::new());
    let worlds = Arc::new(crate::preview::Worlds::default());
    let self_updater = Arc::new(SelfUpdater::new(config.self_update));
    let platform_updater = PlatformUpdater::new(
        config.platform_update,
        config.data_dir.clone(),
        Arc::clone(&operator),
        Arc::clone(&self_updater),
        Arc::clone(&shutdown),
        enable_background_loops,
    );
    struct StudioRoundSwapHandoff {
        operator: std::sync::Weak<OperatorManager>,
        live_mapping: Arc<crate::live_mapping::LiveMappingManager>,
        worlds: Arc<crate::preview::Worlds>,
        self_updater: Arc<SelfUpdater>,
        platform_updater: std::sync::Weak<PlatformUpdater>,
    }
    impl crate::operator::supervisor::RoundSwapHandoffHook for StudioRoundSwapHandoff {
        fn can_handoff(&self, exiting_id: &str) -> bool {
            let Some(operator) = self.operator.upgrade() else {
                return false;
            };
            let platform_busy = self
                .platform_updater
                .upgrade()
                .is_some_and(|p| p.is_busy());
            self.self_updater.can_handoff_round_swap(
                exiting_id,
                &operator,
                &self.live_mapping,
                &self.worlds,
                platform_busy,
            )
        }
        fn trigger_handoff(&self, _exiting_id: &str) {
            self.self_updater.trigger_round_swap_handoff();
        }
    }
    operator.set_handoff_hook(Arc::new(StudioRoundSwapHandoff {
        operator: Arc::downgrade(&operator),
        live_mapping: Arc::clone(&live_mapping),
        worlds: Arc::clone(&worlds),
        self_updater: Arc::clone(&self_updater),
        platform_updater: Arc::downgrade(&platform_updater),
    }));
    // Re-adopt any live managed children handed off by the previous Studio process
    // BEFORE `start_background_loops()` invokes `start_auto_start_instances()`.
    operator.supervisor.adopt_handed_off_children();
    if enable_background_loops {
        operator.start_background_loops()?;
    }
    let shared = Arc::new(SharedState {
        started_at: Instant::now(),
        bind: config.bind,
        auth,
        access,
        operator: Arc::clone(&operator),
        workspace_root: RwLock::new(workspace_root),
        workspace_readonly: config.workspace_readonly,
        web_dir,
        dmrun_bin,
        atelier_handler: config.atelier_handler,
        worlds,
        live_mapping: Arc::clone(&live_mapping),
        self_updater: Arc::clone(&self_updater),
        platform_updater: Arc::clone(&platform_updater),
        shutdown: Arc::clone(&shutdown),
    });

    let server_loop = Arc::clone(&server);
    let shared_loop = Arc::clone(&shared);
    let shutdown_loop = Arc::clone(&shutdown);
    let active_reqs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    const MAX_STUDIO_CONCURRENT_REQUESTS: usize = 128;

    struct StudioReqSlot(Arc<std::sync::atomic::AtomicUsize>);
    impl Drop for StudioReqSlot {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::AcqRel);
        }
    }

    let accept_thread = thread::Builder::new()
        .name("studio-http-accept".to_string())
        .spawn(move || {
            while !shutdown_loop.load(Ordering::Relaxed) {
                shared_loop.worlds.reap();
                shared_loop.self_updater.poll_tick(
                    &shared_loop.operator,
                    &shared_loop.live_mapping,
                    &shared_loop.worlds,
                    shared_loop.platform_updater.is_busy(),
                );
                match server_loop.recv_timeout(Duration::from_millis(250)) {
                    Ok(Some(req)) => {
                        let prev = active_reqs.fetch_add(1, Ordering::AcqRel);
                        if prev >= MAX_STUDIO_CONCURRENT_REQUESTS {
                            active_reqs.fetch_sub(1, Ordering::AcqRel);
                            let _ = req.respond(Response::empty(503));
                            continue;
                        }
                        let slot = StudioReqSlot(Arc::clone(&active_reqs));
                        let st = Arc::clone(&shared_loop);
                        let _ = thread::Builder::new()
                            .name("studio-http-req".to_string())
                            .spawn(move || {
                                let _slot = slot;
                                handle_request(req, st);
                            });
                    }
                    Ok(None) => {}
                    Err(_) => break,
                }
            }
        })
        .context("spawn studio HTTP accept thread")?;

    Ok(RunningServer {
        addr,
        token: token_copy,
        data_dir: config.data_dir,
        server,
        operator,
        live_mapping,
        self_updater,
        platform_updater,
        shutdown,
        accept_thread: Some(accept_thread),
        stopped: false,
    })
}

fn make_header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid HTTP header")
}

fn find_header<'a>(req: &'a Request, key: &str) -> Option<&'a str> {
    req.headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(key))
        .map(|h| h.value.as_str())
}

/// Strictly verify that the Studio server is bound to loopback AND the request arrived
/// directly from a loopback peer without reverse-proxy forwarding headers.
fn is_loopback_request(req: &Request, bind: IpAddr) -> bool {
    if !bind.to_canonical().is_loopback() {
        return false;
    }
    let Some(peer) = req.remote_addr() else {
        return false;
    };
    if !peer.ip().to_canonical().is_loopback() {
        return false;
    }
    if find_header(req, "X-Forwarded-For").is_some()
        || find_header(req, "CF-Connecting-IP").is_some()
        || find_header(req, "Forwarded").is_some()
        || find_header(req, "X-Real-IP").is_some()
    {
        return false;
    }
    true
}

fn respond_studio(req: Request, resp: StudioResponse) {
    let mut http_resp = Response::from_data(resp.body)
        .with_status_code(resp.status)
        .with_header(make_header("Content-Type", &resp.content_type))
        .with_header(make_header("Cache-Control", "no-store"))
        .with_header(make_header("X-Content-Type-Options", "nosniff"));
    for (k, v) in resp.extra_headers {
        if let Ok(h) = Header::from_bytes(k.as_bytes(), v.as_bytes()) {
            http_resp = http_resp.with_header(h);
        }
    }
    let _ = req.respond(http_resp);
}

fn read_body_limited(req: &mut Request, max_bytes: usize) -> Result<Vec<u8>, StudioResponse> {
    let mut buf = Vec::new();
    if req
        .as_reader()
        .take(max_bytes as u64 + 1)
        .read_to_end(&mut buf)
        .is_err()
    {
        return Err(StudioResponse::error(400, "failed to read request body"));
    }
    if buf.len() > max_bytes {
        return Err(StudioResponse::error(
            413,
            format!("request body exceeds {} bytes", max_bytes),
        ));
    }
    Ok(buf)
}

fn parse_json_body<T: for<'de> Deserialize<'de>>(
    req: &mut Request,
    max_bytes: usize,
) -> Result<T, StudioResponse> {
    let bytes = read_body_limited(req, max_bytes)?;
    serde_json::from_slice(&bytes)
        .map_err(|e| StudioResponse::error(400, format!("invalid JSON body: {e}")))
}

fn parse_optional_json_body<T: for<'de> Deserialize<'de> + Default>(
    req: &mut Request,
    max_bytes: usize,
) -> Result<T, StudioResponse> {
    let bytes = read_body_limited(req, max_bytes)?;
    if bytes.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(T::default());
    }
    serde_json::from_slice(&bytes)
        .map_err(|e| StudioResponse::error(400, format!("invalid JSON body: {e}")))
}

fn method_str(method: &Method) -> &'static str {
    match method {
        Method::Get => "GET",
        Method::Post => "POST",
        Method::Put => "PUT",
        Method::Patch => "PATCH",
        Method::Delete => "DELETE",
        Method::Head => "HEAD",
        Method::Options => "OPTIONS",
        _ => "OTHER",
    }
}

fn handle_request(mut req: Request, state: Arc<SharedState>) {
    let (path, query) = {
        let raw_url = req.url();
        match raw_url.split_once('?') {
            Some((p, q)) => (p.to_string(), q.to_string()),
            None => (raw_url.to_string(), String::new()),
        }
    };
    let method = req.method().clone();

    // 1. Public health check.
    if path == "/api/v1/health" {
        if method != Method::Get && method != Method::Head {
            respond_studio(req, StudioResponse::error(405, "GET required"));
            return;
        }
        let uptime_secs = (state.started_at.elapsed().as_secs_f64() * 1000.0).round() / 1000.0;
        let local_picker = is_loopback_request(&req, state.bind);
        let self_update = state.self_updater.status_json(
            &state.operator,
            &state.live_mapping,
            &state.worlds,
            state.platform_updater.is_busy(),
        );
        respond_studio(
            req,
            StudioResponse::json(
                200,
                json!({
                    "ok": true,
                    "service": "dmrun-studio",
                    "version": env!("CARGO_PKG_VERSION"),
                    "auth_required": state.auth.auth_required(),
                    "no_auth": state.auth.is_no_auth(),
                    "local_picker": local_picker,
                    "uptime_secs": uptime_secs,
                    "self_update": self_update,
                }),
            ),
        );
        return;
    }

    // 2. Auth verification endpoint (supports Bearer header, ?token=, or JSON `{ "token": "..." }`).
    if path == "/api/v1/auth/verify" {
        if method != Method::Post && method != Method::Get {
            respond_studio(req, StudioResponse::error(405, "POST or GET required"));
            return;
        }
        let client_ip = client_ip_for_audit(&req);
        let mut principal = state.auth.authenticate_request(&req, &state.access);
        if principal.is_none() && method == Method::Post && !state.auth.is_no_auth() {
            #[derive(Default, Deserialize)]
            struct TokenBody {
                token: Option<String>,
            }
            if let Ok(parsed) = parse_optional_json_body::<TokenBody>(&mut req, 4096) {
                if let Some(tok) = parsed.token.as_deref() {
                    principal = state
                        .auth
                        .authenticate_token_value(tok, &state.access, Some(&client_ip));
                }
            }
        }
        if let Some(p) = principal {
            respond_studio(
                req,
                StudioResponse::json(
                    200,
                    json!({
                        "ok": true,
                        "authenticated": true,
                        "no_auth": state.auth.is_no_auth(),
                        "principal": p,
                    }),
                ),
            );
        } else {
            respond_studio(
                req,
                StudioResponse::json(
                    401,
                    json!({
                        "ok": false,
                        "authenticated": false,
                        "error": "unauthorized",
                    }),
                ),
            );
        }
        return;
    }

    // 3. GitHub Webhook endpoint (authenticated by per-instance HMAC-SHA256 signature!).
    if let Some(id) = path.strip_prefix("/api/v1/webhooks/github/") {
        if id.is_empty() || id.contains('/') {
            respond_studio(req, StudioResponse::error(404, "unknown webhook target"));
            return;
        }
        if method != Method::Post {
            respond_studio(req, StudioResponse::error(405, "POST required"));
            return;
        }
        let Some(rec) = state.operator.store.get(id) else {
            respond_studio(req, StudioResponse::error(404, format!("instance '{id}' not found")));
            return;
        };
        let sig_header = find_header(&req, "X-Hub-Signature-256").map(str::to_string);
        let event_name = find_header(&req, "X-GitHub-Event")
            .unwrap_or("push")
            .to_string();
        let body = match read_body_limited(&mut req, MAX_JSON_BODY) {
            Ok(b) => b,
            Err(resp) => {
                respond_studio(req, resp);
                return;
            }
        };
        if !verify_github_webhook_signature(
            &rec.config.webhook_secret,
            &body,
            sig_header.as_deref(),
        ) {
            respond_studio(req, StudioResponse::error(401, "invalid webhook signature"));
            return;
        }
        let payload: serde_json::Value = if body.is_empty() {
            json!({})
        } else {
            match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(e) => {
                    respond_studio(
                        req,
                        StudioResponse::error(400, format!("invalid webhook JSON: {e}")),
                    );
                    return;
                }
            }
        };
        match state
            .operator
            .handle_github_webhook_event(id, &event_name, &payload)
        {
            Ok(val) => respond_studio(req, StudioResponse::json(200, val)),
            Err(e) => respond_studio(req, StudioResponse::error(500, format!("{e:#}"))),
        }
        return;
    }

    // 3b. Platform self-update Webhook endpoint (authenticated by HMAC-SHA256 signature).
    if path == "/api/v1/webhooks/platform-update" {
        if method != Method::Post {
            respond_studio(req, StudioResponse::error(405, "POST required"));
            return;
        }
        if !state.platform_updater.webhook_enabled() {
            respond_studio(
                req,
                StudioResponse::error(403, "platform update webhook is disabled"),
            );
            return;
        }
        let Some(secret) = state.platform_updater.webhook_secret() else {
            respond_studio(
                req,
                StudioResponse::error(503, "platform update webhook secret not configured"),
            );
            return;
        };
        let sig_header = find_header(&req, "X-Hub-Signature-256").map(str::to_string);
        let event_name = find_header(&req, "X-GitHub-Event")
            .unwrap_or("trigger")
            .to_string();
        let body = match read_body_limited(&mut req, MAX_JSON_BODY) {
            Ok(b) => b,
            Err(resp) => {
                respond_studio(req, resp);
                return;
            }
        };
        if !verify_github_webhook_signature(&secret, &body, sig_header.as_deref()) {
            respond_studio(req, StudioResponse::error(401, "invalid webhook signature"));
            return;
        }
        let payload: serde_json::Value = if body.is_empty() {
            json!({})
        } else {
            match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(e) => {
                    respond_studio(
                        req,
                        StudioResponse::error(400, format!("invalid webhook JSON: {e}")),
                    );
                    return;
                }
            }
        };
        let client_ip = client_ip_for_audit(&req);
        match state.platform_updater.handle_webhook(&event_name, &payload) {
            Ok(val) => {
                let code = if val["queued"].as_bool() == Some(true) {
                    202
                } else {
                    200
                };
                state.access.record_audit(
                    None,
                    &client_ip,
                    method_str(&method),
                    &path,
                    None,
                    "studio.platform_update.webhook",
                    code,
                    format!(
                        "event={} action={}",
                        event_name,
                        val["action"].as_str().unwrap_or("")
                    ),
                );
                respond_studio(req, StudioResponse::json(code, val));
            }
            Err(e) => respond_studio(req, StudioResponse::error(500, format!("{e:#}"))),
        }
        return;
    }

    // 4. Non-API paths -> Static SPA hosting.
    if !path.starts_with("/api/") {
        serve_static_spa(req, &path, &state.web_dir);
        return;
    }

    // 5. All remaining `/api/*` endpoints require Studio authentication (root or scoped RBAC token).
    let client_ip = client_ip_for_audit(&req);
    let Some(principal) = state.auth.authenticate_request(&req, &state.access) else {
        respond_studio(req, StudioResponse::error(401, "unauthorized"));
        return;
    };

    // Track interactive activity (mutations, developer/atelier/fs tools) without letting
    // passive dashboard polling (GET /api/v1/studio/info, GET /api/v1/instances) prevent
    // idle self-replacement.
    let is_interactive = method != Method::Get
        && method != Method::Head
        || path.starts_with("/api/v1/atelier/")
        || path.starts_with("/api/v1/developer/")
        || path.starts_with("/api/v1/fs/");
    let _interactive_guard = is_interactive.then(|| state.self_updater.begin_interactive_request());

    // 5a. Authenticated identity & Studio metadata endpoints.
    if path == "/api/v1/auth/me" {
        if method != Method::Get {
            respond_studio(req, StudioResponse::error(405, "GET required"));
            return;
        }
        respond_studio(
            req,
            StudioResponse::json(200, json!({ "ok": true, "principal": principal })),
        );
        return;
    }
    if path == "/api/v1/studio/info" {
        if method != Method::Get {
            respond_studio(req, StudioResponse::error(405, "GET required"));
            return;
        }
        let uptime_secs = (state.started_at.elapsed().as_secs_f64() * 1000.0).round() / 1000.0;
        let local_picker = is_loopback_request(&req, state.bind) && principal.has(Permission::UseSystem);
        let visible: Vec<_> = state
            .operator
            .store
            .list()
            .into_iter()
            .filter(|i| principal.can_access_instance(&i.config.id))
            .collect();
        let running_count = visible.iter().filter(|i| i.runtime.state == "running").count();
        let ws = state.workspace_root();
        let self_update = state.self_updater.status_json(
            &state.operator,
            &state.live_mapping,
            &state.worlds,
            state.platform_updater.is_busy(),
        );
        let platform_update = state
            .platform_updater
            .status_json_for(principal.has(Permission::ManageAccess));
        respond_studio(
            req,
            StudioResponse::json(
                200,
                json!({
                    "ok": true,
                    "info": {
                        "service": "dmrun-studio",
                        "version": env!("CARGO_PKG_VERSION"),
                        "auth_required": state.auth.auth_required(),
                        "no_auth": state.auth.is_no_auth(),
                        "local_picker": local_picker,
                        "uptime_secs": uptime_secs,
                        "workspace_root": fs_picker::display_clean_path(&ws),
                        "workspace_readonly": state.workspace_readonly,
                        "instances_count": visible.len(),
                        "running_count": running_count,
                        "principal": principal,
                        "self_update": self_update,
                        "platform_update": platform_update,
                    },
                }),
            ),
        );
        return;
    }

    if path == "/api/v1/studio/restart" {
        if method != Method::Post {
            respond_studio(req, StudioResponse::error(405, "POST required"));
            return;
        }
        if let Err(resp) = require_perm(
            &principal,
            Permission::ManageAccess,
            &state,
            &client_ip,
            &method,
            &path,
            None,
        ) {
            respond_studio(req, resp);
            return;
        }
        #[derive(Default, Deserialize)]
        struct RestartBody {
            #[serde(default)]
            force: bool,
        }
        let body: RestartBody = parse_optional_json_body(&mut req, 4096).unwrap_or_default();
        match state.self_updater.request_manual_restart(
            body.force,
            &state.operator,
            &state.live_mapping,
            &state.worlds,
            state.platform_updater.is_busy(),
        ) {
            Ok(()) => {
                state.access.record_audit(
                    Some(&principal),
                    &client_ip,
                    method_str(&method),
                    &path,
                    None,
                    "studio.restart",
                    202,
                    if body.force {
                        "manual restart requested (force=true)".to_string()
                    } else {
                        "manual restart requested".to_string()
                    },
                );
                respond_studio(
                    req,
                    StudioResponse::json(
                        202,
                        json!({
                            "ok": true,
                            "restarting": true,
                            "mode": if state.self_updater.reboot_exit_code().is_some() { "supervisor_exit" } else { "exec" },
                        }),
                    ),
                );
            }
            Err(busy) => {
                state.access.record_audit(
                    Some(&principal),
                    &client_ip,
                    method_str(&method),
                    &path,
                    None,
                    "studio.restart",
                    409,
                    format!("deferred: {}", busy.join(",")),
                );
                respond_studio(
                    req,
                    StudioResponse::json(
                        409,
                        json!({
                            "ok": false,
                            "error": format!("Studio is busy ({}); pass force=true to override", busy.join(", ")),
                            "busy_reasons": busy,
                        }),
                    ),
                );
            }
        }
        return;
    }

    // 5b. Automated platform updates (Web Client + DMRun Engine + Studio UI).
    if path == "/api/v1/studio/platform-update" {
        if method != Method::Get {
            respond_studio(req, StudioResponse::error(405, "GET required"));
            return;
        }
        respond_studio(
            req,
            StudioResponse::json(
                200,
                json!({
                    "ok": true,
                    "platform_update": state
                        .platform_updater
                        .status_json_for(principal.has(Permission::ManageAccess)),
                }),
            ),
        );
        return;
    }

    if path == "/api/v1/studio/platform-update/config" {
        if method != Method::Put && method != Method::Post {
            respond_studio(req, StudioResponse::error(405, "PUT required"));
            return;
        }
        if let Err(resp) = require_perm(
            &principal,
            Permission::ManageAccess,
            &state,
            &client_ip,
            &method,
            &path,
            None,
        ) {
            respond_studio(req, resp);
            return;
        }
        let patch: PolicyOverrides = match parse_json_body(&mut req, 16 * 1024) {
            Ok(p) => p,
            Err(resp) => {
                respond_studio(req, resp);
                return;
            }
        };
        match state.platform_updater.update_policy(patch) {
            Ok(status) => {
                state.access.record_audit(
                    Some(&principal),
                    &client_ip,
                    method_str(&method),
                    &path,
                    None,
                    "studio.platform_update.config",
                    200,
                    format!(
                        "channel={} poll={}s webhook={} auto_web={} auto_engine={}",
                        status["channel"].as_str().unwrap_or(""),
                        status["poll_interval_secs"].as_u64().unwrap_or(0),
                        status["webhook_enabled"].as_bool().unwrap_or(false),
                        status["auto_apply_web_client"].as_bool().unwrap_or(false),
                        status["auto_apply_engine"].as_bool().unwrap_or(false),
                    ),
                );
                respond_studio(
                    req,
                    StudioResponse::json(200, json!({ "ok": true, "platform_update": status })),
                );
            }
            Err(err) => {
                respond_studio(req, StudioResponse::error(400, format!("{err:#}")));
            }
        }
        return;
    }

    if path == "/api/v1/studio/platform-update/rotate-webhook-secret" {
        if method != Method::Post {
            respond_studio(req, StudioResponse::error(405, "POST required"));
            return;
        }
        if let Err(resp) = require_perm(
            &principal,
            Permission::ManageAccess,
            &state,
            &client_ip,
            &method,
            &path,
            None,
        ) {
            respond_studio(req, resp);
            return;
        }
        match state.platform_updater.rotate_webhook_secret() {
            Ok(status) => {
                state.access.record_audit(
                    Some(&principal),
                    &client_ip,
                    method_str(&method),
                    &path,
                    None,
                    "studio.platform_update.rotate_webhook_secret",
                    200,
                    "rotated webhook secret".to_string(),
                );
                respond_studio(
                    req,
                    StudioResponse::json(200, json!({ "ok": true, "platform_update": status })),
                );
            }
            Err(err) => {
                respond_studio(req, StudioResponse::error(400, format!("{err:#}")));
            }
        }
        return;
    }

    if path == "/api/v1/studio/platform-update/check"
        || path == "/api/v1/studio/platform-update/apply"
    {
        if method != Method::Post {
            respond_studio(req, StudioResponse::error(405, "POST required"));
            return;
        }
        if let Err(resp) = require_perm(
            &principal,
            Permission::ManageAccess,
            &state,
            &client_ip,
            &method,
            &path,
            None,
        ) {
            respond_studio(req, resp);
            return;
        }
        #[derive(Default, Deserialize)]
        struct ActionBody {
            #[serde(default)]
            apply: bool,
            #[serde(default)]
            target: Option<String>,
            #[serde(default, rename = "async")]
            run_async: bool,
        }
        let body: ActionBody = parse_optional_json_body(&mut req, 8192).unwrap_or_default();
        let do_apply = path.ends_with("/apply") || body.apply;
        let target = match ApplyTarget::parse(body.target.as_deref().unwrap_or("all")) {
            Ok(t) => t,
            Err(err) => {
                respond_studio(req, StudioResponse::error(400, format!("{err:#}")));
                return;
            }
        };
        if body.run_async {
            match state.platform_updater.spawn_async_action(do_apply, target) {
                Ok(()) => {
                    state.access.record_audit(
                        Some(&principal),
                        &client_ip,
                        method_str(&method),
                        &path,
                        None,
                        if do_apply {
                            "studio.platform_update.apply"
                        } else {
                            "studio.platform_update.check"
                        },
                        202,
                        format!("queued async action target={target:?}"),
                    );
                    respond_studio(
                        req,
                        StudioResponse::json(
                            202,
                            json!({
                                "ok": true,
                                "queued": true,
                                "platform_update": state.platform_updater.status_json_for(true),
                            }),
                        ),
                    );
                }
                Err(msg) => {
                    respond_studio(req, StudioResponse::error(409, msg));
                }
            }
            return;
        }
        let outcome = if do_apply {
            state.platform_updater.apply_now(target)
        } else {
            state.platform_updater.check_now(false, target)
        };
        match outcome {
            Ok(res) => {
                state.access.record_audit(
                    Some(&principal),
                    &client_ip,
                    method_str(&method),
                    &path,
                    None,
                    if do_apply {
                        "studio.platform_update.apply"
                    } else {
                        "studio.platform_update.check"
                    },
                    200,
                    res.message.clone(),
                );
                respond_studio(
                    req,
                    StudioResponse::json(
                        200,
                        json!({
                            "ok": res.ok,
                            "result": res,
                            "platform_update": state.platform_updater.status_json_for(true),
                        }),
                    ),
                );
            }
            Err(err) => {
                let msg = format!("{err:#}");
                state.access.record_audit(
                    Some(&principal),
                    &client_ip,
                    method_str(&method),
                    &path,
                    None,
                    if do_apply {
                        "studio.platform_update.apply"
                    } else {
                        "studio.platform_update.check"
                    },
                    500,
                    msg.clone(),
                );
                respond_studio(
                    req,
                    StudioResponse::json(
                        500,
                        json!({
                            "ok": false,
                            "error": msg,
                            "platform_update": state.platform_updater.status_json_for(true),
                        }),
                    ),
                );
            }
        }
        return;
    }

    if path == "/api/v1/studio/platform-update/rollback" {
        if method != Method::Post {
            respond_studio(req, StudioResponse::error(405, "POST required"));
            return;
        }
        if let Err(resp) = require_perm(
            &principal,
            Permission::ManageAccess,
            &state,
            &client_ip,
            &method,
            &path,
            None,
        ) {
            respond_studio(req, resp);
            return;
        }
        #[derive(Default, Deserialize)]
        struct RollbackBody {
            #[serde(default)]
            target: String,
        }
        let body: RollbackBody = parse_optional_json_body(&mut req, 8192).unwrap_or_default();
        let target = match RollbackTarget::parse(&body.target) {
            Ok(t) => t,
            Err(err) => {
                respond_studio(req, StudioResponse::error(400, format!("{err:#}")));
                return;
            }
        };
        match state.platform_updater.rollback(target) {
            Ok(res) => {
                state.access.record_audit(
                    Some(&principal),
                    &client_ip,
                    method_str(&method),
                    &path,
                    None,
                    "studio.platform_update.rollback",
                    200,
                    res.message.clone(),
                );
                respond_studio(
                    req,
                    StudioResponse::json(
                        200,
                        json!({
                            "ok": true,
                            "result": res,
                            "platform_update": state.platform_updater.status_json_for(true),
                        }),
                    ),
                );
            }
            Err(err) => {
                let msg = format!("{err:#}");
                state.access.record_audit(
                    Some(&principal),
                    &client_ip,
                    method_str(&method),
                    &path,
                    None,
                    "studio.platform_update.rollback",
                    400,
                    msg.clone(),
                );
                respond_studio(
                    req,
                    StudioResponse::json(
                        400,
                        json!({
                            "ok": false,
                            "error": msg,
                            "platform_update": state.platform_updater.status_json_for(true),
                        }),
                    ),
                );
            }
        }
        return;
    }

    // A transient Studio playtest never passes through the operator supervisor.
    if path == "/api/v1/atelier/world" && state.atelier_handler.is_none() {
        if let Err(resp) = require_perm(&principal, Permission::UseAtelier, &state, &client_ip, &method, &path, None) {
            respond_studio(req, resp);
            return;
        }
        let resp = if method != Method::Post {
            StudioResponse::error(405, "POST required")
        } else {
            match read_body_limited(&mut req, crate::preview::MAX_BODY) {
                Ok(body) => {
                    let ws = state.workspace_root();
                    let bin = state
                        .dmrun_bin
                        .clone()
                        .or_else(|| detect_dmrun_bin(None, &ws));
                    state.worlds.request(bin.as_deref(), &body)
                }
                Err(resp) => resp,
            }
        };
        respond_studio(req, resp);
        return;
    }

    // Live Mapping Mode session supervisor & authenticated admin proxy.
    if path == "/api/v1/atelier/live" || path.starts_with("/api/v1/atelier/live/") {
        if let Err(resp) = require_perm(&principal, Permission::UseAtelier, &state, &client_ip, &method, &path, None) {
            respond_studio(req, resp);
            return;
        }
        let max_body = if path == "/api/v1/atelier/live/patch" {
            crate::live_mapping::MAX_PATCH_BODY
        } else {
            MAX_JSON_BODY
        };
        let body = if matches!(method, Method::Get | Method::Head) {
            Vec::new()
        } else {
            match read_body_limited(&mut req, max_body) {
                Ok(b) => b,
                Err(resp) => {
                    respond_studio(req, resp);
                    return;
                }
            }
        };
        let ws = state.workspace_root();
        let studio_targets = state.operator.live_mapping_targets(&principal);
        let pre_target = state.live_mapping.active_audit_target();
        let resp = state.live_mapping.dispatch_http_with_targets(
            method_str(&method),
            &path,
            &query,
            &body,
            &ws,
            state.dmrun_bin.as_deref(),
            &studio_targets,
        );
        if !matches!(method, Method::Get | Method::Head) {
            let sub = path
                .trim_end_matches('/')
                .strip_prefix("/api/v1/atelier/live/")
                .unwrap_or("live");
            let action = format!("atelier.live.{}", sub.replace('/', "."));
            let parsed_body = serde_json::from_slice::<serde_json::Value>(&body).ok();
            let req_target = parsed_body
                .as_ref()
                .and_then(|v| {
                    v.get("instance_id")
                        .or_else(|| v.get("target_url"))
                        .and_then(serde_json::Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned)
                });
            let post_target = state.live_mapping.active_audit_target();
            let audit_target = post_target.or(pre_target).or(req_target);
            let detail = match sub {
                "step" => {
                    let ticks = parsed_body
                        .as_ref()
                        .and_then(|v| v.get("ticks").and_then(serde_json::Value::as_u64))
                        .unwrap_or(1);
                    format!("ticks={ticks}")
                }
                "snapshot/save" | "snapshot/restore" => {
                    let name = parsed_body
                        .as_ref()
                        .and_then(|v| v.get("name").and_then(serde_json::Value::as_str))
                        .unwrap_or("-");
                    format!("snapshot={name}")
                }
                "patch" => {
                    let tiles = parsed_body
                        .as_ref()
                        .and_then(|v| v.get("tiles").and_then(serde_json::Value::as_array).map(Vec::len))
                        .unwrap_or(0);
                    format!("tiles={tiles}")
                }
                "start" => {
                    let mode = parsed_body
                        .as_ref()
                        .and_then(|v| v.get("mode").and_then(serde_json::Value::as_str))
                        .unwrap_or("auto");
                    format!("mode={mode}")
                }
                _ => String::new(),
            };
            state.access.record_audit(
                Some(&principal),
                &client_ip,
                method_str(&method),
                &path,
                audit_target.as_deref(),
                &action,
                resp.status,
                detail,
            );
        }
        respond_studio(req, resp);
        return;
    }

    // 6. Atelier routes (`/api/v1/atelier` and `/api/v1/atelier/*`):
    //    Uses custom `config.atelier_handler` if injected, otherwise built-in `dmrun-atelier`.
    if path == "/api/v1/atelier" || path.starts_with("/api/v1/atelier/") {
        if let Err(resp) = require_perm(&principal, Permission::UseAtelier, &state, &client_ip, &method, &path, None) {
            respond_studio(req, resp);
            return;
        }
        let body = match read_body_limited(&mut req, MAX_ATELIER_BODY) {
            Ok(b) => b,
            Err(resp) => {
                respond_studio(req, resp);
                return;
            }
        };
        if state.workspace_readonly && is_atelier_workspace_write(&method, &path, &body) {
            respond_studio(
                req,
                StudioResponse::json(
                    403,
                    json!({
                        "ok": false,
                        "code": "workspace_readonly",
                        "error": "workspace is read-only; export files or push edits to live VM memory instead of writing to server disk",
                    }),
                ),
            );
            return;
        }
        let ws = state.workspace_root();
        let mut resp = if let Some(ref handler) = state.atelier_handler {
            handler(
                method_str(&method),
                &path,
                &query,
                &body,
                &ws,
            )
            .unwrap_or_else(|| StudioResponse::error(404, "atelier endpoint not found"))
        } else {
            dmrun_atelier::dispatch_http(
                method_str(&method),
                &path,
                &query,
                &body,
                &ws,
            )
            .map(|r| StudioResponse {
                status: r.status,
                content_type: r.content_type.to_string(),
                body: r.body,
                extra_headers: Vec::new(),
            })
            .unwrap_or_else(|| StudioResponse::error(404, "atelier endpoint not found"))
        };

        // Optional live in-game hot-push when saving a `.dmi` sprite sheet (`live_push_target`).
        if method == Method::Post && path == "/api/v1/atelier/dmi/save" && resp.status == 200 {
            if let Ok(req_json) = serde_json::from_slice::<serde_json::Value>(&body) {
                let target = req_json
                    .get("live_push_target")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let rel_path = req_json
                    .get("path")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if let (Some(target), Some(rel_path)) = (target, rel_path) {
                    let can_push = principal.has(Permission::ManageHotReload)
                        && (target.contains("://") && principal.is_owner()
                            || !target.contains("://") && principal.can_access_instance(target));
                    if can_push {
                        let reload_json = json!({ "paths": [rel_path] });
                        let (t_url, t_id) = if target.contains("://") {
                            (Some(target), None)
                        } else {
                            (None, Some(target))
                        };
                        let pushed = developer::proxy_admin_request(
                            &state.operator.store,
                            t_url,
                            t_id,
                            "POST",
                            "/admin/reload",
                            Some(&reload_json),
                            None,
                        );
                        let push_result = json!({
                            "ok": (200..300).contains(&pushed.status),
                            "status": pushed.status,
                            "target": target,
                            "response": serde_json::from_slice::<serde_json::Value>(&pushed.body)
                                .unwrap_or_else(|_| json!(String::from_utf8_lossy(&pushed.body).to_string())),
                        });
                        if let Ok(mut out_json) = serde_json::from_slice::<serde_json::Value>(&resp.body) {
                            if let Some(obj) = out_json.as_object_mut() {
                                obj.insert("live_push".to_string(), push_result);
                                if let Ok(bytes) = serde_json::to_vec(&out_json) {
                                    resp.body = bytes;
                                }
                            }
                        }
                    }
                }
            }
        }

        respond_studio(req, resp);
        return;
    }

    // 7. SSE live log stream (takes ownership of `req` for raw HTTP streaming).
    if method == Method::Get {
        if let Some(rest) = path.strip_prefix("/api/v1/instances/") {
            if let Some(id) = rest.strip_suffix("/logs/stream") {
                if !id.is_empty() && !id.contains('/') {
                    if !principal.has(Permission::ViewFleet) || !principal.can_access_instance(id) {
                        respond_studio(
                            req,
                            StudioResponse::error(403, "forbidden: instance access denied"),
                        );
                        return;
                    }
                    if state.operator.store.get(id).is_none() {
                        respond_studio(
                            req,
                            StudioResponse::error(404, format!("instance '{id}' not found")),
                        );
                        return;
                    }
                    let tail = query_param(&query, "tail")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(100);
                    let since = query_param(&query, "since")
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(0);
                    serve_sse_logs(req, id, tail, since, &state);
                    return;
                }
            }
        }
    }

    // 8. Dispatch Operator, Access, System & Developer JSON APIs.
    let resp = dispatch_api(&mut req, &method, &path, &query, &state, &principal, &client_ip);
    if !matches!(method, Method::Get | Method::Head | Method::Options) && resp.status != 403 {
        let inst_id = path
            .strip_prefix("/api/v1/instances/")
            .and_then(|rest| rest.split('/').next())
            .filter(|s| !s.is_empty());
        let action = infer_audit_action(&method, &path);
        let detail = if resp.status >= 400 {
            serde_json::from_slice::<serde_json::Value>(&resp.body)
                .ok()
                .and_then(|v| v["error"].as_str().map(str::to_owned))
                .unwrap_or_default()
        } else if path.contains("/configs/") || path.ends_with("/config") {
            serde_json::from_slice::<serde_json::Value>(&resp.body)
                .ok()
                .and_then(|v| v["path"].as_str().map(str::to_owned))
                .or_else(|| query_param(&query, "path"))
                .unwrap_or_default()
        } else {
            String::new()
        };
        state.access.record_audit(
            Some(&principal),
            &client_ip,
            method_str(&method),
            &path,
            inst_id,
            &action,
            resp.status,
            detail,
        );
    }
    respond_studio(req, resp);
}

fn require_perm(
    principal: &Principal,
    perm: Permission,
    state: &SharedState,
    client_ip: &str,
    method: &Method,
    path: &str,
    instance_id: Option<&str>,
) -> Result<(), StudioResponse> {
    if principal.has(perm) {
        return Ok(());
    }
    let detail = format!(
        "denied: requires {} (role: {})",
        perm.as_str(),
        principal.role.as_str()
    );
    state.access.record_audit(
        Some(principal),
        client_ip,
        method_str(method),
        path,
        instance_id,
        "auth.forbidden",
        403,
        &detail,
    );
    Err(StudioResponse::error(403, format!("forbidden: {detail}")))
}

fn infer_audit_action(method: &Method, path: &str) -> String {
    if let Some(rest) = path.strip_prefix("/api/v1/access/") {
        let seg = rest.split('/').next().unwrap_or("access");
        return format!("access.{}.{}", seg, method_str(method).to_ascii_lowercase());
    }
    if let Some(rest) = path.strip_prefix("/api/v1/instances/") {
        let parts: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        if parts.len() <= 1 {
            return format!("instance.{}", method_str(method).to_ascii_lowercase());
        }
        let sub = parts[1..].iter().take(2).copied().collect::<Vec<_>>().join(".");
        return format!("instance.{sub}");
    }
    if path == "/api/v1/instances" {
        return format!("instance.{}", method_str(method).to_ascii_lowercase());
    }
    if let Some(rest) = path.strip_prefix("/api/v1/dev/") {
        return format!("dev.{}", rest.replace('/', "."));
    }
    format!(
        "api.{}.{}",
        method_str(method).to_ascii_lowercase(),
        path.trim_start_matches("/api/v1/").replace('/', ".")
    )
}

fn dispatch_access_api(
    req: &mut Request,
    method: &Method,
    path: &str,
    query: &str,
    state: &SharedState,
    principal: &Principal,
    client_ip: &str,
) -> StudioResponse {
    if path == "/api/v1/access/audit" {
        if *method != Method::Get {
            return StudioResponse::error(405, "GET required");
        }
        if let Err(resp) = require_perm(principal, Permission::ViewAudit, state, client_ip, method, path, None) {
            return resp;
        }
        let limit = query_param(query, "limit")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(150);
        let filter = AuditFilter {
            limit,
            actor: query_param(query, "actor").filter(|s| !s.trim().is_empty()),
            role: query_param(query, "role").filter(|s| !s.trim().is_empty()),
            instance_id: query_param(query, "instance").filter(|s| !s.trim().is_empty()),
            action: query_param(query, "action").filter(|s| !s.trim().is_empty()),
        };
        let entries = state.access.query_audit(&filter, principal);
        return StudioResponse::json(200, json!({ "ok": true, "entries": entries }));
    }

    if let Err(resp) = require_perm(principal, Permission::ManageAccess, state, client_ip, method, path, None) {
        return resp;
    }

    if path == "/api/v1/access/tokens" {
        return match method {
            Method::Get => {
                let roles: Vec<_> = Role::ALL
                    .iter()
                    .map(|r| json!({ "role": r.as_str(), "permissions": r.permissions() }))
                    .collect();
                StudioResponse::json(
                    200,
                    json!({
                        "ok": true,
                        "tokens": state.access.list_tokens(),
                        "roles": roles,
                    }),
                )
            }
            Method::Post => {
                let body: CreateTokenRequest = match parse_json_body(req, 65536) {
                    Ok(v) => v,
                    Err(r) => return r,
                };
                match state.access.create_token(body, &principal.token_id) {
                    Ok((token, record)) => StudioResponse::json(
                        201,
                        json!({
                            "ok": true,
                            "token": token,
                            "record": record,
                        }),
                    ),
                    Err(e) => StudioResponse::error(400, format!("{e:#}")),
                }
            }
            _ => StudioResponse::error(405, "GET or POST required"),
        };
    }

    if let Some(rest) = path.strip_prefix("/api/v1/access/tokens/") {
        let parts: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        if parts.is_empty() {
            return StudioResponse::error(404, "not found");
        }
        let tok_id = parts[0];
        let sub = &parts[1..];
        return match (method, sub) {
            (Method::Patch | Method::Put, []) => {
                let body: UpdateTokenRequest = match parse_json_body(req, 65536) {
                    Ok(v) => v,
                    Err(r) => return r,
                };
                match state.access.update_token(tok_id, body) {
                    Ok(record) => StudioResponse::json(200, json!({ "ok": true, "record": record })),
                    Err(e) => StudioResponse::error(400, format!("{e:#}")),
                }
            }
            (Method::Post, ["revoke"]) => match state.access.revoke_token(tok_id) {
                Ok(record) => StudioResponse::json(200, json!({ "ok": true, "record": record })),
                Err(e) => StudioResponse::error(404, format!("{e:#}")),
            },
            (Method::Post, ["rotate"]) => match state.access.rotate_token(tok_id) {
                Ok((token, record)) => StudioResponse::json(
                    200,
                    json!({ "ok": true, "token": token, "record": record }),
                ),
                Err(e) => StudioResponse::error(404, format!("{e:#}")),
            },
            (Method::Delete, []) => match state.access.delete_token(tok_id) {
                Ok(true) => StudioResponse::json(200, json!({ "ok": true, "deleted": tok_id })),
                Ok(false) => StudioResponse::error(404, format!("token '{tok_id}' not found")),
                Err(e) => StudioResponse::error(500, format!("{e:#}")),
            },
            _ => StudioResponse::error(404, "unknown access token operation"),
        };
    }

    StudioResponse::error(404, format!("unknown access endpoint: {path}"))
}

fn dispatch_api(
    req: &mut Request,
    method: &Method,
    path: &str,
    query: &str,
    state: &SharedState,
    principal: &Principal,
    client_ip: &str,
) -> StudioResponse {
    // --- RBAC Access & Audit routes ---
    if path.starts_with("/api/v1/access/") {
        return dispatch_access_api(req, method, path, query, state, principal, client_ip);
    }

    // --- Local Loopback System routes (native OS picker & dynamic workspace switching) ---
    if path.starts_with("/api/v1/system/") {
        if let Err(resp) = require_perm(principal, Permission::UseSystem, state, client_ip, method, path, None) {
            return resp;
        }
        return dispatch_system_api(req, method, path, state);
    }

    // --- Developer Studio routes ---
    if path.starts_with("/api/v1/dev/") {
        if let Err(resp) = require_perm(principal, Permission::UseDeveloper, state, client_ip, method, path, None) {
            return resp;
        }
        return dispatch_dev_api(req, method, path, query, state, principal, client_ip);
    }

    // --- Operator Instance Collection ---
    if path == "/api/v1/instances" {
        return match method {
            Method::Get => {
                if let Err(resp) = require_perm(principal, Permission::ViewFleet, state, client_ip, method, path, None) {
                    return resp;
                }
                let instances: Vec<_> = state
                    .operator
                    .store
                    .list()
                    .into_iter()
                    .filter(|v| principal.can_access_instance(&v.config.id))
                    .map(|v| v.redact_for_principal(principal))
                    .collect();
                StudioResponse::json(
                    200,
                    json!({
                        "ok": true,
                        "instances": instances,
                    }),
                )
            }
            Method::Post => {
                if let Err(resp) = require_perm(principal, Permission::ManageInstances, state, client_ip, method, path, None) {
                    return resp;
                }
                let body: CreateInstanceRequest = match parse_json_body(req, MAX_JSON_BODY) {
                    Ok(v) => v,
                    Err(r) => return r,
                };
                match state.operator.store.create(body) {
                    Ok(view) => StudioResponse::json(
                        201,
                        json!({
                            "ok": true,
                            "instance": view,
                        }),
                    ),
                    Err(e) => StudioResponse::error(400, format!("{e:#}")),
                }
            }
            _ => StudioResponse::error(405, "method not allowed"),
        };
    }

    // --- Operator Per-Instance routes ---
    if let Some(rest) = path.strip_prefix("/api/v1/instances/") {
        let parts: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        if parts.is_empty() {
            return StudioResponse::error(404, "not found");
        }
        let id = parts[0];
        let sub = &parts[1..];
        if !principal.can_access_instance(id) {
            state.access.record_audit(
                Some(principal),
                client_ip,
                method_str(method),
                path,
                Some(id),
                "auth.forbidden_scope",
                403,
                "instance outside token scope",
            );
            return StudioResponse::error(403, format!("forbidden: token does not have access to instance '{id}'"));
        }
        return dispatch_instance_api(req, method, id, sub, query, state, principal, client_ip);
    }

    StudioResponse::error(404, format!("unknown API endpoint: {path}"))
}

fn dispatch_instance_api(
    req: &mut Request,
    method: &Method,
    id: &str,
    sub: &[&str],
    query: &str,
    state: &SharedState,
    principal: &Principal,
    client_ip: &str,
) -> StudioResponse {
    let Some(existing_rec) = state.operator.store.get(id) else {
        return StudioResponse::error(404, format!("instance '{id}' not found"));
    };

    let full_path = if sub.is_empty() {
        format!("/api/v1/instances/{id}")
    } else {
        format!("/api/v1/instances/{id}/{}", sub.join("/"))
    };
    let need = |perm: Permission| {
        require_perm(principal, perm, state, client_ip, method, &full_path, Some(id))
    };

    // Route-level RBAC permission check before acquiring locks or reading bodies.
    let required_perm = match (method, sub) {
        (Method::Get, []) | (Method::Get, ["git"]) | (Method::Get, ["test-merges"]) | (Method::Get, ["logs"]) | (Method::Get, ["hot-reload", "status" | "config"]) | (Method::Get, ["standby", "status"]) => Some(Permission::ViewFleet),
        (Method::Put | Method::Patch, []) => Some(Permission::ManageGit),
        (Method::Delete, []) => Some(Permission::ManageInstances),
        (Method::Post, ["start" | "stop" | "restart" | "prewarm" | "build" | "cancel-deploy" | "arm-upgrade" | "deploy" | "deploy-round-end" | "reboot" | "prewarm-next-round"])
        | (Method::Post, ["standby", "arm" | "cancel" | "swap"])
        | (Method::Post, ["snapshot", "save" | "restore"]) => Some(Permission::OperateInstance),
        (Method::Post, ["git", "sync" | "rollback"] | ["sync"] | ["rollback"]) => Some(Permission::ManageGit),
        (Method::Post | Method::Put | Method::Patch | Method::Delete, ["test-merges", ..]) => {
            if existing_rec.config.build_command.is_empty() {
                Some(Permission::ManageGit)
            } else {
                Some(Permission::ManageInstances)
            }
        }
        (Method::Get, ["configs"]) | (Method::Get, ["configs", "backups"]) | (Method::Get, ["configs", "backups", "read"]) | (Method::Get, ["configs", "file" | "download"] | ["config"]) => Some(Permission::ReadConfigs),
        (Method::Delete, ["configs", "file"]) => {
            if query_param(query, "path")
                .as_deref()
                .is_some_and(config_files::is_dbconfig_path)
            {
                Some(Permission::ManageAccess)
            } else {
                Some(Permission::EditConfigs)
            }
        }
        (Method::Put | Method::Post, ["configs", "file"] | ["config"])
        | (Method::Delete, ["configs", "folder"])
        | (Method::Post, ["configs", "folder"])
        | (Method::Put, ["configs", "upload"])
        | (Method::Post, ["configs", "backups", "restore"]) => Some(Permission::EditConfigs),
        (Method::Get, ["replay", ..]) | (Method::Get, ["replays"]) => Some(Permission::ViewReplays),
        (Method::Post, ["replay", "start" | "stop" | "bookmark"]) => Some(Permission::OperateReplays),
        (Method::Post, ["replay", "config" | "recover" | "delete"]) | (Method::Delete, ["replay", "archives", _]) => Some(Permission::ManageReplays),
        (Method::Post, ["hot-reload", "config" | "trigger" | "reload" | "reload-client"]) => Some(Permission::ManageHotReload),
        (Method::Get, ["incidents"] | ["incidents", _]) => Some(Permission::ViewIncidents),
        (Method::Post, ["incidents", "capture"]) => Some(Permission::CaptureIncidents),
        (Method::Get, ["players"]) => Some(Permission::ViewPlayers),
        (Method::Get, ["vv", "tile" | "obj"]) => Some(Permission::InspectVv),
        (Method::Post, ["vv", "set"]) => Some(Permission::EditVv),
        (Method::Get, ["profile", "status"]) | (Method::Post, ["profile", "start" | "stop"]) => Some(Permission::UseProfiler),
        _ => None,
    };
    if let Some(perm) = required_perm {
        if let Err(resp) = need(perm) {
            return resp;
        }
    }

    // A slow upload must not hold the deployment lock.
    let mut upload = if matches!((method, sub), (Method::Put, ["configs", "upload"])) {
        match read_body_limited(req, MAX_CONFIG_UPLOAD) {
            Ok(bytes) => Some(bytes),
            Err(resp) => return resp,
        }
    } else { None };

    // Config and test-merge mutations must not race a drain, source switch
    // or held boot. A changed launch definition needs a new preflight.
    let edits_plan = matches!((method, sub),
        (Method::Put | Method::Patch, [])
        | (Method::Put | Method::Post, ["configs", "file"] | ["config"])
        | (Method::Delete, ["configs", "file" | "folder"])
        | (Method::Post, ["configs", "folder"])
        | (Method::Put, ["configs", "upload"])
        | (Method::Post, ["configs", "backups", "restore"])
        | (Method::Post | Method::Put | Method::Patch | Method::Delete, ["test-merges", ..]));
    let lock = state.operator.supervisor.deployment_lock(id);
    let _guard = if edits_plan {
        let Ok(guard) = lock.try_lock() else {
            return StudioResponse::error(409, "deployment in progress");
        };
        if !sub.is_empty() {
            if let Err(error) = state.operator.supervisor.cancel_pending(id) {
                return StudioResponse::error(409, format!("{error:#}"));
            }
        }
        Some(guard)
    } else { None };

    match (method, sub) {
        // --- Live Players, Reboot, World Snapshots, Profiler & View Variables ---
        (Method::Get, ["players"]) => {
            state.operator.proxy_round(id, "GET", "/admin/map/clients", None)
        }
        (Method::Post, ["reboot"]) => {
            state.operator.proxy_round(id, "POST", "/admin/reboot", None)
        }
        (Method::Post, ["snapshot", action @ ("save" | "restore")]) => {
            let body: Option<serde_json::Value> = match parse_optional_json_body(req, 16 * 1024) {
                Ok(v) => v,
                Err(r) => return r,
            };
            state.operator.proxy_round(
                id,
                "POST",
                &format!("/admin/map/snapshot/{action}"),
                body.as_ref(),
            )
        }
        (Method::Get, ["profile", "status"]) => {
            state.operator.proxy_round(id, "GET", "/admin/profile/status", None)
        }
        (Method::Post, ["profile", "start"]) => {
            let body: Option<serde_json::Value> = match parse_optional_json_body(req, 16 * 1024) {
                Ok(v) => v,
                Err(r) => return r,
            };
            state.operator.proxy_round(id, "POST", "/admin/profile/start", body.as_ref())
        }
        (Method::Post, ["profile", "stop"]) => {
            #[derive(Default, Deserialize)]
            struct StopFmt {
                format: Option<String>,
            }
            let body: StopFmt = match parse_optional_json_body(req, 8192) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let format = body
                .format
                .or_else(|| query_param(query, "format"))
                .unwrap_or_else(|| "json".to_string());
            if !matches!(format.as_str(), "json" | "folded" | "chrome") {
                return StudioResponse::error(400, "unsupported format; use json, folded, or chrome");
            }
            state.operator.proxy_round(
                id,
                "POST",
                &format!("/admin/profile/stop?format={format}"),
                None,
            )
        }
        (Method::Get, ["vv", "tile"]) => {
            let Some(x) = query_param(query, "x").and_then(|v| v.parse::<i32>().ok()) else {
                return StudioResponse::error(400, "valid x query param required");
            };
            let Some(y) = query_param(query, "y").and_then(|v| v.parse::<i32>().ok()) else {
                return StudioResponse::error(400, "valid y query param required");
            };
            let z = query_param(query, "z")
                .and_then(|v| v.parse::<i32>().ok())
                .unwrap_or(1);
            state.operator.proxy_round(
                id,
                "GET",
                &format!("/admin/vv/tile?x={x}&y={y}&z={z}"),
                None,
            )
        }
        (Method::Get, ["vv", "obj"]) => {
            let Some(oid) = query_param(query, "id").and_then(|v| v.parse::<u32>().ok()) else {
                return StudioResponse::error(400, "valid id query param required");
            };
            state.operator.proxy_round(id, "GET", &format!("/admin/vv/obj?id={oid}"), None)
        }
        (Method::Post, ["vv", "set"]) => {
            let body: serde_json::Value = match parse_json_body(req, 262_144) {
                Ok(v) => v,
                Err(r) => return r,
            };
            state.operator.proxy_round(id, "POST", "/admin/vv/set", Some(&body))
        }
        (Method::Get, ["replay", "status"]) => {
            state.operator.proxy_round(id, "GET", "/admin/replay/status", None)
        }
        (Method::Get, ["replay", "config"]) => {
            state.operator.proxy_round(id, "GET", "/admin/replay/config", None)
        }
        (Method::Get, ["replay", "archives"]) => {
            state.operator.proxy_round(id, "GET", "/admin/replay/archives", None)
        }
        (Method::Get, ["replay", "archives", rid, action @ ("file" | "index")]) => {
            if rid.is_empty()
                || rid.len() > 160
                || !rid.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
                || rid.contains("..")
            {
                return StudioResponse::error(400, "invalid archive ID");
            }
            state.operator.proxy_round(
                id,
                "GET",
                &format!("/admin/replay/archives/{rid}/{action}"),
                None,
            )
        }
        (Method::Delete, ["replay", "archives", rid]) => {
            if rid.is_empty()
                || rid.len() > 160
                || !rid.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
                || rid.contains("..")
            {
                return StudioResponse::error(400, "invalid archive ID");
            }
            let body = json!({"id": rid});
            state.operator.proxy_round(id, "POST", "/admin/replay/delete", Some(&body))
        }
        (Method::Get, ["replays"]) => {
            state.operator.proxy_round(id, "GET", "/api/replays", None)
        }
        (Method::Get, ["hot-reload", "status"] | ["hot-reload", "config"]) => {
            state.operator.proxy_round(id, "GET", "/admin/hot-reload/status", None)
        }
        (Method::Post, ["hot-reload", "config"]) => {
            let body: Option<serde_json::Value> = match parse_optional_json_body(req, 16 * 1024) {
                Ok(v) => v,
                Err(r) => return r,
            };
            state.operator.proxy_round(id, "POST", "/admin/hot-reload/config", body.as_ref())
        }
        (Method::Post, ["hot-reload", "trigger"] | ["hot-reload", "reload"]) => {
            let body: Option<serde_json::Value> = match parse_optional_json_body(req, 16 * 1024) {
                Ok(v) => v,
                Err(r) => return r,
            };
            state.operator.proxy_round(id, "POST", "/admin/reload", body.as_ref())
        }
        (Method::Post, ["hot-reload", "reload-client"]) => {
            state.operator.proxy_round(id, "POST", "/admin/reload-client", None)
        }
        (Method::Get, ["incidents"]) => {
            state.operator.proxy_round(id, "GET", "/admin/incidents", None)
        }
        (Method::Get, ["incidents", incident]) if *incident != "capture" => {
            // Only a single opaque ID can be appended to the authenticated admin URL.
            if incident.len() > 128
                || !incident.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            {
                return StudioResponse::error(400, "invalid incident ID");
            }
            state.operator.proxy_round(id, "GET", &format!("/admin/incidents/{incident}"), None)
        }
        (Method::Get, ["standby", "status"]) => {
            state.operator.proxy_round(id, "GET", "/admin/standby/status", None)
        }
        (Method::Post, ["replay", "start" | "stop" | "bookmark" | "recover" | "config" | "delete"]
            | ["incidents", "capture"] | ["prewarm-next-round"]
            | ["standby", "arm" | "cancel" | "swap"]) => {
            let endpoint = match sub {
                ["replay", "start"] => "/admin/replay/start",
                ["replay", "stop"] => "/admin/replay/stop",
                ["replay", "bookmark"] => "/admin/replay/bookmark",
                ["replay", "recover"] => "/admin/replay/recover",
                ["replay", "config"] => "/admin/replay/config",
                ["replay", "delete"] => "/admin/replay/delete",
                ["incidents", "capture"] => "/admin/incidents/capture",
                ["standby", "arm"] => "/admin/standby/arm",
                ["standby", "cancel"] => "/admin/standby/cancel",
                ["standby", "swap"] => "/admin/standby/swap",
                _ => "/admin/prewarm-next-round",
            };
            let body: Option<serde_json::Value> = match parse_optional_json_body(req, 16 * 1024) {
                Ok(v) => v,
                Err(r) => return r,
            };
            state.operator.proxy_round(id, "POST", endpoint, body.as_ref())
        }
        (_, ["replay", "status" | "start" | "stop" | "bookmark" | "recover" | "config" | "delete" | "archives"]
            | ["replay", "archives", ..]
            | ["hot-reload", ..]
            | ["standby", "status" | "arm" | "cancel" | "swap"]
            | ["incidents"] | ["incidents", _] | ["prewarm-next-round"] | ["replays"]) => {
            StudioResponse::error(405, "method not allowed")
        }
        // CRUD
        (Method::Get, []) => match state.operator.get_view(id) {
            Some(view) => StudioResponse::json(
                200,
                json!({ "ok": true, "instance": view.redact_for_principal(principal) }),
            ),
            None => StudioResponse::error(404, format!("instance '{id}' not found")),
        },
        (Method::Put | Method::Patch, []) => {
            let body: serde_json::Value = match parse_json_body(req, MAX_JSON_BODY) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let port_only = body.as_object().is_some_and(|v| v.len() == 1 && v.contains_key("http_port"));
            let patch: UpdateInstanceRequest = match serde_json::from_value(body) {
                Ok(v) => v,
                Err(error) => return StudioResponse::error(400, format!("invalid configuration: {error}")),
            };
            let Some(current_rec) = state.operator.store.get(id) else {
                return StudioResponse::error(404, format!("instance '{id}' not found"));
            };
            let has_build_command = !current_rec.config.build_command.is_empty()
                || patch.build_command.as_ref().is_some_and(|c| !c.is_empty());
            let touches_sensitive = patch.admin_token.is_some()
                || patch.webhook_secret.is_some()
                || patch.byond_hub.is_some()
                || patch.byond_hub_visibility.is_some()
                || patch.byond_hub_password.is_some()
                || patch.clear_byond_hub_password.is_some()
                || patch.byond_hub_address.is_some()
                || patch.ss14_port.is_some()
                || patch.ss14_client_pack.is_some()
                || patch.ss14_auth.is_some()
                || patch.ss14_public_address.is_some()
                || patch.ss14_hub_urls.is_some()
                || patch.ss14_tags.is_some()
                || patch.ss14_desc.is_some()
                || patch.extra_env.is_some()
                || patch.extra_args.is_some()
                || patch.build_command.is_some()
                || patch.build_triggers.is_some()
                || patch.repo_url.is_some()
                || (patch.branch.is_some() && has_build_command)
                || patch.external_storage.is_some()
                || patch.runtime_generated.is_some()
                || patch.worktree_dir.is_some()
                || patch.external_managed.is_some()
                || patch.systemd_unit.is_some();
            if touches_sensitive {
                if let Err(resp) = need(Permission::ManageInstances) {
                    return resp;
                }
            }
            if state.operator.supervisor.is_running(id)
                && (patch.worktree_dir.is_some() || patch.dme_path.is_some()
                    || patch.http_port.is_some() || patch.bind_addr.is_some())
            {
                let current = current_rec.config.clone();
                if patch.worktree_dir.as_ref().is_some_and(|d| d != &current.worktree_dir)
                    || patch.dme_path.as_ref().is_some_and(|p| *p != current.dme_path)
                    || patch.http_port.is_some_and(|p| p != current.http_port)
                    || patch.bind_addr.as_ref().is_some_and(|a| *a != current.bind_addr)
                {
                    return StudioResponse::error(409, "stop before changing the live project or listener");
                }
            }
            if let Err(error) = state.operator.supervisor.cancel_pending(id) {
                if !port_only || !patch.http_port.is_some_and(|port|
                    state.operator.supervisor.repairable_listener(id, port))
                {
                    return StudioResponse::error(409, format!("{error:#}"));
                }
            }
            let before_cfg = current_rec.config.clone();
            match state.operator.store.update(id, patch) {
                Ok(view) => {
                    let after_rec = state.operator.store.get(id);
                    let (branding_sync, restart_required) = if let Some(ref rec) = after_rec {
                        let is_running = state.operator.supervisor.is_running(id)
                            || (rec.config.external_managed
                                && matches!(rec.runtime.state.as_str(), "running" | "starting"));
                        let branding_did_change =
                            crate::operator::branding_changed(&before_cfg, &rec.config);
                        let restart_only =
                            crate::operator::restart_only_changed(&before_cfg, &rec.config);
                        let sync_status = if is_running && branding_did_change {
                            state.operator.sync_live_branding(id, Some(&before_cfg), &rec.config)
                        } else {
                            crate::operator::BrandingSyncStatus::default()
                        };
                        let restart_req = is_running
                            && (restart_only || (sync_status.attempted && !sync_status.applied));
                        (sync_status, restart_req)
                    } else {
                        (crate::operator::BrandingSyncStatus::default(), false)
                    };
                    StudioResponse::json(
                        200,
                        json!({
                            "ok": true,
                            "instance": view.redact_for_principal(principal),
                            "branding_sync": branding_sync,
                            "restart_required": restart_required,
                        }),
                    )
                }
                Err(e) => StudioResponse::error(400, format!("{e:#}")),
            }
        }
        (Method::Delete, []) => match state.operator.delete_instance(id) {
            Ok(true) => StudioResponse::json(200, json!({ "ok": true, "deleted": id })),
            Ok(false) => StudioResponse::error(404, format!("instance '{id}' not found")),
            Err(e) => StudioResponse::error(500, format!("{e:#}")),
        },

        // Process lifecycle
        (Method::Post, ["start"]) => match state.operator.supervisor.start(id) {
            Ok(pid) => StudioResponse::json(
                200,
                json!({
                    "ok": true,
                    "pid": pid,
                    "instance": state.operator.get_view(id).map(|v| v.redact_for_principal(principal)),
                }),
            ),
            Err(e) => StudioResponse::error(400, format!("{e:#}")),
        },
        (Method::Post, ["stop"]) => match state.operator.supervisor.stop(id) {
            Ok(was_running) => StudioResponse::json(
                200,
                json!({
                    "ok": true,
                    "was_running": was_running,
                    "instance": state.operator.get_view(id).map(|v| v.redact_for_principal(principal)),
                }),
            ),
            Err(e) => StudioResponse::error(500, format!("{e:#}")),
        },
        (Method::Post, ["restart"]) => match state.operator.supervisor.restart(id) {
            Ok(pid) => StudioResponse::json(
                200,
                json!({
                    "ok": true,
                    "pid": pid,
                    "instance": state.operator.get_view(id).map(|v| v.redact_for_principal(principal)),
                }),
            ),
            Err(e) => StudioResponse::error(400, format!("{e:#}")),
        },
        (Method::Post, ["prewarm"]) => match state.operator.supervisor.prewarm(id) {
            Ok(res) => StudioResponse::json(200, serde_json::to_value(res).unwrap_or(json!({}))),
            Err(e) => StudioResponse::error(400, format!("{e:#}")),
        },
        (Method::Post, ["build"]) => {
            #[derive(Default, Deserialize)]
            struct BuildReq {
                force: Option<bool>,
            }
            let body: BuildReq = match parse_optional_json_body(req, 65536) {
                Ok(v) => v,
                Err(r) => return r,
            };
            match state.operator.build_instance(id, body.force.unwrap_or(true)) {
                Ok(res) => StudioResponse::json(200, serde_json::to_value(res).unwrap_or(json!({}))),
                Err(e) => StudioResponse::error(400, format!("{e:#}")),
            }
        }
        (Method::Post, ["cancel-deploy"]) => match state.operator.supervisor.cancel_upgrade(id) {
            Ok(()) => StudioResponse::json(200, json!({"ok": true})),
            Err(e) => StudioResponse::error(409, format!("{e:#}")),
        },
        (Method::Post, ["arm-upgrade"]) => {
            if existing_rec.config.external_managed {
                state.operator.proxy_round(id, "POST", "/admin/arm-upgrade", None)
            } else {
                match state.operator.supervisor.arm_upgrade(id) {
                    Ok(res) => StudioResponse::json(200, serde_json::to_value(res).unwrap_or(json!({}))),
                    Err(e) => StudioResponse::error(500, format!("{e:#}")),
                }
            }
        }
        (Method::Post, ["deploy"] | ["deploy-round-end"]) => {
            #[derive(Default, Deserialize)]
            struct DeployReq {
                mode: Option<String>,
            }
            let body: DeployReq = match parse_optional_json_body(req, 65536) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let explicit_mode = body
                .mode
                .as_deref()
                .or_else(|| (sub == ["deploy-round-end"]).then_some("round_end"));
            match state.operator.deploy_instance(id, explicit_mode) {
                Ok(res) => StudioResponse::json(200, serde_json::to_value(res).unwrap_or(json!({}))),
                Err(e) => StudioResponse::error(400, format!("{e:#}")),
            }
        }

        // Git & Rollback
        (Method::Get, ["git"]) => match state.operator.git_status(id) {
            Ok(status) => StudioResponse::json(
                200,
                json!({
                    "ok": true,
                    "status": status,
                    "instance": state.operator.get_view(id).map(|v| v.redact_for_principal(principal)),
                }),
            ),
            Err(e) => StudioResponse::error(500, format!("{e:#}")),
        },
        (Method::Post, ["git", "sync"] | ["sync"]) => match state.operator.sync_git(id) {
            Ok(res) => StudioResponse::json(200, serde_json::to_value(res).unwrap_or(json!({}))),
            Err(e) => StudioResponse::error(400, format!("{e:#}")),
        },
        (Method::Post, ["git", "rollback"] | ["rollback"]) => {
            #[derive(Default, Deserialize)]
            struct RollbackReq {
                commit: Option<String>,
            }
            let body: RollbackReq = match parse_optional_json_body(req, 65536) {
                Ok(v) => v,
                Err(r) => return r,
            };
            match state.operator.rollback_git(id, body.commit.as_deref()) {
                Ok(res) => StudioResponse::json(200, serde_json::to_value(res).unwrap_or(json!({}))),
                Err(e) => StudioResponse::error(400, format!("{e:#}")),
            }
        }

        // PR Test-Merges
        (Method::Get, ["test-merges"]) => {
            let merges = state
                .operator
                .store
                .get(id)
                .map(|r| r.test_merges)
                .unwrap_or_default();
            StudioResponse::json(200, json!({ "ok": true, "test_merges": merges }))
        }
        (Method::Post, ["test-merges"]) => {
            if state
                .operator
                .store
                .get(id)
                .is_some_and(|r| !r.config.build_command.is_empty())
            {
                if let Err(resp) = need(Permission::ManageInstances) {
                    return resp;
                }
            }
            #[derive(Deserialize)]
            struct AddTmReq {
                pr_number: u64,
                title: Option<String>,
                enabled: Option<bool>,
            }
            let body: AddTmReq = match parse_json_body(req, 65536) {
                Ok(v) => v,
                Err(r) => return r,
            };
            match state
                .operator
                .store
                .upsert_test_merge(id, body.pr_number, body.title, body.enabled)
            {
                Ok(merges) => {
                    StudioResponse::json(200, json!({ "ok": true, "test_merges": merges }))
                }
                Err(e) => StudioResponse::error(400, format!("{e:#}")),
            }
        }
        (Method::Put | Method::Patch, ["test-merges", pr_str]) => {
            if state
                .operator
                .store
                .get(id)
                .is_some_and(|r| !r.config.build_command.is_empty())
            {
                if let Err(resp) = need(Permission::ManageInstances) {
                    return resp;
                }
            }
            let Ok(pr_number) = pr_str.parse::<u64>() else {
                return StudioResponse::error(400, "invalid PR number");
            };
            #[derive(Default, Deserialize)]
            struct UpdateTmReq {
                title: Option<String>,
                enabled: Option<bool>,
            }
            let body: UpdateTmReq = match parse_optional_json_body(req, 65536) {
                Ok(v) => v,
                Err(r) => return r,
            };
            match state
                .operator
                .store
                .upsert_test_merge(id, pr_number, body.title, body.enabled)
            {
                Ok(merges) => {
                    StudioResponse::json(200, json!({ "ok": true, "test_merges": merges }))
                }
                Err(e) => StudioResponse::error(400, format!("{e:#}")),
            }
        }
        (Method::Delete, ["test-merges", pr_str]) => {
            if state
                .operator
                .store
                .get(id)
                .is_some_and(|r| !r.config.build_command.is_empty())
            {
                if let Err(resp) = need(Permission::ManageInstances) {
                    return resp;
                }
            }
            let Ok(pr_number) = pr_str.parse::<u64>() else {
                return StudioResponse::error(400, "invalid PR number");
            };
            match state.operator.store.remove_test_merge(id, pr_number) {
                Ok(removed) => {
                    let merges = state
                        .operator
                        .store
                        .get(id)
                        .map(|r| r.test_merges)
                        .unwrap_or_default();
                    StudioResponse::json(
                        200,
                        json!({ "ok": true, "removed": removed, "test_merges": merges }),
                    )
                }
                Err(e) => StudioResponse::error(400, format!("{e:#}")),
            }
        }

        // Sandboxed Config File Editor
        (Method::Get, ["configs"]) => {
            let root = state.operator.store.resolve_worktree_dir(&existing_rec.config);
            match config_files::config_tree(&root, &existing_rec.config.external_storage) {
                Ok(mut tree) => {
                    if !principal.has(Permission::EditConfigs) {
                        tree.files.retain(|f| !config_files::needs_edit_permission(&f.path));
                    }
                    // Host paths are for owners only
                    if !principal.has(Permission::ManageInstances) {
                        tree.undeclared_link = tree.undeclared_link.map(|_| String::new());
                    }
                    let mut body = serde_json::to_value(tree).unwrap_or(json!({}));
                    body["ok"] = json!(true);
                    StudioResponse::json(200, body)
                }
                Err(e) => StudioResponse::error(400, format!("{e:#}")),
            }
        }
        (Method::Get, ["configs", "backups"]) => {
            let mut backups = config_files::list_backups(state.operator.store.data_dir(), id);
            if !principal.has(Permission::EditConfigs) {
                backups.retain(|b| {
                    !config_files::needs_edit_permission(b.target_path.as_deref().unwrap_or(&b.name))
                });
            }
            StudioResponse::json(200, json!({ "ok": true, "backups": backups }))
        }
        (Method::Get, ["configs", "backups", "read"]) => {
            let Some(name) = query_param(query, "name") else {
                return StudioResponse::error(400, "missing ?name= query parameter");
            };
            if !principal.has(Permission::EditConfigs)
                && config_files::needs_edit_permission(
                    config_files::infer_backup_target_path(&name).as_deref().unwrap_or(&name),
                )
            {
                return StudioResponse::error(403, "forbidden: requires edit_configs for this file");
            }
            match config_files::read_backup(state.operator.store.data_dir(), id, &name) {
                Ok((target_path, raw)) => StudioResponse::json(
                    200,
                    json!({ "ok": true, "name": name, "target_path": target_path, "raw": raw }),
                ),
                Err(e) => StudioResponse::error(400, format!("{e:#}")),
            }
        }
        (Method::Post, ["configs", "backups", "restore"]) => {
            #[derive(Deserialize)]
            struct RestoreReq {
                name: String,
                #[serde(default)]
                path: Option<String>,
            }
            let body: RestoreReq = match parse_json_body(req, 65536) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let root = state.operator.store.resolve_worktree_dir(&existing_rec.config);
            let _workspace = match state.operator.supervisor.live_workspace(&existing_rec.config) {
                Ok(lock) => lock,
                Err(error) => return StudioResponse::error(409, format!("{error:#}")),
            };
            match config_files::restore_backup_with_external(
                &root,
                &existing_rec.config.external_storage,
                state.operator.store.data_dir(),
                id,
                &body.name,
                body.path.as_deref(),
            ) {
                Ok(res) => StudioResponse::json(200, serde_json::to_value(res).unwrap_or(json!({}))),
                Err(e) => StudioResponse::error(400, format!("{e:#}")),
            }
        }
        (Method::Get, ["configs", "file"] | ["config"]) => {
            let Some(rel) = query_param(query, "path") else {
                return StudioResponse::error(400, "missing ?path= query parameter");
            };
            if !principal.has(Permission::EditConfigs) && config_files::needs_edit_permission(&rel) {
                return need(Permission::EditConfigs).unwrap_err();
            }
            let root = state.operator.store.resolve_worktree_dir(&existing_rec.config);
            let resolved_rel = match config_files::resolve_sandboxed_config_path_with_external(
                &root,
                &existing_rec.config.external_storage,
                &rel,
                false,
            ) {
                Ok((canon_rel, _)) => canon_rel,
                Err(e) => return config_error(e),
            };
            if !principal.has(Permission::EditConfigs)
                && config_files::needs_edit_permission(&resolved_rel)
            {
                return need(Permission::EditConfigs).unwrap_err();
            }
            match config_files::read_config_file_with_external(
                &root,
                &existing_rec.config.external_storage,
                &rel,
            ) {
                Ok(payload) => StudioResponse::json(
                    200,
                    json!({
                        "ok": true,
                        "path": payload.path,
                        "format": payload.format,
                        "raw": payload.raw,
                        "entries": payload.entries,
                        "size_bytes": payload.size_bytes,
                        "modified_ms": payload.modified_ms,
                    }),
                ),
                Err(e) => config_error(e),
            }
        }
        (Method::Put | Method::Post, ["configs", "file"] | ["config"]) => {
            #[derive(Deserialize)]
            struct SaveConfigReq {
                path: Option<String>,
                raw: Option<String>,
                entries: Option<Vec<ConfigEntry>>,
                /// Refuse to touch a file that is already there.
                #[serde(default)]
                create: bool,
            }
            let body: SaveConfigReq = match parse_json_body(req, MAX_JSON_BODY) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let Some(rel) = body.path.or_else(|| query_param(query, "path")) else {
                return StudioResponse::error(400, "missing config 'path' in body or ?path= query");
            };
            let rec = state.operator.store.get(id).unwrap();
            let root = state.operator.store.resolve_worktree_dir(&rec.config);
            let _workspace = match state.operator.supervisor.live_workspace(&rec.config) {
                Ok(lock) => lock,
                Err(error) => return StudioResponse::error(409, format!("{error:#}")),
            };
            if body.create {
                match config_files::config_file_exists(&root, &rec.config.external_storage, &rel) {
                    Ok(true) => return StudioResponse::error(409, format!("'{rel}' already exists")),
                    Ok(false) => {}
                    Err(e) => return config_error(e),
                }
            }
            match config_files::save_config_file_with_external(
                &root,
                &rec.config.external_storage,
                state.operator.store.data_dir(),
                id,
                &rel,
                body.raw.as_deref(),
                body.entries.as_deref(),
            ) {
                Ok(res) => StudioResponse::json(200, serde_json::to_value(res).unwrap_or(json!({}))),
                Err(e) => StudioResponse::error(400, format!("{e:#}")),
            }
        }

        (Method::Get, ["configs", "download"]) => {
            let Some(rel) = query_param(query, "path") else {
                return StudioResponse::error(400, "missing ?path= query parameter");
            };
            if !principal.has(Permission::EditConfigs) && config_files::needs_edit_permission(&rel) {
                return need(Permission::EditConfigs).unwrap_err();
            }
            let root = state.operator.store.resolve_worktree_dir(&existing_rec.config);
            let resolved_rel = match config_files::resolve_sandboxed_config_path_with_external(
                &root,
                &existing_rec.config.external_storage,
                &rel,
                false,
            ) {
                Ok((canon_rel, _)) => canon_rel,
                Err(e) => {
                    let resp = config_error(e);
                    state.access.record_audit(
                        Some(principal),
                        client_ip,
                        method_str(method),
                        &full_path,
                        Some(id),
                        "instance.configs.download",
                        resp.status,
                        &rel,
                    );
                    return resp;
                }
            };
            if !principal.has(Permission::EditConfigs)
                && config_files::needs_edit_permission(&resolved_rel)
            {
                return need(Permission::EditConfigs).unwrap_err();
            }
            match config_files::download_config_file(&root, &existing_rec.config.external_storage, &rel) {
                Ok((clean_rel, bytes)) => {
                    state.access.record_audit(
                        Some(principal),
                        client_ip,
                        method_str(method),
                        &full_path,
                        Some(id),
                        "instance.configs.download",
                        200,
                        &clean_rel,
                    );
                    StudioResponse::bytes(200, "application/octet-stream", bytes)
                        .with_header("Content-Disposition", "attachment")
                }
                Err(e) => {
                    let resp = config_error(e);
                    state.access.record_audit(
                        Some(principal),
                        client_ip,
                        method_str(method),
                        &full_path,
                        Some(id),
                        "instance.configs.download",
                        resp.status,
                        &resolved_rel,
                    );
                    resp
                }
            }
        }
        (Method::Put, ["configs", "upload"])
        | (Method::Delete, ["configs", "file" | "folder"])
        | (Method::Post, ["configs", "folder"]) => {
            let Some(rel) = query_param(query, "path") else {
                return StudioResponse::error(400, "missing ?path= query parameter");
            };
            let rec = state.operator.store.get(id).unwrap();
            let root = state.operator.store.resolve_worktree_dir(&rec.config);
            let external = &rec.config.external_storage;
            let data_dir = state.operator.store.data_dir();
            if *method == Method::Delete && sub[1] != "folder" {
                let canon_rel = match config_files::resolve_sandboxed_config_path_with_external(
                    &root, external, &rel, false,
                ) {
                    Ok((canon_rel, _)) => canon_rel,
                    Err(e) => return config_error(e),
                };
                if config_files::is_dbconfig_path(&canon_rel) {
                    if let Err(resp) = need(Permission::ManageAccess) {
                        return resp;
                    }
                }
            }
            let _workspace = match state.operator.supervisor.live_workspace(&rec.config) {
                Ok(lock) => lock,
                Err(error) => return StudioResponse::error(409, format!("{error:#}")),
            };
            let result = match (method, sub[1]) {
                (Method::Put, _) => {
                    let replace = query_param(query, "replace").as_deref() == Some("1");
                    if !replace {
                        match config_files::config_file_exists(&root, external, &rel) {
                            Ok(true) => return StudioResponse::error(409, format!("'{rel}' already exists")),
                            Ok(false) => {}
                            Err(e) => return config_error(e),
                        }
                    }
                    let bytes = upload.take().unwrap_or_default();
                    config_files::upload_config_file(&root, external, data_dir, id, &rel, bytes)
                        .map(|saved| json!({ "ok": true, "path": saved.path, "backup_path": saved.backup_path }))
                }
                (Method::Post, _) => config_files::create_config_folder(&root, external, &rel)
                    .map(|path| json!({ "ok": true, "path": path })),
                (_, "folder") => config_files::delete_config_folder(&root, external, &rel)
                    .map(|path| json!({ "ok": true, "path": path })),
                _ => {
                    let canon_rel = match config_files::resolve_sandboxed_config_path_with_external(
                        &root, external, &rel, false,
                    ) {
                        Ok((canon_rel, _)) => canon_rel,
                        Err(e) => return config_error(e),
                    };
                    if config_files::is_dbconfig_path(&canon_rel) {
                        if let Err(resp) = need(Permission::ManageAccess) {
                            return resp;
                        }
                    }
                    config_files::delete_config_file(&root, external, data_dir, id, &rel)
                        .map(|backup| json!({ "ok": true, "path": canon_rel, "backup_path": backup }))
                }
            };
            match result {
                Ok(body) => StudioResponse::json(200, body),
                Err(e) => config_error(e),
            }
        }

        // Buffered & runtime logs
        (Method::Get, ["logs"]) => {
            let tail = query_param(query, "tail")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(200);
            let since = query_param(query, "since")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let source = query_param(query, "source").unwrap_or_else(|| "process".into());
            if source == "runtime" {
                match state.operator.supervisor.read_runtime_log(id, tail) {
                    Ok(lines) => StudioResponse::json(
                        200,
                        json!({ "ok": true, "source": "runtime", "lines": lines }),
                    ),
                    Err(e) => StudioResponse::error(500, format!("{e:#}")),
                }
            } else {
                let lines = state.operator.supervisor.log_hub(id).snapshot(tail, since);
                StudioResponse::json(
                    200,
                    json!({ "ok": true, "source": "process", "lines": lines }),
                )
            }
        }

        _ => StudioResponse::error(404, "unknown instance operation"),
    }
}

fn config_error(error: anyhow::Error) -> StudioResponse {
    let msg = format!("{error:#}");
    let status = if msg.contains("not found") { 404 } else { 400 };
    StudioResponse::error(status, msg)
}

fn dir_has_dme(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file()
            && p.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("dme"))
        {
            return true;
        }
    }
    false
}

/// Find the closest ancestor directory (up to `max_depth` parent steps above `start_dir`)
/// containing a `.dme` file; falls back to `start_dir`.
fn find_project_root_upwards(start_dir: &Path, max_depth: usize) -> PathBuf {
    let mut cur = start_dir;
    for _ in 0..=max_depth {
        if dir_has_dme(cur) {
            return cur.to_path_buf();
        }
        let Some(parent) = cur.parent() else {
            break;
        };
        if parent == cur {
            break;
        }
        cur = parent;
    }
    start_dir.to_path_buf()
}

/// Resolve a workspace target (existing directory, existing `.dme`/`.dmm` file, or
/// a not-yet-created `.dmm` file inside an existing directory) into `(workspace_dir, relative_file)`.
fn resolve_workspace_target(raw: &str) -> Result<(PathBuf, Option<String>), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err("workspace path must not be empty".to_string());
    }
    let path = PathBuf::from(trimmed);
    if let Ok(meta) = fs::metadata(&path) {
        if meta.is_dir() {
            let canon = fs::canonicalize(&path)
                .map_err(|e| format!("failed to canonicalize workspace directory: {e}"))?;
            return Ok((canon, None));
        }
        if meta.is_file() {
            let canon_file = fs::canonicalize(&path)
                .map_err(|e| format!("failed to canonicalize file path: {e}"))?;
            let Some(parent) = canon_file.parent() else {
                return Err("file has no parent directory".to_string());
            };
            let is_dme = canon_file
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("dme"));
            let root = if is_dme {
                parent.to_path_buf()
            } else {
                find_project_root_upwards(parent, 5)
            };
            let rel = canon_file
                .strip_prefix(&root)
                .ok()
                .map(fs_picker::path_to_forward_slashes)
                .filter(|s| !s.is_empty());
            return Ok((root, rel));
        }
        return Err("workspace target must be a directory or regular file".to_string());
    }

    // Allow a not-yet-created `.dmm` path (e.g. from SaveFile dialog) when its parent directory exists.
    let is_future_dmm = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("dmm"));
    if is_future_dmm {
        if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
            if parent.is_dir() {
                let canon_parent = fs::canonicalize(parent)
                    .map_err(|e| format!("failed to canonicalize parent directory: {e}"))?;
                let root = find_project_root_upwards(&canon_parent, 5);
                let target_file = canon_parent.join(name);
                let rel = target_file
                    .strip_prefix(&root)
                    .ok()
                    .map(fs_picker::path_to_forward_slashes)
                    .filter(|s| !s.is_empty());
                return Ok((root, rel));
            }
        }
    }

    Err("workspace directory does not exist".to_string())
}

fn dispatch_system_api(
    req: &mut Request,
    method: &Method,
    path: &str,
    state: &SharedState,
) -> StudioResponse {
    if !is_loopback_request(req, state.bind) {
        return StudioResponse::error(
            403,
            "system file picker and workspace switching are restricted to direct loopback connections",
        );
    }

    match (method, path) {
        (Method::Post, "/api/v1/system/pick-path") => {
            #[derive(Default, Deserialize)]
            struct PickPathBody {
                #[serde(default)]
                kind: PickKind,
                #[serde(default)]
                title: Option<String>,
                #[serde(default)]
                initial_dir: Option<String>,
                #[serde(default)]
                default_name: Option<String>,
                #[serde(default)]
                extensions: Option<Vec<String>>,
                #[serde(default)]
                relative_to_workspace: Option<bool>,
            }

            let body: PickPathBody = match parse_optional_json_body(req, 65536) {
                Ok(v) => v,
                Err(r) => return r,
            };

            let ws = state.workspace_root();
            let initial_dir = match body
                .initial_dir
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(raw) => {
                    let p = PathBuf::from(raw);
                    if p.is_absolute() {
                        Some(raw.to_string())
                    } else {
                        Some(ws.join(p).to_string_lossy().into_owned())
                    }
                }
                None => Some(fs_picker::display_clean_path(&ws)),
            };
            let filters = body
                .extensions
                .as_deref()
                .map(fs_picker::filters_from_extensions)
                .unwrap_or_default();

            let pick_req = PickRequest {
                kind: body.kind,
                title: body.title,
                initial_dir,
                default_name: body.default_name,
                filters,
            };

            match fs_picker::pick_path(&pick_req) {
                PickResult::Cancelled => {
                    StudioResponse::json(200, PickPathResponse::cancelled().to_json_value())
                }
                PickResult::Unavailable(reason) => StudioResponse::json(
                    501,
                    json!({
                        "ok": false,
                        "error": "picker_unavailable",
                        "message": reason,
                    }),
                ),
                PickResult::Selected(selected) => {
                    let ws_canon = fs::canonicalize(&ws).unwrap_or_else(|_| ws.clone());
                    let sel_canon = fs_picker::canonicalize_existing_or_parent(&selected);
                    let in_workspace = sel_canon.starts_with(&ws_canon);
                    let rel_raw = sel_canon.strip_prefix(&ws_canon).ok().map(|rel| {
                        let s = fs_picker::path_to_forward_slashes(rel);
                        if s.is_empty() {
                            ".".to_string()
                        } else {
                            s
                        }
                    });
                    let relative_path = if body.relative_to_workspace == Some(false) {
                        None
                    } else {
                        rel_raw
                    };
                    let abs_display = fs_picker::display_clean_path(&sel_canon);
                    StudioResponse::json(
                        200,
                        PickPathResponse::selected(abs_display, relative_path, in_workspace)
                            .to_json_value(),
                    )
                }
            }
        }
        (Method::Get, "/api/v1/system/workspace") => {
            let ws = state.workspace_root();
            StudioResponse::json(
                200,
                json!({
                    "ok": true,
                    "workspace_root": fs_picker::display_clean_path(&ws),
                    "has_dme": dir_has_dme(&ws),
                }),
            )
        }
        (Method::Post, "/api/v1/system/workspace") => {
            #[derive(Deserialize)]
            struct SetWorkspaceBody {
                path: String,
            }

            let body: SetWorkspaceBody = match parse_json_body(req, 65536) {
                Ok(v) => v,
                Err(r) => return r,
            };

            let (target_dir, relative_path) = match resolve_workspace_target(&body.path) {
                Ok(res) => res,
                Err(msg) => return StudioResponse::error(400, msg),
            };

            state.live_mapping.stop();
            *state
                .workspace_root
                .write()
                .unwrap_or_else(|e| e.into_inner()) = target_dir.clone();

            StudioResponse::json(
                200,
                json!({
                    "ok": true,
                    "workspace_root": fs_picker::display_clean_path(&target_dir),
                    "relative_path": relative_path,
                    "has_dme": dir_has_dme(&target_dir),
                }),
            )
        }
        (_, "/api/v1/system/pick-path") => StudioResponse::error(405, "POST required"),
        (_, "/api/v1/system/workspace") => StudioResponse::error(405, "GET or POST required"),
        _ => StudioResponse::error(404, format!("unknown system API endpoint: {path}")),
    }
}

fn dispatch_dev_api(
    req: &mut Request,
    method: &Method,
    path: &str,
    query: &str,
    state: &SharedState,
    principal: &Principal,
    client_ip: &str,
) -> StudioResponse {
    match (method, path) {
        (Method::Get, "/api/v1/dev/replays") => {
            let replays = developer::replays::list(&state.workspace_root());
            StudioResponse::json(200, json!({ "ok": true, "replays": replays }))
        }
        (Method::Post, "/api/v1/dev/replays/verify") => {
            #[derive(Deserialize)]
            struct Verify { path: String }
            let body: Verify = match parse_json_body(req, 8192) {
                Ok(v) => v,
                Err(r) => return r,
            };
            developer::replays::verify(&state.workspace_root(), &body.path, state.dmrun_bin.as_deref())
        }
        (_, "/api/v1/dev/replays" | "/api/v1/dev/replays/verify") => {
            StudioResponse::error(405, "method not allowed")
        }
        (Method::Get, "/api/v1/dev/toolchain") => {
            let ws = state.workspace_root();
            let report = developer::detect_toolchain(
                &ws,
                state.dmrun_bin.as_deref(),
            );
            StudioResponse::json(200, serde_json::to_value(report).unwrap_or(json!({})))
        }
        (Method::Get, "/api/v1/dev/hot-reload") => {
            let target = query_param(query, "target");
            let inst_id = query_param(query, "instance_id");
            if let Some(ref id) = inst_id {
                if !principal.can_access_instance(id) {
                    return StudioResponse::error(403, "forbidden: instance outside token scope");
                }
            } else if target.is_some() && !principal.is_owner() {
                return StudioResponse::error(403, "forbidden: direct target URL requires owner role");
            }
            let token = query_param(query, "admin_token");
            developer::proxy_admin_request(
                &state.operator.store,
                target.as_deref(),
                inst_id.as_deref(),
                "GET",
                "/admin/hot-reload/status",
                None,
                token.as_deref(),
            )
        }
        (Method::Post, "/api/v1/dev/hot-reload") => {
            #[derive(Default, Deserialize)]
            struct HotReloadReq {
                target: Option<String>,
                instance_id: Option<String>,
                admin_token: Option<String>,
                action: Option<String>,
                paths: Option<Vec<String>>,
            }
            let body: HotReloadReq = match parse_optional_json_body(req, 65536) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let target = body.target.or_else(|| query_param(query, "target"));
            let inst_id = body
                .instance_id
                .or_else(|| query_param(query, "instance_id"));
            if let Some(ref id) = inst_id {
                if !principal.can_access_instance(id) {
                    return StudioResponse::error(403, "forbidden: instance outside token scope");
                }
            } else if target.is_some() && !principal.is_owner() {
                return StudioResponse::error(403, "forbidden: direct target URL requires owner role");
            }
            let action = body.action.as_deref().unwrap_or("reload");
            let admin_path = match action {
                "reload" | "hot-reload" => {
                    if let Err(resp) = require_perm(principal, Permission::ManageHotReload, state, client_ip, method, path, inst_id.as_deref()) {
                        return resp;
                    }
                    "/admin/reload"
                }
                "reload-client" => {
                    if let Err(resp) = require_perm(principal, Permission::ManageHotReload, state, client_ip, method, path, inst_id.as_deref()) {
                        return resp;
                    }
                    "/admin/reload-client"
                }
                "arm-upgrade" => {
                    if let Err(resp) = require_perm(principal, Permission::OperateInstance, state, client_ip, method, path, inst_id.as_deref()) {
                        return resp;
                    }
                    "/admin/arm-upgrade"
                }
                "reboot" => {
                    if let Err(resp) = require_perm(principal, Permission::OperateInstance, state, client_ip, method, path, inst_id.as_deref()) {
                        return resp;
                    }
                    "/admin/reboot"
                }
                other => {
                    return StudioResponse::error(
                        400,
                        format!("unsupported hot-reload action '{other}'"),
                    );
                }
            };
            let fwd_body = body.paths.map(|paths| json!({ "paths": paths }));
            developer::proxy_admin_request(
                &state.operator.store,
                target.as_deref(),
                inst_id.as_deref(),
                "POST",
                admin_path,
                fwd_body.as_ref(),
                body.admin_token.as_deref(),
            )
        }
        (Method::Get, "/api/v1/dev/profile/status") => {
            let target = query_param(query, "target");
            let inst_id = query_param(query, "instance_id");
            if let Some(ref id) = inst_id {
                if !principal.can_access_instance(id) {
                    return StudioResponse::error(403, "forbidden: instance outside token scope");
                }
            } else if target.is_some() && !principal.is_owner() {
                return StudioResponse::error(403, "forbidden: direct target URL requires owner role");
            }
            let token = query_param(query, "admin_token");
            developer::proxy_admin_request(
                &state.operator.store,
                target.as_deref(),
                inst_id.as_deref(),
                "GET",
                "/admin/profile/status",
                None,
                token.as_deref(),
            )
        }
        (Method::Post, "/api/v1/dev/profile/start") => {
            #[derive(Default, Deserialize)]
            struct ProfileStartReq {
                target: Option<String>,
                instance_id: Option<String>,
                admin_token: Option<String>,
                max_ticks: Option<u64>,
                max_seconds: Option<f64>,
            }
            let body: ProfileStartReq = match parse_optional_json_body(req, 65536) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let target = body.target.or_else(|| query_param(query, "target"));
            let inst_id = body
                .instance_id
                .or_else(|| query_param(query, "instance_id"));
            if let Some(ref id) = inst_id {
                if !principal.can_access_instance(id) {
                    return StudioResponse::error(403, "forbidden: instance outside token scope");
                }
            } else if target.is_some() && !principal.is_owner() {
                return StudioResponse::error(403, "forbidden: direct target URL requires owner role");
            }
            let mut payload = serde_json::Map::new();
            if let Some(t) = body.max_ticks {
                payload.insert("max_ticks".into(), json!(t));
            }
            if let Some(s) = body.max_seconds {
                payload.insert("max_seconds".into(), json!(s));
            }
            let fwd = (!payload.is_empty()).then_some(serde_json::Value::Object(payload));
            developer::proxy_admin_request(
                &state.operator.store,
                target.as_deref(),
                inst_id.as_deref(),
                "POST",
                "/admin/profile/start",
                fwd.as_ref(),
                body.admin_token.as_deref(),
            )
        }
        (Method::Post, "/api/v1/dev/profile/stop") => {
            #[derive(Default, Deserialize)]
            struct ProfileStopReq {
                target: Option<String>,
                instance_id: Option<String>,
                admin_token: Option<String>,
                format: Option<String>,
            }
            let body: ProfileStopReq = match parse_optional_json_body(req, 65536) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let target = body.target.or_else(|| query_param(query, "target"));
            let inst_id = body
                .instance_id
                .or_else(|| query_param(query, "instance_id"));
            if let Some(ref id) = inst_id {
                if !principal.can_access_instance(id) {
                    return StudioResponse::error(403, "forbidden: instance outside token scope");
                }
            } else if target.is_some() && !principal.is_owner() {
                return StudioResponse::error(403, "forbidden: direct target URL requires owner role");
            }
            let format = body
                .format
                .or_else(|| query_param(query, "format"))
                .unwrap_or_else(|| "json".to_string());
            if !matches!(format.as_str(), "json" | "folded" | "chrome") {
                return StudioResponse::error(
                    400,
                    "unsupported profile format; use json, folded, or chrome",
                );
            }
            let admin_path = format!("/admin/profile/stop?format={format}");
            developer::proxy_admin_request(
                &state.operator.store,
                target.as_deref(),
                inst_id.as_deref(),
                "POST",
                &admin_path,
                None,
                body.admin_token.as_deref(),
            )
        }
        (Method::Post, "/api/v1/dev/repro") => {
            let body: ReproRequest = match parse_json_body(req, MAX_JSON_BODY) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let ws = state.workspace_root();
            match developer::run_repro(&body, state.dmrun_bin.as_deref(), &ws) {
                Ok(res) => StudioResponse::json(200, serde_json::to_value(res).unwrap_or(json!({}))),
                Err(e) => StudioResponse::error(400, format!("{e:#}")),
            }
        }
        _ => StudioResponse::error(404, format!("unknown developer API endpoint: {path}")),
    }
}

/// Stream live instance logs and periodic telemetry over Server-Sent Events (`text/event-stream`).
fn serve_sse_logs(
    req: Request,
    instance_id: &str,
    tail: usize,
    since: u64,
    state: &SharedState,
) {
    let mut writer = req.into_writer();
    let header_block = concat!(
        "HTTP/1.1 200 OK\r\n",
        "Content-Type: text/event-stream; charset=utf-8\r\n",
        "Cache-Control: no-cache, no-transform\r\n",
        "Connection: close\r\n",
        "X-Accel-Buffering: no\r\n",
        "X-Content-Type-Options: nosniff\r\n",
        "\r\n"
    );
    if writer.write_all(header_block.as_bytes()).is_err() || writer.flush().is_err() {
        return;
    }

    let (backlog, rx) = state
        .operator
        .supervisor
        .log_hub(instance_id)
        .subscribe(tail, since);

    for line in backlog {
        if write_sse_event(&mut *writer, "log", &serde_json::to_value(&line).unwrap_or(json!({}))).is_err() {
            return;
        }
    }
    if emit_telemetry_sse(&mut *writer, instance_id, state).is_err() {
        return;
    }

    let mut last_telemetry = Instant::now();
    while !state.shutdown.load(Ordering::Relaxed) {
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(line) => {
                if write_sse_event(
                    &mut *writer,
                    "log",
                    &serde_json::to_value(&line).unwrap_or(json!({})),
                )
                .is_err()
                {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if last_telemetry.elapsed() >= Duration::from_secs(3) {
                    if emit_telemetry_sse(&mut *writer, instance_id, state).is_err() {
                        break;
                    }
                    if writer.write_all(b": keepalive\n\n").is_err() || writer.flush().is_err() {
                        break;
                    }
                    last_telemetry = Instant::now();
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn emit_telemetry_sse(
    writer: &mut dyn Write,
    instance_id: &str,
    state: &SharedState,
) -> std::io::Result<()> {
    let payload = if let Some(rec) = state.operator.store.get(instance_id) {
        json!({
            "instance_id": instance_id,
            "state": rec.runtime.state,
            "pid": rec.runtime.pid,
            "pending_deploy": rec.runtime.pending_deploy,
            "crash_count": rec.runtime.crash_count,
            "telemetry": rec.runtime.telemetry,
        })
    } else {
        json!({
            "instance_id": instance_id,
            "state": "deleted",
        })
    };
    write_sse_event(writer, "telemetry", &payload)
}

fn write_sse_event(
    writer: &mut dyn Write,
    event: &str,
    data: &serde_json::Value,
) -> std::io::Result<()> {
    let payload = format!("event: {event}\ndata: {}\n\n", data);
    writer.write_all(payload.as_bytes())?;
    writer.flush()
}

/// Serve static SPA files from `web_dir` with strict path canonicalization and SPA index fallback.
fn serve_static_spa(req: Request, req_path: &str, web_dir: &Path) {
    if !matches!(req.method(), Method::Get | Method::Head) {
        respond_studio(req, StudioResponse::error(405, "GET required"));
        return;
    }

    let Ok(canonical_web) = fs::canonicalize(web_dir) else {
        let placeholder = concat!(
            "<!doctype html><html><head><meta charset=\"utf-8\"><title>DMRun Studio</title></head>",
            "<body><h1>DMRun Studio Backend</h1>",
            "<p>API is online at <code>/api/v1/health</code>. Build the SPA into <code>studio/dist</code> to serve the web UI.</p>",
            "</body></html>"
        );
        let resp = Response::from_string(placeholder)
            .with_status_code(200)
            .with_header(make_header("Content-Type", "text/html; charset=utf-8"))
            .with_header(make_header("Cache-Control", "no-cache"))
            .with_header(make_header("X-Content-Type-Options", "nosniff"));
        let _ = req.respond(resp);
        return;
    };

    let rel = req_path.trim_start_matches('/');
    let decoded_rel = percent_decode_path(rel);

    // Reject path traversal explicitly.
    if let Some(target_file) = resolve_safe_web_file(&canonical_web, &decoded_rel) {
        if let Ok(bytes) = fs::read(&target_file) {
            let ctype = static_content_type(&target_file);
            let has_version_query = req.url().split_once('?').is_some_and(|(_, q)| {
                q.split('&')
                    .any(|pair| pair.starts_with("v=") && pair.len() > 2)
            });
            let cache = if has_version_query {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache"
            };
            let resp = Response::from_data(bytes)
                .with_status_code(200)
                .with_header(make_header("Content-Type", ctype))
                .with_header(make_header("Cache-Control", cache))
                .with_header(make_header("X-Content-Type-Options", "nosniff"));
            let _ = req.respond(resp);
            return;
        }
    }

    // If path has a file extension (missing asset), return 404 rather than masking with HTML.
    let looks_like_asset = decoded_rel
        .rsplit('/')
        .next()
        .is_some_and(|seg| seg.contains('.'))
        && !decoded_rel.is_empty();
    if looks_like_asset {
        respond_studio(req, StudioResponse::error(404, "static asset not found"));
        return;
    }

    // SPA fallback to `index.html`.
    let index_file = canonical_web.join("index.html");
    match fs::read(&index_file) {
        Ok(bytes) => {
            let resp = Response::from_data(bytes)
                .with_status_code(200)
                .with_header(make_header("Content-Type", "text/html; charset=utf-8"))
                .with_header(make_header("Cache-Control", "no-cache"))
                .with_header(make_header("X-Content-Type-Options", "nosniff"));
            let _ = req.respond(resp);
        }
        Err(_) => {
            respond_studio(req, StudioResponse::error(404, "index.html not found"));
        }
    }
}

fn resolve_safe_web_file(canonical_web: &Path, rel: &str) -> Option<PathBuf> {
    if rel.contains('\0') {
        return None;
    }
    let effective = if rel.is_empty() { "index.html" } else { rel };
    let mut cleaned = PathBuf::new();
    for comp in Path::new(effective).components() {
        match comp {
            Component::Normal(seg) => cleaned.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    let joined = canonical_web.join(cleaned);
    let canon = fs::canonicalize(&joined).ok()?;
    if !canon.starts_with(canonical_web) || !canon.is_file() {
        return None;
    }
    Some(canon)
}

fn percent_decode_path(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn static_content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json" | "map") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Returns `true` when an `/api/v1/atelier/*` request would mutate files inside the
/// Studio workspace directory on disk (blocked under `--workspace-readonly`).
fn is_atelier_workspace_write(method: &Method, path: &str, body: &[u8]) -> bool {
    if !matches!(method, Method::Post | Method::Put | Method::Patch | Method::Delete) {
        return false;
    }
    match path {
        "/api/v1/atelier/dmm/save"
        | "/api/v1/atelier/dmm/create"
        | "/api/v1/atelier/dmm/save-merged"
        | "/api/v1/atelier/dmi/save"
        | "/api/v1/atelier/dmi/create"
        | "/api/v1/atelier/prefabs/save"
        | "/api/v1/atelier/prefabs/delete" => true,
        "/api/v1/atelier/dmm/merge" => serde_json::from_slice::<serde_json::Value>(body)
            .ok()
            .and_then(|v| v.get("save_as").and_then(|s| s.as_str()).map(|s| !s.trim().is_empty()))
            .unwrap_or(false),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atelier_workspace_write_guard_covers_all_disk_mutations_only() {
        assert!(is_atelier_workspace_write(&Method::Post, "/api/v1/atelier/dmm/save", b"{}"));
        assert!(is_atelier_workspace_write(&Method::Post, "/api/v1/atelier/dmm/create", b"{}"));
        assert!(is_atelier_workspace_write(&Method::Post, "/api/v1/atelier/dmm/save-merged", b"{}"));
        assert!(is_atelier_workspace_write(&Method::Post, "/api/v1/atelier/dmi/save", b"{}"));
        assert!(is_atelier_workspace_write(&Method::Post, "/api/v1/atelier/dmi/create", b"{}"));
        assert!(is_atelier_workspace_write(&Method::Post, "/api/v1/atelier/prefabs/save", b"{}"));
        assert!(is_atelier_workspace_write(&Method::Post, "/api/v1/atelier/prefabs/delete", b"{}"));
        assert!(is_atelier_workspace_write(
            &Method::Post,
            "/api/v1/atelier/dmm/merge",
            br#"{"files":["a.dmm"],"save_as":"out.dmm"}"#,
        ));
        assert!(!is_atelier_workspace_write(
            &Method::Post,
            "/api/v1/atelier/dmm/merge",
            br#"{"files":["a.dmm"]}"#,
        ));
        assert!(!is_atelier_workspace_write(&Method::Post, "/api/v1/atelier/dmm/export-full", b"{}"));
        assert!(!is_atelier_workspace_write(&Method::Post, "/api/v1/atelier/dmm/map", b"{}"));
        assert!(!is_atelier_workspace_write(&Method::Get, "/api/v1/atelier/dmm/list", b""));
    }

    #[test]
    fn resolve_workspace_target_handles_dirs_dme_and_nested_dmm() {
        let tmp = tempfile::tempdir().unwrap();
        let proj = tmp.path().join("station_proj");
        let maps = proj.join("maps").join("sub");
        fs::create_dir_all(&maps).unwrap();
        let dme = proj.join("station.dme");
        let dmm = maps.join("deck1.dmm");
        fs::write(&dme, "// test dme\n").unwrap();
        fs::write(&dmm, "\"a\" = (/turf,/area)\n(1,1,1) = {\"\na\n\"}\n").unwrap();

        let canon_proj = fs::canonicalize(&proj).unwrap();

        // Direct directory
        let (dir, rel) = resolve_workspace_target(proj.to_str().unwrap()).unwrap();
        assert_eq!(dir, canon_proj);
        assert_eq!(rel, None);

        // Direct .dme file
        let (dir, rel) = resolve_workspace_target(dme.to_str().unwrap()).unwrap();
        assert_eq!(dir, canon_proj);
        assert_eq!(rel.as_deref(), Some("station.dme"));

        // Nested .dmm file walks up to .dme project root
        let (dir, rel) = resolve_workspace_target(dmm.to_str().unwrap()).unwrap();
        assert_eq!(dir, canon_proj);
        assert_eq!(rel.as_deref(), Some("maps/sub/deck1.dmm"));

        // Future (non-existent) .dmm in existing dir also walks up to .dme root
        let future_dmm = maps.join("brand_new.dmm");
        let (dir, rel) = resolve_workspace_target(future_dmm.to_str().unwrap()).unwrap();
        assert_eq!(dir, canon_proj);
        assert_eq!(rel.as_deref(), Some("maps/sub/brand_new.dmm"));

        // Standalone .dmm without any ancestor .dme falls back to parent dir
        let solo_dir = tmp.path().join("standalone");
        fs::create_dir_all(&solo_dir).unwrap();
        let solo_dmm = solo_dir.join("solo.dmm");
        fs::write(&solo_dmm, "\"a\" = (/turf,/area)\n").unwrap();
        let (dir, rel) = resolve_workspace_target(solo_dmm.to_str().unwrap()).unwrap();
        assert_eq!(dir, fs::canonicalize(&solo_dir).unwrap());
        assert_eq!(rel.as_deref(), Some("solo.dmm"));

        // Non-existent directory is rejected
        let missing = tmp.path().join("does_not_exist");
        assert!(resolve_workspace_target(missing.to_str().unwrap()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn try_stop_for_self_replace_aborts_before_stopping_listener_when_child_not_handoff_ready() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("studio-data");
        let worktree = dir.path().join("world");
        fs::create_dir_all(&worktree).unwrap();
        fs::write(worktree.join("game.dme"), "// dme\n").unwrap();

        let cfg = StudioConfig {
            http_port: 0,
            data_dir,
            workspace_root: worktree.clone(),
            no_auth: true,
            self_update: crate::self_update::SelfUpdateConfig {
                preserve_children_on_restart: Some(true),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut srv = start_server(cfg, false).unwrap();
        srv.operator
            .store
            .create(crate::operator::store::CreateInstanceRequest {
                id: Some("live".into()),
                name: "Live".into(),
                worktree_dir: Some(worktree.display().to_string()),
                dme_path: Some("game.dme".into()),
                http_port: Some(18499),
                ..Default::default()
            })
            .unwrap();
        // Register a running managed child that has NO control socket handoff runtime.
        srv.operator.supervisor.register_test_running("live", &worktree);

        // Simulate a non-forced self-replace having been armed earlier.
        srv.self_updater.trigger_round_swap_handoff();
        assert!(srv.restart_requested());

        // `try_stop_for_self_replace` MUST abort BEFORE stopping the HTTP listener or child!
        let err = srv
            .try_stop_for_self_replace()
            .expect_err("non-forced self-replace must abort when live child is not handoff-ready");
        assert!(
            err.contains("no Unix control socket") || err.contains("no longer running"),
            "unexpected deferral reason: {err}"
        );
        assert!(
            !srv.restart_requested(),
            "aborted self-replace must clear restart_requested so Studio keeps serving"
        );
        assert!(!srv.stopped, "HTTP listener must remain alive");
        assert!(
            srv.operator.is_running("live"),
            "running child must NOT be stopped when self-replace aborts"
        );

        // Verify the HTTP listener is genuinely still serving requests!
        let agent = ureq::AgentBuilder::new()
            .try_proxy_from_env(false)
            .timeout(Duration::from_secs(2))
            .build();
        let resp = agent
            .get(&format!("http://{}/api/v1/studio/info", srv.addr()))
            .call()
            .expect("Studio HTTP listener must still respond after aborted self-replace");
        assert_eq!(resp.status(), 200);

        srv.stop();
    }
}
