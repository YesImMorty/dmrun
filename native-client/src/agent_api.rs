//! Fine-grained headless GPU HTTP/JSON Agent Control API (`--agent-api <port>`) for autonomous QA players.
//!
//! Exposes a loopback-only (`127.0.0.1:<port>`) HTTP/1.1 JSON control plane that drives the real
//! `DmrunApp` + `WgpuCompositor` + `egui_wgpu::Renderer` + `LauncherState` + `WorkspaceState` +
//! `WebViewHost` + `AudioHost` + `AssetManager` + `WsHandle` pipeline with ZERO OS windows.

use crate::audio::{AcousticTelemetry, AudioEngine, AudioHost};
use crate::protocol::{App, DecodedView, PromptMsg, ScreenObjRow};
use crate::render::{GpuBackendInfo, RenderTelemetry};
use crate::scene::{
    AssetManager, CameraFollow, DecodedSpriteSheet, DrawOp, LogicalVec2, PLANE_MASTER,
    apply_color_matrix_rgba,
    camera::{build_hit_test_ops, hit_test},
    dir_to_slot, is_secondary_map_screen_loc, lookup_state, parse_color, parse_screen_positions,
    select_frame_index_with_loop,
};
use crate::ui::chat_html::{ChatEntry, ChatSegment, ChatSemantic, parse_chat_html};
use crate::ui::motion::ToastSeverity;
use crate::ui::workspace::{SideTab, WorkspaceState};
use crate::webview::WebViewHost;
use dmrun_client_core::scene_math::Transform2D;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

const MAX_HTTP_HEADER_BYTES: usize = 64 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 4 * 1024 * 1024;
const MAX_VISIBLE_ATOMS: usize = 250;
const RESERVED_NEARBY_TURFS: usize = 25;
const MAX_CHAT_TAIL: usize = 40;
const MAX_VERBS_RETURNED: usize = 400;
const MAX_STAT_SAMPLE_LINES: usize = 30;
const MAX_RECENT_TOASTS: usize = 10;
pub const MAX_EVENTS_TIMEOUT_MS: u64 = 5_000;
pub const DEFAULT_EVENTS_TIMEOUT_MS: u64 = 2_000;
pub const MAX_BATCH_ACTIONS: usize = 64;

// ── Minimal HTTP/1.1 Request / Response Codec ────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl HttpRequest {
    pub fn query_param(&self, key: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub status_text: &'static str,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn json<T: Serialize>(status: u16, payload: &T) -> Self {
        let body = serde_json::to_vec(payload)
            .unwrap_or_else(|e| format!(r#"{{"ok":false,"error":"serialize error: {e}"}}"#).into_bytes());
        Self {
            status,
            status_text: status_reason(status),
            content_type: "application/json; charset=utf-8",
            body,
        }
    }

    pub fn error(status: u16, message: impl Into<String>) -> Self {
        Self::json(status, &json!({ "ok": false, "error": message.into() }))
    }

    pub fn png(bytes: Vec<u8>) -> Self {
        Self {
            status: 200,
            status_text: "OK",
            content_type: "image/png",
            body: bytes,
        }
    }

    pub fn no_content() -> Self {
        Self {
            status: 204,
            status_text: "No Content",
            content_type: "text/plain; charset=utf-8",
            body: Vec::new(),
        }
    }

    pub fn to_wire_bytes(&self) -> Vec<u8> {
        let head = format!(
            "HTTP/1.1 {} {}\r\n\
             Content-Type: {}\r\n\
             Content-Length: {}\r\n\
             Access-Control-Allow-Origin: *\r\n\
             Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
             Access-Control-Allow-Headers: Content-Type\r\n\
             Connection: close\r\n\r\n",
            self.status,
            self.status_text,
            self.content_type,
            self.body.len()
        );
        let mut out = Vec::with_capacity(head.len() + self.body.len());
        out.extend_from_slice(head.as_bytes());
        out.extend_from_slice(&self.body);
        out
    }
}

fn status_reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Unknown",
    }
}

/// Percent-decode a URL query component (`+` -> space, `%XX` -> raw byte).
pub fn url_decode_component(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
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

/// RFC 3986 percent-encode a URL query component (UTF-8 bytes outside unreserved `A-Z a-z 0-9 - _ . ~`).
pub fn url_encode_component(raw: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(raw.len());
    for &b in raw.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

/// Format an exact TG/SPLURT TGUI `act` topic href:
/// `?tgui=1&window_id=<id>&type=act/<action>&payload=<url_encoded_json>`.
pub fn build_tgui_act_topic(
    window_id: &str,
    action: &str,
    params: Option<&Value>,
) -> Result<String, String> {
    let win = window_id.trim();
    if win.is_empty() {
        return Err("window_id cannot be empty".to_string());
    }
    let act_raw = action.trim();
    let act_name = act_raw.strip_prefix("act/").unwrap_or(act_raw).trim();
    if act_name.is_empty() {
        return Err("action cannot be empty".to_string());
    }
    let payload_val = match params {
        Some(v) if !v.is_null() => v.clone(),
        _ => json!({}),
    };
    let payload_json = serde_json::to_string(&payload_val)
        .map_err(|e| format!("Failed serializing tgui_act params: {e}"))?;
    Ok(format!(
        "?tgui=1&window_id={}&type=act/{}&payload={}",
        url_encode_component(win),
        url_encode_component(act_name),
        url_encode_component(&payload_json),
    ))
}

/// Parse `a=1&b=hello%20world` into decoded `(key, value)` pairs.
pub fn parse_query_params(query: &str) -> Vec<(String, String)> {
    if query.is_empty() {
        return Vec::new();
    }
    query
        .split('&')
        .filter(|part| !part.is_empty())
        .map(|part| match part.split_once('=') {
            Some((k, v)) => (url_decode_component(k), url_decode_component(v)),
            None => (url_decode_component(part), String::new()),
        })
        .collect()
}

/// Parse one HTTP/1.x request from `buf`.
///
/// Returns `Ok(None)` when more bytes are required, `Ok(Some((req, consumed)))` on a complete
/// request, or `Err(msg)` on malformed syntax or oversized headers/body.
pub fn parse_http_request(buf: &[u8]) -> Result<Option<(HttpRequest, usize)>, String> {
    let Some(header_end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
        if buf.len() > MAX_HTTP_HEADER_BYTES {
            return Err("HTTP headers exceed maximum size".to_string());
        }
        return Ok(None);
    };
    let head_bytes = &buf[..header_end];
    let head_str = std::str::from_utf8(head_bytes)
        .map_err(|_| "Invalid UTF-8 in HTTP request headers".to_string())?;
    let mut lines = head_str.split("\r\n");
    let request_line = lines
        .next()
        .ok_or_else(|| "Empty HTTP request line".to_string())?;
    let mut req_parts = request_line.split_whitespace();
    let method = req_parts
        .next()
        .ok_or_else(|| "Missing HTTP method".to_string())?
        .to_ascii_uppercase();
    let target = req_parts
        .next()
        .ok_or_else(|| "Missing HTTP target".to_string())?;
    let _version = req_parts
        .next()
        .ok_or_else(|| "Missing HTTP version".to_string())?;

    let (raw_path, raw_query) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target, ""),
    };
    let path = url_decode_component(raw_path);
    let query = parse_query_params(raw_query);

    let mut headers = HashMap::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        if let Some((name, val)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), val.trim().to_string());
        }
    }

    let content_length: usize = match headers.get("content-length") {
        Some(raw) => raw
            .parse::<usize>()
            .map_err(|_| format!("Invalid Content-Length header: '{raw}'"))?,
        None => 0,
    };
    if content_length > MAX_HTTP_BODY_BYTES {
        return Err(format!(
            "HTTP body too large ({content_length} > {MAX_HTTP_BODY_BYTES} bytes)"
        ));
    }

    let body_start = header_end + 4;
    let total_len = body_start + content_length;
    if buf.len() < total_len {
        return Ok(None);
    }
    let body = buf[body_start..total_len].to_vec();
    Ok(Some((
        HttpRequest {
            method,
            path,
            query,
            headers,
            body,
        },
        total_len,
    )))
}

// ── Agent Command Payloads & Routing ─────────────────────────────────────────

#[derive(Debug, Clone, Deserialize)]
pub struct ScreenshotPayload {
    #[serde(default)]
    pub out: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConnectPayload {
    pub url: String,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub session_token: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub wait_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct StepPayload {
    #[serde(default)]
    pub frames: Option<u32>,
    #[serde(default)]
    pub wait_ms: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct KeyPayload {
    pub action: String,
    pub key: String,
    #[serde(default)]
    pub hold_ms: Option<u64>,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MousePayload {
    pub action: String,
    pub x: f32,
    pub y: f32,
    #[serde(default)]
    pub to_x: Option<f32>,
    #[serde(default)]
    pub to_y: Option<f32>,
    #[serde(default)]
    pub dx: Option<f32>,
    #[serde(default)]
    pub dy: Option<f32>,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub button: Option<String>,
    #[serde(default)]
    pub mid_screenshot: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ClickAtomPayload {
    pub id: u64,
    #[serde(default)]
    pub button: Option<String>,
    #[serde(default)]
    pub double: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DragAtomPayload {
    pub from_id: u64,
    pub to_id: u64,
    #[serde(default)]
    pub button: Option<String>,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub mid_screenshot: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CommandPayload {
    pub text: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TopicPayload {
    pub href: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TguiActPayload {
    pub window_id: String,
    pub action: String,
    #[serde(default)]
    pub params: Option<Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PromptReplyPayload {
    #[serde(default)]
    pub id: Option<u64>,
    #[serde(default)]
    pub value: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UiPayload {
    pub action: String,
    #[serde(default)]
    pub value: Option<Value>,
}

/// Tagged sequential action executed inside `POST /batch`.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BatchAction {
    Key(KeyPayload),
    ClickAtom(ClickAtomPayload),
    DragAtom(DragAtomPayload),
    Mouse(MousePayload),
    Command(CommandPayload),
    Topic(TopicPayload),
    TguiAct(TguiActPayload),
    PromptReply(PromptReplyPayload),
    Step(StepPayload),
}

#[derive(Debug, Clone, Deserialize)]
pub struct BatchPayload {
    pub actions: Vec<BatchAction>,
    #[serde(default)]
    pub stop_on_error: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventsQuery {
    pub since_rev: Option<u64>,
    pub since_chat: Option<usize>,
    pub since_prompt: Option<u64>,
    pub since_tgui: Option<u64>,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone)]
pub enum AgentCommand {
    Health,
    GetState {
        compact: bool,
        since_chat: Option<usize>,
    },
    WaitEvents(EventsQuery),
    GetWebView { id: Option<String> },
    Screenshot { out: Option<PathBuf> },
    Connect(ConnectPayload),
    Step(StepPayload),
    Key(KeyPayload),
    Mouse(MousePayload),
    ClickAtom(ClickAtomPayload),
    DragAtom(DragAtomPayload),
    Command(CommandPayload),
    Topic(TopicPayload),
    TguiAct(TguiActPayload),
    PromptReply(PromptReplyPayload),
    Ui(UiPayload),
    Batch(BatchPayload),
    Shutdown,
}

pub struct AgentRequest {
    pub command: AgentCommand,
    pub reply: mpsc::SyncSender<HttpResponse>,
}

fn parse_json_body<T: for<'de> Deserialize<'de>>(body: &[u8]) -> Result<T, HttpResponse> {
    if body.is_empty() {
        return Err(HttpResponse::error(400, "Request body must be valid JSON"));
    }
    serde_json::from_slice(body)
        .map_err(|e| HttpResponse::error(400, format!("Invalid JSON body: {e}")))
}

fn parse_optional_json_body<T: for<'de> Deserialize<'de> + Default>(
    body: &[u8],
) -> Result<T, HttpResponse> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(T::default());
    }
    serde_json::from_slice(body)
        .map_err(|e| HttpResponse::error(400, format!("Invalid JSON body: {e}")))
}

/// Route a parsed `HttpRequest` into a typed `AgentCommand` (or immediate HTTP error response).
pub fn route_request(req: &HttpRequest) -> Result<AgentCommand, HttpResponse> {
    if req.method == "OPTIONS" {
        return Err(HttpResponse::no_content());
    }
    let path = req.path.trim_end_matches('/');
    let path = if path.is_empty() { "/" } else { path };

    match (req.method.as_str(), path) {
        ("GET", "/health") => Ok(AgentCommand::Health),
        ("GET", "/state") => {
            let compact = req.query_param("compact").is_some_and(|v| {
                matches!(
                    v.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes"
                )
            });
            let since_chat = req
                .query_param("since_chat")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|raw| {
                    raw.parse::<usize>().map_err(|_| {
                        HttpResponse::error(400, format!("Invalid since_chat parameter: '{raw}'"))
                    })
                })
                .transpose()?;
            Ok(AgentCommand::GetState {
                compact,
                since_chat,
            })
        }
        ("GET", "/events") => {
            let since_rev = req
                .query_param("since_rev")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|raw| {
                    raw.parse::<u64>().map_err(|_| {
                        HttpResponse::error(400, format!("Invalid since_rev parameter: '{raw}'"))
                    })
                })
                .transpose()?;
            let since_chat = req
                .query_param("since_chat")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|raw| {
                    raw.parse::<usize>().map_err(|_| {
                        HttpResponse::error(400, format!("Invalid since_chat parameter: '{raw}'"))
                    })
                })
                .transpose()?;
            let since_prompt = req
                .query_param("since_prompt")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|raw| {
                    raw.parse::<u64>().map_err(|_| {
                        HttpResponse::error(400, format!("Invalid since_prompt parameter: '{raw}'"))
                    })
                })
                .transpose()?;
            let since_tgui = req
                .query_param("since_tgui")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|raw| {
                    let clean = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X"));
                    if let Some(hex) = clean {
                        u64::from_str_radix(hex, 16)
                    } else if raw.len() == 16 && raw.bytes().all(|b| b.is_ascii_hexdigit()) {
                        u64::from_str_radix(raw, 16)
                    } else {
                        raw.parse::<u64>()
                            .or_else(|_| u64::from_str_radix(raw, 16))
                    }
                    .map_err(|_| {
                        HttpResponse::error(400, format!("Invalid since_tgui parameter: '{raw}'"))
                    })
                })
                .transpose()?;
            let timeout_ms = match req
                .query_param("timeout_ms")
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(raw) => raw
                    .parse::<u64>()
                    .map_err(|_| {
                        HttpResponse::error(400, format!("Invalid timeout_ms parameter: '{raw}'"))
                    })?
                    .min(MAX_EVENTS_TIMEOUT_MS),
                None => DEFAULT_EVENTS_TIMEOUT_MS,
            };
            Ok(AgentCommand::WaitEvents(EventsQuery {
                since_rev,
                since_chat,
                since_prompt,
                since_tgui,
                timeout_ms,
            }))
        }
        ("GET", "/webview") => {
            let id = req
                .query_param("id")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            Ok(AgentCommand::GetWebView { id })
        }
        ("GET", "/screenshot") => {
            let out = req
                .query_param("out")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from);
            Ok(AgentCommand::Screenshot { out })
        }
        ("POST", "/screenshot") => {
            let out = if req.body.iter().all(u8::is_ascii_whitespace) {
                req.query_param("out")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
            } else {
                let payload: ScreenshotPayload = parse_json_body(&req.body)?;
                payload
                    .out
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
            };
            Ok(AgentCommand::Screenshot { out })
        }
        ("POST", "/connect") => Ok(AgentCommand::Connect(parse_json_body(&req.body)?)),
        ("POST", "/step") => Ok(AgentCommand::Step(parse_optional_json_body(&req.body)?)),
        ("POST", "/key") => Ok(AgentCommand::Key(parse_json_body(&req.body)?)),
        ("POST", "/mouse") => Ok(AgentCommand::Mouse(parse_json_body(&req.body)?)),
        ("POST", "/click_atom") => Ok(AgentCommand::ClickAtom(parse_json_body(&req.body)?)),
        ("POST", "/drag_atom") => Ok(AgentCommand::DragAtom(parse_json_body(&req.body)?)),
        ("POST", "/command") => Ok(AgentCommand::Command(parse_json_body(&req.body)?)),
        ("POST", "/topic") => Ok(AgentCommand::Topic(parse_json_body(&req.body)?)),
        ("POST", "/tgui_act") => Ok(AgentCommand::TguiAct(parse_json_body(&req.body)?)),
        ("POST", "/prompt_reply") => Ok(AgentCommand::PromptReply(parse_json_body(&req.body)?)),
        ("POST", "/ui") => Ok(AgentCommand::Ui(parse_json_body(&req.body)?)),
        ("POST", "/batch") => {
            let payload: BatchPayload = parse_json_body(&req.body)?;
            if payload.actions.len() > MAX_BATCH_ACTIONS {
                return Err(HttpResponse::error(
                    400,
                    format!(
                        "Batch exceeds maximum of {MAX_BATCH_ACTIONS} actions (got {})",
                        payload.actions.len()
                    ),
                ));
            }
            Ok(AgentCommand::Batch(payload))
        }
        ("POST", "/shutdown") => Ok(AgentCommand::Shutdown),
        (_, "/state" | "/events" | "/health" | "/webview") => {
            Err(HttpResponse::error(405, "Method Not Allowed (use GET)"))
        }
        (
            _,
            "/connect" | "/step" | "/key" | "/mouse" | "/click_atom" | "/drag_atom" | "/command"
            | "/topic" | "/tgui_act" | "/prompt_reply" | "/ui" | "/batch" | "/shutdown",
        ) => Err(HttpResponse::error(405, "Method Not Allowed (use POST)")),
        (_, "/screenshot") => Err(HttpResponse::error(
            405,
            "Method Not Allowed (use GET or POST)",
        )),
        _ => Err(HttpResponse::error(
            404,
            format!("Unknown endpoint: {} {}", req.method, req.path),
        )),
    }
}

// ── Loopback Background HTTP Listener ────────────────────────────────────────

pub struct AgentApiServer {
    port: u16,
    shutdown: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
}

impl AgentApiServer {
    /// Bind strictly to `127.0.0.1:<port>` and start forwarding requests to the returned channel.
    pub fn bind(port: u16) -> Result<(Self, mpsc::Receiver<AgentRequest>), String> {
        let listener = TcpListener::bind(("127.0.0.1", port))
            .map_err(|e| format!("Failed to bind --agent-api on 127.0.0.1:{port}: {e}"))?;
        let bound_port = listener
            .local_addr()
            .map_err(|e| format!("Failed reading bound --agent-api address: {e}"))?
            .port();
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("Failed configuring --agent-api listener: {e}"))?;

        let (tx, rx) = mpsc::channel::<AgentRequest>();
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_bg = Arc::clone(&shutdown);

        let handle = std::thread::Builder::new()
            .name("dmrun-agent-api".to_string())
            .spawn(move || {
                while !shutdown_bg.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _peer)) => {
                            let tx_conn = tx.clone();
                            let _ = std::thread::Builder::new()
                                .name("dmrun-agent-conn".to_string())
                                .spawn(move || {
                                    handle_http_connection(stream, tx_conn);
                                });
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        Err(err) => {
                            if !shutdown_bg.load(Ordering::Relaxed) {
                                tracing::warn!("agent-api accept error: {err}");
                            }
                            std::thread::sleep(Duration::from_millis(20));
                        }
                    }
                }
            })
            .map_err(|e| format!("Failed spawning agent-api thread: {e}"))?;

        Ok((
            Self {
                port: bound_port,
                shutdown,
                accept_thread: Some(handle),
            },
            rx,
        ))
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn stop(mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for AgentApiServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
    }
}

fn handle_http_connection(mut stream: TcpStream, tx: mpsc::Sender<AgentRequest>) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));

    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let mut sent_continue = false;

    let req = loop {
        match parse_http_request(&buf) {
            Ok(Some((req, _))) => break req,
            Ok(None) => {
                // Handle `Expect: 100-continue` for curl / Python clients sending larger bodies.
                if !sent_continue {
                    if let Some(hend) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        if let Ok(head) = std::str::from_utf8(&buf[..hend]) {
                            if head.to_ascii_lowercase().contains("expect: 100-continue") {
                                let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
                                let _ = stream.flush();
                                sent_continue = true;
                            }
                        }
                    }
                }
                match stream.read(&mut chunk) {
                    Ok(0) => {
                        if buf.is_empty() {
                            return;
                        }
                        let resp = HttpResponse::error(400, "Incomplete HTTP request");
                        let _ = stream.write_all(&resp.to_wire_bytes());
                        return;
                    }
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    Err(e) => {
                        let resp = HttpResponse::error(400, format!("Socket read error: {e}"));
                        let _ = stream.write_all(&resp.to_wire_bytes());
                        return;
                    }
                }
            }
            Err(err) => {
                let code = if err.contains("too large") { 413 } else { 400 };
                let resp = HttpResponse::error(code, err);
                let _ = stream.write_all(&resp.to_wire_bytes());
                return;
            }
        }
    };

    let response = match route_request(&req) {
        Err(immediate) => immediate,
        Ok(command) => {
            let (reply_tx, reply_rx) = mpsc::sync_channel::<HttpResponse>(1);
            if tx
                .send(AgentRequest {
                    command,
                    reply: reply_tx,
                })
                .is_err()
            {
                HttpResponse::error(503, "Headless client loop is shutting down")
            } else {
                match reply_rx.recv_timeout(Duration::from_secs(45)) {
                    Ok(resp) => resp,
                    Err(_) => HttpResponse::error(503, "Timed out waiting for headless GPU loop"),
                }
            }
        }
    };

    let _ = stream.write_all(&response.to_wire_bytes());
    let _ = stream.flush();
}

// ── Coordinate Projection & Target Resolution ────────────────────────────────

/// Project logical BYOND viewport coordinates (`+X` right, `+Y` up, `(0, 0)` bottom-left)
/// into exact logical egui screen coordinates inside `map_rect = [min_x, min_y, width, height]`.
pub fn logical_to_map_screen(
    map_rect: [f32; 4],
    view_size: [f32; 2],
    logical_x: f32,
    logical_y: f32,
) -> [f32; 2] {
    let [min_x, min_y, rect_w, rect_h] = map_rect;
    let vw = view_size[0].max(1.0);
    let vh = view_size[1].max(1.0);
    let sx = min_x + (logical_x / vw) * rect_w;
    let sy = (min_y + rect_h) - (logical_y / vh) * rect_h;
    [sx, sy]
}

/// Project a world tile `(wx, wy)` plus pixel offset `(px, py)` and optional active glide for
/// `atom_id` into exact logical egui screen coordinates inside `map_rect`.
#[allow(clippy::too_many_arguments)]
pub fn world_to_map_screen(
    map_rect: [f32; 4],
    camera: &CameraFollow,
    wx: i32,
    wy: i32,
    px: f32,
    py: f32,
    atom_id: Option<u64>,
    now_ms: f64,
) -> [f32; 2] {
    let log = camera.logical_view_size();
    let cam = camera.camera_offset(now_ms);
    let [gx, gy] = atom_id.map_or([0.0, 0.0], |id| camera.atom_offset(id, now_ms));
    let lx = ((wx - (camera.cx - camera.rx)) as f32) * 32.0 + 16.0 + px + gx - cam.x.get();
    let ly = ((wy - (camera.cy - camera.ry)) as f32) * 32.0 + 16.0 + py + gy - cam.y.get();
    logical_to_map_screen(map_rect, [log.x.get(), log.y.get()], lx, ly)
}

/// Project a BYOND HUD `screen_loc` string plus pixel offset `(px, py)` and sprite dimensions
/// `(sprite_w, sprite_h)` into exact logical egui screen coordinates inside `map_rect`.
///
/// Using the sprite's actual dimensions (e.g. `16×16` for mini HUD buttons like `throw/catch`
/// at `EAST-1:28,SOUTH+1:24`) ensures the projected center lands inside the rendered HUD quad
/// instead of overshooting by `+16,+16` onto the world turf behind it.
#[allow(clippy::too_many_arguments)]
pub fn hud_to_map_screen_sized(
    map_rect: [f32; 4],
    camera: &CameraFollow,
    screen_loc: &str,
    px: f32,
    py: f32,
    sprite_w: f32,
    sprite_h: f32,
) -> Option<[f32; 2]> {
    let cols = 2 * camera.rx.max(1) + 1;
    let rows = 2 * camera.ry.max(1) + 1;
    let positions = parse_screen_positions(screen_loc, cols, rows);
    if positions.is_empty() {
        return None;
    }
    let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
    let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
    for [ax, ay] in positions {
        min_x = min_x.min(ax);
        max_x = max_x.max(ax);
        min_y = min_y.min(ay);
        max_y = max_y.max(ay);
    }
    let half_w = if sprite_w.is_finite() && sprite_w > 0.0 {
        sprite_w * 0.5
    } else {
        16.0
    };
    let half_h = if sprite_h.is_finite() && sprite_h > 0.0 {
        sprite_h * 0.5
    } else {
        16.0
    };
    let lx = (min_x + max_x) * 0.5 + half_w + px;
    let ly = (min_y + max_y) * 0.5 + half_h + py;
    let log = camera.logical_view_size();
    Some(logical_to_map_screen(
        map_rect,
        [log.x.get(), log.y.get()],
        lx,
        ly,
    ))
}

/// Project a BYOND HUD `screen_loc` string plus pixel offset `(px, py)` into exact logical egui
/// screen coordinates inside `map_rect` assuming a standard 32×32 HUD sprite. Returns `None` if
/// `screen_loc` does not map onto the primary map viewport.
pub fn hud_to_map_screen(
    map_rect: [f32; 4],
    camera: &CameraFollow,
    screen_loc: &str,
    px: f32,
    py: f32,
) -> Option<[f32; 2]> {
    hud_to_map_screen_sized(map_rect, camera, screen_loc, px, py, 32.0, 32.0)
}

fn collect_app_icon_paths(app: &App, out: &mut Vec<String>) {
    if let Some(icon) = app.i.as_deref().filter(|s| !s.is_empty()) {
        if !out.iter().any(|existing| existing == icon) {
            out.push(icon.to_string());
        }
    }
    if let Some(overlays) = &app.o {
        for child in overlays {
            collect_app_icon_paths(child, out);
        }
    }
    if let Some(underlays) = &app.u {
        for child in underlays {
            collect_app_icon_paths(child, out);
        }
    }
}

/// Collect all icon sheet paths referenced by `target_id` (HUD object or world atom, including
/// overlays and underlays) so callers can pre-warm evicted/cold sheets before hit-testing.
pub fn collect_target_icon_paths(view: &DecodedView, target_id: u64) -> Vec<String> {
    let mut out = Vec::new();
    for scr in &view.screen {
        if scr.id == target_id && (scr.app.f.unwrap_or(0) & PLANE_MASTER) == 0 {
            collect_app_icon_paths(&scr.app, &mut out);
        }
    }
    for atom in &view.atoms {
        if atom.id == target_id || atom.loc == Some(target_id) {
            collect_app_icon_paths(&atom.app, &mut out);
        }
    }
    out
}

/// Scan the active DMI frame of `sheet` for opaque pixels (`alpha > 0` after any color matrices),
/// returning `(opaque_centroid_local, opaque_pixel_coords)` in BYOND bottom-up icon-local space.
fn scan_opaque_frame_pixels(
    sheet: &DecodedSpriteSheet,
    state: &str,
    dir: u8,
    moving: bool,
    time_ds: f64,
    flick_elapsed_ds: Option<f64>,
    colors: &[crate::protocol::WireColor],
    extra_colors: &[&[crate::protocol::WireColor]],
) -> Option<([f32; 2], Vec<(u32, u32)>)> {
    let frame_slot = if sheet.meta.states.is_empty() {
        0
    } else {
        let st = lookup_state(&sheet.meta, state, moving)?;
        let dir_slot = dir_to_slot(dir, st.dirs);
        let fidx = select_frame_index_with_loop(st, time_ds, flick_elapsed_ds);
        st.first_frame + fidx * usize::from(st.dirs.max(1)) + dir_slot
    };

    let w = sheet.meta.width.max(1);
    let h = sheet.meta.height.max(1);
    let cols = (sheet.width / w).max(1) as usize;
    let cell_x = (frame_slot % cols) as u32 * w;
    let cell_y = (frame_slot / cols) as u32 * h;
    let step = (w.max(h) / 64).max(1);

    let mut mats = Vec::new();
    for c in colors {
        if let Some(m) = parse_color(c) {
            mats.push(m);
        }
    }
    for slice in extra_colors {
        for c in *slice {
            if let Some(m) = parse_color(c) {
                mats.push(m);
            }
        }
    }

    let mut sum_x = 0.0_f64;
    let mut sum_y = 0.0_f64;
    let mut pixels = Vec::new();
    let mut iy = 0u32;
    while iy < h {
        let px_y = cell_y + (h.saturating_sub(1)).saturating_sub(iy);
        if px_y < sheet.height {
            let mut ix = 0u32;
            while ix < w {
                let px_x = cell_x + ix;
                if px_x < sheet.width {
                    let idx = ((px_y * sheet.width + px_x) * 4) as usize;
                    if idx + 3 < sheet.rgba.len() {
                        let mut pixel = [
                            sheet.rgba[idx],
                            sheet.rgba[idx + 1],
                            sheet.rgba[idx + 2],
                            sheet.rgba[idx + 3],
                        ];
                        for mat in &mats {
                            apply_color_matrix_rgba(&mut pixel, mat);
                        }
                        if pixel[3] > 0 {
                            sum_x += f64::from(ix) + 0.5;
                            sum_y += f64::from(iy) + 0.5;
                            pixels.push((ix, iy));
                        }
                    }
                }
                ix += step;
            }
        }
        iy += step;
    }

    if pixels.is_empty() {
        return None;
    }
    let count = pixels.len() as f64;
    Some(([(sum_x / count) as f32, (sum_y / count) as f32], pixels))
}

/// Project a HUD screen object to its best clickable egui screen coordinates using actual decoded
/// sprite dimensions and (when `mouse_opacity == 1` and loaded) the opaque pixel centroid.
fn hud_screen_obj_map_pos(
    map_rect: [f32; 4],
    camera: &CameraFollow,
    scr: &ScreenObjRow,
    assets: Option<&AssetManager>,
    time_ds: f64,
) -> Option<[f32; 2]> {
    let cols = 2 * camera.rx.max(1) + 1;
    let rows = 2 * camera.ry.max(1) + 1;
    let positions = parse_screen_positions(&scr.screen_loc, cols, rows);
    if positions.is_empty() {
        return None;
    }
    let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
    let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
    for [ax, ay] in positions {
        min_x = min_x.min(ax);
        max_x = max_x.max(ax);
        min_y = min_y.min(ay);
        max_y = max_y.max(ay);
    }
    let px = scr.app.x.unwrap_or(0.0) + scr.app.w.unwrap_or(0.0);
    let py = scr.app.y.unwrap_or(0.0) + scr.app.z.unwrap_or(0.0);

    let mut local_center = [16.0_f32, 16.0_f32];
    if let (Some(assets), Some(icon)) = (assets, scr.app.i.as_deref().filter(|s| !s.is_empty())) {
        if let Some(sheet) = assets.get_or_request(icon) {
            local_center = [
                sheet.meta.width as f32 * 0.5,
                sheet.meta.height as f32 * 0.5,
            ];
            if scr.app.m.unwrap_or(1) == 1 {
                let state = scr.app.s.as_deref().unwrap_or("");
                let dir = scr.app.d.unwrap_or(2);
                let colors: Vec<_> = scr.app.c.iter().cloned().collect();
                if let Some((centroid, _)) =
                    scan_opaque_frame_pixels(&sheet, state, dir, false, time_ds, None, &colors, &[])
                {
                    local_center = centroid;
                }
            }
        }
    }

    let [mut off_x, mut off_y] = local_center;
    if let Some(tr) = scr.app.tr {
        let half_w = assets
            .and_then(|a| scr.app.i.as_deref().and_then(|i| a.get_or_request(i)))
            .map_or(16.0, |s| s.meta.width as f32 * 0.5);
        let half_h = assets
            .and_then(|a| scr.app.i.as_deref().and_then(|i| a.get_or_request(i)))
            .map_or(16.0, |s| s.meta.height as f32 * 0.5);
        let [tx, ty] = Transform2D(tr).transform_point(off_x - half_w, off_y - half_h);
        off_x = half_w + tx;
        off_y = half_h + ty;
    }

    let lx = (min_x + max_x) * 0.5 + off_x + px;
    let ly = (min_y + max_y) * 0.5 + off_y + py;
    let log = camera.logical_view_size();
    Some(logical_to_map_screen(
        map_rect,
        [log.x.get(), log.y.get()],
        lx,
        ly,
    ))
}

/// Forward-transform an icon-local `(local_x, local_y)` point of `op` into logical viewport
/// coordinates, mirroring `hit_test`'s inverse transform and `KEEP_TOGETHER` group anchor chain.
#[allow(clippy::too_many_arguments)]
fn op_local_to_logical(
    op: &DrawOp,
    ops: &[DrawOp],
    anchor_chain: &[usize],
    camera: &CameraFollow,
    assets: &AssetManager,
    now_ms: f64,
    time_ds: f64,
    icon_w: f32,
    icon_h: f32,
    local_x: f32,
    local_y: f32,
) -> [f32; 2] {
    let [ox, oy] = camera.sprite_logical_pos_at(op, now_ms, time_ds);
    let [mut wx, mut wy] = if let Some(tr) = op.transform {
        let half_w = icon_w * 0.5;
        let half_h = icon_h * 0.5;
        let [tx, ty] = Transform2D(tr).transform_point(local_x - half_w, local_y - half_h);
        [ox + half_w + tx, oy + half_h + ty]
    } else {
        [ox + local_x, oy + local_y]
    };

    // Unwind in reverse of hit_test: apply enclosing group transforms innermost -> outermost.
    for &anchor_idx in anchor_chain {
        let anchor = &ops[anchor_idx];
        if let Some(gtr) = anchor.transform {
            let pivot_pos = camera.sprite_logical_pos_at(anchor, now_ms, time_ds);
            let (aw, ah) = if !anchor.icon.is_empty() {
                assets
                    .get_or_request(&anchor.icon)
                    .map_or((32.0, 32.0), |s| (s.meta.width as f32, s.meta.height as f32))
            } else {
                (32.0, 32.0)
            };
            let px = pivot_pos[0] + aw * 0.5;
            let py = pivot_pos[1] + ah * 0.5;
            let [tx, ty] = Transform2D(gtr).transform_point(wx - px, wy - py);
            wx = px + tx;
            wy = py + ty;
        }
    }
    [wx, wy]
}

/// Resolve the exact clickable egui screen coordinates for an atom or HUD screen object `target_id`.
///
/// Inspects the target's actual flattened `DrawOp`s (exact sprite dimensions including 16×16 HUD
/// buttons, `screen_loc` pixel offsets like `EAST-1:28,SOUTH+1:24`, overlays, transforms, and
/// per-pixel alpha masks) and verifies the exact `logical_to_map_screen` -> `map_pointer` inverse
/// round-trip against `hit_test()` so clicks never slip through to the turf behind a HUD button.
#[allow(clippy::too_many_arguments)]
pub fn find_clickable_target_screen_pos(
    target_id: u64,
    map_rect: [f32; 4],
    view: &DecodedView,
    camera: &CameraFollow,
    assets: &AssetManager,
    now_ms: f64,
    time_ds: f64,
) -> Option<[f32; 2]> {
    let log = camera.logical_view_size();
    let log_arr = [log.x.get(), log.y.get()];

    if map_rect[2] > 1.0 && map_rect[3] > 1.0 {
        let ops = build_hit_test_ops(view);
        let mut anchors: HashMap<u64, usize> = HashMap::new();
        for (idx, op) in ops.iter().enumerate() {
            if op.group_anchor {
                if let Some(gid) = op.group {
                    anchors.insert(gid, idx);
                }
            }
        }

        // Verify that a logical coordinate round-trips through `logical_to_map_screen` AND the
        // exact inverse formula used by `WorkspaceState::map_pointer` and still hits `target_id`.
        let verify_logical = |lx: f32, ly: f32| -> Option<[f32; 2]> {
            if !lx.is_finite() || !ly.is_finite() || lx < 0.0 || ly < 0.0 || lx >= log_arr[0] || ly >= log_arr[1] {
                return None;
            }
            let [sx, sy] = logical_to_map_screen(map_rect, log_arr, lx, ly);
            let inv_x = ((sx - map_rect[0]) / map_rect[2]) * log_arr[0];
            let inv_y = ((map_rect[1] + map_rect[3] - sy) / map_rect[3]) * log_arr[1];
            if !inv_x.is_finite()
                || !inv_y.is_finite()
                || inv_x < 0.0
                || inv_y < 0.0
                || inv_x >= log_arr[0]
                || inv_y >= log_arr[1]
            {
                return None;
            }
            hit_test(
                &ops,
                camera,
                LogicalVec2::new(inv_x, inv_y),
                now_ms,
                time_ds,
                |p| assets.get_or_request(p),
            )
            .filter(|h| h.id == target_id)
            .map(|_| [sx, sy])
        };

        // Walk flattened draw ops front-to-back so frontmost/HUD ops for `target_id` are probed first.
        for op in ops.iter().rev() {
            if op.group_anchor || op.mouse_opacity == 0 || op.alpha <= 0.0 {
                continue;
            }
            if op.target.as_deref().is_some_and(|rt| rt.starts_with('*')) {
                continue;
            }
            if op.icon.is_empty() && op.mouse_opacity != 2 {
                continue;
            }
            if op.hit_id.unwrap_or(op.id) != target_id {
                continue;
            }

            let mut chain = Vec::new();
            if !anchors.is_empty() {
                if let Some(mut gid) = op.group {
                    while let Some(&anchor_idx) = anchors.get(&gid) {
                        chain.push(anchor_idx);
                        if chain.len() >= 16 {
                            break;
                        }
                        match ops[anchor_idx].parent_group {
                            Some(p) => gid = p,
                            None => break,
                        }
                    }
                }
            }

            let sheet = if !op.icon.is_empty() {
                assets.get_or_request(&op.icon)
            } else {
                None
            };
            let (icon_w, icon_h) = sheet
                .as_ref()
                .map_or((32.0, 32.0), |s| (s.meta.width as f32, s.meta.height as f32));

            let test_local = |local_x: f32, local_y: f32| -> Option<[f32; 2]> {
                let [lx, ly] = op_local_to_logical(
                    op, &ops, &chain, camera, assets, now_ms, time_ds, icon_w, icon_h, local_x,
                    local_y,
                );
                verify_logical(lx, ly)
            };

            // 1. Fast path: true geometric center of the sprite (`w/2, h/2`, e.g. `(8, 8)` for 16×16).
            if let Some(hit_pos) = test_local(icon_w * 0.5, icon_h * 0.5) {
                return Some(hit_pos);
            }

            // 2. Exact decoded-frame alpha mask scan (handles 16×16 buttons embedded inside 32×32
            //    DMIs, corner/offset icons, hollow silhouettes, and partially occluded sprites).
            if let Some(sheet) = sheet.as_ref() {
                let moving = !op.screen && camera.is_atom_moving(op.id, now_ms);
                let anchor_color_slices: Vec<&[crate::protocol::WireColor]> = chain
                    .iter()
                    .rev()
                    .map(|&idx| ops[idx].colors.as_slice())
                    .collect();
                if let Some(([cx, cy], mut opaque)) = scan_opaque_frame_pixels(
                    sheet,
                    &op.state,
                    op.dir,
                    moving,
                    time_ds,
                    op.flick_elapsed_ds,
                    &op.colors,
                    &anchor_color_slices,
                ) {
                    // Try exact opaque pixel centroid (snapped to pixel center for ±0.5px safety).
                    let c_px = cx.floor().clamp(0.0, icon_w - 1.0) + 0.5;
                    let c_py = cy.floor().clamp(0.0, icon_h - 1.0) + 0.5;
                    if let Some(hit_pos) = test_local(c_px, c_py) {
                        return Some(hit_pos);
                    }
                    // Otherwise probe opaque pixels closest to the centroid first (stays deep inside
                    // the clickable interior rather than grazing transparent borders).
                    opaque.sort_by(|&(ax, ay), &(bx, by)| {
                        let da = (ax as f32 + 0.5 - cx).powi(2) + (ay as f32 + 0.5 - cy).powi(2);
                        let db = (bx as f32 + 0.5 - cx).powi(2) + (by as f32 + 0.5 - cy).powi(2);
                        da.total_cmp(&db)
                    });
                    for (ix, iy) in opaque {
                        if let Some(hit_pos) = test_local(ix as f32 + 0.5, iy as f32 + 0.5) {
                            return Some(hit_pos);
                        }
                    }
                }
            } else if op.mouse_opacity == 2 {
                // Bounding-box hit without decoded sheet: probe interior pixel centers.
                let steps = [0.5_f32, 0.25, 0.75, 0.125, 0.875];
                for &fy in &steps {
                    for &fx in &steps {
                        let lx = (icon_w * fx).floor().clamp(0.0, icon_w - 1.0) + 0.5;
                        let ly = (icon_h * fy).floor().clamp(0.0, icon_h - 1.0) + 0.5;
                        if let Some(hit_pos) = test_local(lx, ly) {
                            return Some(hit_pos);
                        }
                    }
                }
            }
        }
    }

    // Fallback when target exists in view but has no currently hittable pixel (e.g. cold asset or
    // mouse_opacity == 0): project its actual sprite center (using decoded dimensions if known).
    if let Some(scr) = view
        .screen
        .iter()
        .find(|s| s.id == target_id && (s.app.f.unwrap_or(0) & PLANE_MASTER) == 0)
    {
        if let Some(pos) = hud_screen_obj_map_pos(map_rect, camera, scr, Some(assets), time_ds) {
            return Some(pos);
        }
    }

    if let Some(atom) = view.atoms.iter().find(|a| a.id == target_id) {
        let cam = camera.camera_offset(now_ms);
        let [gx, gy] = camera.atom_offset(atom.id, now_ms);
        let px = atom.app.x.unwrap_or(0.0) + atom.app.w.unwrap_or(0.0);
        let py = atom.app.y.unwrap_or(0.0) + atom.app.z.unwrap_or(0.0);
        let (half_w, half_h) = atom
            .app
            .i
            .as_deref()
            .and_then(|p| assets.get_or_request(p))
            .map_or((16.0, 16.0), |s| {
                (s.meta.width as f32 * 0.5, s.meta.height as f32 * 0.5)
            });
        let lx = ((atom.x - (camera.cx - camera.rx)) as f32) * 32.0 + half_w + px + gx
            - cam.x.get();
        let ly = ((atom.y - (camera.cy - camera.ry)) as f32) * 32.0 + half_h + py + gy
            - cam.y.get();
        return Some(logical_to_map_screen(map_rect, log_arr, lx, ly));
    }

    None
}

// ── Key / Pointer Mapping Helpers ────────────────────────────────────────────

/// Map a flexible key string (`"W"`, `"ArrowRight"`, `"Enter"`, `"Space"`, `"F3"`, ...)
/// into `(canonical_byond_key, Option<egui::Key>)`.
pub fn normalize_agent_key(raw: &str) -> (String, Option<egui::Key>) {
    use egui::Key;
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "a" => ("A".into(), Some(Key::A)),
        "b" => ("B".into(), Some(Key::B)),
        "c" => ("C".into(), Some(Key::C)),
        "d" => ("D".into(), Some(Key::D)),
        "e" => ("E".into(), Some(Key::E)),
        "f" => ("F".into(), Some(Key::F)),
        "g" => ("G".into(), Some(Key::G)),
        "h" => ("H".into(), Some(Key::H)),
        "i" => ("I".into(), Some(Key::I)),
        "j" => ("J".into(), Some(Key::J)),
        "k" => ("K".into(), Some(Key::K)),
        "l" => ("L".into(), Some(Key::L)),
        "m" => ("M".into(), Some(Key::M)),
        "n" => ("N".into(), Some(Key::N)),
        "o" => ("O".into(), Some(Key::O)),
        "p" => ("P".into(), Some(Key::P)),
        "q" => ("Q".into(), Some(Key::Q)),
        "r" => ("R".into(), Some(Key::R)),
        "s" => ("S".into(), Some(Key::S)),
        "t" => ("T".into(), Some(Key::T)),
        "u" => ("U".into(), Some(Key::U)),
        "v" => ("V".into(), Some(Key::V)),
        "w" => ("W".into(), Some(Key::W)),
        "x" => ("X".into(), Some(Key::X)),
        "y" => ("Y".into(), Some(Key::Y)),
        "z" => ("Z".into(), Some(Key::Z)),
        "0" | "num0" => ("0".into(), Some(Key::Num0)),
        "1" | "num1" => ("1".into(), Some(Key::Num1)),
        "2" | "num2" => ("2".into(), Some(Key::Num2)),
        "3" | "num3" => ("3".into(), Some(Key::Num3)),
        "4" | "num4" => ("4".into(), Some(Key::Num4)),
        "5" | "num5" => ("5".into(), Some(Key::Num5)),
        "6" | "num6" => ("6".into(), Some(Key::Num6)),
        "7" | "num7" => ("7".into(), Some(Key::Num7)),
        "8" | "num8" => ("8".into(), Some(Key::Num8)),
        "9" | "num9" => ("9".into(), Some(Key::Num9)),
        "arrowup" | "up" | "north" => ("North".into(), Some(Key::ArrowUp)),
        "arrowdown" | "down" | "south" => ("South".into(), Some(Key::ArrowDown)),
        "arrowleft" | "left" | "west" => ("West".into(), Some(Key::ArrowLeft)),
        "arrowright" | "right" | "east" => ("East".into(), Some(Key::ArrowRight)),
        "enter" | "return" => ("Return".into(), Some(Key::Enter)),
        "escape" | "esc" => ("Escape".into(), Some(Key::Escape)),
        "space" | " " => ("Space".into(), Some(Key::Space)),
        "tab" => ("Tab".into(), Some(Key::Tab)),
        "backspace" | "back" => ("Back".into(), Some(Key::Backspace)),
        "delete" | "del" => ("Delete".into(), Some(Key::Delete)),
        "insert" | "ins" => ("Insert".into(), Some(Key::Insert)),
        "home" | "northwest" => ("Northwest".into(), Some(Key::Home)),
        "end" | "southwest" => ("Southwest".into(), Some(Key::End)),
        "pageup" | "northeast" => ("Northeast".into(), Some(Key::PageUp)),
        "pagedown" | "southeast" => ("Southeast".into(), Some(Key::PageDown)),
        "f1" => ("F1".into(), Some(Key::F1)),
        "f2" => ("F2".into(), Some(Key::F2)),
        "f3" => ("F3".into(), Some(Key::F3)),
        "f4" => ("F4".into(), Some(Key::F4)),
        "f5" => ("F5".into(), Some(Key::F5)),
        "f6" => ("F6".into(), Some(Key::F6)),
        "f7" => ("F7".into(), Some(Key::F7)),
        "f8" => ("F8".into(), Some(Key::F8)),
        "f9" => ("F9".into(), Some(Key::F9)),
        "f10" => ("F10".into(), Some(Key::F10)),
        "f11" => ("F11".into(), Some(Key::F11)),
        "f12" => ("F12".into(), Some(Key::F12)),
        "shift" => ("Shift".into(), None),
        "ctrl" | "control" => ("Ctrl".into(), None),
        "alt" => ("Alt".into(), None),
        "-" | "minus" => ("-".into(), Some(Key::Minus)),
        "=" | "equals" => ("=".into(), Some(Key::Equals)),
        "[" => ("[".into(), Some(Key::OpenBracket)),
        "]" => ("]".into(), Some(Key::CloseBracket)),
        ";" => (";".into(), Some(Key::Semicolon)),
        "'" => ("'".into(), Some(Key::Quote)),
        "," => (",".into(), Some(Key::Comma)),
        "." => (".".into(), Some(Key::Period)),
        "/" => ("/".into(), Some(Key::Slash)),
        "\\" => ("\\".into(), Some(Key::Backslash)),
        "`" => ("`".into(), Some(Key::Backtick)),
        _ => (trimmed.to_string(), None),
    }
}

pub fn parse_pointer_button(raw: Option<&str>) -> egui::PointerButton {
    match raw.map(str::trim).unwrap_or("left").to_ascii_lowercase().as_str() {
        "right" | "secondary" => egui::PointerButton::Secondary,
        "middle" => egui::PointerButton::Middle,
        _ => egui::PointerButton::Primary,
    }
}

// ── Perception Snapshot Schema (`GET /state`) ────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct AgentGpuInfo {
    pub adapter_name: String,
    pub backend: String,
    pub device_type: String,
    pub is_software: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentTelemetry {
    pub draw_calls: usize,
    pub sprite_draw_calls: usize,
    pub sprite_instances: usize,
    pub planes: usize,
    pub textures: usize,
    pub atlas_layers: u32,
    pub atlas_max_layers: u32,
    pub atlas_evictions: u64,
    pub frame_cache_hit: bool,
    pub gpu_particles_active: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentPlayerInfo {
    pub mob_id: Option<u64>,
    pub x: i32,
    pub y: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z: Option<i32>,
    pub eye_x: i32,
    pub eye_y: i32,
    pub view_w: i32,
    pub view_h: i32,
    pub view_rev: u64,
    pub server_wt: f64,
    pub server_tl: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentAtomInfo {
    pub id: u64,
    pub name: String,
    pub rank: u8,
    pub x: i32,
    pub y: i32,
    pub screen_x: f32,
    pub screen_y: f32,
    pub icon: String,
    pub state: String,
    pub dir: u8,
    pub has_anim: bool,
    pub mouse_opacity: u8,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentHudInfo {
    pub id: u64,
    pub name: String,
    pub screen_loc: String,
    pub screen_x: Option<f32>,
    pub screen_y: Option<f32>,
    pub icon: String,
    pub state: String,
    pub has_anim: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentTopButtonInfo {
    pub id: String,
    pub label: String,
    pub command: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentLink {
    pub label: String,
    pub href: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentChatEntry {
    pub raw: String,
    pub plain: String,
    pub classes: Vec<String>,
    pub image_count: usize,
    pub links: Vec<AgentLink>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentStatPanel {
    pub name: String,
    pub line_count: usize,
    pub sample_lines: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentPromptInfo {
    pub id: u64,
    pub kind: String,
    pub message: String,
    pub title: String,
    pub choices: Vec<String>,
    pub labels: Vec<String>,
    pub cancelable: bool,
    pub default: Option<String>,
}

impl From<&PromptMsg> for AgentPromptInfo {
    fn from(p: &PromptMsg) -> Self {
        Self {
            id: p.id,
            kind: p.kind.clone(),
            message: p.message.clone(),
            title: p.title.clone(),
            choices: p.choices.clone(),
            labels: p.labels.clone(),
            cancelable: p.cancelable,
            default: p.default.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentWebViewInfo {
    pub id: String,
    pub title: String,
    pub width: f32,
    pub height: f32,
    pub visible: bool,
    pub is_tgui: bool,
    pub tgui_title: Option<String>,
    pub tgui_interface: Option<String>,
    pub tgui_data_preview: Option<String>,
    pub links: Vec<AgentLink>,
    pub text_preview: String,
    pub pending_js_count: usize,
    pub last_js_preview: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentOcclusionSummary {
    pub spatial_cues_total: u64,
    pub occluded_cues_total: u64,
    pub vacuum_cues_total: u64,
    pub listener_in_vacuum: bool,
    pub last_walls_occluded: u32,
    pub last_lowpass_hz: f32,
    pub last_in_vacuum: bool,
}

impl From<AcousticTelemetry> for AgentOcclusionSummary {
    fn from(t: AcousticTelemetry) -> Self {
        Self {
            spatial_cues_total: t.spatial_cues_total,
            occluded_cues_total: t.occluded_cues_total,
            vacuum_cues_total: t.vacuum_cues_total,
            listener_in_vacuum: t.listener_in_vacuum,
            last_walls_occluded: t.last_params.walls_occluded,
            last_lowpass_hz: t.last_params.lowpass_cutoff_hz,
            last_in_vacuum: t.last_params.in_vacuum,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentAudioInfo {
    pub backend: String,
    pub cached_sounds: usize,
    pub active_channels: usize,
    pub occlusion_summary: AgentOcclusionSummary,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentDragInfo {
    pub is_dragging: bool,
    pub active_drag_atom_id: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentToastInfo {
    pub id: u64,
    pub message: String,
    pub severity: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentStateSnapshot {
    pub screen: &'static str,
    pub connected: bool,
    pub connection_status: String,
    pub server_title: String,
    pub rtt_ms: Option<f32>,
    pub fps: f32,
    pub gpu_frame_ms: f32,
    pub render_fps: f32,
    pub theme_dark: bool,
    pub ui_scale: f32,
    pub gpu: AgentGpuInfo,
    pub telemetry: AgentTelemetry,
    pub player: AgentPlayerInfo,
    pub map_rect: [f32; 4],
    pub visible_atoms: Vec<AgentAtomInfo>,
    pub hud_objects: Vec<AgentHudInfo>,
    pub top_buttons: Vec<AgentTopButtonInfo>,
    pub chat_tail: Vec<AgentChatEntry>,
    pub stat_panels: Vec<AgentStatPanel>,
    pub verbs_total: usize,
    pub verbs: Vec<String>,
    pub pending_prompt: Option<AgentPromptInfo>,
    pub webviews: Vec<AgentWebViewInfo>,
    pub audio: AgentAudioInfo,
    pub drag: AgentDragInfo,
    pub settings_open: bool,
    pub perf_hud_open: bool,
    pub active_tab: &'static str,
    pub recent_toasts: Vec<AgentToastInfo>,
}

pub fn toast_severity_label(sev: ToastSeverity) -> &'static str {
    match sev {
        ToastSeverity::Info => "info",
        ToastSeverity::Success => "success",
        ToastSeverity::Warning => "warning",
        ToastSeverity::Error => "error",
    }
}

pub fn side_tab_label(tab: SideTab) -> &'static str {
    match tab {
        SideTab::Chat => "chat",
        SideTab::Status => "status",
        SideTab::Verbs => "verbs",
    }
}

pub fn truncate_utf8(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn chat_semantic_name(sem: ChatSemantic) -> &'static str {
    match sem {
        ChatSemantic::Danger => "danger",
        ChatSemantic::DangerAlert => "userdanger",
        ChatSemantic::Warning => "warning",
        ChatSemantic::Notice => "notice",
        ChatSemantic::Radio => "radio",
        ChatSemantic::Security => "security",
        ChatSemantic::Engineering => "engineering",
        ChatSemantic::Medical => "medical",
        ChatSemantic::Science => "science",
        ChatSemantic::Supply => "supply",
        ChatSemantic::Command => "command",
        ChatSemantic::Service => "service",
        ChatSemantic::Syndie => "syndie",
        ChatSemantic::Centcom => "centcom",
        ChatSemantic::Binary => "binary",
        ChatSemantic::Ooc => "ooc",
        ChatSemantic::Ghost => "ghost",
        ChatSemantic::Admin => "admin",
        ChatSemantic::Mentor => "mentor",
        ChatSemantic::Green => "green",
        ChatSemantic::Purple => "purple",
        ChatSemantic::Rose => "rose",
        ChatSemantic::Clown => "clown",
        ChatSemantic::Say => "say",
        ChatSemantic::Name => "name",
        ChatSemantic::Emote => "emote",
        ChatSemantic::Whisper => "whisper",
    }
}

/// Extract CSS class tokens declared via `class="..."` / `class='...'` in raw HTML.
pub fn extract_html_classes(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lower = html.to_ascii_lowercase();
    let mut offset = 0usize;
    while let Some(rel) = lower[offset..].find("class=") {
        let pos = offset + rel + 6;
        let rest = &html[pos..];
        let trimmed = rest.trim_start();
        let consumed = rest.len() - trimmed.len();
        let val_start = pos + consumed;
        if let Some(quote) = trimmed.chars().next().filter(|c| *c == '"' || *c == '\'') {
            let after_q = &trimmed[1..];
            let end = after_q.find(quote).unwrap_or(after_q.len());
            for tok in after_q[..end].split_ascii_whitespace() {
                if !tok.is_empty() && !out.iter().any(|c| c == tok) {
                    out.push(tok.to_string());
                }
            }
            offset = (val_start + 1 + end + 1).min(html.len());
        } else {
            let end = trimmed
                .find(|c: char| c.is_ascii_whitespace() || c == '>')
                .unwrap_or(trimmed.len());
            let tok = &trimmed[..end];
            if !tok.is_empty() && !out.iter().any(|c| c == tok) {
                out.push(tok.to_string());
            }
            offset = (val_start + end).min(html.len());
        }
    }
    out
}

fn summarize_chat_entry(entry: &ChatEntry) -> AgentChatEntry {
    let mut plain = String::new();
    let mut classes = extract_html_classes(&entry.raw_html);
    let mut links = Vec::new();
    let mut image_count = 0usize;

    for run in &entry.runs {
        plain.push_str(&run.text);
        if let Some(sem) = run.semantic {
            let name = chat_semantic_name(sem);
            if !classes.iter().any(|c| c.eq_ignore_ascii_case(name)) {
                classes.push(name.to_string());
            }
        }
        if let Some(href) = &run.href {
            links.push(AgentLink {
                label: run.text.trim().to_string(),
                href: href.clone(),
            });
        }
    }
    for seg in &entry.segments {
        if let ChatSegment::Image(img) = seg {
            image_count += 1;
            if let Some(href) = &img.href {
                links.push(AgentLink {
                    label: img.alt.clone(),
                    href: href.clone(),
                });
            }
        }
    }

    AgentChatEntry {
        raw: entry.raw_html.clone(),
        plain,
        classes,
        image_count,
        links,
    }
}

/// Build the complete `AgentPlayerInfo` summary for `/state` and `/step`.
pub fn build_player_info(
    view: Option<&DecodedView>,
    camera: &CameraFollow,
    view_rev: u64,
    server_wt: f64,
    server_tl: f64,
) -> AgentPlayerInfo {
    let mob_id = view.and_then(|v| v.mob_id);
    let eye_x = view.map_or(camera.cx, |v| v.cx);
    let eye_y = view.map_or(camera.cy, |v| v.cy);
    let z = view.and_then(|v| v.cz).or(camera.cz);
    let (px, py) = view
        .and_then(|v| {
            let id = v.mob_id?;
            v.atoms.iter().find(|a| a.id == id).map(|a| (a.x, a.y))
        })
        .unwrap_or((eye_x, eye_y));

    let rx = view.map_or(camera.rx, |v| v.rx).max(1);
    let ry = view.map_or(camera.ry, |v| v.ry).max(1);
    AgentPlayerInfo {
        mob_id,
        x: px,
        y: py,
        z,
        eye_x,
        eye_y,
        view_w: 2 * rx + 1,
        view_h: 2 * ry + 1,
        view_rev,
        server_wt,
        server_tl,
    }
}

/// Collect all known webviews in `WebViewHost` with live TGUI metadata & data previews.
fn collect_webviews(
    webview: &WebViewHost,
    known_webview_ids: &[String],
) -> Vec<AgentWebViewInfo> {
    let mut candidates: Vec<String> = Vec::new();
    for id in webview.visible_window_ids() {
        candidates.push(id);
    }
    for id in webview.window_ids() {
        candidates.push(id);
    }
    for id in known_webview_ids {
        candidates.push(id.clone());
    }
    for builtin in [
        "title_browser",
        "nova_title_browser",
        "lobby_menu",
        "escape_menu",
        "browser",
        "browseroutput",
        "statbrowser",
        "asset_cache_browser",
        "Tooltip",
        "tooltip",
        "tgui_say",
    ] {
        candidates.push(builtin.to_string());
    }
    for idx in 1..=16 {
        candidates.push(format!("tgui-window-{idx}"));
    }

    let mut seen_ids = HashSet::<String>::new();
    let mut out = Vec::new();
    for cand in candidates {
        let Some(win) = webview.get(&cand) else {
            continue;
        };
        if !seen_ids.insert(win.id.clone()) {
            continue;
        }
        let sanitized = crate::webview::sanitize_fallback_html(&win.html);
        let plain = parse_chat_html(&sanitized)
            .into_iter()
            .map(|r| r.text)
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let pending_js = webview.pending_js_for(&win.id);
        let last_js_preview = pending_js.last().map(|s| truncate_utf8(s, 240));
        let tgui_data_preview = win
            .tgui_data
            .as_ref()
            .and_then(|v| serde_json::to_string(v).ok())
            .map(|s| truncate_utf8(&s, 800));
        out.push(AgentWebViewInfo {
            id: win.id.clone(),
            title: win.title.clone(),
            width: win.width,
            height: win.height,
            visible: win.visible,
            is_tgui: win.is_tgui,
            tgui_title: win.tgui_title.clone(),
            tgui_interface: win.tgui_interface.clone(),
            tgui_data_preview,
            links: win
                .extracted_links
                .iter()
                .map(|(label, href)| AgentLink {
                    label: label.clone(),
                    href: href.clone(),
                })
                .collect(),
            text_preview: truncate_utf8(&plain, 400),
            pending_js_count: pending_js.len(),
            last_js_preview,
        });
    }
    out
}

/// Collect untruncated webview / TGUI state for `GET /webview` (optionally filtered by window ID).
pub fn collect_webviews_full(
    webview: &WebViewHost,
    known_webview_ids: &[String],
    filter_id: Option<&str>,
) -> Value {
    let mut candidates: Vec<String> = Vec::new();
    if let Some(exact) = filter_id {
        candidates.push(exact.to_string());
    } else {
        for id in webview.visible_window_ids() {
            candidates.push(id);
        }
        for id in webview.window_ids() {
            candidates.push(id);
        }
        for id in known_webview_ids {
            candidates.push(id.clone());
        }
    }
    let mut seen_ids = HashSet::<String>::new();
    let mut out = Vec::new();
    for cand in candidates {
        let Some(win) = webview.get(&cand) else {
            continue;
        };
        if !seen_ids.insert(win.id.clone()) {
            continue;
        }
        let sanitized = crate::webview::sanitize_fallback_html(&win.html);
        let plain = parse_chat_html(&sanitized)
            .into_iter()
            .map(|r| r.text)
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let links: Vec<Value> = win
            .extracted_links
            .iter()
            .map(|(label, href)| json!({ "label": label, "href": href }))
            .collect();
        out.push(json!({
            "id": win.id,
            "title": win.title,
            "width": win.width,
            "height": win.height,
            "visible": win.visible,
            "is_tgui": win.is_tgui,
            "tgui_title": win.tgui_title,
            "tgui_interface": win.tgui_interface,
            "tgui_data": win.tgui_data,
            "links": links,
            "text": truncate_utf8(&plain, 32768),
        }));
    }
    json!({ "ok": true, "webviews": out })
}

/// Build the full `GET /state` JSON perception snapshot from the live headless client subsystems.
///
/// Kept 100% backwards-compatible; calls [`build_state_snapshot_with_assets`] without asset
/// dimension lookup. Live callers with an [`AssetManager`] should call
/// [`build_state_snapshot_with_assets`] so 16×16 HUD buttons project to their exact clickable centers.
#[allow(clippy::too_many_arguments)]
pub fn build_state_snapshot(
    is_workspace: bool,
    workspace: &WorkspaceState,
    fps: f32,
    gpu_frame_ms: f32,
    theme_dark: bool,
    ui_scale: f32,
    gpu_info: &GpuBackendInfo,
    telemetry: &RenderTelemetry,
    current_view: Option<&DecodedView>,
    camera: &CameraFollow,
    webview: &WebViewHost,
    known_webview_ids: &[String],
    audio: &AudioHost,
    settings_open: bool,
    view_rev: u64,
    server_wt: f64,
    server_tl: f64,
    now_ms: f64,
    recent_toasts: &[AgentToastInfo],
) -> AgentStateSnapshot {
    build_state_snapshot_with_assets(
        is_workspace,
        workspace,
        fps,
        gpu_frame_ms,
        theme_dark,
        ui_scale,
        gpu_info,
        telemetry,
        current_view,
        camera,
        None,
        webview,
        known_webview_ids,
        audio,
        settings_open,
        view_rev,
        server_wt,
        server_tl,
        now_ms,
        server_wt + now_ms / 100.0,
        recent_toasts,
    )
}

/// Asset-aware variant of [`build_state_snapshot`] that projects HUD `screen_x`/`screen_y` using
/// each sprite's actual decoded dimensions and opaque centroid (e.g. 16×16 HUD buttons).
#[allow(clippy::too_many_arguments)]
pub fn build_state_snapshot_with_assets(
    is_workspace: bool,
    workspace: &WorkspaceState,
    fps: f32,
    gpu_frame_ms: f32,
    theme_dark: bool,
    ui_scale: f32,
    gpu_info: &GpuBackendInfo,
    telemetry: &RenderTelemetry,
    current_view: Option<&DecodedView>,
    camera: &CameraFollow,
    assets: Option<&AssetManager>,
    webview: &WebViewHost,
    known_webview_ids: &[String],
    audio: &AudioHost,
    settings_open: bool,
    view_rev: u64,
    server_wt: f64,
    server_tl: f64,
    now_ms: f64,
    time_ds: f64,
    recent_toasts: &[AgentToastInfo],
) -> AgentStateSnapshot {
    let map_rect = if is_workspace {
        workspace
            .last_map_rect()
            .map(|r| [r.min.x, r.min.y, r.width(), r.height()])
            .unwrap_or([0.0, 0.0, 0.0, 0.0])
    } else {
        [0.0, 0.0, 0.0, 0.0]
    };

    let player = build_player_info(current_view, camera, view_rev, server_wt, server_tl);

    let mut visible_atoms = Vec::new();
    let mut hud_objects = Vec::new();

    if let Some(view) = current_view {
        let mut non_turfs: Vec<(i64, &crate::protocol::AtomRow)> = Vec::new();
        let mut turfs: Vec<(i64, &crate::protocol::AtomRow)> = Vec::new();
        for atom in &view.atoms {
            if atom.app.rt.as_deref().is_some_and(|rt| rt.starts_with('*')) {
                continue;
            }
            let dx = i64::from(atom.x - player.x);
            let dy = i64::from(atom.y - player.y);
            let dist_sq = dx * dx + dy * dy;
            if atom.rank > 0 {
                non_turfs.push((dist_sq, atom));
            } else {
                turfs.push((dist_sq, atom));
            }
        }
        non_turfs.sort_by_key(|(d, a)| (*d, std::cmp::Reverse(a.rank), a.id));
        turfs.sort_by_key(|(d, a)| (*d, a.id));

        let non_turf_cap = if non_turfs.len() > MAX_VISIBLE_ATOMS - RESERVED_NEARBY_TURFS
            && !turfs.is_empty()
        {
            MAX_VISIBLE_ATOMS - RESERVED_NEARBY_TURFS.min(turfs.len())
        } else {
            MAX_VISIBLE_ATOMS
        };

        let mut selected: Vec<(i64, &crate::protocol::AtomRow)> =
            non_turfs.into_iter().take(non_turf_cap).collect();
        let turf_slots = MAX_VISIBLE_ATOMS.saturating_sub(selected.len());
        selected.extend(turfs.into_iter().take(turf_slots));
        selected.sort_by_key(|(d, a)| (*d, if a.rank == 0 { 1u8 } else { 0u8 }, a.id));

        visible_atoms.reserve(selected.len());
        for (_, atom) in selected {
            let px = atom.app.x.unwrap_or(0.0) + atom.app.w.unwrap_or(0.0);
            let py = atom.app.y.unwrap_or(0.0) + atom.app.z.unwrap_or(0.0);
            let [sx, sy] = world_to_map_screen(
                map_rect,
                camera,
                atom.x,
                atom.y,
                px,
                py,
                Some(atom.id),
                now_ms,
            );
            visible_atoms.push(AgentAtomInfo {
                id: atom.id,
                name: atom.name.to_string(),
                rank: atom.rank,
                x: atom.x,
                y: atom.y,
                screen_x: sx,
                screen_y: sy,
                icon: atom.app.i.clone().unwrap_or_default(),
                state: atom.app.s.clone().unwrap_or_default(),
                dir: atom.app.d.unwrap_or(2),
                has_anim: atom.app.an.as_ref().is_some_and(|tracks| !tracks.is_empty()),
                mouse_opacity: atom.loc_mouse.or(atom.app.m).unwrap_or(1),
            });
        }

        for scr in &view.screen {
            if (scr.app.f.unwrap_or(0) & PLANE_MASTER) != 0 {
                continue;
            }
            let pos = if map_rect[2] > 1.0 && map_rect[3] > 1.0 {
                hud_screen_obj_map_pos(map_rect, camera, scr, assets, time_ds)
            } else {
                None
            };
            hud_objects.push(AgentHudInfo {
                id: scr.id,
                name: scr.name.to_string(),
                screen_loc: scr.screen_loc.to_string(),
                screen_x: pos.map(|p| p[0]),
                screen_y: pos.map(|p| p[1]),
                icon: scr.app.i.clone().unwrap_or_default(),
                state: scr.app.s.clone().unwrap_or_default(),
                has_anim: scr.app.an.as_ref().is_some_and(|tracks| !tracks.is_empty()),
            });
        }
    }

    let top_buttons = workspace
        .top_buttons_summary()
        .into_iter()
        .map(|(id, label, command)| AgentTopButtonInfo { id, label, command })
        .collect();

    let chat_start = workspace.chat.len().saturating_sub(MAX_CHAT_TAIL);
    let chat_tail = workspace
        .chat
        .iter()
        .skip(chat_start)
        .map(summarize_chat_entry)
        .collect();

    let stat_panels = workspace
        .stat_panels
        .iter()
        .map(|panel| AgentStatPanel {
            name: panel.name.clone(),
            line_count: panel.lines.len(),
            sample_lines: panel
                .lines
                .iter()
                .take(MAX_STAT_SAMPLE_LINES)
                .map(|(k, v, _)| {
                    if k.is_empty() {
                        v.clone()
                    } else {
                        format!("{k} {v}")
                    }
                })
                .collect(),
        })
        .collect();

    let verbs_total = workspace.verbs.len();
    let verbs = workspace
        .verbs
        .iter()
        .take(MAX_VERBS_RETURNED)
        .cloned()
        .collect();

    let webviews = collect_webviews(webview, known_webview_ids);

    let audio_info = AgentAudioInfo {
        backend: audio.backend_name().to_string(),
        cached_sounds: audio.cached_sound_count(),
        active_channels: audio.active_channels(),
        occlusion_summary: AgentOcclusionSummary::from(audio.acoustic_telemetry()),
    };

    let toast_start = recent_toasts.len().saturating_sub(MAX_RECENT_TOASTS);
    let clean_gpu_ms = if gpu_frame_ms.is_finite() && gpu_frame_ms > 0.0 {
        gpu_frame_ms
    } else {
        0.0
    };
    let render_fps = if clean_gpu_ms >= 0.05 {
        1000.0 / clean_gpu_ms
    } else if clean_gpu_ms > 0.0 {
        20_000.0
    } else {
        fps
    };

    AgentStateSnapshot {
        screen: if is_workspace { "workspace" } else { "launcher" },
        connected: workspace.connected,
        connection_status: workspace.connection_status.clone(),
        server_title: workspace.server_title.clone(),
        rtt_ms: workspace.rtt_ms,
        fps,
        gpu_frame_ms: clean_gpu_ms,
        render_fps,
        theme_dark,
        ui_scale,
        gpu: AgentGpuInfo {
            adapter_name: gpu_info.adapter_name.clone(),
            backend: gpu_info.backend.clone(),
            device_type: gpu_info.device_type.clone(),
            is_software: gpu_info.is_software(),
        },
        telemetry: AgentTelemetry {
            draw_calls: telemetry.draw_calls,
            sprite_draw_calls: telemetry.sprite_draw_calls,
            sprite_instances: telemetry.sprite_instances,
            planes: telemetry.active_planes,
            textures: telemetry.uploaded_textures,
            atlas_layers: telemetry.mega_atlas.active_layers,
            atlas_max_layers: telemetry.mega_atlas.max_layers,
            atlas_evictions: telemetry.atlas_evictions.max(telemetry.mega_atlas.evictions),
            frame_cache_hit: telemetry.frame_cache_hit,
            gpu_particles_active: telemetry.gpu_particles_active,
        },
        player,
        map_rect,
        visible_atoms,
        hud_objects,
        top_buttons,
        chat_tail,
        stat_panels,
        verbs_total,
        verbs,
        pending_prompt: workspace.pending_prompt.as_ref().map(AgentPromptInfo::from),
        webviews,
        audio: audio_info,
        drag: AgentDragInfo {
            is_dragging: workspace.is_dragging(),
            active_drag_atom_id: workspace.active_drag_atom_id(),
        },
        settings_open,
        perf_hud_open: workspace.show_perf_hud,
        active_tab: side_tab_label(workspace.active_tab),
        recent_toasts: recent_toasts[toast_start..].to_vec(),
    }
}

// ── Fast-Brain Compact Perception & Event Helpers ────────────────────────────

#[inline]
fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentCompactPlayerInfo {
    pub mob_id: Option<u64>,
    pub x: i32,
    pub y: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z: Option<i32>,
    pub eye_x: i32,
    pub eye_y: i32,
    pub pixel_x: f32,
    pub pixel_y: f32,
    pub glide_size: Option<f32>,
    pub dir: u8,
    pub view_w: i32,
    pub view_h: i32,
    pub view_rev: u64,
    pub server_wt: f64,
    pub server_tl: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentCompactAtomInfo {
    pub id: u64,
    pub name: String,
    pub rank: u8,
    pub x: i32,
    pub y: i32,
    #[serde(skip_serializing_if = "is_zero_f32")]
    pub px: f32,
    #[serde(skip_serializing_if = "is_zero_f32")]
    pub py: f32,
    pub dir: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity: Option<bool>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    pub state: String,
    pub mouse_opacity: u8,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentCompactHudInfo {
    pub id: u64,
    pub name: String,
    pub screen_loc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen_x: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen_y: Option<f32>,
    pub state: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentCompactWebViewInfo {
    pub id: String,
    pub title: String,
    pub visible: bool,
    pub is_tgui: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tgui_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tgui_interface: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentCompactChatEntry {
    pub index: usize,
    pub plain: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<AgentLink>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentCompactStateSnapshot {
    pub compact: bool,
    pub screen: &'static str,
    pub connected: bool,
    pub fps: f32,
    pub gpu_frame_ms: f32,
    pub rtt_ms: Option<f32>,
    pub player: AgentCompactPlayerInfo,
    pub map_rect: [f32; 4],
    pub held_keys: Vec<String>,
    pub pending_prompt: Option<AgentPromptInfo>,
    pub webviews: Vec<AgentCompactWebViewInfo>,
    pub hud_objects: Vec<AgentCompactHudInfo>,
    pub visible_atoms: Vec<AgentCompactAtomInfo>,
    pub chat_total: usize,
    pub chat: Vec<AgentCompactChatEntry>,
}

/// Build the compact `AgentCompactPlayerInfo` including sub-tile `pixel_x`, `pixel_y`, and
/// `glide_size` from the player's own atom (falling back to eye step/glide if omitted).
pub fn build_compact_player_info(
    view: Option<&DecodedView>,
    camera: &CameraFollow,
    view_rev: u64,
    server_wt: f64,
    server_tl: f64,
) -> AgentCompactPlayerInfo {
    let mob_id = view.and_then(|v| v.mob_id);
    let eye_x = view.map_or(camera.cx, |v| v.cx);
    let eye_y = view.map_or(camera.cy, |v| v.cy);
    let z = view.and_then(|v| v.cz).or(camera.cz);
    let player_atom = view.and_then(|v| {
        let id = v.mob_id?;
        v.atoms
            .iter()
            .find(|a| a.id == id && a.loc.is_none())
            .or_else(|| v.atoms.iter().find(|a| a.id == id))
    });
    let (x, y) = player_atom.map_or((eye_x, eye_y), |a| (a.x, a.y));
    let (pixel_x, pixel_y) = if let Some(atom) = player_atom {
        (
            atom.app.x.unwrap_or(0.0) + atom.app.w.unwrap_or(0.0),
            atom.app.y.unwrap_or(0.0) + atom.app.z.unwrap_or(0.0),
        )
    } else if let Some(step) = view.and_then(|v| v.eye_step_frac.or(v.eye_step)) {
        (step[0], step[1])
    } else {
        (0.0, 0.0)
    };
    let glide_size = player_atom
        .and_then(|a| a.glide)
        .or_else(|| view.and_then(|v| v.eye_glide));
    let dir = player_atom.and_then(|a| a.app.d).unwrap_or(2);
    let rx = view.map_or(camera.rx, |v| v.rx).max(1);
    let ry = view.map_or(camera.ry, |v| v.ry).max(1);

    AgentCompactPlayerInfo {
        mob_id,
        x,
        y,
        z,
        eye_x,
        eye_y,
        pixel_x,
        pixel_y,
        glide_size,
        dir,
        view_w: 2 * rx + 1,
        view_h: 2 * ry + 1,
        view_rev,
        server_wt,
        server_tl,
    }
}

/// Collect metadata-only summaries for currently visible webviews / TGUI windows.
pub fn collect_compact_webviews(
    webview: &WebViewHost,
    known_webview_ids: &[String],
) -> Vec<AgentCompactWebViewInfo> {
    let mut candidates: Vec<String> = webview.visible_window_ids();
    for id in known_webview_ids {
        candidates.push(id.clone());
    }
    let mut seen = HashSet::<String>::new();
    let mut out = Vec::new();
    for cand in candidates {
        let Some(win) = webview.get(&cand) else {
            continue;
        };
        if !win.visible || !seen.insert(win.id.clone()) {
            continue;
        }
        out.push(AgentCompactWebViewInfo {
            id: win.id.clone(),
            title: win.title.clone(),
            visible: true,
            is_tgui: win.is_tgui,
            tgui_title: win.tgui_title.clone(),
            tgui_interface: win.tgui_interface.clone(),
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

#[inline]
fn fnv1a_update(h: &mut u64, bytes: &[u8]) {
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    for &b in bytes {
        *h ^= u64::from(b);
        *h = h.wrapping_mul(PRIME);
    }
}

fn hash_json_value(h: &mut u64, val: &Value) {
    match val {
        Value::Null => fnv1a_update(h, b"N"),
        Value::Bool(b) => fnv1a_update(h, if *b { b"T" } else { b"F" }),
        Value::Number(n) => {
            fnv1a_update(h, b"#");
            fnv1a_update(h, n.to_string().as_bytes());
        }
        Value::String(s) => {
            fnv1a_update(h, b"S");
            fnv1a_update(h, &(s.len() as u64).to_le_bytes());
            fnv1a_update(h, s.as_bytes());
        }
        Value::Array(arr) => {
            fnv1a_update(h, b"[");
            fnv1a_update(h, &(arr.len() as u64).to_le_bytes());
            for item in arr {
                hash_json_value(h, item);
            }
            fnv1a_update(h, b"]");
        }
        Value::Object(map) => {
            fnv1a_update(h, b"{");
            fnv1a_update(h, &(map.len() as u64).to_le_bytes());
            for (k, v) in map {
                fnv1a_update(h, &(k.len() as u64).to_le_bytes());
                fnv1a_update(h, k.as_bytes());
                hash_json_value(h, v);
            }
            fnv1a_update(h, b"}");
        }
    }
}

/// Fast deterministic 64-bit fingerprint over all currently visible webviews / TGUI panels so
/// `GET /events` wakes up immediately whenever any visible TGUI opens, closes, or updates.
pub fn visible_tgui_signature(webview: &WebViewHost, known_webview_ids: &[String]) -> u64 {
    let mut ids: Vec<String> = webview.visible_window_ids();
    for id in known_webview_ids {
        if webview.get(id).is_some_and(|w| w.visible) {
            ids.push(id.clone());
        }
    }
    ids.sort();
    ids.dedup();

    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for id in ids {
        let Some(win) = webview.get(&id) else {
            continue;
        };
        if !win.visible {
            continue;
        }
        fnv1a_update(&mut h, b"W:");
        fnv1a_update(&mut h, win.id.as_bytes());
        fnv1a_update(&mut h, b"|");
        fnv1a_update(&mut h, win.title.as_bytes());
        fnv1a_update(&mut h, if win.is_tgui { b"|1|" } else { b"|0|" });
        if let Some(t) = win.tgui_title.as_deref() {
            fnv1a_update(&mut h, t.as_bytes());
        }
        fnv1a_update(&mut h, b"|");
        if let Some(iface) = win.tgui_interface.as_deref() {
            fnv1a_update(&mut h, iface.as_bytes());
        }
        fnv1a_update(&mut h, b"|");
        fnv1a_update(&mut h, &(win.html.len() as u64).to_le_bytes());
        fnv1a_update(&mut h, win.html.as_bytes());
        fnv1a_update(&mut h, b"|");
        fnv1a_update(&mut h, &(win.extracted_links.len() as u64).to_le_bytes());
        if let Some(data) = win.tgui_data.as_ref() {
            hash_json_value(&mut h, data);
        }
    }
    h
}

/// Collect compact chat entries with global index `>= since_chat` (surviving ring-buffer eviction).
pub fn collect_chat_since(
    workspace: &WorkspaceState,
    since_chat: Option<usize>,
) -> (usize, Vec<AgentCompactChatEntry>) {
    let total = workspace.chat_total();
    let retained = workspace.chat.len();
    let base = total.saturating_sub(retained);
    let requested = since_chat.unwrap_or_else(|| total.saturating_sub(MAX_CHAT_TAIL));
    let skip_in_deque = requested.saturating_sub(base).min(retained);

    let mut entries = Vec::with_capacity(retained.saturating_sub(skip_in_deque));
    for (offset, entry) in workspace.chat.iter().skip(skip_in_deque).enumerate() {
        let summary = summarize_chat_entry(entry);
        entries.push(AgentCompactChatEntry {
            index: base + skip_in_deque + offset,
            plain: summary.plain,
            classes: summary.classes,
            links: summary.links,
        });
    }
    (total, entries)
}

/// Build the ultra-compact 20 Hz perception snapshot for `GET /state?compact=1&since_chat=<N>`.
#[allow(clippy::too_many_arguments)]
pub fn build_compact_state_snapshot(
    is_workspace: bool,
    workspace: &WorkspaceState,
    fps: f32,
    gpu_frame_ms: f32,
    current_view: Option<&DecodedView>,
    camera: &CameraFollow,
    assets: Option<&AssetManager>,
    webview: &WebViewHost,
    known_webview_ids: &[String],
    view_rev: u64,
    server_wt: f64,
    server_tl: f64,
    time_ds: f64,
    since_chat: Option<usize>,
) -> AgentCompactStateSnapshot {
    let map_rect = if is_workspace {
        workspace
            .last_map_rect()
            .map(|r| [r.min.x, r.min.y, r.width(), r.height()])
            .unwrap_or([0.0, 0.0, 0.0, 0.0])
    } else {
        [0.0, 0.0, 0.0, 0.0]
    };

    let player = build_compact_player_info(current_view, camera, view_rev, server_wt, server_tl);
    let mut visible_atoms = Vec::new();
    let mut hud_objects = Vec::new();

    if let Some(view) = current_view {
        let mut non_turfs: Vec<(i64, &crate::protocol::AtomRow)> = Vec::new();
        let mut turfs: Vec<(i64, &crate::protocol::AtomRow)> = Vec::new();
        for atom in &view.atoms {
            if atom.app.rt.as_deref().is_some_and(|rt| rt.starts_with('*'))
                || (atom.app.f.unwrap_or(0) & PLANE_MASTER) != 0
            {
                continue;
            }
            let mouse_opacity = atom.loc_mouse.or(atom.app.m).unwrap_or(1);
            if atom.name.is_empty() && mouse_opacity == 0 {
                continue;
            }
            let dx = i64::from(atom.x - player.x);
            let dy = i64::from(atom.y - player.y);
            let dist_sq = dx * dx + dy * dy;
            if atom.rank > 0 {
                non_turfs.push((dist_sq, atom));
            } else {
                turfs.push((dist_sq, atom));
            }
        }
        non_turfs.sort_by_key(|(d, a)| (*d, std::cmp::Reverse(a.rank), a.id));
        turfs.sort_by_key(|(d, a)| (*d, a.id));

        let non_turf_cap = if non_turfs.len() > MAX_VISIBLE_ATOMS - RESERVED_NEARBY_TURFS
            && !turfs.is_empty()
        {
            MAX_VISIBLE_ATOMS - RESERVED_NEARBY_TURFS.min(turfs.len())
        } else {
            MAX_VISIBLE_ATOMS
        };

        let mut selected: Vec<(i64, &crate::protocol::AtomRow)> =
            non_turfs.into_iter().take(non_turf_cap).collect();
        let turf_slots = MAX_VISIBLE_ATOMS.saturating_sub(selected.len());
        selected.extend(turfs.into_iter().take(turf_slots));
        selected.sort_by_key(|(d, a)| (*d, if a.rank == 0 { 1u8 } else { 0u8 }, a.id));

        visible_atoms.reserve(selected.len());
        for (_, atom) in selected {
            let px = atom.app.x.unwrap_or(0.0) + atom.app.w.unwrap_or(0.0);
            let py = atom.app.y.unwrap_or(0.0) + atom.app.z.unwrap_or(0.0);
            visible_atoms.push(AgentCompactAtomInfo {
                id: atom.id,
                name: atom.name.to_string(),
                rank: atom.rank,
                x: atom.x,
                y: atom.y,
                px,
                py,
                dir: atom.app.d.unwrap_or(2),
                density: atom.app.density,
                opacity: atom.app.opacity,
                icon: atom.app.i.clone().unwrap_or_default(),
                state: atom.app.s.clone().unwrap_or_default(),
                mouse_opacity: atom.loc_mouse.or(atom.app.m).unwrap_or(1),
            });
        }

        for scr in &view.screen {
            if (scr.app.f.unwrap_or(0) & PLANE_MASTER) != 0
                || scr.app.rt.as_deref().is_some_and(|rt| rt.starts_with('*'))
                || is_secondary_map_screen_loc(&scr.screen_loc)
            {
                continue;
            }
            let pos = if map_rect[2] > 1.0 && map_rect[3] > 1.0 {
                hud_screen_obj_map_pos(map_rect, camera, scr, assets, time_ds)
            } else {
                None
            };
            hud_objects.push(AgentCompactHudInfo {
                id: scr.id,
                name: scr.name.to_string(),
                screen_loc: scr.screen_loc.to_string(),
                screen_x: pos.map(|p| p[0]),
                screen_y: pos.map(|p| p[1]),
                state: scr.app.s.clone().unwrap_or_default(),
            });
        }
    }

    let (chat_total, chat) = collect_chat_since(workspace, since_chat);
    let clean_gpu_ms = if gpu_frame_ms.is_finite() && gpu_frame_ms > 0.0 {
        gpu_frame_ms
    } else {
        0.0
    };

    AgentCompactStateSnapshot {
        compact: true,
        screen: if is_workspace { "workspace" } else { "launcher" },
        connected: workspace.connected,
        fps,
        gpu_frame_ms: clean_gpu_ms,
        rtt_ms: workspace.rtt_ms,
        player,
        map_rect,
        held_keys: workspace.held_keys(),
        pending_prompt: workspace.pending_prompt.as_ref().map(AgentPromptInfo::from),
        webviews: collect_compact_webviews(webview, known_webview_ids),
        hud_objects,
        visible_atoms,
        chat_total,
        chat,
    }
}

/// Inspect whether a map-canvas pointer coordinate `pos` is occluded by an open floating egui
/// modal/TGUI/browse window, server prompt modal, or settings drawer.
///
/// Returns `(occluded, visible_window_ids)` so `POST /click_atom` can surface `"occluded_by_ui": true`
/// alongside visible window IDs whenever an open UI panel absorbs a world-atom click.
pub fn detect_click_ui_occlusion(
    egui_ctx: &egui::Context,
    pos: egui::Pos2,
    visible_webview_ids: &[String],
    has_pending_prompt: bool,
    settings_open: bool,
) -> (bool, Vec<String>) {
    let mut visible_windows = Vec::with_capacity(visible_webview_ids.len());
    let mut occluded = false;

    for id in visible_webview_ids {
        visible_windows.push(id.clone());
        let area_id = egui::Id::new(("browse_win", id.as_str()));
        if egui_ctx
            .memory(|m| m.area_rect(area_id))
            .is_some_and(|rect| rect.contains(pos))
        {
            occluded = true;
        }
    }

    if let Some(layer) = egui_ctx.layer_id_at(pos) {
        if layer.order != egui::Order::Background {
            occluded = true;
        }
    }

    if !occluded && (has_pending_prompt || settings_open) {
        if egui_ctx.is_pointer_over_area() {
            occluded = true;
        }
    }

    (occluded, visible_windows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_parser_handles_get_query_and_post_json() {
        let raw_get = b"GET /screenshot?out=scratch%2Fagent-api%20smoke.png&foo=1 HTTP/1.1\r\nHost: 127.0.0.1:9100\r\n\r\n";
        let (req, consumed) = parse_http_request(raw_get)
            .expect("parse GET")
            .expect("complete GET");
        assert_eq!(consumed, raw_get.len());
        assert_eq!(req.method, "GET");
        assert_eq!(req.path, "/screenshot");
        assert_eq!(req.query_param("out"), Some("scratch/agent-api smoke.png"));
        assert_eq!(req.query_param("foo"), Some("1"));
        match route_request(&req).expect("route screenshot") {
            AgentCommand::Screenshot { out } => {
                assert_eq!(out, Some(PathBuf::from("scratch/agent-api smoke.png")));
            }
            other => panic!("unexpected command: {other:?}"),
        }

        // Partial POST body must return Ok(None) until Content-Length bytes arrive.
        let body = br#"{"action":"click","x":120.5,"y":240.0}"#;
        let partial = format!(
            "POST /mouse HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            &std::str::from_utf8(&body[..10]).unwrap()
        );
        assert!(parse_http_request(partial.as_bytes()).unwrap().is_none());

        let full = format!(
            "POST /mouse HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            std::str::from_utf8(body).unwrap()
        );
        let (post_req, post_consumed) = parse_http_request(full.as_bytes())
            .expect("parse POST")
            .expect("complete POST");
        assert_eq!(post_consumed, full.len());
        match route_request(&post_req).expect("route mouse") {
            AgentCommand::Mouse(m) => {
                assert_eq!(m.action, "click");
                assert!((m.x - 120.5).abs() < 1e-4);
                assert!((m.y - 240.0).abs() < 1e-4);
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn http_response_serialization_formats_json_and_png() {
        let json_resp = HttpResponse::json(200, &json!({ "ok": true, "screen": "launcher" }));
        let wire = json_resp.to_wire_bytes();
        let wire_str = std::str::from_utf8(&wire).expect("UTF-8 JSON response");
        assert!(wire_str.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(wire_str.contains("Content-Type: application/json; charset=utf-8\r\n"));
        assert!(wire_str.contains(r#""screen":"launcher""#));

        let png_resp = HttpResponse::png(vec![0x89, b'P', b'N', b'G']);
        let png_wire = png_resp.to_wire_bytes();
        let split = png_wire
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("header terminator");
        let head = std::str::from_utf8(&png_wire[..split]).unwrap();
        assert!(head.contains("Content-Type: image/png\r\n"));
        assert!(head.contains("Content-Length: 4\r\n"));
        assert_eq!(&png_wire[split + 4..], &[0x89, b'P', b'N', b'G']);
    }

    #[test]
    fn route_request_validates_methods_and_endpoints() {
        let wrong_method = HttpRequest {
            method: "GET".into(),
            path: "/shutdown".into(),
            query: vec![],
            headers: HashMap::new(),
            body: vec![],
        };
        assert_eq!(route_request(&wrong_method).unwrap_err().status, 405);

        let missing = HttpRequest {
            method: "GET".into(),
            path: "/does_not_exist".into(),
            query: vec![],
            headers: HashMap::new(),
            body: vec![],
        };
        assert_eq!(route_request(&missing).unwrap_err().status, 404);
    }

    #[test]
    fn world_and_hud_coordinate_projections_match_inverse_map_pointer() {
        let mut cam = CameraFollow::new(false);
        cam.cx = 50;
        cam.cy = 60;
        cam.rx = 7;
        cam.ry = 7;
        // 15x15 tiles => 480x480 logical pixels; rendered into a 900x900 canvas at (100, 42).
        let map_rect = [100.0, 42.0, 900.0, 900.0];

        // Player center tile (50, 60) must project to exact center of map_rect: (550, 492).
        let [cx, cy] = world_to_map_screen(map_rect, &cam, 50, 60, 0.0, 0.0, None, 0.0);
        assert!((cx - 550.0).abs() < 1e-3, "center x={cx}");
        assert!((cy - 492.0).abs() < 1e-3, "center y={cy}");

        // One tile East (+1 X) and one tile North (+1 Y in BYOND => -Y on screen).
        let tile_screen = 900.0 / 15.0; // 60.0 px per tile
        let [nx, ny] = world_to_map_screen(map_rect, &cam, 51, 61, 0.0, 0.0, None, 0.0);
        assert!((nx - (550.0 + tile_screen)).abs() < 1e-3, "east x={nx}");
        assert!((ny - (492.0 - tile_screen)).abs() < 1e-3, "north y={ny}");

        // Bottom-left HUD tile `WEST:0,SOUTH:0` (1,1) -> center of bottom-left 60x60 tile.
        let [hx, hy] = hud_to_map_screen(map_rect, &cam, "WEST:0,SOUTH:0", 0.0, 0.0)
            .expect("WEST:0,SOUTH:0 must project");
        assert!((hx - (100.0 + 30.0)).abs() < 1e-3, "hud x={hx}");
        assert!((hy - (42.0 + 900.0 - 30.0)).abs() < 1e-3, "hud y={hy}");

        // Bottom-center HUD tile `CENTER:0,SOUTH:0` -> exact horizontal center, bottom row.
        let [bcx, bcy] = hud_to_map_screen(map_rect, &cam, "CENTER:0,SOUTH:0", 0.0, 0.0)
            .expect("CENTER:0,SOUTH:0 must project");
        assert!((bcx - 550.0).abs() < 1e-3, "bottom-center x={bcx}");
        assert!((bcy - (42.0 + 900.0 - 30.0)).abs() < 1e-3, "bottom-center y={bcy}");

        // Round-trip back through WorkspaceState::map_pointer's exact inverse formula!
        let log = cam.logical_view_size();
        let inv_lx = ((nx - map_rect[0]) / map_rect[2]) * log.x.get();
        let inv_ly = ((map_rect[1] + map_rect[3] - ny) / map_rect[3]) * log.y.get();
        assert!((inv_lx - (8.0 * 32.0 + 16.0)).abs() < 1e-3);
        assert!((inv_ly - (8.0 * 32.0 + 16.0)).abs() < 1e-3);
    }

    #[test]
    fn html_class_extractor_and_key_normalizer_work() {
        let classes = extract_html_classes(
            r#"<span class="notice bold"><b class='engineering'>test</b></span>"#,
        );
        assert_eq!(classes, vec!["notice", "bold", "engineering"]);

        assert_eq!(normalize_agent_key("w"), ("W".into(), Some(egui::Key::W)));
        assert_eq!(
            normalize_agent_key("ArrowRight"),
            ("East".into(), Some(egui::Key::ArrowRight))
        );
        assert_eq!(
            normalize_agent_key("Enter"),
            ("Return".into(), Some(egui::Key::Enter))
        );
    }

    #[test]
    fn route_request_covers_all_thirteen_endpoints() {
        let make = |method: &str, path: &str, body: &[u8]| HttpRequest {
            method: method.into(),
            path: path.into(),
            query: vec![],
            headers: HashMap::new(),
            body: body.to_vec(),
        };

        assert!(matches!(
            route_request(&make("GET", "/state", b"")).unwrap(),
            AgentCommand::GetState {
                compact: false,
                since_chat: None
            }
        ));
        assert!(matches!(
            route_request(&make("GET", "/screenshot", b"")).unwrap(),
            AgentCommand::Screenshot { out: None }
        ));
        assert!(matches!(
            route_request(&make("POST", "/screenshot", br#"{"out":"a.png"}"#)).unwrap(),
            AgentCommand::Screenshot { out: Some(_) }
        ));
        assert!(matches!(
            route_request(&make("POST", "/connect", br#"{"url":"http://127.0.0.1:8390","key":"Lyra"}"#)).unwrap(),
            AgentCommand::Connect(_)
        ));
        assert!(matches!(
            route_request(&make("POST", "/step", b"")).unwrap(),
            AgentCommand::Step(_)
        ));
        assert!(matches!(
            route_request(&make("POST", "/key", br#"{"action":"hold","key":"D","hold_ms":300}"#)).unwrap(),
            AgentCommand::Key(_)
        ));
        assert!(matches!(
            route_request(&make("POST", "/mouse", br#"{"action":"drag","x":10,"y":20,"to_x":80,"to_y":90}"#)).unwrap(),
            AgentCommand::Mouse(_)
        ));
        assert!(matches!(
            route_request(&make("POST", "/click_atom", br#"{"id":42}"#)).unwrap(),
            AgentCommand::ClickAtom(_)
        ));
        assert!(matches!(
            route_request(&make("POST", "/drag_atom", br#"{"from_id":1,"to_id":2}"#)).unwrap(),
            AgentCommand::DragAtom(_)
        ));
        assert!(matches!(
            route_request(&make("POST", "/command", br#"{"text":"say hi"}"#)).unwrap(),
            AgentCommand::Command(_)
        ));
        assert!(matches!(
            route_request(&make("POST", "/topic", br#"{"href":"?join=1"}"#)).unwrap(),
            AgentCommand::Topic(_)
        ));
        assert!(matches!(
            route_request(&make(
                "POST",
                "/tgui_act",
                br#"{"window_id":"tgui-window-1","action":"join","params":{"job":"Assistant"}}"#
            ))
            .unwrap(),
            AgentCommand::TguiAct(_)
        ));
        assert_eq!(
            route_request(&make("GET", "/tgui_act", b"")).unwrap_err().status,
            405
        );
        assert!(matches!(
            route_request(&make("POST", "/prompt_reply", br#"{"value":"Yes"}"#)).unwrap(),
            AgentCommand::PromptReply(_)
        ));
        assert!(matches!(
            route_request(&make("POST", "/ui", br#"{"action":"toggle_theme"}"#)).unwrap(),
            AgentCommand::Ui(_)
        ));
        assert!(matches!(
            route_request(&make("POST", "/shutdown", b"")).unwrap(),
            AgentCommand::Shutdown
        ));
    }

    #[test]
    fn loopback_server_round_trips_json_and_binary_png() {
        let (server, rx) = AgentApiServer::bind(0).expect("bind ephemeral loopback port");
        let port = server.port();

        let worker = std::thread::spawn(move || {
            for _ in 0..2 {
                let req = rx.recv_timeout(Duration::from_secs(5)).expect("recv request");
                let resp = match req.command {
                    AgentCommand::GetState { .. } => {
                        HttpResponse::json(200, &json!({ "screen": "launcher" }))
                    }
                    AgentCommand::Screenshot { out: None } => HttpResponse::png(vec![137, 80, 78, 71]),
                    other => HttpResponse::error(400, format!("unexpected {other:?}")),
                };
                let _ = req.reply.send(resp);
            }
        });

        // 1. GET /state JSON
        let mut s1 = TcpStream::connect(("127.0.0.1", port)).expect("connect /state");
        s1.write_all(b"GET /state HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .expect("write /state");
        let mut resp1 = Vec::new();
        s1.read_to_end(&mut resp1).expect("read /state");
        let resp1_str = std::str::from_utf8(&resp1).expect("utf8 /state");
        assert!(resp1_str.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(resp1_str.contains(r#""screen":"launcher""#));

        // 2. GET /screenshot raw PNG bytes
        let mut s2 = TcpStream::connect(("127.0.0.1", port)).expect("connect /screenshot");
        s2.write_all(b"GET /screenshot HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .expect("write /screenshot");
        let mut resp2 = Vec::new();
        s2.read_to_end(&mut resp2).expect("read /screenshot");
        let split = resp2
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("header terminator");
        let head2 = std::str::from_utf8(&resp2[..split]).unwrap();
        assert!(head2.contains("Content-Type: image/png\r\n"));
        assert_eq!(&resp2[split + 4..], &[137, 80, 78, 71]);

        worker.join().expect("worker join");
        server.stop();
    }

    #[test]
    fn find_clickable_target_and_state_snapshot_work() {
        use crate::protocol::{App, AtomRow, ScreenObjRow};

        let mut cam = CameraFollow::new(false);
        cam.cx = 10;
        cam.cy = 10;
        cam.rx = 7;
        cam.ry = 7;
        let view = DecodedView {
            is_delta: false,
            mob_id: Some(100),
            eye_id: Some(100),
            eye_step: None,
            eye_pixel: [0.0, 0.0],
            client_anim: None,
            eye_glide: None,
            eye_mount: None,
            sight_shade: None,
            sight_opaque: None,
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
            sight_turf_opaque: None,
            sight_flags: 0,
            cx: 10,
            cy: 10,
            cz: Some(1),
            rx: 7,
            ry: 7,
            wt: Some(42.0),
            tl: 0.5,
            pipeline: true,
            atoms: vec![
                AtomRow {
                    id: 100,
                    x: 10,
                    y: 10,
                    rank: 2,
                    name: "Crew Member".into(),
                    app: Arc::new(App {
                        i: Some("mob.dmi".into()),
                        s: Some("idle".into()),
                        d: Some(2),
                        m: Some(2),
                        ..Default::default()
                    }),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                },
                AtomRow {
                    id: 200,
                    x: 11,
                    y: 10,
                    rank: 1,
                    name: "Toolbox".into(),
                    app: Arc::new(App {
                        i: Some("obj.dmi".into()),
                        s: Some("red".into()),
                        d: Some(2),
                        m: Some(2),
                        ..Default::default()
                    }),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                },
            ],
            screen: vec![ScreenObjRow {
                id: 300,
                screen_loc: "CENTER:0,SOUTH:0".into(),
                name: "Intent HUD".into(),
                app: Arc::new(App {
                    i: Some("hud.dmi".into()),
                    s: Some("help".into()),
                    m: Some(2),
                    ..Default::default()
                }),
            }],
        };

        let assets = AssetManager::new(16);
        let map_rect = [0.0, 42.0, 900.0, 900.0];
        let [tx, ty] =
            find_clickable_target_screen_pos(200, map_rect, &view, &cam, &assets, 0.0, 42.0)
                .expect("find toolbox");
        assert!((tx - 510.0).abs() < 2.0, "toolbox x={tx}");
        assert!((ty - 492.0).abs() < 2.0, "toolbox y={ty}");

        let [hx, hy] =
            find_clickable_target_screen_pos(300, map_rect, &view, &cam, &assets, 0.0, 42.0)
                .expect("find hud");
        assert!((hx - 450.0).abs() < 2.0, "hud x={hx}");
        assert!((hy - (42.0 + 900.0 - 30.0)).abs() < 2.0, "hud y={hy}");

        let mut ws = WorkspaceState::new();
        ws.verbs = (0..420).map(|i| format!("Verb-{i}")).collect();
        let mut wv = WebViewHost::new();
        wv.open_or_update(
            "window=tgui-window-1;titlebar=0",
            r#"<html><head><script src="tgui.bundle.js"></script></head><body><div id="react-root"></div></body></html>"#,
        );
        let _ = wv.drain_actions();
        wv.dispatch_window_js(
            "tgui-window-1.browser:update",
            &url_encode_component(
                r#"{"type":"update","payload":{"config":{"title":"Spawners","interface":{"name":"SpawnersMenu"}},"data":{"spawners":["Drone"]}}}"#,
            ),
        );
        let audio = AudioHost::new();
        let snap = build_state_snapshot(
            true,
            &ws,
            500.0,
            2.0,
            true,
            1.0,
            &GpuBackendInfo::default(),
            &RenderTelemetry::default(),
            Some(&view),
            &cam,
            &wv,
            &[],
            &audio,
            false,
            7,
            42.0,
            0.5,
            0.0,
            &[],
        );
        let v = serde_json::to_value(&snap).expect("serialize snapshot");
        assert_eq!(v["screen"], "workspace");
        assert_eq!(v["player"]["mob_id"], 100);
        assert_eq!(v["player"]["view_w"], 15);
        assert_eq!(v["visible_atoms"].as_array().unwrap().len(), 2);
        assert_eq!(v["hud_objects"].as_array().unwrap().len(), 1);
        assert_eq!(v["gpu_frame_ms"], 2.0);
        assert_eq!(v["render_fps"], 500.0);
        assert_eq!(v["verbs_total"], 420);
        assert_eq!(v["verbs"].as_array().unwrap().len(), 400);
        let wv0 = &v["webviews"][0];
        assert_eq!(wv0["id"], "tgui-window-1");
        assert_eq!(wv0["tgui_title"], "Spawners");
        assert_eq!(wv0["tgui_interface"], "SpawnersMenu");
        assert!(
            wv0["tgui_data_preview"]
                .as_str()
                .unwrap()
                .contains("Drone")
        );
    }

    #[test]
    fn tgui_act_topic_builder_encodes_tg_splurt_payloads() {
        let params = json!({ "job": "Assistant" });
        let href = build_tgui_act_topic("tgui-window-1", "join", Some(&params)).unwrap();
        assert_eq!(
            href,
            "?tgui=1&window_id=tgui-window-1&type=act/join&payload=%7B%22job%22%3A%22Assistant%22%7D"
        );

        // Omitted params defaults to empty JSON object `{}` and strips redundant `act/` prefix.
        let empty_href = build_tgui_act_topic("tgui-window-2", "act/ready", None).unwrap();
        assert_eq!(
            empty_href,
            "?tgui=1&window_id=tgui-window-2&type=act/ready&payload=%7B%7D"
        );

        // UTF-8 CJK parameters percent-encode cleanly and round-trip via `url_decode_component`.
        let zh_params = json!({ "job": "助理" });
        let zh_href = build_tgui_act_topic("tgui-window-1", "join", Some(&zh_params)).unwrap();
        let pairs = parse_query_params(zh_href.trim_start_matches('?'));
        let payload_pair = pairs.iter().find(|(k, _)| k == "payload").unwrap();
        assert_eq!(payload_pair.1, r#"{"job":"助理"}"#);

        assert!(build_tgui_act_topic("", "join", None).is_err());
        assert!(build_tgui_act_topic("tgui-window-1", "", None).is_err());
    }

    #[test]
    fn launch_options_parses_agent_api_flag() {
        use crate::app::{CliCommand, LaunchOptions};
        let cmd = LaunchOptions::parse_args([
            "--headless-gpu",
            "--require-discrete-gpu",
            "--agent-api",
            "9123",
            "--viewport",
            "1600x960",
        ])
        .expect("parse --agent-api");
        let CliCommand::Run(opts) = cmd else {
            panic!("expected Run");
        };
        assert!(opts.headless_gpu);
        assert!(opts.require_discrete_gpu);
        assert_eq!(opts.agent_api_port, Some(9123));
        assert_eq!(opts.viewport_size, Some([1600, 960]));
    }

    #[test]
    fn offset_16x16_hud_button_east_1_28_south_1_24_hits_hud_not_world_turf() {
        use crate::protocol::{App, AtomRow, ScreenObjRow};
        use crate::scene::{
            AnimationState, DecodedSpriteSheet, DmiMetadata, camera::HitTestCache,
            dmi::DmiState,
        };

        let mut cam = CameraFollow::new(false);
        cam.cx = 50;
        cam.cy = 50;
        cam.rx = 7;
        cam.ry = 7;
        // Non-power-of-two map rect to also exercise f32 screen <-> logical round-trip quantization.
        let map_rect = [17.0, 42.0, 887.0, 887.0];

        // Fill the entire 15x15 world viewport with clickable space turfs behind the HUD.
        let mut atoms = Vec::new();
        let mut turf_id = 1000u64;
        for ty in (cam.cy - cam.ry)..=(cam.cy + cam.ry) {
            for tx in (cam.cx - cam.rx)..=(cam.cx + cam.rx) {
                atoms.push(AtomRow {
                    id: turf_id,
                    x: tx,
                    y: ty,
                    rank: 0,
                    name: "space".into(),
                    app: Arc::new(App {
                        i: Some("space.dmi".into()),
                        s: Some("space".into()),
                        p: Some(-2),
                        l: Some(2.0),
                        m: Some(2),
                        ..Default::default()
                    }),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                });
                turf_id += 1;
            }
        }

        let throw_hud_id = 28_427_179u64;
        let view = DecodedView {
            is_delta: false,
            mob_id: None,
            eye_id: None,
            eye_step: None,
            eye_pixel: [0.0, 0.0],
            client_anim: None,
            eye_glide: None,
            eye_mount: None,
            sight_shade: None,
            sight_opaque: None,
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
            sight_turf_opaque: None,
            sight_flags: 0,
            cx: 50,
            cy: 50,
            cz: Some(1),
            rx: 7,
            ry: 7,
            wt: Some(10.0),
            tl: 0.5,
            pipeline: true,
            atoms,
            screen: vec![
                // Case A: Native 16x16 DMI sprite at exact production screen_loc `EAST-1:28,SOUTH+1:24`.
                ScreenObjRow {
                    id: throw_hud_id,
                    screen_loc: "EAST-1:28,SOUTH+1:24".into(),
                    name: "throw/catch".into(),
                    app: Arc::new(App {
                        i: Some("hud_16.dmi".into()),
                        s: Some("act_throw_off".into()),
                        p: Some(20),
                        l: Some(20.0),
                        m: Some(1),
                        ..Default::default()
                    }),
                },
                // Case B: 32x32 DMI sprite whose opaque 16x16 button sits only in bottom-left [0..16, 0..16).
                ScreenObjRow {
                    id: throw_hud_id + 1,
                    screen_loc: "EAST-2:26,SOUTH+1:24".into(),
                    name: "drop".into(),
                    app: Arc::new(App {
                        i: Some("hud_32_sub16.dmi".into()),
                        s: Some("act_drop".into()),
                        p: Some(20),
                        l: Some(20.0),
                        m: Some(1),
                        ..Default::default()
                    }),
                },
            ],
        };

        let assets = AssetManager::new(16);
        // 16x16 solid HUD icon (`act_throw_off`).
        let mut states_16 = HashMap::new();
        states_16.insert(
            "act_throw_off".to_string(),
            DmiState {
                name: "act_throw_off".to_string(),
                dirs: 1,
                frames: 1,
                delays: vec![],
                rewind: false,
                movement: false,
                loop_count: 0,
                first_frame: 0,
            },
        );
        assets.insert_sheet(DecodedSpriteSheet {
            path: "hud_16.dmi".to_string(),
            width: 16,
            height: 16,
            rgba: vec![255u8; 16 * 16 * 4],
            meta: DmiMetadata {
                version: "4.0".to_string(),
                width: 16,
                height: 16,
                states: states_16,
                total_frames: 1,
            },
        });

        // 32x32 DMI with opaque pixels ONLY in bottom-left 16x16 (BYOND iy in 0..16 => PNG y in 16..32, x in 0..16).
        let mut rgba_32 = vec![0u8; 32 * 32 * 4];
        for png_y in 16..32u32 {
            for png_x in 0..16u32 {
                let idx = ((png_y * 32 + png_x) * 4) as usize;
                rgba_32[idx..idx + 4].copy_from_slice(&[200, 50, 50, 255]);
            }
        }
        let mut states_32 = HashMap::new();
        states_32.insert(
            "act_drop".to_string(),
            DmiState {
                name: "act_drop".to_string(),
                dirs: 1,
                frames: 1,
                delays: vec![],
                rewind: false,
                movement: false,
                loop_count: 0,
                first_frame: 0,
            },
        );
        assets.insert_sheet(DecodedSpriteSheet {
            path: "hud_32_sub16.dmi".to_string(),
            width: 32,
            height: 32,
            rgba: rgba_32,
            meta: DmiMetadata {
                version: "4.0".to_string(),
                width: 32,
                height: 32,
                states: states_32,
                total_frames: 1,
            },
        });

        let ops = build_hit_test_ops(&view);
        let mut cache = HitTestCache::new();
        let anim = AnimationState::default();
        let log = cam.logical_view_size();
        let screen_to_logical = |sx: f32, sy: f32| -> LogicalVec2 {
            let lx = ((sx - map_rect[0]) / map_rect[2]) * log.x.get();
            let ly = ((map_rect[1] + map_rect[3] - sy) / map_rect[3]) * log.y.get();
            LogicalVec2::new(lx, ly)
        };

        // Sanity-check the old bug: hardcoded 32x32 `+16,+16` projection at `EAST-1:28,SOUTH+1:24`
        // lands at (460, 72) which is OUTSIDE the 16x16 sprite [444..460, 56..72) and hits the space turf!
        let [old_sx, old_sy] =
            hud_to_map_screen(map_rect, &cam, "EAST-1:28,SOUTH+1:24", 0.0, 0.0).unwrap();
        let old_hit = hit_test(&ops, &cam, screen_to_logical(old_sx, old_sy), 0.0, 10.0, |p| {
            assets.get_or_request(p)
        })
        .expect("old projection falls through to world space turf");
        assert_ne!(old_hit.id, throw_hud_id);
        assert!(!old_hit.screen, "old +16,+16 projection hit world turf behind HUD");

        // Fixed `hud_to_map_screen_sized(..., 16.0, 16.0)` lands dead-center at (452, 64) and hits the HUD!
        let [sized_sx, sized_sy] =
            hud_to_map_screen_sized(map_rect, &cam, "EAST-1:28,SOUTH+1:24", 0.0, 0.0, 16.0, 16.0)
                .unwrap();
        let sized_hit = hit_test(
            &ops,
            &cam,
            screen_to_logical(sized_sx, sized_sy),
            0.0,
            10.0,
            |p| assets.get_or_request(p),
        )
        .expect("16x16 sized HUD projection must hit");
        assert_eq!(sized_hit.id, throw_hud_id);
        assert!(sized_hit.screen);

        // Both `find_clickable_target_screen_pos` AND `HitTestCache::hit_test` must resolve the
        // exact HUD button (never the turf behind it) for BOTH native 16x16 and 32x32-sub16 buttons!
        for target_id in [throw_hud_id, throw_hud_id + 1] {
            let [cx, cy] =
                find_clickable_target_screen_pos(target_id, map_rect, &view, &cam, &assets, 0.0, 10.0)
                    .expect("find clickable HUD button");
            let pt = screen_to_logical(cx, cy);
            let direct_hit = hit_test(&ops, &cam, pt, 0.0, 10.0, |p| assets.get_or_request(p))
                .expect("direct hit_test must hit HUD");
            assert_eq!(direct_hit.id, target_id);
            assert!(direct_hit.screen);

            let cached_hit = cache
                .hit_test(&view, 1, &anim, 10.0, 0.0, &cam, pt, 0.0, 10.0, |p| {
                    assets.get_or_request(p)
                })
                .expect("HitTestCache::hit_test must hit HUD");
            assert_eq!(cached_hit.id, target_id);
            assert!(cached_hit.screen);
        }

        // Also verify `build_compact_state_snapshot` reports accurate clickable HUD `screen_x/y`.
        let ws = WorkspaceState::new();
        let wv = WebViewHost::new();
        // Directly verify `hud_screen_obj_map_pos` lands on each HUD button.
        for scr in &view.screen {
            let [hx, hy] = hud_screen_obj_map_pos(map_rect, &cam, scr, Some(&assets), 10.0)
                .expect("hud screen pos");
            let h = hit_test(&ops, &cam, screen_to_logical(hx, hy), 0.0, 10.0, |p| {
                assets.get_or_request(p)
            })
            .expect("reported HUD screen_x/y must hit the HUD button");
            assert_eq!(h.id, scr.id);
        }
        let _ = build_compact_state_snapshot(
            true,
            &ws,
            60.0,
            1.5,
            Some(&view),
            &cam,
            Some(&assets),
            &wv,
            &[],
            1,
            10.0,
            0.5,
            10.0,
            None,
        );
    }

    #[test]
    fn fast_brain_routes_batch_compact_state_and_events() {
        let make = |method: &str, path: &str, query: Vec<(&str, &str)>, body: &[u8]| HttpRequest {
            method: method.into(),
            path: path.into(),
            query: query
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            headers: HashMap::new(),
            body: body.to_vec(),
        };

        // GET /state?compact=1&since_chat=12
        match route_request(&make(
            "GET",
            "/state",
            vec![("compact", "1"), ("since_chat", "12")],
            b"",
        ))
        .unwrap()
        {
            AgentCommand::GetState {
                compact: true,
                since_chat: Some(12),
            } => {}
            other => panic!("unexpected GetState: {other:?}"),
        }

        // GET /events caps timeout_ms at 5000ms
        match route_request(&make(
            "GET",
            "/events",
            vec![
                ("since_rev", "42"),
                ("since_chat", "7"),
                ("timeout_ms", "99999"),
            ],
            b"",
        ))
        .unwrap()
        {
            AgentCommand::WaitEvents(q) => {
                assert_eq!(q.since_rev, Some(42));
                assert_eq!(q.since_chat, Some(7));
                assert_eq!(q.timeout_ms, MAX_EVENTS_TIMEOUT_MS);
            }
            other => panic!("unexpected WaitEvents: {other:?}"),
        }
        assert_eq!(
            route_request(&make("POST", "/events", vec![], b""))
                .unwrap_err()
                .status,
            405
        );

        // POST /batch with all 9 tagged action variants
        let batch_body = br#"{
            "actions": [
                {"type": "key", "action": "down", "key": "W"},
                {"type": "click_atom", "id": 101},
                {"type": "drag_atom", "from_id": 101, "to_id": 202},
                {"type": "mouse", "action": "move", "x": 50.0, "y": 60.0},
                {"type": "command", "text": "say fast"},
                {"type": "topic", "href": "?ping=1"},
                {"type": "tgui_act", "window_id": "tgui-window-1", "action": "press", "params": {"k": 1}},
                {"type": "prompt_reply", "value": "OK"},
                {"type": "step", "frames": 2}
            ]
        }"#;
        match route_request(&make("POST", "/batch", vec![], batch_body)).unwrap() {
            AgentCommand::Batch(b) => {
                assert_eq!(b.actions.len(), 9);
                assert!(matches!(b.actions[0], BatchAction::Key(_)));
                assert!(matches!(b.actions[1], BatchAction::ClickAtom(_)));
                assert!(matches!(b.actions[2], BatchAction::DragAtom(_)));
                assert!(matches!(b.actions[3], BatchAction::Mouse(_)));
                assert!(matches!(b.actions[4], BatchAction::Command(_)));
                assert!(matches!(b.actions[5], BatchAction::Topic(_)));
                assert!(matches!(b.actions[6], BatchAction::TguiAct(_)));
                assert!(matches!(b.actions[7], BatchAction::PromptReply(_)));
                assert!(matches!(b.actions[8], BatchAction::Step(_)));
            }
            other => panic!("unexpected Batch: {other:?}"),
        }
        assert_eq!(
            route_request(&make("GET", "/batch", vec![], b""))
                .unwrap_err()
                .status,
            405
        );
    }

    #[test]
    fn compact_state_includes_subtile_pose_filters_internals_and_slices_chat_delta() {
        use crate::protocol::{App, AtomRow, ScreenObjRow};

        let mut cam = CameraFollow::new(false);
        cam.cx = 20;
        cam.cy = 30;
        cam.rx = 7;
        cam.ry = 7;

        let view = DecodedView {
            is_delta: false,
            mob_id: Some(100),
            eye_id: Some(100),
            eye_step: None,
            eye_pixel: [0.0, 0.0],
            client_anim: None,
            eye_glide: Some(8.0),
            eye_mount: None,
            sight_shade: None,
            sight_opaque: None,
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
            sight_turf_opaque: None,
            sight_flags: 0,
            cx: 20,
            cy: 30,
            cz: Some(2),
            rx: 7,
            ry: 7,
            wt: Some(123.5),
            tl: 0.5,
            pipeline: true,
            atoms: vec![
                AtomRow {
                    id: 100,
                    x: 20,
                    y: 30,
                    rank: 2,
                    name: "Assistant".into(),
                    app: Arc::new(App {
                        x: Some(6.0),
                        y: Some(-4.0),
                        w: Some(2.0),
                        z: Some(1.0),
                        d: Some(4),
                        s: Some("human".into()),
                        density: Some(true),
                        ..Default::default()
                    }),
                    glide: Some(12.0),
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                },
                // Internal `*` render_target atom must be filtered out.
                AtomRow {
                    id: 101,
                    x: 20,
                    y: 30,
                    rank: 1,
                    name: "internal_fx".into(),
                    app: Arc::new(App {
                        rt: Some("*lighting".into()),
                        ..Default::default()
                    }),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                },
                // Internal unnamed click-through atom must be filtered out.
                AtomRow {
                    id: 102,
                    x: 21,
                    y: 30,
                    rank: 1,
                    name: "".into(),
                    app: Arc::new(App {
                        m: Some(0),
                        ..Default::default()
                    }),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                },
            ],
            screen: vec![
                // PLANE_MASTER must be skipped.
                ScreenObjRow {
                    id: 500,
                    screen_loc: "1,1".into(),
                    name: "hud_plane_master".into(),
                    app: Arc::new(App {
                        f: Some(PLANE_MASTER),
                        p: Some(20),
                        ..Default::default()
                    }),
                },
                // Offscreen `*` render target HUD object must be skipped.
                ScreenObjRow {
                    id: 501,
                    screen_loc: "1,1".into(),
                    name: "mask_relay".into(),
                    app: Arc::new(App {
                        rt: Some("*emissive".into()),
                        ..Default::default()
                    }),
                },
                // Real HUD button must be retained.
                ScreenObjRow {
                    id: 502,
                    screen_loc: "EAST-1:28,SOUTH+1:24".into(),
                    name: "throw/catch".into(),
                    app: Arc::new(App {
                        s: Some("act_throw_off".into()),
                        ..Default::default()
                    }),
                },
            ],
        };

        let mut ws = WorkspaceState::new();
        ws.connected = true;
        ws.rtt_ms = Some(14.5);
        for i in 0..5 {
            ws.push_chat_html(&format!("<span class='notice'>line {i}</span>"));
        }

        let mut wv = WebViewHost::new();
        wv.open_or_update(
            "window=tgui-window-1;titlebar=0",
            "<html><body>visible panel</body></html>",
        );
        wv.dispatch_window_js(
            "tgui-window-1.browser:update",
            &url_encode_component(
                r#"{"type":"update","payload":{"config":{"title":"Airlock","interface":{"name":"AirlockUI"}},"data":{"bolted":true}}}"#,
            ),
        );
        wv.open_or_update(
            "window=tgui-window-2;titlebar=0",
            "<html><body>hidden panel</body></html>",
        );
        let _ = wv.close_window("tgui-window-2");

        let sig_before = visible_tgui_signature(&wv, &[]);
        wv.dispatch_window_js(
            "tgui-window-1.browser:update",
            &url_encode_component(
                r#"{"type":"update","payload":{"config":{"title":"Airlock","interface":{"name":"AirlockUI"}},"data":{"bolted":false}}}"#,
            ),
        );
        let sig_after = visible_tgui_signature(&wv, &[]);
        assert_ne!(
            sig_before, sig_after,
            "visible_tgui_signature must detect TGUI data updates"
        );

        let snap = build_compact_state_snapshot(
            true,
            &ws,
            120.0,
            1.2,
            Some(&view),
            &cam,
            None,
            &wv,
            &[],
            99,
            123.5,
            0.5,
            123.5,
            Some(3),
        );
        let v = serde_json::to_value(&snap).expect("serialize compact snapshot");
        assert_eq!(v["compact"], true);
        assert_eq!(v["connected"], true);
        assert_eq!(v["rtt_ms"], 14.5);
        assert_eq!(v["player"]["x"], 20);
        assert_eq!(v["player"]["y"], 30);
        assert_eq!(v["player"]["z"], 2);
        assert_eq!(v["player"]["pixel_x"], 8.0);
        assert_eq!(v["player"]["pixel_y"], -3.0);
        assert_eq!(v["player"]["glide_size"], 12.0);
        assert_eq!(v["player"]["dir"], 4);
        assert_eq!(v["visible_atoms"].as_array().unwrap().len(), 1);
        assert_eq!(v["visible_atoms"][0]["id"], 100);
        assert_eq!(v["visible_atoms"][0]["density"], true);
        assert_eq!(v["hud_objects"].as_array().unwrap().len(), 1);
        assert_eq!(v["hud_objects"][0]["id"], 502);
        // Only visible webviews, metadata-only (no huge preview fields).
        let wvs = v["webviews"].as_array().unwrap();
        assert_eq!(wvs.len(), 1);
        assert_eq!(wvs[0]["id"], "tgui-window-1");
        assert_eq!(wvs[0]["tgui_interface"], "AirlockUI");
        assert!(wvs[0].get("tgui_data_preview").is_none());
        assert!(wvs[0].get("text_preview").is_none());
        // Chat delta from since_chat=3 onward.
        assert_eq!(v["chat_total"], 5);
        let chat = v["chat"].as_array().unwrap();
        assert_eq!(chat.len(), 2);
        assert_eq!(chat[0]["index"], 3);
        assert_eq!(chat[0]["plain"], "line 3");
        assert_eq!(chat[1]["index"], 4);
        assert_eq!(chat[1]["plain"], "line 4");
        assert!(chat[0].get("raw").is_none());

        // Verify monotonic chat_total survives ring-buffer eviction (> 600 messages).
        for i in 5..650 {
            ws.push_chat_html(&format!("line {i}"));
        }
        assert_eq!(ws.chat_total(), 650);
        let (total, tail) = collect_chat_since(&ws, Some(648));
        assert_eq!(total, 650);
        assert_eq!(tail.len(), 2);
        assert_eq!(tail[0].index, 648);
        assert_eq!(tail[0].plain, "line 648");
        assert_eq!(tail[1].index, 649);
        assert_eq!(tail[1].plain, "line 649");
    }

    #[test]
    fn key_down_and_up_hold_continuous_movement_cleanly() {
        use crate::protocol::ClientPacket;
        use crate::ui::workspace::WorkspaceAction;

        let mut ws = WorkspaceState::new();
        ws.connected = true;
        ws.set_server_tl(0.5); // 50ms repeat cadence

        let mut acts = Vec::new();
        assert!(ws.handle_key_down("W", false, false, false, 100.0, &mut acts));
        assert_eq!(ws.held_keys(), vec!["W".to_string()]);
        assert_eq!(acts.len(), 1);
        assert!(matches!(acts[0], WorkspaceAction::SendPacket(ClientPacket::Move { dir: 1, .. })));

        // Duplicate `down` while held is idempotent (no duplicate packet).
        acts.clear();
        assert!(ws.handle_key_down("W", false, false, false, 110.0, &mut acts));
        assert!(acts.is_empty());

        // Holding across frames emits repeated Move packets automatically.
        ws.tick_held_movement(160.0, &mut acts);
        assert_eq!(acts.len(), 1);
        assert!(matches!(acts[0], WorkspaceAction::SendPacket(ClientPacket::Move { dir: 1, .. })));

        // Releasing with `up` stops movement cleanly.
        acts.clear();
        ws.handle_key_up("W", &mut acts);
        assert!(ws.held_keys().is_empty());
        ws.tick_held_movement(300.0, &mut acts);
        assert!(acts.is_empty());
    }

    #[test]
    fn detect_click_ui_occlusion_flags_open_tgui_modal_covering_target() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
        let mut ws = WorkspaceState::new();
        let mut host = WebViewHost::new();
        let assets = AssetManager::new(1);
        let mut actions = Vec::new();

        host.open_or_update(
            "window=tgui-window-3;size=420x320",
            "<html><body>TGUI modal</body></html>",
        );
        host.apply_winset("tgui-window-3", "is-visible=true");

        for _ in 0..3 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |_ui| {});
                    ws.show_browse_windows(ctx, &mut host, &assets, &mut actions);
                },
            );
        }

        let visible = host.visible_window_ids();
        assert_eq!(visible, vec!["tgui-window-3".to_string()]);
        let modal_rect = ctx
            .memory(|m| m.area_rect(egui::Id::new(("browse_win", "tgui-window-3"))))
            .expect("browse_win modal rect recorded");

        // Point inside the open TGUI window is flagged as occluded with visible window IDs.
        let (occluded_inside, wins_inside) = detect_click_ui_occlusion(
            &ctx,
            modal_rect.center(),
            &visible,
            false,
            false,
        );
        assert!(occluded_inside);
        assert_eq!(wins_inside, vec!["tgui-window-3".to_string()]);

        // Point far outside the TGUI window on the bare map canvas is NOT occluded.
        let outside_pos = egui::pos2(8.0, 8.0);
        assert!(!modal_rect.contains(outside_pos));
        let (occluded_outside, _) =
            detect_click_ui_occlusion(&ctx, outside_pos, &visible, false, false);
        assert!(!occluded_outside);
    }
}
