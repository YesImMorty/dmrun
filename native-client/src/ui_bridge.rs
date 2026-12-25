//! In-process loopback HTTP + WebSocket UI Bridge (`NativeBridge` v1).
//!
//! Serves the Unified Native UI Shell bundle (`native-shell.html`, `native-shell.js`,
//! `native-shell.css`) on `127.0.0.1:<ephemeral>` protected by a per-launch cryptographically
//! random 32-byte hex token, proxies remote `/cache/`, `/rsc/`, `/rgba/`, `/meta/`, `/font/`,
//! and `/skin` assets with an in-memory raw-byte `browse_rsc` store + SHA-256 disk cache,
//! persists per-server `hubStorage`/`byondstorage` atomically as JSON, and bridges
//! bidirectional JSON messages over `/ws` with pre-`shell_ready` buffering.

use futures_util::{SinkExt, StreamExt};
use parking_lot::{Mutex, RwLock};
use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, Semaphore, mpsc};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{
    ErrorResponse, Request as WsRequest, Response as WsResponse,
};
use tokio_tungstenite::tungstenite::http::StatusCode;

const MAX_HTTP_HEADER_BYTES: usize = 64 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 16 * 1024 * 1024;
const MAX_PROMPT_UPLOAD_BODY_BYTES: usize = 64 * 1024 * 1024;
const MAX_PROMPT_UPLOAD_RESPONSE_BYTES: usize = 64 * 1024;
const MAX_UPSTREAM_ASSET_BYTES: usize = 64 * 1024 * 1024;
const MAX_MEMORY_ASSETS_BYTES: usize = 32 * 1024 * 1024;
/// Bounded concurrency for background NTFS/Defender disk-cache writes so WebView2
/// HTTP 200 responses never block on disk I/O while burst loads stay bounded.
const MAX_CONCURRENT_DISK_CACHE_WRITES: usize = 8;
/// Upper bound on total bytes held in the in-flight write-through pending disk cache map.
const MAX_PENDING_DISK_WRITE_BYTES: usize = 64 * 1024 * 1024;
const MAX_PRE_READY_BUFFER: usize = 4096;
/// Hard bound on queued active WebSocket outbound messages so a stalled WebView2 process
/// can never grow the bridge channel unboundedly into an OOM.
const MAX_WS_OUTBOUND_QUEUE: usize = 2048;
/// Remaining free-slot threshold below which coalescable high-rate telemetry/status frames
/// are shed immediately, reserving the upper half of the queue for real UI/chat/control packets.
const WS_OUTBOUND_TELEMETRY_RESERVE: usize = MAX_WS_OUTBOUND_QUEUE / 2;
const AUTH_COOKIE_NAME: &str = "dmrun_tok";
const AUTH_HEADER_NAME: &str = "x-dmrun-token";
const DISK_CACHE_V2_MAGIC: &[u8; 4] = b"DMC2";

/// Configuration overrides for [`UiBridgeServer`] (defaults use OS app-data/cache paths
/// and auto-discovered `client/dist/native-shell` bundle).
#[derive(Debug, Clone, Default)]
pub struct UiBridgeConfig {
    /// Optional explicit directory holding `index.html`, `app.js`, and `style.css`.
    pub shell_bundle_dir: Option<PathBuf>,
    /// Optional disk cache root override for proxied `/cache/`, `/rsc/`, `/rgba/`, `/meta/`, `/font/` assets.
    pub cache_dir: Option<PathBuf>,
    /// Optional directory override for persistent `hubStorage` JSON files.
    pub storage_dir: Option<PathBuf>,
    /// Optional initial remote DMRun server base URL (e.g. `http://127.0.0.1:8390`).
    pub remote_server_url: Option<String>,
}

/// Top-level native shell mode toggled by `app.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NativeMode {
    Launcher,
    #[serde(rename = "ingame")]
    InGame,
}

/// Live telemetry payload pushed to the Shell header via `{"t":"native_status", ...}`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeStatusPayload {
    pub connected: bool,
    pub fps: f32,
    pub gpu: String,
    pub backend: String,
    pub frame_ms: f32,
    pub ping_ms: f32,
    pub protocol: String,
}

/// Inbound events sent by the Unified Native UI Shell over `/ws` (`NativeBridge` v1).
#[derive(Debug, Clone, PartialEq)]
pub enum UiBridgeEvent {
    ShellReady,
    StageRect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        dpr: f64,
        vw: f64,
        vh: f64,
        phys_x: i32,
        phys_y: i32,
        phys_w: u32,
        phys_h: u32,
    },
    StageFocus {
        focused: bool,
    },
    MapPointer {
        kind: String,
        x: f64,
        y: f64,
        button: i32,
        buttons: u32,
        delta_x: f64,
        delta_y: f64,
        shift: bool,
        ctrl: bool,
        alt: bool,
    },
    SubmapMouse {
        kind: String,
        control: String,
        id: u64,
        ix: i32,
        iy: i32,
        vx: Option<i32>,
        vy: Option<i32>,
        button: String,
        shift: bool,
        ctrl: bool,
        alt: bool,
        sl: String,
        double: bool,
        dx: f32,
        dy: f32,
        x: i32,
        y: i32,
    },
    MapKey {
        kind: String,
        code: String,
        key: String,
        shift: bool,
        ctrl: bool,
        alt: bool,
        repeat: bool,
    },
    Topic {
        href: String,
        window: Option<String>,
    },
    Command {
        text: String,
    },
    WinsetSync {
        control: String,
        params: String,
    },
    WingetReply {
        id: u64,
        values: Map<String, Value>,
    },
    PromptReply {
        id: u64,
        value: Option<String>,
    },
    ContextMenuSelect {
        id: u64,
        proc: String,
        holder: Option<u64>,
        verb: String,
        target: String,
    },
    MeasureReply {
        id: u64,
        width: f64,
        height: f64,
    },
    RenderIconReply {
        id: u64,
        data_url: String,
        png: String,
    },
    StatPanel {
        name: String,
    },
    InspectorTelemetry,
    Inspect {
        id: u64,
    },
    StatClick {
        id: u64,
    },
    OpenExternal {
        url: String,
    },
    NativeAction {
        action: String,
        payload: Value,
    },
}

#[derive(Debug, Clone)]
struct MemoryAsset {
    bytes: Arc<[u8]>,
    content_type: String,
}

#[derive(Debug)]
struct MemoryAssetEntry {
    asset: MemoryAsset,
    aliases: Vec<String>,
}

/// Bounded FIFO/LRU in-memory `browse_rsc` store enforcing a strict total byte cap
/// (`MAX_MEMORY_ASSETS_BYTES`) with exact unique-payload accounting across path aliases.
#[derive(Debug)]
struct MemoryAssetCache {
    max_bytes: usize,
    total_bytes: usize,
    entries: HashMap<String, MemoryAssetEntry>,
    index: HashMap<String, String>,
    order: VecDeque<String>,
}

impl MemoryAssetCache {
    fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            total_bytes: 0,
            entries: HashMap::new(),
            index: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn get(&self, key: &str) -> Option<MemoryAsset> {
        let canon = self.index.get(key)?;
        self.entries.get(canon).map(|e| e.asset.clone())
    }

    fn insert(&mut self, norm: String, asset: MemoryAsset) {
        let len = asset.bytes.len();
        if len == 0 {
            return;
        }
        if self.entries.contains_key(&norm) {
            self.remove_canonical(&norm);
        }
        if len > self.max_bytes {
            return;
        }
        while self.total_bytes.saturating_add(len) > self.max_bytes {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(entry) = self.entries.remove(&oldest) {
                self.total_bytes = self.total_bytes.saturating_sub(entry.asset.bytes.len());
                for alias in &entry.aliases {
                    if self.index.get(alias).map(String::as_str) == Some(oldest.as_str()) {
                        self.index.remove(alias);
                    }
                }
            }
        }

        let mut aliases = Vec::with_capacity(3);
        self.index.insert(norm.clone(), norm.clone());
        aliases.push(norm.clone());

        let lower = norm.to_ascii_lowercase();
        if lower != norm {
            self.index.insert(lower.clone(), norm.clone());
            aliases.push(lower);
        }
        // Also index by basename when there are no slashes or when prefixed by scope.
        if let Some(leaf) = norm.rsplit('/').next() {
            if !leaf.is_empty() && leaf != norm {
                let leaf_lower = leaf.to_ascii_lowercase();
                if !self.index.contains_key(&leaf_lower) {
                    self.index.insert(leaf_lower.clone(), norm.clone());
                    aliases.push(leaf_lower);
                }
            }
        }

        self.total_bytes = self.total_bytes.saturating_add(len);
        self.entries
            .insert(norm.clone(), MemoryAssetEntry { asset, aliases });
        self.order.push_back(norm);
    }

    fn remove_canonical(&mut self, canon: &str) {
        if let Some(entry) = self.entries.remove(canon) {
            self.total_bytes = self.total_bytes.saturating_sub(entry.asset.bytes.len());
            for alias in &entry.aliases {
                if self.index.get(alias).map(String::as_str) == Some(canon) {
                    self.index.remove(alias);
                }
            }
        }
        if let Some(pos) = self.order.iter().position(|k| k == canon) {
            self.order.remove(pos);
        }
    }

    fn invalidate_matching(&mut self, needles: &[String]) {
        let to_remove: Vec<String> = self
            .entries
            .iter()
            .filter_map(|(canon, entry)| {
                let matched = entry.aliases.iter().any(|alias| {
                    let kl = alias.to_ascii_lowercase();
                    needles
                        .iter()
                        .any(|n| kl == *n || kl.ends_with(&format!("/{n}")))
                });
                matched.then(|| canon.clone())
            })
            .collect();
        for canon in to_remove {
            self.remove_canonical(&canon);
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.index.clear();
        self.order.clear();
        self.total_bytes = 0;
    }

    #[cfg(test)]
    fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

struct OutboundState {
    shell_ready: bool,
    active_tx: Option<mpsc::Sender<String>>,
    buffered: VecDeque<String>,
    dropped_backpressure: u64,
}

impl OutboundState {
    fn new() -> Self {
        Self {
            shell_ready: false,
            active_tx: None,
            buffered: VecDeque::new(),
            dropped_backpressure: 0,
        }
    }

    fn send_or_buffer(&mut self, text: String) {
        if self.shell_ready {
            if let Some(tx) = self.active_tx.as_ref() {
                if tx.capacity() <= WS_OUTBOUND_TELEMETRY_RESERVE
                    && is_coalescable_telemetry_json(&text)
                {
                    self.dropped_backpressure = self.dropped_backpressure.saturating_add(1);
                    return;
                }
                match tx.try_send(text) {
                    Ok(()) => return,
                    Err(mpsc::error::TrySendError::Full(_)) => {
                        self.dropped_backpressure = self.dropped_backpressure.saturating_add(1);
                        if self.dropped_backpressure == 1 || self.dropped_backpressure % 256 == 0 {
                            tracing::warn!(
                                "UiBridge WS outbound queue full ({MAX_WS_OUTBOUND_QUEUE}); dropped {} messages under backpressure",
                                self.dropped_backpressure
                            );
                        }
                        return;
                    }
                    Err(mpsc::error::TrySendError::Closed(unsent)) => {
                        // Active sink closed unexpectedly — re-buffer without cloning until shell reconnects.
                        self.shell_ready = false;
                        self.active_tx = None;
                        if self.buffered.len() >= MAX_PRE_READY_BUFFER {
                            self.buffered.pop_front();
                        }
                        self.buffered.push_back(unsent);
                        return;
                    }
                }
            }
            self.shell_ready = false;
            self.active_tx = None;
        }
        if self.buffered.len() >= MAX_PRE_READY_BUFFER {
            self.buffered.pop_front();
        }
        self.buffered.push_back(text);
    }

    fn attach_ws(&mut self, tx: mpsc::Sender<String>) {
        self.active_tx = Some(tx);
        self.shell_ready = false;
    }

    fn mark_ready_and_flush(&mut self) -> usize {
        self.shell_ready = true;
        let mut flushed = 0usize;
        if let Some(tx) = self.active_tx.as_ref() {
            while let Some(msg) = self.buffered.pop_front() {
                if tx.capacity() <= WS_OUTBOUND_TELEMETRY_RESERVE
                    && is_coalescable_telemetry_json(&msg)
                {
                    self.dropped_backpressure = self.dropped_backpressure.saturating_add(1);
                    continue;
                }
                match tx.try_send(msg) {
                    Ok(()) => flushed += 1,
                    Err(mpsc::error::TrySendError::Full(unsent)) => {
                        self.buffered.push_front(unsent);
                        self.dropped_backpressure = self.dropped_backpressure.saturating_add(1);
                        break;
                    }
                    Err(mpsc::error::TrySendError::Closed(unsent)) => {
                        self.buffered.push_front(unsent);
                        self.shell_ready = false;
                        self.active_tx = None;
                        break;
                    }
                }
            }
        }
        flushed
    }

    fn clear_session_buffered(&mut self) {
        self.buffered.retain(|msg| !is_session_ui_packet_json(msg));
    }

    fn detach_ws_if_same(&mut self, tx: &mpsc::Sender<String>) {
        if self
            .active_tx
            .as_ref()
            .is_some_and(|cur| cur.same_channel(tx))
        {
            self.active_tx = None;
            self.shell_ready = false;
        }
    }
}

/// Returns `true` for high-frequency coalescable telemetry/status packets that may be safely
/// dropped first whenever the active WebView2 WS outbound queue backs up.
fn is_coalescable_telemetry_json(raw: &str) -> bool {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return false;
    };
    let Some(tag) = val.get("t").and_then(|v| v.as_str()) else {
        return false;
    };
    matches!(
        tag,
        "native_telemetry" | "native_status" | "acoustic_pulse" | "native_submap_ops"
    )
}

/// Returns `true` for per-session game/UI packets that must be purged from the
/// pre-ready outbound buffer when resetting a session (while preserving host
/// window/settings/launcher/updater state packets).
fn is_session_ui_packet_json(raw: &str) -> bool {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return false;
    };
    let Some(tag) = val.get("t").and_then(|v| v.as_str()) else {
        return false;
    };
    matches!(
        tag,
        "native_init"
            | "native_session_connected"
            | "native_session_reset"
            | "native_submap_ops"
            | "acoustic_pulse"
            | "browse"
            | "browse_rsc"
            | "output"
            | "chat"
            | "msg"
            | "winset"
            | "winget"
            | "winshow"
            | "winclone"
            | "skin"
            | "verbs"
            | "statpanels"
            | "cache_scope"
            | "view_meta"
            | "prompt"
            | "alert"
            | "list_prompt"
            | "link"
    )
}

struct StorageState {
    dir: PathBuf,
    server_hash: String,
    values: HashMap<String, String>,
}

impl StorageState {
    fn new(dir: PathBuf, remote_server_url: Option<&str>) -> Self {
        let server_hash = hash_server_key(remote_server_url.unwrap_or("default"));
        let mut state = Self {
            dir,
            server_hash,
            values: HashMap::new(),
        };
        state.load_from_disk();
        state.ensure_splurt_chat_seed();
        state
    }

    fn switch_server(&mut self, remote_server_url: Option<&str>) {
        let next_hash = hash_server_key(remote_server_url.unwrap_or("default"));
        if next_hash == self.server_hash {
            return;
        }
        self.server_hash = next_hash;
        self.values.clear();
        self.load_from_disk();
        self.ensure_splurt_chat_seed();
    }

    fn file_path(&self) -> PathBuf {
        self.dir.join(format!("{}.json", self.server_hash))
    }

    fn load_from_disk(&mut self) {
        let path = self.file_path();
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return;
        };
        let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) else {
            return;
        };
        for (k, v) in map {
            let Some(s) = value_to_storage_string(v) else {
                continue;
            };
            if is_corrupted_tgui_geometry(&s) {
                continue;
            }
            self.values.insert(k, s);
        }
    }

    fn ensure_splurt_chat_seed(&mut self) {
        let has_chat_state = self.values.keys().any(|k| k.ends_with("chat-state"));
        if !has_chat_state {
            self.values
                .insert("chat-state".to_string(), default_splurt_chat_state_json());
        }
    }

    fn set(&mut self, key: String, value: String) -> io::Result<()> {
        if is_corrupted_tgui_geometry(&value) {
            self.values.remove(&key);
        } else {
            self.values.insert(key, value);
        }
        self.save_atomic()
    }

    fn remove(&mut self, key: &str) -> io::Result<()> {
        self.values.remove(key);
        self.save_atomic()
    }

    fn clear(&mut self) -> io::Result<()> {
        self.values.clear();
        self.ensure_splurt_chat_seed();
        self.save_atomic()
    }

    fn snapshot_json_map(&self) -> Map<String, Value> {
        let mut out = Map::with_capacity(self.values.len());
        for (k, v) in &self.values {
            out.insert(k.clone(), Value::String(v.clone()));
        }
        out
    }

    fn save_atomic(&self) -> io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let path = self.file_path();
        let seq = ATOMIC_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = self.dir.join(format!(
            ".{}.tmp.{}.{seq}",
            self.server_hash,
            std::process::id()
        ));
        let json = serde_json::to_string_pretty(&self.values)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        std::fs::write(&tmp, json.as_bytes())?;
        // On Windows, rename fails if target exists; remove first when needed.
        if let Err(err) = std::fs::rename(&tmp, &path) {
            let _ = std::fs::remove_file(&path);
            if let Err(err2) = std::fs::rename(&tmp, &path) {
                let _ = std::fs::remove_file(&tmp);
                return Err(err2.kind().eq(&io::ErrorKind::NotFound).then_some(err).unwrap_or(err2));
            }
        }
        Ok(())
    }
}

static ATOMIC_TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
struct StudioUpstream {
    base_url: String,
    token: String,
}

#[derive(Debug, Clone)]
struct PendingDiskEntry {
    generation: u64,
    content_type: String,
    etag: Option<String>,
    body: Arc<[u8]>,
}

#[derive(Debug, Default)]
struct PendingDiskCache {
    entries: HashMap<String, PendingDiskEntry>,
    total_bytes: usize,
}

impl PendingDiskCache {
    fn get(&self, key: &str) -> Option<(String, Option<String>, Arc<[u8]>)> {
        self.entries
            .get(key)
            .map(|e| (e.content_type.clone(), e.etag.clone(), Arc::clone(&e.body)))
    }

    fn insert(&mut self, key: String, entry: PendingDiskEntry) -> bool {
        let new_len = entry.body.len();
        let existing_len = self.entries.get(&key).map_or(0, |e| e.body.len());
        let projected = self
            .total_bytes
            .saturating_sub(existing_len)
            .saturating_add(new_len);
        if projected > MAX_PENDING_DISK_WRITE_BYTES {
            return false;
        }
        if let Some(prev) = self.entries.insert(key, entry) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.body.len());
        }
        self.total_bytes = self.total_bytes.saturating_add(new_len);
        true
    }

    fn is_current(&self, key: &str, generation: u64) -> bool {
        self.entries
            .get(key)
            .is_some_and(|e| e.generation == generation)
    }

    fn finish_if_current(&mut self, key: &str, generation: u64) -> bool {
        if self.is_current(key, generation) {
            if let Some(removed) = self.entries.remove(key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.body.len());
            }
            return true;
        }
        false
    }

    fn invalidate_matching(&mut self, needles: &[String]) {
        let to_remove: Vec<String> = self
            .entries
            .keys()
            .filter(|k| {
                let kl = k.trim_start_matches('/').to_ascii_lowercase();
                needles
                    .iter()
                    .any(|n| kl == *n || kl.ends_with(&format!("/{n}")))
            })
            .cloned()
            .collect();
        for k in to_remove {
            if let Some(removed) = self.entries.remove(&k) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.body.len());
            }
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
    }
}

struct BridgeShared {
    token: String,
    port: u16,
    shell_bundle_dir: Option<PathBuf>,
    cache_dir: PathBuf,
    remote_server_url: RwLock<Option<String>>,
    cache_scope: RwLock<Option<String>>,
    studio_upstream: RwLock<Option<StudioUpstream>>,
    memory_assets: RwLock<MemoryAssetCache>,
    pending_disk_writes: RwLock<PendingDiskCache>,
    disk_write_sem: Arc<Semaphore>,
    disk_write_gen: AtomicU64,
    /// Shared while a finished write replaces the cached file, exclusive while assets are invalidated.
    disk_publish: RwLock<()>,
    created_cache_dirs: Mutex<HashSet<PathBuf>>,
    disk_index: RwLock<HashMap<String, PathBuf>>,
    storage: RwLock<StorageState>,
    outbound: RwLock<OutboundState>,
    acoustic_hud: RwLock<crate::audio::AcousticHud>,
    theme_style: RwLock<crate::config::ThemeStyle>,
    shell_ready_flag: AtomicBool,
    event_tx: mpsc::UnboundedSender<UiBridgeEvent>,
    wake_cb: RwLock<Option<Arc<dyn Fn() + Send + Sync>>>,
    http_agent: ureq::Agent,
    studio_sse_agent: ureq::Agent,
    shutdown_notify: Arc<Notify>,
    shutdown_flag: AtomicBool,
    #[cfg(test)]
    test_disk_write_delay_ms: AtomicU64,
    #[cfg(test)]
    test_active_disk_writes: AtomicU64,
    #[cfg(test)]
    test_max_concurrent_disk_writes: AtomicU64,
}

impl BridgeShared {
    fn notify_wake(&self) {
        if let Some(cb) = self.wake_cb.read().as_ref().cloned() {
            cb();
        }
    }

    fn verify_token(&self, candidate: Option<&str>) -> bool {
        let Some(c) = candidate else {
            return false;
        };
        constant_time_eq(c.as_bytes(), self.token.as_bytes())
    }

    fn port_cookie_name(&self) -> String {
        format!("{AUTH_COOKIE_NAME}_{}", self.port)
    }

    /// Build both a port-scoped cookie (`dmrun_tok_<port>`) and the legacy compatibility
    /// cookie (`dmrun_tok`) with `SameSite=Lax`.
    ///
    /// RFC 6265 cookies are host-scoped (`127.0.0.1`), not port-scoped: without a
    /// port-scoped cookie name, launching a second `dmrun-client` window overwrites
    /// `dmrun_tok` for every other loopback bridge. Using `SameSite=Lax` (instead of
    /// `Strict`) keeps cross-site CSRF & cross-site subresource protection intact while
    /// preventing WebView2 / WebKitGTK from withholding cookies on same-origin iframe
    /// navigations from `about:blank`.
    fn auth_set_cookie_headers(&self) -> (String, String) {
        let port_cookie = format!(
            "{}={}; Path=/; SameSite=Lax",
            self.port_cookie_name(),
            self.token
        );
        let compat_cookie = format!("{AUTH_COOKIE_NAME}={}; Path=/; SameSite=Lax", self.token);
        (port_cookie, compat_cookie)
    }

    /// Authenticate an HTTP request against the bridge token via any supported carrier:
    /// - `X-DMRun-Token` header
    /// - `Cookie: dmrun_tok_<port>=...` or `Cookie: dmrun_tok=...` (scanning ALL occurrences
    ///   so a stale duplicate cookie can never shadow a valid one)
    /// - `?dmrun_tok=...` (dedicated bridge query param that never collides with Studio's `?token=`)
    /// - `?token=...` (entry URL / compatibility param)
    fn verify_request_auth(&self, req: &ParsedHttpRequest) -> bool {
        if let Some(tok) = req.headers.get(AUTH_HEADER_NAME) {
            if self.verify_token(Some(tok.as_str())) {
                return true;
            }
        }
        if let Some(cookie_hdr) = req.headers.get("cookie") {
            let port_name = self.port_cookie_name();
            if cookie_matches_token(cookie_hdr, &port_name, &self.token)
                || cookie_matches_token(cookie_hdr, AUTH_COOKIE_NAME, &self.token)
            {
                return true;
            }
        }
        if query_param_matches(&req.query, AUTH_COOKIE_NAME, &self.token)
            || query_param_matches(&req.query, "token", &self.token)
        {
            return true;
        }
        false
    }

    fn verify_ws_request_auth(&self, req: &WsRequest) -> bool {
        if let Some(hdr) = req
            .headers()
            .get(AUTH_HEADER_NAME)
            .and_then(|v| v.to_str().ok())
        {
            if self.verify_token(Some(hdr)) {
                return true;
            }
        }
        if let Some(q) = req.uri().query() {
            if query_param_matches(q, AUTH_COOKIE_NAME, &self.token)
                || query_param_matches(q, "token", &self.token)
            {
                return true;
            }
        }
        let port_name = self.port_cookie_name();
        for hdr in req.headers().get_all("cookie") {
            if let Ok(s) = hdr.to_str() {
                if cookie_matches_token(s, &port_name, &self.token)
                    || cookie_matches_token(s, AUTH_COOKIE_NAME, &self.token)
                {
                    return true;
                }
            }
        }
        false
    }

    fn current_server_hash(&self) -> String {
        let url = self.remote_server_url.read();
        hash_server_key(url.as_deref().unwrap_or("default"))
    }

    fn lookup_memory_asset(&self, req_path: &str) -> Option<MemoryAsset> {
        let map = self.memory_assets.read();
        let trimmed = req_path.trim_start_matches('/');
        if let Some(hit) = map.get(trimmed) {
            return Some(hit);
        }
        let lower = trimmed.to_ascii_lowercase();
        if let Some(hit) = map.get(&lower) {
            return Some(hit);
        }
        // Strip `/cache/<scope>/` or `/rsc/` prefixes to match bare `browse_rsc` file names.
        if let Some(rest) = trimmed.strip_prefix("cache/") {
            if let Some(hit) = map.get(rest).or_else(|| map.get(&rest.to_ascii_lowercase())) {
                return Some(hit);
            }
            if let Some((_, after_scope)) = rest.split_once('/') {
                if let Some(hit) = map
                    .get(after_scope)
                    .or_else(|| map.get(&after_scope.to_ascii_lowercase()))
                {
                    return Some(hit);
                }
            }
        } else if let Some(rest) = trimmed.strip_prefix("rsc/") {
            if let Some(hit) = map.get(rest).or_else(|| map.get(&rest.to_ascii_lowercase())) {
                return Some(hit);
            }
        }
        None
    }

    fn register_memory_asset(&self, name: &str, bytes: Vec<u8>, content_type: Option<&str>) {
        if bytes.is_empty() {
            return;
        }
        let norm = normalize_asset_key(name);
        if norm.is_empty() {
            return;
        }
        let raw_mime = content_type
            .map(str::to_owned)
            .unwrap_or_else(|| guess_content_type(&norm).to_string());
        let mime = refine_image_content_type(&raw_mime, &bytes);
        let asset = MemoryAsset {
            bytes: Arc::from(bytes),
            content_type: mime,
        };
        self.memory_assets.write().insert(norm, asset);
    }

    fn disk_cache_path(&self, req_path: &str) -> PathBuf {
        let server_hash = self.current_server_hash();
        let key_hash = sha256_hex(req_path.as_bytes());
        self.cache_dir
            .join(server_hash)
            .join(&key_hash[..2])
            .join(format!("{key_hash}.bin"))
    }

    fn read_disk_cache_with_etag(&self, req_path: &str) -> Option<(String, Option<String>, Vec<u8>)> {
        let path = self.disk_cache_path(req_path);
        let raw = std::fs::read(&path).ok()?;
        decode_disk_cache_entry_with_etag(&raw)
    }

    fn lookup_pending_disk_write(
        &self,
        disk_cache_key: &str,
    ) -> Option<(String, Option<String>, Arc<[u8]>)> {
        self.pending_disk_writes.read().get(disk_cache_key)
    }

    /// Record a freshly fetched upstream payload synchronously in the in-memory pending
    /// write-through map (so immediate repeat requests hit RAM in O(1)) and fire-and-forget
    /// the NTFS/Defender disk write on a bounded concurrency semaphore (max 8).
    fn schedule_async_disk_cache_write(
        self: &Arc<Self>,
        disk_cache_key: String,
        content_type: String,
        etag: Option<String>,
        body: Arc<[u8]>,
    ) {
        let generation = self.disk_write_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let tracked = self.pending_disk_writes.write().insert(
            disk_cache_key.clone(),
            PendingDiskEntry {
                generation,
                content_type: content_type.clone(),
                etag: etag.clone(),
                body: Arc::clone(&body),
            },
        );
        if !tracked {
            // Burst exceeded pending-write memory cap; skip caching this item to disk rather
            // than blocking WebView2 or growing RAM unboundedly.
            return;
        }
        let bridge = Arc::clone(self);
        tokio::spawn(async move {
            let Ok(_permit) = Arc::clone(&bridge.disk_write_sem).acquire_owned().await else {
                bridge
                    .pending_disk_writes
                    .write()
                    .finish_if_current(&disk_cache_key, generation);
                return;
            };
            let bridge_blk = Arc::clone(&bridge);
            let _ = tokio::task::spawn_blocking(move || {
                if !bridge_blk
                    .pending_disk_writes
                    .read()
                    .is_current(&disk_cache_key, generation)
                {
                    return;
                }
                #[cfg(test)]
                {
                    let cur = bridge_blk
                        .test_active_disk_writes
                        .fetch_add(1, Ordering::SeqCst)
                        + 1;
                    bridge_blk
                        .test_max_concurrent_disk_writes
                        .fetch_max(cur, Ordering::SeqCst);
                    let delay = bridge_blk.test_disk_write_delay_ms.load(Ordering::Relaxed);
                    if delay > 0 {
                        std::thread::sleep(Duration::from_millis(delay));
                    }
                }
                bridge_blk.write_disk_cache_with_etag(
                    &disk_cache_key,
                    generation,
                    &content_type,
                    etag.as_deref(),
                    &body,
                );
                #[cfg(test)]
                {
                    bridge_blk
                        .test_active_disk_writes
                        .fetch_sub(1, Ordering::SeqCst);
                }
                bridge_blk
                    .pending_disk_writes
                    .write()
                    .finish_if_current(&disk_cache_key, generation);
            })
            .await;
        });
    }

    fn ensure_cache_dir(&self, dir: &Path) -> io::Result<()> {
        if self.created_cache_dirs.lock().contains(dir) {
            return Ok(());
        }
        std::fs::create_dir_all(dir)?;
        self.created_cache_dirs.lock().insert(dir.to_path_buf());
        Ok(())
    }

    fn write_disk_cache_with_etag(
        &self,
        req_path: &str,
        generation: u64,
        content_type: &str,
        etag: Option<&str>,
        body: &[u8],
    ) -> bool {
        let path = self.disk_cache_path(req_path);
        if let Some(parent) = path.parent() {
            if self.ensure_cache_dir(parent).is_err() {
                return false;
            }
        }
        let encoded = encode_disk_cache_entry_with_etag(content_type, etag, body);
        let seq = ATOMIC_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_extension(format!("tmp.{}.{seq}", std::process::id()));
        let write_ok = match std::fs::write(&tmp, &encoded) {
            Ok(()) => true,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if let Some(parent) = path.parent() {
                    self.created_cache_dirs.lock().remove(parent);
                    self.ensure_cache_dir(parent).is_ok() && std::fs::write(&tmp, &encoded).is_ok()
                } else {
                    false
                }
            }
            Err(_) => false,
        };
        if !write_ok {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        let _publishing = self.disk_publish.read();
        if !self.pending_disk_writes.read().is_current(req_path, generation) {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        let renamed = {
            #[cfg(target_os = "windows")]
            {
                let mut ok = false;
                for attempt in 0..=3 {
                    match std::fs::rename(&tmp, &path) {
                        Ok(()) => {
                            ok = true;
                            break;
                        }
                        Err(e) => {
                            if matches!(e.raw_os_error(), Some(5) | Some(32)) && attempt < 3 {
                                std::thread::sleep(Duration::from_millis(10));
                                continue;
                            }
                            let _ = std::fs::remove_file(&path);
                            if std::fs::rename(&tmp, &path).is_ok() {
                                ok = true;
                                break;
                            }
                            if attempt < 3 {
                                std::thread::sleep(Duration::from_millis(10));
                            }
                        }
                    }
                }
                ok
            }
            #[cfg(not(target_os = "windows"))]
            {
                if std::fs::rename(&tmp, &path).is_ok() {
                    true
                } else {
                    let _ = std::fs::remove_file(&path);
                    std::fs::rename(&tmp, &path).is_ok()
                }
            }
        };
        if !renamed {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        self.disk_index
            .write()
            .insert(req_path.trim_start_matches('/').to_ascii_lowercase(), path);
        true
    }

    fn invalidate_disk_paths(&self, paths: &[String]) {
        let needles: Vec<String> = paths
            .iter()
            .map(|p| normalize_asset_key(p).to_ascii_lowercase())
            .filter(|p| !p.is_empty())
            .collect();
        if needles.is_empty() {
            return;
        }
        let _invalidating = self.disk_publish.write();
        self.pending_disk_writes.write().invalidate_matching(&needles);
        let mut idx = self.disk_index.write();
        let mut to_remove = Vec::new();
        for (k, file) in idx.iter() {
            if needles.iter().any(|n| k == n || k.ends_with(&format!("/{n}"))) {
                let _ = std::fs::remove_file(file);
                to_remove.push(k.clone());
            }
        }
        for k in to_remove {
            idx.remove(&k);
        }
    }

    fn invalidate_paths(&self, paths: &[String]) {
        let needles: Vec<String> = paths
            .iter()
            .map(|p| normalize_asset_key(p).to_ascii_lowercase())
            .filter(|p| !p.is_empty())
            .collect();
        if needles.is_empty() {
            return;
        }
        {
            self.memory_assets.write().invalidate_matching(&needles);
        }
        self.invalidate_disk_paths(paths);
    }

    fn load_shell_bundle_file(&self, filename: &str) -> Option<Vec<u8>> {
        for dir in candidate_shell_bundle_dirs(self.shell_bundle_dir.as_deref()) {
            let path = dir.join(filename);
            if let Ok(bytes) = std::fs::read(&path) {
                if !bytes.is_empty() {
                    return Some(bytes);
                }
            }
        }
        None
    }

    fn load_hero_station_asset(&self, prefer_png: bool) -> Option<(Vec<u8>, String)> {
        let mut webp_candidates: Vec<PathBuf> = Vec::new();
        let mut png_candidates: Vec<PathBuf> = Vec::new();

        for dir in candidate_shell_bundle_dirs(self.shell_bundle_dir.as_deref()) {
            webp_candidates.push(dir.join("hero-station.webp"));
            webp_candidates.push(dir.join("brand/hero-station.webp"));
            webp_candidates.push(dir.join("assets/hero-station.webp"));
            png_candidates.push(dir.join("assets/hero-station.png"));
            png_candidates.push(dir.join("hero-station.png"));
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(exe_dir) = exe.parent() {
                webp_candidates.push(exe_dir.join("hero-station.webp"));
                webp_candidates.push(exe_dir.join("assets/hero-station.webp"));
                webp_candidates.push(exe_dir.join("brand/hero-station.webp"));
                webp_candidates.push(exe_dir.join("../assets/hero-station.webp"));
                png_candidates.push(exe_dir.join("assets/hero-station.png"));
                png_candidates.push(exe_dir.join("hero-station.png"));
                png_candidates.push(exe_dir.join("../assets/hero-station.png"));
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            webp_candidates.push(cwd.join("client/src/brand/hero-station.webp"));
            webp_candidates.push(cwd.join("../client/src/brand/hero-station.webp"));
            png_candidates.push(cwd.join("assets/hero-station.png"));
            png_candidates.push(cwd.join("native-client/assets/hero-station.png"));
            png_candidates.push(cwd.join("../native-client/assets/hero-station.png"));
        }
        webp_candidates.push(PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../client/src/brand/hero-station.webp"
        )));
        png_candidates.push(PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/hero-station.png"
        )));

        let ordered = if prefer_png {
            png_candidates.into_iter().chain(webp_candidates)
        } else {
            webp_candidates.into_iter().chain(png_candidates)
        };

        for path in ordered {
            if let Ok(bytes) = std::fs::read(&path) {
                if !bytes.is_empty() {
                    let declared = guess_content_type(&path.to_string_lossy());
                    let mime = refine_image_content_type(declared, &bytes);
                    return Some((bytes, mime));
                }
            }
        }
        None
    }
}

/// Server entrypoint that starts the in-process loopback HTTP + WebSocket UI bridge.
pub struct UiBridgeServer;

impl UiBridgeServer {
    /// Bind `127.0.0.1:0` on the provided Tokio runtime and return a [`UiBridgeHandle`].
    pub fn start(
        rt: &tokio::runtime::Handle,
        config: UiBridgeConfig,
    ) -> io::Result<UiBridgeHandle> {
        let std_listener = std::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))?;
        std_listener.set_nonblocking(true)?;
        let port = std_listener.local_addr()?.port();
        let token = generate_random_hex_token();

        let base_data = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir);
        let base_cache = dirs::cache_dir().unwrap_or_else(std::env::temp_dir);
        let storage_dir = config
            .storage_dir
            .unwrap_or_else(|| base_data.join("dmrun-client").join("hub_storage"));
        let cache_dir = config
            .cache_dir
            .unwrap_or_else(|| base_cache.join("dmrun-client").join("asset_cache"));

        let remote_norm = config
            .remote_server_url
            .as_deref()
            .and_then(normalize_remote_base_url);
        let storage = StorageState::new(storage_dir, remote_norm.as_deref());

        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let http_agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(5))
            .timeout_read(Duration::from_secs(30))
            .timeout_write(Duration::from_secs(15))
            .user_agent("DMRun-NativeClient-UiBridge/1.0")
            .build();
        let studio_sse_agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(5))
            .timeout_write(Duration::from_secs(10))
            .user_agent("DMRun-NativeClient-UiBridge/1.0")
            .build();

        let shutdown_notify = Arc::new(Notify::new());
        let shared = Arc::new(BridgeShared {
            token,
            port,
            shell_bundle_dir: config.shell_bundle_dir,
            cache_dir,
            remote_server_url: RwLock::new(remote_norm),
            cache_scope: RwLock::new(None),
            studio_upstream: RwLock::new(None),
            memory_assets: RwLock::new(MemoryAssetCache::new(MAX_MEMORY_ASSETS_BYTES)),
            pending_disk_writes: RwLock::new(PendingDiskCache::default()),
            disk_write_sem: Arc::new(Semaphore::new(MAX_CONCURRENT_DISK_CACHE_WRITES)),
            disk_write_gen: AtomicU64::new(0),
            disk_publish: RwLock::new(()),
            created_cache_dirs: Mutex::new(HashSet::new()),
            disk_index: RwLock::new(HashMap::new()),
            storage: RwLock::new(storage),
            outbound: RwLock::new(OutboundState::new()),
            acoustic_hud: Default::default(),
            theme_style: Default::default(),
            shell_ready_flag: AtomicBool::new(false),
            event_tx,
            wake_cb: RwLock::new(None),
            http_agent,
            studio_sse_agent,
            shutdown_notify: Arc::clone(&shutdown_notify),
            shutdown_flag: AtomicBool::new(false),
            #[cfg(test)]
            test_disk_write_delay_ms: AtomicU64::new(0),
            #[cfg(test)]
            test_active_disk_writes: AtomicU64::new(0),
            #[cfg(test)]
            test_max_concurrent_disk_writes: AtomicU64::new(0),
        });

        let accept_shared = Arc::clone(&shared);
        rt.spawn(async move {
            let listener = match TcpListener::from_std(std_listener) {
                Ok(l) => l,
                Err(e) => {
                    tracing::error!("UiBridgeServer failed converting TcpListener: {e}");
                    return;
                }
            };
            loop {
                tokio::select! {
                    _ = accept_shared.shutdown_notify.notified() => {
                        break;
                    }
                    accepted = listener.accept() => {
                        match accepted {
                            Ok((stream, _peer)) => {
                                let conn_shared = Arc::clone(&accept_shared);
                                tokio::spawn(async move {
                                    handle_connection(stream, conn_shared).await;
                                });
                            }
                            Err(e) => {
                                if accept_shared.shutdown_flag.load(Ordering::Relaxed) {
                                    break;
                                }
                                tracing::warn!("UiBridgeServer accept error: {e}");
                                tokio::time::sleep(Duration::from_millis(20)).await;
                            }
                        }
                    }
                }
            }
        });

        Ok(UiBridgeHandle { shared, event_rx })
    }
}

/// Handle held by `app.rs` to drive the Unified Native UI Shell over the loopback bridge.
pub struct UiBridgeHandle {
    shared: Arc<BridgeShared>,
    event_rx: mpsc::UnboundedReceiver<UiBridgeEvent>,
}

impl UiBridgeHandle {
    /// Entry URL to navigate the single transparent WebView to:
    /// `http://127.0.0.1:<port>/native-shell.html?token=<tok>`.
    pub fn url(&self) -> String {
        format!(
            "http://127.0.0.1:{}/native-shell.html?token={}",
            self.shared.port, self.shared.token
        )
    }

    /// Entry URL stamped with the initial shell mode (`launcher` vs `ingame`) so
    /// the WebView paints the correct layout on frame 1 before WebSocket init.
    pub fn url_for_mode(&self, mode: NativeMode) -> String {
        let mode_str = match mode {
            NativeMode::Launcher => "launcher",
            NativeMode::InGame => "ingame",
        };
        format!(
            "http://127.0.0.1:{}/native-shell.html?token={}&mode={mode_str}",
            self.shared.port, self.shared.token
        )
    }

    /// Loopback WebSocket URL for the shell (`ws://127.0.0.1:<port>/ws?token=<tok>`).
    pub fn ws_url(&self) -> String {
        format!(
            "ws://127.0.0.1:{}/ws?token={}",
            self.shared.port, self.shared.token
        )
    }

    /// Loopback HTTP origin (`http://127.0.0.1:<port>`).
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.shared.port)
    }

    pub fn port(&self) -> u16 {
        self.shared.port
    }

    pub fn token(&self) -> &str {
        &self.shared.token
    }

    pub fn is_shell_ready(&self) -> bool {
        self.shared.shell_ready_flag.load(Ordering::Relaxed)
    }

    /// Register a lightweight cross-thread callback invoked immediately whenever the UI shell
    /// pushes an event (e.g. `MapKey`, `MapPointer`, `StageFocus`, `ShellReady`) so the desktop
    /// event loop wakes in <0.2 ms instead of waiting for a periodic timer tick.
    pub fn set_wake_callback(&self, cb: Option<Arc<dyn Fn() + Send + Sync>>) {
        *self.shared.wake_cb.write() = cb;
    }

    /// Send an arbitrary JSON message to the Shell (buffered if `shell_ready` has not arrived yet).
    pub fn send_json(&self, msg: &Value) {
        if let Ok(text) = serde_json::to_string(msg) {
            self.shared.outbound.write().send_or_buffer(text);
        }
    }

    pub fn set_acoustic_hud(&self, mode: crate::audio::AcousticHud) {
        *self.shared.acoustic_hud.write() = mode;
    }

    /// Stamped into the served page, so the first paint already has the chosen look.
    pub fn set_theme_style(&self, style: crate::config::ThemeStyle) {
        *self.shared.theme_style.write() = style;
    }

    pub fn send_acoustic_pulse(&self, pulse: crate::audio::AcousticPulseMsg) {
        if self.is_shell_ready() {
            self.send_json(&serde_json::json!({
                "t":"acoustic_pulse", "sector":pulse.sector,
                // The shared SVG overlay consumes unit values.
                "intensity":f64::from(pulse.intensity)/255.,
                "diffusion":f64::from(pulse.diffusion)/255., "category":pulse.category, "duration_ms":pulse.duration_ms,
            }));
        }
    }

    /// Forward a verbatim DMRun server UI packet (`skin`, `browse`, `browse_rsc`, `output`,
    /// `winset`, `winclone`, `winget`, `cache_scope`, `font_resource`, `statpanels`, `verbs`,
    /// `prompt`, `context_menu`, `popup_mode`, `map_cursor`, `link`, `ftp`, `run`, `render_icon`,
    /// `measure`, `reboot`, `replaced`, `chat`, `msg`, etc.) to the Shell without lossy re-encoding.
    pub fn send_server_packet(&self, packet: &Value) {
        if let Some(tag) = packet.get("t").and_then(Value::as_str) {
            match tag {
                "cache_scope" | "world_cache_scope" => {
                    if let Some(id) = packet.get("id").and_then(Value::as_str) {
                        self.set_cache_scope(id);
                    }
                }
                "browse_rsc" => {
                    let name = packet
                        .get("name")
                        .or_else(|| packet.get("file"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if !name.is_empty() {
                        if let Some(b64) = packet.get("data").and_then(Value::as_str) {
                            let _ = self.register_browse_rsc_base64(name, b64, None);
                        } else {
                            // URL-only `browse_rsc` may overwrite a mutable `/cache/<scope>/...` file
                            // (e.g. `loading_screen.gif` across rounds); evict any stale cached copy.
                            self.invalidate_cached_assets(&[name.to_string()]);
                        }
                    }
                }
                "reload_assets" => {
                    if let Some(arr) = packet.get("paths").and_then(Value::as_array) {
                        let paths: Vec<String> = arr
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect();
                        self.invalidate_cached_assets(&paths);
                    }
                }
                _ => {}
            }
        }
        self.send_json(packet);
    }

    /// Push the `native_init` bootstrap message carrying the current persistent `hubStorage` snapshot.
    pub fn send_init(
        &self,
        server_url: &str,
        server_name: &str,
        player_key: &str,
        locale: &str,
        version: &str,
    ) {
        let storage = self.storage_snapshot();
        let msg = serde_json::json!({
            "t": "native_init",
            "serverUrl": server_url,
            "serverName": server_name,
            "playerKey": player_key,
            "locale": locale,
            "storage": storage,
            "version": version,
        });
        self.send_json(&msg);
    }

    /// Push live GPU/connection telemetry (`{"t":"native_status", ...}`).
    pub fn send_status(&self, status: &NativeStatusPayload) {
        let msg = serde_json::json!({
            "t": "native_status",
            "connected": status.connected,
            "fps": status.fps,
            "gpu": status.gpu,
            "backend": status.backend,
            "frameMs": status.frame_ms,
            "pingMs": status.ping_ms,
            "protocol": status.protocol,
        });
        self.send_json(&msg);
    }

    /// Switch the Shell between Launcher and In-Game overlays (`{"t":"native_mode", ...}`).
    pub fn send_mode(&self, mode: NativeMode) {
        let msg = serde_json::json!({
            "t": "native_mode",
            "mode": mode,
        });
        self.send_json(&msg);
    }

    /// Purge stale pre-ready game-session packets and instruct the Shell to tear down
    /// all previous-session windows/iframes (`statbrowser`, `browseroutput`, TGUI pools,
    /// skin controls, overrides) before a fresh connection or return to the launcher.
    pub fn send_session_reset(&self) {
        self.shared.outbound.write().clear_session_buffered();
        let msg = serde_json::json!({ "t": "native_session_reset" });
        self.send_json(&msg);
    }

    /// Push host window chrome state (`{"t":"window_state", ...}`) for the custom frameless titlebar.
    pub fn send_window_state(
        &self,
        maximized: bool,
        fullscreen: bool,
        focused: bool,
        frameless: bool,
        is_game_window: bool,
    ) {
        let platform = if cfg!(target_os = "windows") {
            "windows"
        } else if cfg!(target_os = "macos") {
            "macos"
        } else {
            "linux"
        };
        let msg = serde_json::json!({
            "t": "window_state",
            "maximized": maximized,
            "fullscreen": fullscreen,
            "focused": focused,
            "frameless": frameless,
            "isGameWindow": is_game_window,
            "platform": platform,
        });
        self.send_json(&msg);
    }

    fn send_typed_json(&self, tag: &str, payload: &Value) {
        if let Value::Object(map) = payload {
            if map.get("t").and_then(Value::as_str) == Some(tag) {
                self.send_json(payload);
                return;
            }
        }
        let mut msg = match payload {
            Value::Object(map) => Value::Object(map.clone()),
            other => serde_json::json!({ "payload": other }),
        };
        if let Some(obj) = msg.as_object_mut() {
            obj.insert("t".to_string(), Value::String(tag.to_string()));
        }
        self.send_json(&msg);
    }

    /// Push the full native settings & backend state (`{"t":"native_settings_state", ...}`).
    pub fn send_settings_state(&self, payload: &Value) {
        self.send_typed_json("native_settings_state", payload);
    }

    /// Push 4 Hz hardware GPU / Mega-Atlas / spatial acoustics telemetry (`{"t":"native_telemetry", ...}`).
    pub fn send_telemetry(&self, payload: &Value) {
        self.send_typed_json("native_telemetry", payload);
    }

    /// Push the unified Launcher state snapshot (`{"t":"launcher_state", ...}`).
    pub fn send_launcher_state(&self, payload: &Value) {
        self.send_typed_json("launcher_state", payload);
    }

    /// Push native auto-updater lifecycle & download progress (`{"t":"updater_state", ...}`).
    pub fn send_updater_state(&self, state: &crate::updater::UpdaterStatePayload) {
        if let Ok(val) = serde_json::to_value(state) {
            self.send_typed_json("updater_state", &val);
        }
    }

    /// Open DMRun Studio inside the Native App's embedded iframe (`{"t":"studio_embed_open", ...}`).
    pub fn send_studio_embed_open(
        &self,
        url: &str,
        persona: &str,
        title: &str,
        raw_url: &str,
    ) {
        let msg = serde_json::json!({
            "t": "studio_embed_open",
            "url": url,
            "persona": persona,
            "title": title,
            "rawUrl": raw_url,
        });
        self.send_json(&msg);
    }

    /// Close the in-app embedded DMRun Studio overlay (`{"t":"studio_embed_close"}`).
    pub fn send_studio_embed_close(&self) {
        let msg = serde_json::json!({
            "t": "studio_embed_close",
        });
        self.send_json(&msg);
    }

    /// Push a transient Launcher / In-Game toast banner (`{"t":"launcher_toast", ...}`).
    pub fn send_launcher_toast(&self, message: &str, severity: &str) {
        self.send_launcher_toast_with_action(message, severity, None, None, None);
    }

    /// Push a transient toast banner with an optional one-click native action button
    /// (for example, `action = Some("reconnect")` after toggling Binary View Protocol in-game).
    pub fn send_launcher_toast_with_action(
        &self,
        message: &str,
        severity: &str,
        action: Option<&str>,
        action_label: Option<&str>,
        ttl_ms: Option<u64>,
    ) {
        let mut msg = serde_json::json!({
            "t": "launcher_toast",
            "message": message,
            "severity": severity,
        });
        if let Some(obj) = msg.as_object_mut() {
            if let (Some(act), Some(lbl)) = (action, action_label) {
                if !act.is_empty() && !lbl.is_empty() {
                    obj.insert("action".into(), serde_json::json!(act));
                    obj.insert("actionLabel".into(), serde_json::json!(lbl));
                }
            }
            if let Some(ms) = ttl_ms {
                obj.insert("ttlMs".into(), serde_json::json!(ms));
            }
        }
        self.send_json(&msg);
    }

    /// Push inline auth modal feedback (`{"t":"launcher_auth_feedback", ...}`).
    pub fn send_launcher_auth_feedback(
        &self,
        address: &str,
        message: &str,
        is_error: bool,
        cooldown_secs: Option<u64>,
    ) {
        self.send_launcher_auth_feedback_ex(address, message, is_error, cooldown_secs, false, false);
    }

    /// Open the in-Launcher Auth modal for `address` with an immediate status notice.
    pub fn send_launcher_auth_open(&self, address: &str, message: &str, is_error: bool) {
        self.send_launcher_auth_feedback_ex(address, message, is_error, None, true, false);
    }

    /// Close the in-Launcher Auth modal after authentication succeeds and show a success toast.
    pub fn send_launcher_auth_success_close(&self, address: &str, message: &str) {
        self.send_launcher_auth_feedback_ex(address, message, false, None, false, true);
    }

    fn send_launcher_auth_feedback_ex(
        &self,
        address: &str,
        message: &str,
        is_error: bool,
        cooldown_secs: Option<u64>,
        open_modal: bool,
        close_modal: bool,
    ) {
        let mut msg = serde_json::json!({
            "t": "launcher_auth_feedback",
            "address": address,
            "message": message,
            "isError": is_error,
        });
        if open_modal {
            if let Some(obj) = msg.as_object_mut() {
                obj.insert("openModal".to_string(), Value::Bool(true));
            }
        }
        if close_modal {
            if let Some(obj) = msg.as_object_mut() {
                obj.insert("closeModal".to_string(), Value::Bool(true));
            }
        }
        if let Some(secs) = cooldown_secs {
            if let Some(obj) = msg.as_object_mut() {
                obj.insert("cooldownSecs".to_string(), Value::from(secs));
            }
        }
        self.send_json(&msg);
    }

    /// Forward extracted secondary-map batches (`character_preview_map`, `<ByondUi type="map">`)
    /// matching `#12` (`maps: { "<map_id>": { ops, width, height, iconSize } }`).
    pub fn send_submap_ops<T: Serialize>(&self, maps: &T) {
        if let Ok(maps_val) = serde_json::to_value(maps) {
            let msg = serde_json::json!({
                "t": "native_submap_ops",
                "maps": maps_val,
            });
            self.send_json(&msg);
        }
    }

    /// Store raw binary `browse_rsc` / `display=0;file=...` bytes in memory (never mangled through UTF-8).
    pub fn register_browse_rsc_bytes(
        &self,
        name: &str,
        bytes: Vec<u8>,
        content_type: Option<&str>,
    ) {
        self.shared.register_memory_asset(name, bytes, content_type);
    }

    /// Decode base64 `browse_rsc` payload (with optional `data:...;base64,` prefix) into raw bytes.
    pub fn register_browse_rsc_base64(
        &self,
        name: &str,
        data: &str,
        content_type: Option<&str>,
    ) -> bool {
        let (inferred_mime, payload) = if let Some(rest) = data.strip_prefix("data:") {
            if let Some((meta, body)) = rest.split_once(";base64,") {
                (
                    (!meta.is_empty()).then_some(meta),
                    body,
                )
            } else {
                (None, data)
            }
        } else {
            (None, data)
        };
        let Some(bytes) = decode_base64(payload) else {
            return false;
        };
        self.register_browse_rsc_bytes(name, bytes, content_type.or(inferred_mime));
        true
    }

    /// Register a `browse(body, "file=<name>;display=0")` UTF-8 text payload safely.
    ///
    /// Binary media/font/audio assets (e.g. `loading_screen.gif`) are ALWAYS served by the
    /// remote DMRun server over HTTP `/cache/<scope>/<name>` and can NEVER travel as raw
    /// bytes inside a JSON `browse.html` string. When a game passes an `/icon` datum to
    /// `browse(icon, "file=loading_screen.gif;display=0")`, older servers serialize it as
    /// `"html": "/icon"` (or `""`). Blindly storing those text bytes in `memory_assets`
    /// would shadow the real image on the server and turn the lobby wallpaper pitch black!
    ///
    /// Returns `true` if the payload was stored in `memory_assets`, `false` if skipped.
    pub fn register_browse_display_zero_text(&self, name: &str, text: &str) -> bool {
        let norm = normalize_asset_key(name);
        if norm.is_empty() {
            return false;
        }
        let trimmed = text.trim();
        if is_binary_asset_name(&norm) {
            if trimmed.starts_with("data:") && trimmed.contains(";base64,") {
                return self.register_browse_rsc_base64(name, trimmed, None);
            }
            // Evict any stale disk-cached copy so the next request pulls fresh bytes
            // from the remote server's `/cache/<scope>/...` endpoint.
            self.shared.invalidate_disk_paths(&[norm]);
            return false;
        }
        if trimmed.is_empty() || looks_like_dm_type_path_fallback(trimmed) {
            self.shared.invalidate_disk_paths(&[norm]);
            return false;
        }
        self.register_browse_rsc_bytes(name, text.as_bytes().to_vec(), None);
        true
    }

    /// Set or clear the connected remote DMRun server base URL (e.g. `http://127.0.0.1:8390`
    /// or `https://station.example.org/play/`). Clears per-session `memory_assets` &
    /// `cache_scope` and switches the persistent per-server `hubStorage` file accordingly.
    pub fn set_remote_server(&self, url: Option<String>) {
        let norm = url.as_deref().and_then(normalize_remote_base_url);
        self.shared.memory_assets.write().clear();
        self.shared.pending_disk_writes.write().clear();
        *self.shared.cache_scope.write() = None;
        *self.shared.remote_server_url.write() = norm.clone();
        self.shared.storage.write().switch_server(norm.as_deref());
    }

    /// Register or clear the upstream DMRun Studio server proxied at `/studio-proxy/*` and
    /// `/api/v1/*` for seamless in-app Studio embedding (both local and remote Studio).
    pub fn set_studio_upstream(&self, base_url: Option<String>, token: Option<String>) {
        let next = base_url
            .as_deref()
            .and_then(normalize_remote_base_url)
            .map(|base_url| StudioUpstream {
                base_url,
                token: token.unwrap_or_default().trim().to_string(),
            });
        *self.shared.studio_upstream.write() = next;
    }

    /// Build the authenticated in-app loopback proxy URL
    /// (`http://127.0.0.1:<port>/studio-proxy/?embed=1&persona=...&dmrun_tok=<bridge_tok>#<hash>`)
    /// for embedding the requested Studio persona natively inside the DMRun desktop app.
    pub fn studio_proxy_url(&self, persona: &str) -> String {
        crate::studio_bridge::build_studio_proxy_url_with_auth(
            &self.base_url(),
            persona,
            Some(&self.shared.token),
        )
    }

    pub fn set_cache_scope(&self, scope: impl Into<String>) {
        let s = scope.into();
        if !s.trim().is_empty() {
            *self.shared.cache_scope.write() = Some(s);
        }
    }

    pub fn invalidate_cached_assets(&self, paths: &[String]) {
        self.shared.invalidate_paths(paths);
    }

    /// Return a snapshot of the active server's persistent `hubStorage` map.
    pub fn storage_snapshot(&self) -> Map<String, Value> {
        self.shared.storage.read().snapshot_json_map()
    }

    /// Drain all inbound events received from the Shell since the last poll (non-blocking).
    pub fn poll_events(&mut self) -> Vec<UiBridgeEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.event_rx.try_recv() {
            out.push(ev);
        }
        out
    }

    /// Shut down the background loopback listener task.
    pub fn shutdown(&self) {
        self.shared.shutdown_flag.store(true, Ordering::Relaxed);
        self.shared.shutdown_notify.notify_waiters();
    }
}

impl Drop for UiBridgeHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// ── Connection / HTTP + WS Dispatcher ────────────────────────────────────────

/// `TcpStream` wrapper that replays already-read prefix bytes before reading from the socket.
struct PrefixedStream {
    prefix: Vec<u8>,
    pos: usize,
    inner: TcpStream,
}

impl PrefixedStream {
    fn new(prefix: Vec<u8>, inner: TcpStream) -> Self {
        Self {
            prefix,
            pos: 0,
            inner,
        }
    }
}

impl AsyncRead for PrefixedStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.pos < self.prefix.len() {
            let remaining = &self.prefix[self.pos..];
            let to_copy = remaining.len().min(buf.remaining());
            buf.put_slice(&remaining[..to_copy]);
            self.pos += to_copy;
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for PrefixedStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

struct ParsedHttpRequest {
    method: String,
    raw_target: String,
    path: String,
    query: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

impl ParsedHttpRequest {
    fn is_ws_upgrade(&self) -> bool {
        self.method.eq_ignore_ascii_case("GET")
            && self.path == "/ws"
            && self
                .headers
                .get("upgrade")
                .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
    }

    fn wants_keep_alive(&self) -> bool {
        !self
            .headers
            .get("connection")
            .is_some_and(|v| v.to_ascii_lowercase().contains("close"))
    }
}

async fn handle_connection(mut stream: TcpStream, shared: Arc<BridgeShared>) {
    let _ = stream.set_nodelay(true);
    let mut carry = Vec::<u8>::new();

    loop {
        let header_end = match read_http_headers(&mut stream, &mut carry).await {
            Ok(Some(end)) => end,
            Ok(None) | Err(_) => return,
        };

        let header_slice = &carry[..header_end];
        let Some(mut req) = parse_http_head(header_slice) else {
            let _ = write_http_response(
                &mut stream,
                400,
                "Bad Request",
                "text/plain; charset=utf-8",
                &[],
                b"Malformed HTTP request",
                false,
            )
            .await;
            return;
        };

        if req.is_ws_upgrade() {
            let prefixed = PrefixedStream::new(carry, stream);
            handle_ws_upgrade(prefixed, shared).await;
            return;
        }

        let content_len = req
            .headers
            .get("content-length")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        let max_body_bytes = if req.path == "/api/prompt-upload" {
            MAX_PROMPT_UPLOAD_BODY_BYTES
        } else {
            MAX_HTTP_BODY_BYTES
        };
        if content_len > max_body_bytes {
            let (ct, body): (&str, &[u8]) = if req.path == "/api/prompt-upload" {
                (
                    "application/json; charset=utf-8",
                    br#"{"ok":false,"error":"file exceeds maximum allowed size"}"#,
                )
            } else {
                ("text/plain; charset=utf-8", b"Request body exceeds limit")
            };
            let _ = write_http_response(
                &mut stream,
                413,
                "Payload Too Large",
                ct,
                &[("Cache-Control", "no-store")],
                body,
                false,
            )
            .await;
            return;
        }

        // Split off headers and ensure full body is present in `carry`.
        let leftover = carry.split_off(header_end);
        carry = leftover;
        while carry.len() < content_len {
            let mut chunk = [0u8; 4096];
            match stream.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(n) => carry.extend_from_slice(&chunk[..n]),
            }
        }
        let next_carry = carry.split_off(content_len);
        req.body = carry;
        carry = next_carry;

        let keep_alive = req.wants_keep_alive();
        let ok = dispatch_http_request(&mut stream, req, &shared, keep_alive).await;
        if !ok || !keep_alive {
            return;
        }
    }
}

async fn read_http_headers(stream: &mut TcpStream, buf: &mut Vec<u8>) -> io::Result<Option<usize>> {
    loop {
        if let Some(pos) = find_header_end(buf) {
            return Ok(Some(pos));
        }
        if buf.len() >= MAX_HTTP_HEADER_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "HTTP header section too large",
            ));
        }
        let mut tmp = [0u8; 4096];
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            if buf.is_empty() {
                return Ok(None);
            }
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "EOF in headers"));
        }
        buf.extend_from_slice(&tmp[..n]);
    }
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| i + 4)
}

fn parse_http_head(raw: &[u8]) -> Option<ParsedHttpRequest> {
    let text = std::str::from_utf8(raw).ok()?;
    let mut lines = text.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let raw_target = parts.next()?.to_string();
    let _version = parts.next()?;

    let (raw_path, query) = match raw_target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (raw_target.clone(), String::new()),
    };

    let mut headers = HashMap::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            // Join multiple Cookie headers with `; ` per RFC 6265.
            if key == "cookie" {
                headers
                    .entry(key)
                    .and_modify(|existing: &mut String| {
                        existing.push_str("; ");
                        existing.push_str(&val);
                    })
                    .or_insert(val);
            } else {
                headers.insert(key, val);
            }
        }
    }

    Some(ParsedHttpRequest {
        method,
        raw_target,
        path: raw_path,
        query,
        headers,
        body: Vec::new(),
    })
}

async fn dispatch_http_request(
    stream: &mut TcpStream,
    req: ParsedHttpRequest,
    shared: &Arc<BridgeShared>,
    keep_alive: bool,
) -> bool {
    if req.method.eq_ignore_ascii_case("OPTIONS") {
        let extra = [
            ("Access-Control-Allow-Origin", "*"),
            (
                "Access-Control-Allow-Methods",
                "GET, HEAD, PUT, POST, PATCH, DELETE, OPTIONS",
            ),
            (
                "Access-Control-Allow-Headers",
                "Content-Type, X-DMRun-Token, Authorization, Last-Event-ID",
            ),
            ("Cache-Control", "no-store"),
        ];
        return write_http_response(stream, 204, "No Content", "text/plain", &extra, &[], keep_alive)
            .await
            .is_ok();
    }

    let is_read_only = req.method.eq_ignore_ascii_case("GET")
        || req.method.eq_ignore_ascii_case("HEAD");

    // Sandboxed `srcdoc` iframes (`sandbox="allow-scripts allow-modals"`) execute under an
    // opaque `null` origin and never send `Cookie: dmrun_tok=...` (`SameSite=Strict`) on
    // `<img>`, `<script>`, `<link>`, CSS `url()`, or XHR asset loads against `<base href>`.
    // Allow read-only GET/HEAD asset proxy routes cleanly while keeping strict `dmrun_tok`
    // auth on `/`, `/native-shell.*`, `/api/storage`, `/studio-proxy/*`, `/api/v1/*`, `/ws`,
    // and all mutating methods.
    if is_read_only && is_hero_station_route(&req.path) {
        return handle_hero_station_request(stream, &req, shared, keep_alive).await;
    }

    if is_read_only && is_proxy_route(&req.path) {
        return handle_proxy_request(stream, req, shared, keep_alive).await;
    }

    if !shared.verify_request_auth(&req) {
        let _ = write_http_response(
            stream,
            403,
            "Forbidden",
            "text/plain; charset=utf-8",
            &[("Cache-Control", "no-store")],
            b"Unauthorized DMRun UI bridge request",
            false,
        )
        .await;
        return false;
    }

    // Redirect bare `/studio-proxy` -> `/studio-proxy/` so relative `./app.js` & `./app.css`
    // inside `studio/dist/index.html` resolve cleanly under the `/studio-proxy/` prefix.
    if req.path == "/studio-proxy" {
        let location = if req.query.is_empty() {
            "/studio-proxy/".to_string()
        } else {
            format!("/studio-proxy/?{}", req.query)
        };
        let (port_cookie, compat_cookie) = shared.auth_set_cookie_headers();
        return write_http_response(
            stream,
            307,
            "Temporary Redirect",
            "text/plain; charset=utf-8",
            &[
                ("Location", location.as_str()),
                ("Set-Cookie", port_cookie.as_str()),
                ("Set-Cookie", compat_cookie.as_str()),
                ("Cache-Control", "no-store"),
            ],
            &[],
            keep_alive,
        )
        .await
        .is_ok();
    }

    if is_studio_proxy_route(&req.path) {
        return handle_studio_proxy_request(stream, req, shared, keep_alive).await;
    }

    let is_head = req.method.eq_ignore_ascii_case("HEAD");

    // 1. Native Shell entry + bundle assets
    match req.path.as_str() {
        "/" | "/index.html" | "/native-shell.html" => {
            let mut bytes = shared
                .load_shell_bundle_file("index.html")
                .unwrap_or_else(|| EMBEDDED_NATIVE_SHELL_HTML.to_vec());
            if query_param_matches(&req.query, "mode", "launcher") {
                if let Ok(html) = std::str::from_utf8(&bytes) {
                    if html.contains("data-native-mode=\"ingame\"") {
                        bytes = html
                            .replacen("data-native-mode=\"ingame\"", "data-native-mode=\"launcher\"", 1)
                            .into_bytes();
                    }
                }
            }
            if *shared.theme_style.read() == crate::config::ThemeStyle::Flat {
                if let Ok(html) = std::str::from_utf8(&bytes) {
                    bytes = html
                        .replacen(" data-theme=", " data-style=\"flat\" data-theme=", 1)
                        .into_bytes();
                }
            }
            let (port_cookie, compat_cookie) = shared.auth_set_cookie_headers();
            let extra = [
                ("Set-Cookie", port_cookie.as_str()),
                ("Set-Cookie", compat_cookie.as_str()),
                ("Cache-Control", "no-store"),
                ("X-Content-Type-Options", "nosniff"),
            ];
            let body = if is_head { &[][..] } else { &bytes[..] };
            return write_http_response_len(
                stream,
                200,
                "OK",
                "text/html; charset=utf-8",
                &extra,
                body,
                bytes.len(),
                keep_alive,
            )
            .await
            .is_ok();
        }
        "/native-shell.js" | "/app.js" => {
            let bundle = shared
                .load_shell_bundle_file("app.js")
                .unwrap_or_else(|| EMBEDDED_NATIVE_SHELL_JS.to_vec());
            let mut bytes = include_bytes!("app/hud_settings.js").to_vec();
            bytes.push(b'(');
            serde_json::to_writer(&mut bytes, &*shared.acoustic_hud.read()).unwrap();
            bytes.extend_from_slice(b");\n");
            bytes.extend_from_slice(&bundle);
            bytes.extend_from_slice(include_bytes!("inspector.js"));
            bytes.extend_from_slice(include_bytes!("replay/shell.js"));
            let extra = [
                ("Cache-Control", "no-store"),
                ("X-Content-Type-Options", "nosniff"),
            ];
            let body = if is_head { &[][..] } else { &bytes[..] };
            return write_http_response_len(
                stream,
                200,
                "OK",
                "application/javascript; charset=utf-8",
                &extra,
                body,
                bytes.len(),
                keep_alive,
            )
            .await
            .is_ok();
        }
        "/native-shell.css" | "/style.css" => {
            let bytes = shared
                .load_shell_bundle_file("style.css")
                .unwrap_or_else(|| EMBEDDED_NATIVE_SHELL_CSS.to_vec());
            let extra = [
                ("Cache-Control", "no-store"),
                ("X-Content-Type-Options", "nosniff"),
            ];
            let body = if is_head { &[][..] } else { &bytes[..] };
            return write_http_response_len(
                stream,
                200,
                "OK",
                "text/css; charset=utf-8",
                &extra,
                body,
                bytes.len(),
                keep_alive,
            )
            .await
            .is_ok();
        }
        "/api/storage" => {
            return handle_storage_api(stream, req, shared, keep_alive).await;
        }
        "/api/prompt-upload" => {
            return handle_prompt_upload_api(stream, req, shared, keep_alive).await;
        }
        _ => {}
    }

    // 2. Remote Asset/Cache Proxy (`/cache/`, `/rsc/`, `/rgba/`, `/meta/`, `/font/`, `/skin`)
    if is_proxy_route(&req.path) {
        return handle_proxy_request(stream, req, shared, keep_alive).await;
    }

    write_http_response(
        stream,
        404,
        "Not Found",
        "text/plain; charset=utf-8",
        &[("Cache-Control", "no-store")],
        b"Not Found",
        keep_alive,
    )
    .await
    .is_ok()
}

async fn handle_hero_station_request(
    stream: &mut TcpStream,
    req: &ParsedHttpRequest,
    shared: &Arc<BridgeShared>,
    keep_alive: bool,
) -> bool {
    let prefer_png = req.path.ends_with(".png");
    let Some((bytes, mime)) = shared.load_hero_station_asset(prefer_png) else {
        return write_http_response(
            stream,
            404,
            "Not Found",
            "text/plain; charset=utf-8",
            &[("Cache-Control", "no-store")],
            b"Hero station asset not found",
            keep_alive,
        )
        .await
        .is_ok();
    };
    let is_head = req.method.eq_ignore_ascii_case("HEAD");
    let extra = [
        ("Access-Control-Allow-Origin", "*"),
        ("X-Content-Type-Options", "nosniff"),
        ("Cache-Control", "public, max-age=86400"),
    ];
    let body = if is_head { &[][..] } else { &bytes[..] };
    write_http_response_len(
        stream,
        200,
        "OK",
        &mime,
        &extra,
        body,
        bytes.len(),
        keep_alive,
    )
    .await
    .is_ok()
}

async fn handle_prompt_upload_api(
    stream: &mut TcpStream,
    req: ParsedHttpRequest,
    shared: &Arc<BridgeShared>,
    keep_alive: bool,
) -> bool {
    if !req.method.eq_ignore_ascii_case("POST") {
        return write_http_response(
            stream,
            405,
            "Method Not Allowed",
            "application/json; charset=utf-8",
            &[("Allow", "POST, OPTIONS"), ("Cache-Control", "no-store")],
            br#"{"ok":false,"error":"method not allowed"}"#,
            keep_alive,
        )
        .await
        .is_ok();
    }

    let Some(base) = shared.remote_server_url.read().clone() else {
        return write_http_response(
            stream,
            503,
            "Service Unavailable",
            "application/json; charset=utf-8",
            &[("Cache-Control", "no-store")],
            br#"{"ok":false,"error":"not connected to game server"}"#,
            keep_alive,
        )
        .await
        .is_ok();
    };

    // Strip the loopback UI bridge token (`dmrun_tok`) before forwarding upstream.
    let forwarded_query = strip_query_param(&req.query, AUTH_COOKIE_NAME);
    let forwarded_target = if forwarded_query.is_empty() {
        req.path.clone()
    } else {
        format!("{}?{forwarded_query}", req.path)
    };
    let upstream_url = build_upstream_proxy_url(&base, &forwarded_target);
    let req_content_type = req
        .headers
        .get("content-type")
        .cloned()
        .unwrap_or_else(|| "application/octet-stream".to_string());
    let req_body = req.body;
    let agent = shared.http_agent.clone();

    let forward_res = tokio::task::spawn_blocking(move || -> Result<(u16, String, Vec<u8>), String> {
        use std::io::Read;

        let resp_res = agent
            .post(&upstream_url)
            .timeout(Duration::from_secs(60))
            .set("Content-Type", &req_content_type)
            .send_bytes(&req_body);

        let (status, resp) = match resp_res {
            Ok(r) => (r.status(), r),
            Err(ureq::Error::Status(code, r)) => (code, r),
            Err(ureq::Error::Transport(t)) => return Err(t.to_string()),
        };
        let content_type = resp
            .header("Content-Type")
            .map(str::to_owned)
            .unwrap_or_else(|| "application/json; charset=utf-8".to_string());
        let mut body = Vec::new();
        resp.into_reader()
            .take(MAX_PROMPT_UPLOAD_RESPONSE_BYTES as u64)
            .read_to_end(&mut body)
            .map_err(|e| e.to_string())?;
        Ok((status, content_type, body))
    })
    .await;

    match forward_res {
        Ok(Ok((status, content_type, body))) => write_http_response(
            stream,
            status,
            http_reason_phrase(status),
            &content_type,
            &[
                ("Cache-Control", "no-store"),
                ("X-Content-Type-Options", "nosniff"),
            ],
            &body,
            keep_alive,
        )
        .await
        .is_ok(),
        Ok(Err(e)) => {
            tracing::debug!("UiBridge prompt upload upstream error: {e}");
            write_http_response(
                stream,
                502,
                "Bad Gateway",
                "application/json; charset=utf-8",
                &[("Cache-Control", "no-store")],
                br#"{"ok":false,"error":"upstream upload failed"}"#,
                keep_alive,
            )
            .await
            .is_ok()
        }
        Err(_) => write_http_response(
            stream,
            500,
            "Internal Server Error",
            "application/json; charset=utf-8",
            &[("Cache-Control", "no-store")],
            br#"{"ok":false,"error":"upload worker cancelled"}"#,
            keep_alive,
        )
        .await
        .is_ok(),
    }
}

async fn handle_storage_api(
    stream: &mut TcpStream,
    req: ParsedHttpRequest,
    shared: &Arc<BridgeShared>,
    keep_alive: bool,
) -> bool {
    if req.method.eq_ignore_ascii_case("GET") {
        let snapshot = shared.storage.read().snapshot_json_map();
        let body = serde_json::to_vec(&snapshot).unwrap_or_else(|_| b"{}".to_vec());
        return write_http_response(
            stream,
            200,
            "OK",
            "application/json; charset=utf-8",
            &[("Cache-Control", "no-store")],
            &body,
            keep_alive,
        )
        .await
        .is_ok();
    }

    if req.method.eq_ignore_ascii_case("PUT") || req.method.eq_ignore_ascii_case("POST") {
        let Ok(payload) = serde_json::from_slice::<Value>(&req.body) else {
            return write_http_response(
                stream,
                400,
                "Bad Request",
                "application/json; charset=utf-8",
                &[("Cache-Control", "no-store")],
                br#"{"error":"invalid json"}"#,
                keep_alive,
            )
            .await
            .is_ok();
        };

        let bridge = Arc::clone(shared);
        let res = tokio::task::spawn_blocking(move || {
            let mut st = bridge.storage.write();
            if let Some(op) = payload.get("op").and_then(Value::as_str) {
                match op {
                    "remove" => {
                        if let Some(k) = payload.get("key").and_then(Value::as_str) {
                            st.remove(k)
                        } else {
                            Ok(())
                        }
                    }
                    "clear" => st.clear(),
                    _ => {
                        if let Some(k) = payload.get("key").and_then(Value::as_str) {
                            let val = payload
                                .get("value")
                                .cloned()
                                .and_then(value_to_storage_string)
                                .unwrap_or_default();
                            st.set(k.to_string(), val)
                        } else {
                            Ok(())
                        }
                    }
                }
            } else if let (Some(k), Some(v)) = (
                payload.get("key").and_then(Value::as_str),
                payload.get("value").cloned().and_then(value_to_storage_string),
            ) {
                st.set(k.to_string(), v)
            } else if let Some(obj) = payload.as_object() {
                for (k, v) in obj {
                    if let Some(s) = value_to_storage_string(v.clone()) {
                        if !is_corrupted_tgui_geometry(&s) {
                            st.values.insert(k.clone(), s);
                        }
                    }
                }
                st.ensure_splurt_chat_seed();
                st.save_atomic()
            } else {
                Ok(())
            }
        })
        .await
        .unwrap_or_else(|e| Err(io::Error::other(e)));

        if let Err(e) = res {
            tracing::warn!("Failed persisting hubStorage: {e}");
            return write_http_response(
                stream,
                500,
                "Internal Server Error",
                "application/json; charset=utf-8",
                &[("Cache-Control", "no-store")],
                br#"{"error":"storage_write_failed"}"#,
                keep_alive,
            )
            .await
            .is_ok();
        }

        let snapshot = shared.storage.read().snapshot_json_map();
        let body = serde_json::to_vec(&snapshot).unwrap_or_else(|_| b"{}".to_vec());
        return write_http_response(
            stream,
            200,
            "OK",
            "application/json; charset=utf-8",
            &[("Cache-Control", "no-store")],
            &body,
            keep_alive,
        )
        .await
        .is_ok();
    }

    write_http_response(
        stream,
        405,
        "Method Not Allowed",
        "text/plain; charset=utf-8",
        &[("Allow", "GET, PUT, POST, OPTIONS")],
        b"Method Not Allowed",
        keep_alive,
    )
    .await
    .is_ok()
}

async fn handle_proxy_request(
    stream: &mut TcpStream,
    req: ParsedHttpRequest,
    shared: &Arc<BridgeShared>,
    keep_alive: bool,
) -> bool {
    let decoded_path = percent_decode(&req.path);
    if !is_safe_proxy_path(&decoded_path) {
        return write_http_response(
            stream,
            400,
            "Bad Request",
            "text/plain; charset=utf-8",
            &[("Cache-Control", "no-store")],
            b"Invalid asset path",
            keep_alive,
        )
        .await
        .is_ok();
    }

    let is_head = req.method.eq_ignore_ascii_case("HEAD");
    let is_cache_xhr = has_query_flag(&req.query, "__dmrun_cache_xhr", "1");
    let cacheable = req.path != "/skin" && req.path != "/status";
    let mutable_cache = cacheable && is_mutable_cache_path(&decoded_path);

    // 1. Check in-memory raw-byte `browse_rsc` / `display=0;file=...` store first!
    if let Some(mem) = shared.lookup_memory_asset(&decoded_path) {
        let extra = [
            ("Access-Control-Allow-Origin", "*"),
            ("X-Content-Type-Options", "nosniff"),
            ("Cache-Control", "public, max-age=60"),
        ];
        let body = if is_head { &[][..] } else { mem.bytes.as_ref() };
        return write_http_response_len(
            stream,
            200,
            "OK",
            &mem.content_type,
            &extra,
            body,
            mem.bytes.len(),
            keep_alive,
        )
        .await
        .is_ok();
    }

    // 2. Check local disk cache (when cacheable and scoped to the active remote server).
    // For immutable content-hashed `/cache/<scope>/<hash>-<name>` assets (such as TGUI bundles
    // and the 15 MB `spawnpanel_atom_data.json`), strip the ephemeral per-session `<scope>` UUID
    // so reconnects and restarts hit local NVMe disk cache immediately instead of re-downloading!
    let remote_base = shared.remote_server_url.read().clone();
    let cache_path_for_disk = if !mutable_cache {
        canonical_hashed_cache_disk_path(&decoded_path)
    } else {
        decoded_path.clone()
    };
    let raw_cache_key = if req.query.is_empty() || is_cache_xhr {
        cache_path_for_disk
    } else {
        format!("{cache_path_for_disk}?{}", req.query)
    };
    let disk_cache_key = match remote_base.as_deref() {
        Some(base) => format!("{base}|{raw_cache_key}"),
        None => raw_cache_key,
    };
    let disk_entry: Option<(String, Option<String>, Arc<[u8]>)> = if cacheable {
        if let Some(mem_hit) = shared.lookup_pending_disk_write(&disk_cache_key) {
            Some(mem_hit)
        } else {
            let bridge = Arc::clone(shared);
            let key = disk_cache_key.clone();
            tokio::task::spawn_blocking(move || bridge.read_disk_cache_with_etag(&key))
                .await
                .ok()
                .flatten()
                .map(|(ct, etag, bytes)| (ct, etag, Arc::from(bytes)))
        }
    } else {
        None
    };

    // Immutable assets (`/rsc/`, `/rgba/`, `/meta/`, `/font/`, and content-hashed `/cache/`)
    // hit disk cache immediately with zero network round-trip. Unhashed `/cache/<scope>/...`
    // assets (such as `loading_screen.gif`) revalidate via `If-None-Match` so title-screen
    // updates across startup/rounds never stay stale while still avoiding large re-downloads.
    if !mutable_cache {
        if let Some((content_type, _etag, bytes)) = disk_entry {
            let mime = refine_image_content_type(&content_type, &bytes);
            let extra = [
                ("Access-Control-Allow-Origin", "*"),
                ("X-Content-Type-Options", "nosniff"),
                ("Cache-Control", "public, max-age=300"),
                ("X-DMRun-Cache", "disk-hit"),
            ];
            let body = if is_head { &[][..] } else { bytes.as_ref() };
            return write_http_response_len(
                stream,
                200,
                "OK",
                &mime,
                &extra,
                body,
                bytes.len(),
                keep_alive,
            )
            .await
            .is_ok();
        }
    }

    // 3. Proxy upstream from connected remote DMRun server.
    let Some(base) = remote_base else {
        // Preserve `__dmrun_cache_xhr=1` 204 semantics when probing unpublished local cache.
        let (code, reason) = if is_cache_xhr {
            (204, "No Content")
        } else {
            (404, "Not Found")
        };
        return write_http_response(
            stream,
            code,
            reason,
            "text/plain; charset=utf-8",
            &[
                ("Access-Control-Allow-Origin", "*"),
                ("Cache-Control", "no-store"),
            ],
            &[],
            keep_alive,
        )
        .await
        .is_ok();
    };

    let upstream_url = build_upstream_proxy_url(&base, &req.raw_target);
    let sec_fetch_dest = req
        .headers
        .get("sec-fetch-dest")
        .cloned()
        .or_else(|| {
            (!is_cache_xhr && req.path.starts_with("/cache/"))
                .then(|| infer_sec_fetch_dest(&decoded_path).map(str::to_owned))
                .flatten()
        });
    let if_none_match = disk_entry.as_ref().and_then(|(_, etag, _)| etag.clone());

    // If an unscoped `/cache/<alias>` misses with 404 (e.g. `browse()` raced ahead of
    // `cache_scope` on the client), transparently retry `/cache/<scope>/<alias>` when
    // the bridge already knows the server's `cache_scope`.
    let scoped_fallback_url = unscoped_cache_alias(&req.path).and_then(|alias| {
        let scope = shared.cache_scope.read().clone()?;
        let scoped_target = if req.query.is_empty() {
            format!("/cache/{scope}/{alias}")
        } else {
            format!("/cache/{scope}/{alias}?{}", req.query)
        };
        Some(build_upstream_proxy_url(&base, &scoped_target))
    });

    let agent = shared.http_agent.clone();
    let fetch_res = tokio::task::spawn_blocking(move || {
        let primary = fetch_upstream_asset(
            &agent,
            &upstream_url,
            sec_fetch_dest.as_deref(),
            if_none_match.as_deref(),
        )?;
        if primary.status == 404 {
            if let Some(fallback_url) = scoped_fallback_url {
                if let Ok(fallback) = fetch_upstream_asset(
                    &agent,
                    &fallback_url,
                    sec_fetch_dest.as_deref(),
                    if_none_match.as_deref(),
                ) {
                    if fallback.status != 404 {
                        return Ok::<UpstreamResponse, String>(fallback);
                    }
                }
            }
        }
        Ok(primary)
    })
    .await;

    let fetched = match fetch_res {
        Ok(Ok(resp)) => resp,
        Ok(Err(e)) => {
            tracing::debug!("UiBridge proxy upstream error for {}: {e}", req.raw_target);
            return write_http_response(
                stream,
                502,
                "Bad Gateway",
                "text/plain; charset=utf-8",
                &[
                    ("Access-Control-Allow-Origin", "*"),
                    ("Cache-Control", "no-store"),
                ],
                b"Upstream fetch failed",
                keep_alive,
            )
            .await
            .is_ok();
        }
        Err(_) => {
            return write_http_response(
                stream,
                500,
                "Internal Server Error",
                "text/plain; charset=utf-8",
                &[("Cache-Control", "no-store")],
                b"Proxy worker cancelled",
                keep_alive,
            )
            .await
            .is_ok();
        }
    };

    if fetched.status == 304 {
        if let Some((cached_ct, _etag, cached_bytes)) = disk_entry {
            let mime = refine_image_content_type(&cached_ct, &cached_bytes);
            let extra = [
                ("Access-Control-Allow-Origin", "*"),
                ("X-Content-Type-Options", "nosniff"),
                ("Cache-Control", "no-cache"),
                ("X-DMRun-Cache", "revalidated-hit"),
            ];
            let body = if is_head { &[][..] } else { cached_bytes.as_ref() };
            return write_http_response_len(
                stream,
                200,
                "OK",
                &mime,
                &extra,
                body,
                cached_bytes.len(),
                keep_alive,
            )
            .await
            .is_ok();
        }
    }

    if fetched.status == 200 {
        let raw_mime = fetched
            .content_type
            .unwrap_or_else(|| guess_content_type(&decoded_path).to_string());
        let mime = refine_image_content_type(&raw_mime, &fetched.body);
        let body_arc: Arc<[u8]> = Arc::from(fetched.body);
        if cacheable && !body_arc.is_empty() {
            // Update in-memory pending cache synchronously and persist to disk asynchronously
            // so WebView2 receives HTTP 200 immediately without waiting for NTFS/Defender scans.
            shared.schedule_async_disk_cache_write(
                disk_cache_key,
                mime.clone(),
                fetched.etag,
                Arc::clone(&body_arc),
            );
        }
        let upstream_immutable = fetched
            .cache_control
            .as_deref()
            .is_some_and(|cc| cc.to_ascii_lowercase().contains("immutable"));
        let cache_header = if !cacheable {
            "no-store"
        } else if mutable_cache && !upstream_immutable {
            "no-cache"
        } else {
            "public, max-age=300"
        };
        let extra = [
            ("Access-Control-Allow-Origin", "*"),
            ("X-Content-Type-Options", "nosniff"),
            ("Cache-Control", cache_header),
        ];
        let body = if is_head { &[][..] } else { body_arc.as_ref() };
        return write_http_response_len(
            stream,
            200,
            "OK",
            &mime,
            &extra,
            body,
            body_arc.len(),
            keep_alive,
        )
        .await
        .is_ok();
    }

    // Preserve 204 (`__dmrun_cache_xhr=1` unpublished miss) and 404/other upstream statuses verbatim!
    let reason = http_reason_phrase(fetched.status);
    let mime = fetched
        .content_type
        .unwrap_or_else(|| "text/plain; charset=utf-8".to_string());
    let body = if is_head || fetched.status == 204 || fetched.status == 304 {
        &[][..]
    } else {
        &fetched.body[..]
    };
    write_http_response_len(
        stream,
        fetched.status,
        reason,
        &mime,
        &[
            ("Access-Control-Allow-Origin", "*"),
            ("Cache-Control", "no-store"),
        ],
        body,
        if fetched.status == 204 || fetched.status == 304 {
            0
        } else {
            fetched.body.len()
        },
        keep_alive,
    )
    .await
    .is_ok()
}

struct UpstreamResponse {
    status: u16,
    content_type: Option<String>,
    etag: Option<String>,
    cache_control: Option<String>,
    body: Vec<u8>,
}

fn fetch_upstream_asset(
    agent: &ureq::Agent,
    url: &str,
    sec_fetch_dest: Option<&str>,
    if_none_match: Option<&str>,
) -> Result<UpstreamResponse, String> {
    use std::io::Read;
    let mut req = agent.get(url);
    if let Some(dest) = sec_fetch_dest {
        req = req.set("Sec-Fetch-Dest", dest);
    }
    if let Some(etag) = if_none_match {
        req = req.set("If-None-Match", etag);
    }
    match req.call() {
        Ok(resp) => {
            let status = resp.status();
            let content_type = resp.header("Content-Type").map(str::to_owned);
            let etag = resp.header("ETag").map(str::to_owned);
            let cache_control = resp.header("Cache-Control").map(str::to_owned);
            let mut body = Vec::new();
            if status != 204 && status != 304 {
                resp.into_reader()
                    .take(MAX_UPSTREAM_ASSET_BYTES as u64)
                    .read_to_end(&mut body)
                    .map_err(|e| format!("read body failed: {e}"))?;
            }
            Ok(UpstreamResponse {
                status,
                content_type,
                etag,
                cache_control,
                body,
            })
        }
        Err(ureq::Error::Status(status, resp)) => {
            let content_type = resp.header("Content-Type").map(str::to_owned);
            let etag = resp.header("ETag").map(str::to_owned);
            let cache_control = resp.header("Cache-Control").map(str::to_owned);
            let mut body = Vec::new();
            if status != 204 && status != 304 {
                let _ = resp.into_reader().take(64 * 1024).read_to_end(&mut body);
            }
            Ok(UpstreamResponse {
                status,
                content_type,
                etag,
                cache_control,
                body,
            })
        }
        Err(ureq::Error::Transport(t)) => Err(t.to_string()),
    }
}

enum StudioProxyOutcome {
    Buffered {
        status: u16,
        content_type: String,
        cache_control: Option<String>,
        etag: Option<String>,
        location: Option<String>,
        body: Vec<u8>,
    },
    Sse {
        content_type: String,
        chunks: mpsc::Receiver<Vec<u8>>,
    },
}

/// Reverse-proxy `/studio-proxy/*` and `/api/v1/*` to the active local or remote DMRun Studio
/// server so Studio embeds seamlessly inside the Native App's iframe.
///
/// - Injects `Authorization: Bearer <token>` server-side whenever a Studio token is registered.
/// - Strips `X-Frame-Options` and `Content-Security-Policy` frame restrictions from responses.
/// - Streams `text/event-stream` (SSE) log endpoints live without buffering.
async fn handle_studio_proxy_request(
    stream: &mut TcpStream,
    req: ParsedHttpRequest,
    shared: &Arc<BridgeShared>,
    keep_alive: bool,
) -> bool {
    let decoded_path = percent_decode(&req.path);
    if !is_safe_proxy_path(&decoded_path) {
        return write_http_response(
            stream,
            400,
            "Bad Request",
            "application/json; charset=utf-8",
            &[("Cache-Control", "no-store")],
            br#"{"ok":false,"error":"invalid studio proxy path"}"#,
            keep_alive,
        )
        .await
        .is_ok();
    }

    let Some(upstream) = shared.studio_upstream.read().clone() else {
        return write_http_response(
            stream,
            503,
            "Service Unavailable",
            "application/json; charset=utf-8",
            &[("Cache-Control", "no-store")],
            br#"{"ok":false,"error":"studio upstream not configured"}"#,
            keep_alive,
        )
        .await
        .is_ok();
    };

    let is_studio_spa_route = req.path.starts_with("/studio-proxy/");
    let mapped_path = req
        .path
        .strip_prefix("/studio-proxy")
        .filter(|rest| !rest.is_empty())
        .unwrap_or(&req.path);
    // Strip the loopback UI bridge token (`dmrun_tok`) before forwarding upstream so the
    // local bridge secret is NEVER leaked to a local or remote VPS Studio server.
    let forwarded_query = strip_query_param(&req.query, AUTH_COOKIE_NAME);
    let mapped_target = if forwarded_query.is_empty() {
        mapped_path.to_string()
    } else {
        format!("{mapped_path}?{forwarded_query}")
    };
    let upstream_url = build_upstream_proxy_url(&upstream.base_url, &mapped_target);
    let is_remote_upstream = is_remote_studio_upstream(&upstream.base_url);

    let method = req.method.to_ascii_uppercase();
    let is_head = method == "HEAD";
    let wants_sse = req
        .headers
        .get("accept")
        .is_some_and(|v| v.to_ascii_lowercase().contains("text/event-stream"))
        || req.path.ends_with("/logs/stream");
    let agent = if wants_sse {
        shared.studio_sse_agent.clone()
    } else {
        shared.http_agent.clone()
    };

    let req_content_type = req.headers.get("content-type").cloned();
    let req_accept = req.headers.get("accept").cloned();
    let req_if_none_match = req.headers.get("if-none-match").cloned();
    let req_last_event_id = req.headers.get("last-event-id").cloned();
    let req_auth = req.headers.get("authorization").cloned();
    let req_body = req.body;
    let fallback_path = mapped_path.to_string();

    let (head_tx, head_rx) = tokio::sync::oneshot::channel::<Result<StudioProxyOutcome, String>>();
    tokio::task::spawn_blocking(move || {
        use std::io::Read;

        let mut ureq_req = agent.request(&method, &upstream_url);
        if let Some(ct) = req_content_type.as_deref() {
            ureq_req = ureq_req.set("Content-Type", ct);
        }
        if let Some(acc) = req_accept.as_deref() {
            ureq_req = ureq_req.set("Accept", acc);
        }
        if let Some(inm) = req_if_none_match.as_deref() {
            ureq_req = ureq_req.set("If-None-Match", inm);
        }
        if let Some(lei) = req_last_event_id.as_deref() {
            ureq_req = ureq_req.set("Last-Event-ID", lei);
        }
        if !upstream.token.is_empty() {
            ureq_req = ureq_req.set("Authorization", &format!("Bearer {}", upstream.token));
        } else if let Some(auth) = req_auth.as_deref() {
            ureq_req = ureq_req.set("Authorization", auth);
        }

        let resp_res = if !req_body.is_empty()
            || matches!(method.as_str(), "POST" | "PUT" | "PATCH")
        {
            ureq_req.send_bytes(&req_body)
        } else {
            ureq_req.call()
        };

        let (status, resp) = match resp_res {
            Ok(r) => (r.status(), r),
            Err(ureq::Error::Status(code, r)) => (code, r),
            Err(ureq::Error::Transport(t)) => {
                let _ = head_tx.send(Err(t.to_string()));
                return;
            }
        };

        let content_type = resp
            .header("Content-Type")
            .map(str::to_owned)
            .unwrap_or_else(|| guess_content_type(&fallback_path).to_string());
        let cache_control = resp.header("Cache-Control").map(str::to_owned);
        let etag = resp.header("ETag").map(str::to_owned);
        let location = resp
            .header("Location")
            .filter(|loc| loc.starts_with('/'))
            .map(str::to_owned);

        let is_sse = status == 200
            && !is_head
            && content_type
                .to_ascii_lowercase()
                .starts_with("text/event-stream");
        if is_sse {
            let (chunk_tx, chunk_rx) = mpsc::channel::<Vec<u8>>(32);
            if head_tx
                .send(Ok(StudioProxyOutcome::Sse {
                    content_type,
                    chunks: chunk_rx,
                }))
                .is_err()
            {
                return;
            }
            let mut reader = resp.into_reader();
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if chunk_tx.blocking_send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                }
            }
            return;
        }

        let mut body = Vec::new();
        if !is_head && status != 204 && status != 304 {
            if let Err(e) = resp
                .into_reader()
                .take(MAX_UPSTREAM_ASSET_BYTES as u64)
                .read_to_end(&mut body)
            {
                let _ = head_tx.send(Err(format!("read studio upstream body failed: {e}")));
                return;
            }
        }
        let _ = head_tx.send(Ok(StudioProxyOutcome::Buffered {
            status,
            content_type,
            cache_control,
            etag,
            location,
            body,
        }));
    });

    match head_rx.await {
        Ok(Ok(StudioProxyOutcome::Sse {
            content_type,
            mut chunks,
        })) => {
            let head = format!(
                "HTTP/1.1 200 OK\r\n\
                 Connection: close\r\n\
                 Content-Type: {content_type}\r\n\
                 Cache-Control: no-cache, no-transform\r\n\
                 X-Accel-Buffering: no\r\n\
                 X-Content-Type-Options: nosniff\r\n\
                 Access-Control-Allow-Origin: *\r\n\r\n"
            );
            if stream.write_all(head.as_bytes()).await.is_err() || stream.flush().await.is_err() {
                return false;
            }
            loop {
                tokio::select! {
                    _ = shared.shutdown_notify.notified() => break,
                    maybe_chunk = chunks.recv() => {
                        match maybe_chunk {
                            Some(chunk) => {
                                if stream.write_all(&chunk).await.is_err()
                                    || stream.flush().await.is_err()
                                {
                                    break;
                                }
                            }
                            None => break,
                        }
                    }
                }
            }
            false
        }
        Ok(Ok(StudioProxyOutcome::Buffered {
            status,
            content_type,
            cache_control,
            etag,
            location,
            body,
        })) => {
            let reason = http_reason_phrase(status);
            let is_studio_html = is_studio_spa_route
                && status == 200
                && content_type.to_ascii_lowercase().starts_with("text/html");
            let final_body = if is_studio_html && !is_head {
                inject_studio_bridge_auth_html(&body, &shared.token, is_remote_upstream)
            } else {
                body
            };
            let cc = if is_studio_html {
                "no-store"
            } else {
                cache_control.as_deref().unwrap_or("no-store")
            };
            let (port_cookie, compat_cookie) = shared.auth_set_cookie_headers();
            let mut extra: Vec<(&str, &str)> = vec![
                ("Access-Control-Allow-Origin", "*"),
                ("X-Content-Type-Options", "nosniff"),
                ("Cache-Control", cc),
            ];
            if is_studio_html {
                extra.push(("Set-Cookie", port_cookie.as_str()));
                extra.push(("Set-Cookie", compat_cookie.as_str()));
            } else if let Some(et) = etag.as_deref() {
                extra.push(("ETag", et));
            }
            if let Some(loc) = location.as_deref() {
                extra.push(("Location", loc));
            }
            let send_body = if is_head || status == 204 || status == 304 {
                &[][..]
            } else {
                &final_body[..]
            };
            let content_len = if status == 204 || status == 304 {
                0
            } else {
                final_body.len()
            };
            write_http_response_len(
                stream,
                status,
                reason,
                &content_type,
                &extra,
                send_body,
                content_len,
                keep_alive,
            )
            .await
            .is_ok()
        }
        Ok(Err(e)) => {
            tracing::debug!("UiBridge studio proxy error for {}: {e}", req.raw_target);
            write_http_response(
                stream,
                502,
                "Bad Gateway",
                "application/json; charset=utf-8",
                &[("Cache-Control", "no-store")],
                br#"{"ok":false,"error":"studio upstream unreachable"}"#,
                keep_alive,
            )
            .await
            .is_ok()
        }
        Err(_) => write_http_response(
            stream,
            500,
            "Internal Server Error",
            "application/json; charset=utf-8",
            &[("Cache-Control", "no-store")],
            br#"{"ok":false,"error":"studio proxy worker cancelled"}"#,
            keep_alive,
        )
        .await
        .is_ok(),
    }
}

async fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    extra_headers: &[(&str, &str)],
    body: &[u8],
    keep_alive: bool,
) -> io::Result<()> {
    write_http_response_len(
        stream,
        status,
        reason,
        content_type,
        extra_headers,
        body,
        body.len(),
        keep_alive,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn write_http_response_len(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    extra_headers: &[(&str, &str)],
    body: &[u8],
    content_length: usize,
    keep_alive: bool,
) -> io::Result<()> {
    let conn = if keep_alive { "keep-alive" } else { "close" };
    let mut head = format!("HTTP/1.1 {status} {reason}\r\nConnection: {conn}\r\n");
    if status != 204 {
        head.push_str(&format!(
            "Content-Type: {content_type}\r\nContent-Length: {content_length}\r\n"
        ));
    }
    for (k, v) in extra_headers {
        head.push_str(k);
        head.push_str(": ");
        head.push_str(v);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await?;
    if !body.is_empty() {
        stream.write_all(body).await?;
    }
    stream.flush().await
}

// ── WebSocket Bridge (`/ws`) ─────────────────────────────────────────────────

async fn handle_ws_upgrade(stream: PrefixedStream, shared: Arc<BridgeShared>) {
    let auth_shared = Arc::clone(&shared);
    let ws_stream = match tokio_tungstenite::accept_hdr_async(
        stream,
        move |req: &WsRequest, resp: WsResponse| -> Result<WsResponse, ErrorResponse> {
            if auth_shared.verify_ws_request_auth(req) {
                Ok(resp)
            } else {
                let mut err = ErrorResponse::new(Some("Unauthorized WS token".to_string()));
                *err.status_mut() = StatusCode::FORBIDDEN;
                Err(err)
            }
        },
    )
    .await
    {
        Ok(ws) => ws,
        Err(e) => {
            tracing::debug!("UiBridge WS upgrade rejected/failed: {e}");
            return;
        }
    };

    let (mut ws_sink, mut ws_stream) = ws_stream.split();
    let (out_tx, mut out_rx) = mpsc::channel::<String>(MAX_WS_OUTBOUND_QUEUE);

    {
        shared.outbound.write().attach_ws(out_tx.clone());
        shared.shell_ready_flag.store(false, Ordering::Relaxed);
    }

    let send_task = tokio::spawn(async move {
        while let Some(text) = out_rx.recv().await {
            if ws_sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    while let Some(msg) = ws_stream.next().await {
        match msg {
            Ok(Message::Text(text)) => {
                handle_shell_ws_message(text.as_str(), &shared).await;
            }
            Ok(Message::Close(_)) => break,
            Ok(Message::Ping(_) | Message::Pong(_) | Message::Binary(_) | Message::Frame(_)) => {}
            Err(e) => {
                tracing::debug!("UiBridge WS read ended: {e}");
                break;
            }
        }
    }

    send_task.abort();
    {
        let mut out = shared.outbound.write();
        out.detach_ws_if_same(&out_tx);
        if !out.shell_ready {
            shared.shell_ready_flag.store(false, Ordering::Relaxed);
        }
    }
}

async fn handle_shell_ws_message(text: &str, shared: &Arc<BridgeShared>) {
    let Ok(val) = serde_json::from_str::<Value>(text) else {
        tracing::warn!("Ignoring invalid JSON from Native UI Shell");
        return;
    };
    let Some(tag) = val.get("t").and_then(Value::as_str) else {
        return;
    };

    match tag {
        "shell_ready" => {
            let flushed = shared.outbound.write().mark_ready_and_flush();
            shared.shell_ready_flag.store(true, Ordering::Relaxed);
            tracing::debug!("Native UI Shell ready (flushed {flushed} buffered messages)");
            if shared.event_tx.send(UiBridgeEvent::ShellReady).is_ok() {
                shared.notify_wake();
            }
        }
        "storage_set" | "storage_remove" | "storage_clear" => {
            // Preserve websocket ordering without blocking the runtime on fsync.
            let shared = Arc::clone(shared);
            let result = tokio::task::spawn_blocking(move || {
                let mut storage = shared.storage.write();
                match (val["t"].as_str(), val["key"].as_str()) {
                    (Some("storage_set"), Some(key)) => storage.set(
                        key.to_owned(),
                        value_to_storage_string(val["value"].clone()).unwrap_or_default(),
                    ),
                    (Some("storage_remove"), Some(key)) => storage.remove(key),
                    (Some("storage_clear"), _) => storage.clear(),
                    _ => Ok(()),
                }
            })
            .await;
            match result {
                Err(e) => tracing::warn!("hubStorage worker failed: {e}"),
                Ok(Err(e)) => tracing::warn!("hubStorage save failed: {e}"),
                Ok(Ok(())) => {}
            }
        }
        _ => {
            if let Some(ev) = parse_shell_event(tag, &val) {
                if shared.event_tx.send(ev).is_ok() {
                    shared.notify_wake();
                }
            }
        }
    }
}

fn parse_shell_event(tag: &str, val: &Value) -> Option<UiBridgeEvent> {
    let f64_at = |k: &str| val.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    let i32_at = |k: &str| {
        val.get(k)
            .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f.round() as i64)))
            .unwrap_or(0) as i32
    };
    let u32_at = |k: &str| {
        val.get(k)
            .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0).round() as u64)))
            .unwrap_or(0) as u32
    };
    let u64_at = |k: &str| {
        val.get(k)
            .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0).round() as u64)))
            .unwrap_or(0)
    };
    let bool_at = |k: &str| val.get(k).and_then(Value::as_bool).unwrap_or(false);
    let str_at = |k: &str| val.get(k).and_then(Value::as_str).unwrap_or("").to_string();

    match tag {
        "stage_rect" => {
            let x = f64_at("x");
            let y = f64_at("y");
            let w = f64_at("w");
            let h = f64_at("h");
            let dpr = val.get("dpr").and_then(Value::as_f64).unwrap_or(1.0).max(0.25);
            let vw = val
                .get("vw")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or(0.0);
            let vh = val
                .get("vh")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or(0.0);
            let phys_x = val
                .get("physX")
                .and_then(Value::as_f64)
                .map(|v| v.round() as i32)
                .unwrap_or_else(|| (x * dpr).round() as i32);
            let phys_y = val
                .get("physY")
                .and_then(Value::as_f64)
                .map(|v| v.round() as i32)
                .unwrap_or_else(|| (y * dpr).round() as i32);
            let phys_w = val
                .get("physW")
                .and_then(Value::as_f64)
                .map(|v| v.max(0.0).round() as u32)
                .unwrap_or_else(|| (w * dpr).max(0.0).round() as u32);
            let phys_h = val
                .get("physH")
                .and_then(Value::as_f64)
                .map(|v| v.max(0.0).round() as u32)
                .unwrap_or_else(|| (h * dpr).max(0.0).round() as u32);
            Some(UiBridgeEvent::StageRect {
                x,
                y,
                w,
                h,
                dpr,
                vw,
                vh,
                phys_x,
                phys_y,
                phys_w,
                phys_h,
            })
        }
        "stage_focus" => Some(UiBridgeEvent::StageFocus {
            focused: bool_at("focused"),
        }),
        "map_pointer" => Some(UiBridgeEvent::MapPointer {
            kind: str_at("kind"),
            x: f64_at("x"),
            y: f64_at("y"),
            button: i32_at("button"),
            buttons: u32_at("buttons"),
            delta_x: f64_at("deltaX"),
            delta_y: f64_at("deltaY"),
            shift: bool_at("shift"),
            ctrl: bool_at("ctrl"),
            alt: bool_at("alt"),
        }),
        "submap_mouse" => Some(UiBridgeEvent::SubmapMouse {
            kind: str_at("kind"),
            control: str_at("control"),
            id: u64_at("id"),
            ix: val.get("ix").and_then(Value::as_i64).unwrap_or(16) as i32,
            iy: val.get("iy").and_then(Value::as_i64).unwrap_or(16) as i32,
            vx: val.get("vx").and_then(Value::as_i64).map(|v| v as i32),
            vy: val.get("vy").and_then(Value::as_i64).map(|v| v as i32),
            button: str_at("button"),
            shift: bool_at("shift"),
            ctrl: bool_at("ctrl"),
            alt: bool_at("alt"),
            sl: str_at("sl"),
            double: bool_at("double"),
            dx: f64_at("dx") as f32,
            dy: f64_at("dy") as f32,
            x: i32_at("x"),
            y: i32_at("y"),
        }),
        "map_key" => Some(UiBridgeEvent::MapKey {
            kind: str_at("kind"),
            code: str_at("code"),
            key: str_at("key"),
            shift: bool_at("shift"),
            ctrl: bool_at("ctrl"),
            alt: bool_at("alt"),
            repeat: bool_at("repeat"),
        }),
        "topic" => Some(UiBridgeEvent::Topic {
            href: str_at("href"),
            window: val.get("window").and_then(Value::as_str).map(str::to_owned),
        }),
        "command" => Some(UiBridgeEvent::Command {
            text: str_at("text"),
        }),
        "winset_sync" => Some(UiBridgeEvent::WinsetSync {
            control: str_at("control"),
            params: str_at("params"),
        }),
        "winget_reply" => {
            let values = val
                .get("values")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            Some(UiBridgeEvent::WingetReply {
                id: u64_at("id"),
                values,
            })
        }
        "prompt_reply" => {
            let value = match val.get("value") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => Some(s.clone()),
                Some(other) => Some(other.to_string()),
            };
            Some(UiBridgeEvent::PromptReply {
                id: u64_at("id"),
                value,
            })
        }
        "context_menu_select" => {
            let proc_name = val
                .get("proc")
                .or_else(|| val.get("verb"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let verb = val
                .get("verb")
                .or_else(|| val.get("proc"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let id = val
                .get("id")
                .and_then(|v| {
                    v.as_u64()
                        .or_else(|| v.as_f64().map(|f| f.max(0.0).round() as u64))
                        .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
                })
                .or_else(|| {
                    val.get("target")
                        .and_then(Value::as_str)
                        .and_then(|s| s.parse::<u64>().ok())
                })
                .unwrap_or(0);
            let target = val
                .get("target")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| id.to_string());
            let holder = val
                .get("holder")
                .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0).round() as u64)));
            Some(UiBridgeEvent::ContextMenuSelect {
                id,
                proc: proc_name,
                holder,
                verb,
                target,
            })
        }
        "measure_reply" => Some(UiBridgeEvent::MeasureReply {
            id: u64_at("id"),
            width: f64_at("width"),
            height: f64_at("height"),
        }),
        "render_icon_reply" => {
            let data_url = str_at("dataUrl");
            let png = val
                .get("png")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    data_url
                        .strip_prefix("data:image/png;base64,")
                        .or_else(|| data_url.split_once(";base64,").map(|(_, r)| r))
                        .unwrap_or(&data_url)
                        .to_string()
                });
            Some(UiBridgeEvent::RenderIconReply {
                id: u64_at("id"),
                data_url,
                png,
            })
        }
        "statpanel" => Some(UiBridgeEvent::StatPanel {
            name: str_at("name"),
        }),
        "telemetry"=>Some(UiBridgeEvent::InspectorTelemetry),
        "inspect" => Some(UiBridgeEvent::Inspect { id: u64_at("id") }),
        "stat_click" => Some(UiBridgeEvent::StatClick { id: u64_at("id") }),
        "open_external" => Some(UiBridgeEvent::OpenExternal { url: str_at("url") }),
        "native_action" => Some(UiBridgeEvent::NativeAction {
            action: str_at("action"),
            payload: val.get("payload").cloned().unwrap_or(Value::Null),
        }),
        "list_local_replays"
        | "open_replay_file"
        | "open_replays_dir"
        | "delete_local_replay"
        | "fetch_server_replays"
        | "replay_control"
        | "save_pov_clip"
        | "toggle_pov_recorder"
        | "launcher_pick_path"
        | "launcher_close_auth_modal" => Some(UiBridgeEvent::NativeAction {
            action: tag.to_string(),
            payload: val.clone(),
        }),
        _ => None,
    }
}

// ── Helpers: Auth, Storage Seed, Cache Encoding, MIME, Base64, Paths ────────

/// Default SPLURT/TG v5 `chat-state` JSON seed matching `client/src/main.ts:1910-1933`.
pub fn default_splurt_chat_state_json() -> String {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    serde_json::json!({
        "version": 5,
        "currentPageId": "main",
        "scrollTracking": true,
        "pages": ["main"],
        "pageById": {
            "main": {
                "id": "main",
                "isMain": true,
                "name": "Main",
                "acceptedTypes": {
                    "system": true,
                    "localchat": true,
                    "radio": true,
                    "entertainment": true,
                    "info": true,
                    "warning": true,
                    "deadchat": true,
                    "ooc": true,
                    "looc": true,
                    "subtle": true,
                    "mentor": true,
                    "adminpm": true,
                    "combat": true,
                    "unknown": true,
                    "adminchat": true,
                    "modchat": true,
                    "prayer": true,
                    "adminlog": true,
                    "attacklog": true,
                    "debug": true,
                    "rlooc": true
                },
                "unreadCount": 0,
                "hideUnreadCount": false,
                "createdAt": now_ms
            }
        }
    })
    .to_string()
}

fn is_corrupted_tgui_geometry(raw: &str) -> bool {
    let trimmed = raw.trim();
    if !trimmed.starts_with('{') || !trimmed.contains("\"size\"") {
        return false;
    }
    let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
        return false;
    };
    let Some(size) = v.get("size").and_then(Value::as_array) else {
        return false;
    };
    if size.len() != 2 {
        return false;
    }
    let w = size[0].as_f64().unwrap_or(0.0);
    let h = size[1].as_f64().unwrap_or(0.0);
    !w.is_finite() || !h.is_finite() || w < 16.0 || h < 16.0
}

fn value_to_storage_string(v: Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s),
        other => Some(other.to_string()),
    }
}

fn generate_random_hex_token() -> String {
    let rng = SystemRandom::new();
    let mut bytes = [0u8; 32];
    if rng.fill(&mut bytes).is_err() {
        // Extremely unlikely OS RNG fallback: hash monotonic timestamp + pid.
        let seed = format!(
            "{:?}-{}",
            SystemTime::now().duration_since(UNIX_EPOCH),
            std::process::id()
        );
        return sha256_hex(seed.as_bytes());
    }
    hex_encode(&bytes)
}

fn sha256_hex(input: &[u8]) -> String {
    let d = digest(&SHA256, input);
    hex_encode(d.as_ref())
}

fn hash_server_key(server_url: &str) -> String {
    let norm = server_url.trim().trim_end_matches('/').to_ascii_lowercase();
    let full = sha256_hex(norm.as_bytes());
    full[..16].to_string()
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn query_param_matches(query: &str, name: &str, expected: &str) -> bool {
    if query.is_empty() {
        return false;
    }
    for part in query.split('&') {
        if let Some((k, v)) = part.split_once('=') {
            if k == name {
                let decoded = percent_decode(v);
                if constant_time_eq(decoded.as_bytes(), expected.as_bytes()) {
                    return true;
                }
            }
        }
    }
    false
}

fn strip_query_param(query: &str, name: &str) -> String {
    if query.is_empty() {
        return String::new();
    }
    query
        .split('&')
        .filter(|part| {
            if part.is_empty() {
                return false;
            }
            let key = part.split_once('=').map(|(k, _)| k).unwrap_or(part);
            key != name
        })
        .collect::<Vec<_>>()
        .join("&")
}

fn has_query_flag(query: &str, name: &str, expected: &str) -> bool {
    query.split('&').any(|part| {
        part.split_once('=')
            .is_some_and(|(k, v)| k == name && v == expected)
    })
}

fn cookie_matches_token(header: &str, name: &str, expected: &str) -> bool {
    for pair in header.split(';') {
        if let Some((k, v)) = pair.trim().split_once('=') {
            if k.trim() == name {
                let val = v.trim();
                if constant_time_eq(val.as_bytes(), expected.as_bytes()) {
                    return true;
                }
            }
        }
    }
    false
}

/// Return `true` when the upstream Studio base URL points to a non-loopback host
/// (e.g. a remote VPS Studio such as `https://studio.spacestation14cn.com`).
fn is_remote_studio_upstream(base_url: &str) -> bool {
    let trimmed = base_url.trim();
    if trimmed.is_empty() {
        return false;
    }
    let candidate = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let Ok(parsed) = url::Url::parse(&candidate) else {
        return false;
    };
    match parsed.host() {
        Some(url::Host::Domain(domain)) => {
            let d = domain.trim_end_matches('.').to_ascii_lowercase();
            !d.is_empty() && d != "localhost"
        }
        Some(url::Host::Ipv4(ip)) => !ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => !ip.is_loopback(),
        None => false,
    }
}

/// Propagate the UI bridge token into proxied Studio SPA HTML so its `<link>`, `<script>`,
/// and runtime API/SSE/image calls authenticate seamlessly even if a WebView withholds or
/// clobbers `127.0.0.1` cookies. When proxying a remote Studio upstream, also inject
/// `<meta name="dmrun-studio-remote" content="1">` so Studio's World Builder detects remote
/// origin mode accurately even though the iframe itself is loaded from `127.0.0.1`.
fn inject_studio_bridge_auth_html(raw: &[u8], token: &str, is_remote: bool) -> Vec<u8> {
    let Ok(mut html) = String::from_utf8(raw.to_vec()) else {
        return raw.to_vec();
    };
    let mut metas = String::new();
    if !html.contains("dmrun-bridge-token") {
        metas.push_str(&format!(
            r#"<meta name="dmrun-bridge-token" content="{token}">"#
        ));
    }
    if is_remote && !html.contains("dmrun-studio-remote") {
        if !metas.is_empty() {
            metas.push_str("\n    ");
        }
        metas.push_str(r#"<meta name="dmrun-studio-remote" content="1">"#);
    }
    if !metas.is_empty() {
        if let Some(pos) = html.find("</head>") {
            html.insert_str(pos, &format!("    {metas}\n  "));
        } else if let Some(pos) = html.find("<head>") {
            html.insert_str(pos + "<head>".len(), &metas);
        } else {
            html.insert_str(0, &metas);
        }
    }
    html = html
        .replace(
            r#"href="./app.css""#,
            &format!(r#"href="./app.css?{AUTH_COOKIE_NAME}={token}""#),
        )
        .replace(
            r#"src="./app.js""#,
            &format!(r#"src="./app.js?{AUTH_COOKIE_NAME}={token}""#),
        )
        .replace(
            r#"href="./assets/dmrun-studio-mark.svg""#,
            &format!(r#"href="./assets/dmrun-studio-mark.svg?{AUTH_COOKIE_NAME}={token}""#),
        );
    html.into_bytes()
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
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

fn is_hero_station_route(path: &str) -> bool {
    matches!(
        path,
        "/assets/hero-station.png"
            | "/hero-station.webp"
            | "/assets/hero-station.webp"
            | "/brand/hero-station.webp"
    )
}

fn is_proxy_route(path: &str) -> bool {
    path == "/skin"
        || path == "/status"
        || path.starts_with("/cache/")
        || path.starts_with("/rsc/")
        || path.starts_with("/rgba/")
        || path.starts_with("/meta/")
        || path.starts_with("/font/")
}

fn is_studio_proxy_route(path: &str) -> bool {
    path.starts_with("/studio-proxy/")
        || path == "/api/v1"
        || path.starts_with("/api/v1/")
}

fn is_safe_proxy_path(decoded: &str) -> bool {
    if decoded.is_empty()
        || !decoded.starts_with('/')
        || decoded.bytes().any(|b| b < 0x20 || b == 0x7f || b == b'\\')
    {
        return false;
    }
    !decoded.split('/').any(|seg| seg == ".." || seg == ".")
}

fn normalize_asset_key(raw: &str) -> String {
    raw.trim()
        .replace('\\', "/")
        .trim_start_matches('/')
        .to_string()
}

fn normalize_remote_base_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    if let Ok(mut parsed) = url::Url::parse(&with_scheme) {
        parsed.set_query(None);
        parsed.set_fragment(None);
        let cleaned_path = parsed
            .path()
            .strip_suffix("/index.html")
            .unwrap_or_else(|| parsed.path())
            .trim_end_matches('/')
            .to_string();
        parsed.set_path(&cleaned_path);
        return Some(parsed.to_string().trim_end_matches('/').to_string());
    }
    Some(with_scheme.trim_end_matches('/').to_string())
}

fn build_upstream_proxy_url(base: &str, raw_target: &str) -> String {
    let base_clean = base.trim_end_matches('/');
    if raw_target.starts_with('/') {
        format!("{base_clean}{raw_target}")
    } else {
        format!("{base_clean}/{raw_target}")
    }
}

fn is_binary_asset_name(name: &str) -> bool {
    let base = name.split(['?', '#']).next().unwrap_or(name);
    let ext = base
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "gif"
            | "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "bmp"
            | "ico"
            | "dmi"
            | "ttf"
            | "otf"
            | "woff"
            | "woff2"
            | "ogg"
            | "oga"
            | "wav"
            | "mp3"
            | "mp4"
            | "webm"
            | "wasm"
            | "bin"
            | "rsc"
            | "zip"
            | "gz"
    )
}

fn looks_like_dm_type_path_fallback(trimmed: &str) -> bool {
    if trimmed.eq_ignore_ascii_case("icon") {
        return true;
    }
    trimmed.starts_with('/')
        && trimmed.len() <= 128
        && !trimmed.contains('<')
        && !trimmed.contains('{')
        && !trimmed.chars().any(char::is_whitespace)
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-'))
}

fn unscoped_cache_alias(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("/cache/")?;
    if rest.is_empty() || rest.contains('/') {
        return None;
    }
    Some(rest)
}

fn is_mutable_cache_path(decoded_path: &str) -> bool {
    let Some(rest) = decoded_path.strip_prefix("/cache/") else {
        return false;
    };
    let leaf = rest.rsplit('/').next().unwrap_or(rest);
    !has_content_hash_segment(leaf)
}

/// Normalize immutable content-hashed `/cache/<session-scope>/<hash>-<name>` paths to a
/// scope-independent key `/cache/_hashed/<leaf>` so large hashed TGUI assets (e.g.
/// `spawnpanel_atom_data.json`, `tgui.bundle.js`) persist across reconnects and restarts.
fn canonical_hashed_cache_disk_path(decoded_path: &str) -> String {
    if let Some(rest) = decoded_path.strip_prefix("/cache/") {
        let leaf = rest.rsplit('/').next().unwrap_or(rest);
        if has_content_hash_segment(leaf) {
            return format!("/cache/_hashed/{leaf}");
        }
    }
    decoded_path.to_string()
}

fn has_content_hash_segment(filename: &str) -> bool {
    let stem = filename
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(filename);
    stem.split(['.', '-', '_']).any(|seg| {
        seg.len() >= 8 && seg.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

fn infer_sec_fetch_dest(path: &str) -> Option<&'static str> {
    let base = path.split(['?', '#']).next().unwrap_or(path);
    let ext = base.rsplit_once('.')?.1.to_ascii_lowercase();
    match ext.as_str() {
        "gif" | "png" | "jpg" | "jpeg" | "webp" | "svg" | "ico" | "bmp" | "dmi" => Some("image"),
        "ttf" | "otf" | "woff" | "woff2" => Some("font"),
        "css" => Some("style"),
        "js" | "mjs" => Some("script"),
        "ogg" | "oga" | "wav" | "mp3" => Some("audio"),
        "mp4" | "webm" => Some("video"),
        _ => None,
    }
}

fn sniff_image_content_type(body: &[u8]) -> Option<&'static str> {
    if body.len() >= 8 && body.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Some("image/png");
    }
    if body.len() >= 6 && (body.starts_with(b"GIF87a") || body.starts_with(b"GIF89a")) {
        return Some("image/gif");
    }
    if body.len() >= 3 && body.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some("image/jpeg");
    }
    if body.len() >= 12 && body.starts_with(b"RIFF") && &body[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

fn refine_image_content_type(declared: &str, body: &[u8]) -> String {
    let lower = declared.trim().to_ascii_lowercase();
    if lower.starts_with("image/") || lower == "application/octet-stream" || lower.is_empty() {
        if let Some(sniffed) = sniff_image_content_type(body) {
            return sniffed.to_string();
        }
    }
    declared.to_string()
}

fn encode_disk_cache_entry_with_etag(
    content_type: &str,
    etag: Option<&str>,
    body: &[u8],
) -> Vec<u8> {
    let ct_bytes = content_type.as_bytes();
    let ct_len = ct_bytes.len().min(u16::MAX as usize) as u16;
    let etag_bytes = etag.unwrap_or("").as_bytes();
    let etag_len = etag_bytes.len().min(u16::MAX as usize) as u16;
    let mut out =
        Vec::with_capacity(DISK_CACHE_V2_MAGIC.len() + 2 + ct_len as usize + 2 + etag_len as usize + body.len());
    out.extend_from_slice(DISK_CACHE_V2_MAGIC);
    out.extend_from_slice(&ct_len.to_le_bytes());
    out.extend_from_slice(&ct_bytes[..ct_len as usize]);
    out.extend_from_slice(&etag_len.to_le_bytes());
    out.extend_from_slice(&etag_bytes[..etag_len as usize]);
    out.extend_from_slice(body);
    out
}

fn decode_disk_cache_entry_with_etag(raw: &[u8]) -> Option<(String, Option<String>, Vec<u8>)> {
    if raw.len() >= 8 && &raw[..4] == DISK_CACHE_V2_MAGIC {
        let ct_len = u16::from_le_bytes([raw[4], raw[5]]) as usize;
        let etag_off = 6 + ct_len;
        if raw.len() < etag_off + 2 {
            return None;
        }
        let ct = std::str::from_utf8(&raw[6..etag_off]).ok()?.to_string();
        let etag_len = u16::from_le_bytes([raw[etag_off], raw[etag_off + 1]]) as usize;
        let body_off = etag_off + 2 + etag_len;
        if raw.len() < body_off {
            return None;
        }
        let etag = if etag_len == 0 {
            None
        } else {
            Some(
                std::str::from_utf8(&raw[etag_off + 2..body_off])
                    .ok()?
                    .to_string(),
            )
        };
        let body = raw[body_off..].to_vec();
        return Some((ct, etag, body));
    }
    // Backward compatibility with legacy v1 disk cache entries.
    if raw.len() < 2 {
        return None;
    }
    let ct_len = u16::from_le_bytes([raw[0], raw[1]]) as usize;
    if raw.len() < 2 + ct_len {
        return None;
    }
    let ct = std::str::from_utf8(&raw[2..2 + ct_len]).ok()?.to_string();
    let body = raw[2 + ct_len..].to_vec();
    Some((ct, None, body))
}

fn candidate_shell_bundle_dirs(explicit: Option<&Path>) -> Vec<PathBuf> {
    let env_dir = std::env::var("DMRUN_NATIVE_SHELL_DIR").ok();
    resolve_shell_bundle_dirs(explicit, env_dir.as_deref(), cfg!(debug_assertions))
}

fn resolve_shell_bundle_dirs(
    explicit: Option<&Path>,
    env_dir: Option<&str>,
    allow_dev_disk_search: bool,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = explicit {
        dirs.push(dir.to_path_buf());
    }
    if let Some(env_dir) = env_dir {
        if !env_dir.trim().is_empty() {
            dirs.push(PathBuf::from(env_dir));
        }
    }
    // In release builds, prefer the compiled-in EMBEDDED_NATIVE_SHELL_* assets over
    // sibling `assets/native-shell/` directories on disk so incremental binary delta
    // updates (`dmrpatch-v1`) atomically update the Launcher/Shell UI without stale
    // sidecar files shadowing the newly patched binary.
    if allow_dev_disk_search {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(exe_dir) = exe.parent() {
                dirs.push(exe_dir.join("assets/native-shell"));
                dirs.push(exe_dir.join("native-shell"));
                dirs.push(exe_dir.join("../assets/native-shell"));
                dirs.push(exe_dir.join("../native-shell"));
                dirs.push(exe_dir.join("../../client/dist/native-shell"));
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            dirs.push(cwd.join("client/dist/native-shell"));
            dirs.push(cwd.join("../client/dist/native-shell"));
        }
        dirs.push(PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../client/dist/native-shell"
        )));
    }
    dirs
}

/// Detect MIME type from an asset path/extension.
pub fn guess_content_type(path: &str) -> &'static str {
    let base = path.split(['?', '#']).next().unwrap_or(path);
    let ext = base
        .rsplit('.')
        .next()
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "png" | "dmi" => "image/png",
        "gif" => "image/gif",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "ogg" | "oga" => "audio/ogg",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "txt" | "log" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn http_reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        422 => "Unprocessable Entity",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

/// RFC 4648 base64 decoder (zero external crate dependency).
fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((input.len() * 3) / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for b in input.bytes() {
        if b.is_ascii_whitespace() || b == b'=' {
            continue;
        }
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}

/// Standalone compiled-in Unified Native UI Shell bundle (`client/dist/native-shell/`)
/// used whenever no on-disk override is found (so `dmrun-client` works directly from
/// `target/release/` as a single self-contained binary with zero external assets).
const EMBEDDED_NATIVE_SHELL_HTML: &[u8] =
    include_bytes!("../../client/dist/native-shell/index.html");
const EMBEDDED_NATIVE_SHELL_CSS: &[u8] =
    include_bytes!("../../client/dist/native-shell/style.css");
const EMBEDDED_NATIVE_SHELL_JS: &[u8] =
    include_bytes!("../../client/dist/native-shell/app.js");

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn temp_test_dir(tag: &str) -> PathBuf {
        let seq = ATOMIC_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "dmrun-ui-bridge-test-{tag}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn http_auth_cookie_bundle_and_raw_binary_browse_rsc() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let root = temp_test_dir("http-auth");
        let bundle_dir = root.join("bundle");
        std::fs::create_dir_all(&bundle_dir).unwrap();
        std::fs::write(bundle_dir.join("index.html"), b"<html><body>OK-SHELL</body></html>")
            .unwrap();
        std::fs::write(bundle_dir.join("app.js"), b"console.log('shell-js');").unwrap();
        std::fs::write(bundle_dir.join("style.css"), b"body{background:transparent}").unwrap();

        let bridge = UiBridgeServer::start(
            rt.handle(),
            UiBridgeConfig {
                shell_bundle_dir: Some(bundle_dir),
                cache_dir: Some(root.join("cache")),
                storage_dir: Some(root.join("storage")),
                remote_server_url: None,
            },
        )
        .unwrap();

        let agent = ureq::AgentBuilder::new().build();

        // 1. Unauthorized requests must fail with 403.
        let unauth = agent
            .get(&format!("{}/native-shell.html", bridge.base_url()))
            .call();
        assert!(matches!(unauth, Err(ureq::Error::Status(403, _))));

        // 2. Entry URL with ?token=... succeeds and sets both port-scoped and compat cookies.
        let resp = agent.get(&bridge.url()).call().unwrap();
        assert_eq!(resp.status(), 200);
        let cookies = resp.all("Set-Cookie");
        assert!(
            cookies.iter().any(|c| c.contains(&format!(
                "dmrun_tok_{}={}",
                bridge.port(),
                bridge.token()
            )) && c.contains("SameSite=Lax")),
            "expected port-scoped SameSite=Lax Set-Cookie, got {cookies:?}"
        );
        assert!(
            cookies
                .iter()
                .any(|c| c.contains(&format!("dmrun_tok={}", bridge.token()))
                    && c.contains("SameSite=Lax")),
            "expected compat SameSite=Lax Set-Cookie, got {cookies:?}"
        );
        let html = resp.into_string().unwrap();
        assert!(html.contains("OK-SHELL"));

        // 3. Subsequent JS/CSS (and alias /app.js, /style.css) authenticate via Cookie header.
        let cookie_hdr = format!("dmrun_tok={}", bridge.token());
        let js = agent
            .get(&format!("{}/native-shell.js", bridge.base_url()))
            .set("Cookie", &cookie_hdr)
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(js.contains("shell-js"));
        let js_alias = agent
            .get(&format!("{}/app.js", bridge.base_url()))
            .set("Cookie", &cookie_hdr)
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert_eq!(js_alias, js);

        // 4. Raw binary GIF bytes in browse_rsc must NEVER be mangled through UTF-8, AND
        //    sandboxed `srcdoc` iframes (opaque `null` origin, NO cookies or token header)
        //    must be able to fetch read-only `/cache/`, `/rsc/`, `/font/` assets cleanly!
        let gif_bytes: Vec<u8> = vec![
            0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0xff, 0xfe, 0x80, 0x00, 0x01, 0x00, 0x3b,
        ];
        bridge.register_browse_rsc_bytes("loading_screen.gif", gif_bytes.clone(), None);
        let gif_resp = agent
            .get(&format!(
                "{}/cache/11111111-2222-3333-4444-555555555555/loading_screen.gif",
                bridge.base_url()
            ))
            .call()
            .unwrap();
        assert_eq!(gif_resp.header("Content-Type"), Some("image/gif"));
        assert_eq!(gif_resp.header("Access-Control-Allow-Origin"), Some("*"));
        let mut got = Vec::new();
        gif_resp.into_reader().read_to_end(&mut got).unwrap();
        assert_eq!(got, gif_bytes);

        // Non-read-only methods on proxy routes AND `/api/storage` must STILL require auth!
        let unauth_post = agent
            .post(&format!(
                "{}/cache/11111111-2222-3333-4444-555555555555/loading_screen.gif",
                bridge.base_url()
            ))
            .call();
        assert!(matches!(unauth_post, Err(ureq::Error::Status(403, _))));
        let unauth_storage = agent
            .get(&format!("{}/api/storage", bridge.base_url()))
            .call();
        assert!(matches!(unauth_storage, Err(ureq::Error::Status(403, _))));

        // 5. Missing cache XHR probe preserves 204 semantics even without cookies/token.
        let miss = agent
            .get(&format!(
                "{}/cache/11111111-2222-3333-4444-555555555555/absent.json?__dmrun_cache_xhr=1",
                bridge.base_url()
            ))
            .call()
            .unwrap();
        assert_eq!(miss.status(), 204);

        bridge.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn invalidated_asset_never_reaches_disk_from_a_write_in_progress() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _guard = rt.enter();
        let root = temp_test_dir("invalidate-in-flight");
        let bridge = UiBridgeServer::start(
            rt.handle(),
            UiBridgeConfig {
                shell_bundle_dir: None,
                cache_dir: Some(root.join("cache")),
                storage_dir: Some(root.join("storage")),
                remote_server_url: None,
            },
        )
        .unwrap();
        let shared = &bridge.shared;
        shared.test_disk_write_delay_ms.store(50, Ordering::Relaxed);
        let key = "http://127.0.0.1:1|/rsc/icons/test.png";
        shared.schedule_async_disk_cache_write(
            key.to_string(),
            "image/png".to_string(),
            None,
            Arc::from(&b"old"[..]),
        );
        while shared.test_active_disk_writes.load(Ordering::SeqCst) == 0 {
            std::thread::yield_now();
        }

        bridge.invalidate_cached_assets(&["icons/test.png".to_string()]);
        while shared.test_active_disk_writes.load(Ordering::SeqCst) > 0 {
            assert!(shared.read_disk_cache_with_etag(key).is_none());
        }
        assert!(shared.read_disk_cache_with_etag(key).is_none());

        bridge.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn upstream_proxy_caches_to_disk_and_forwards_204_and_invalidates() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let root = temp_test_dir("proxy-disk");
        let hits = Arc::new(AtomicU64::new(0));
        let hits_srv = Arc::clone(&hits);

        // Minimal mock remote DMRun HTTP server.
        let mock_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mock_port = mock_listener.local_addr().unwrap().port();
        mock_listener.set_nonblocking(true).unwrap();
        rt.spawn(async move {
            let listener = TcpListener::from_std(mock_listener).unwrap();
            loop {
                let Ok((mut s, _)) = listener.accept().await else {
                    break;
                };
                let hits_inner = Arc::clone(&hits_srv);
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let Ok(Some(end)) = read_http_headers(&mut s, &mut buf).await else {
                        return;
                    };
                    let Some(req) = parse_http_head(&buf[..end]) else {
                        return;
                    };
                    hits_inner.fetch_add(1, Ordering::Relaxed);
                    if req.path == "/rsc/icons/test.png" {
                        let png = [0x89u8, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0xff, 0x00];
                        let _ = write_http_response(&mut s, 200, "OK", "image/png", &[], &png, false)
                            .await;
                    } else if req.path.starts_with("/cache/")
                        && has_query_flag(&req.query, "__dmrun_cache_xhr", "1")
                    {
                        let _ = write_http_response(&mut s, 204, "No Content", "text/plain", &[], &[], false)
                            .await;
                    } else {
                        let _ = write_http_response(&mut s, 404, "Not Found", "text/plain", &[], b"nope", false)
                            .await;
                    }
                });
            }
        });

        let bridge = UiBridgeServer::start(
            rt.handle(),
            UiBridgeConfig {
                shell_bundle_dir: None,
                cache_dir: Some(root.join("cache")),
                storage_dir: Some(root.join("storage")),
                remote_server_url: Some(format!("http://127.0.0.1:{mock_port}")),
            },
        )
        .unwrap();

        let agent = ureq::AgentBuilder::new().build();
        let url = format!("{}/rsc/icons/test.png", bridge.base_url());

        // First fetch (even unauthenticated, as from a sandboxed srcdoc iframe) hits upstream and writes disk cache.
        let r1 = agent.get(&url).call().unwrap();
        assert_eq!(r1.header("Content-Type"), Some("image/png"));
        let mut b1 = Vec::new();
        r1.into_reader().read_to_end(&mut b1).unwrap();
        assert_eq!(b1, vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0xff, 0x00]);
        assert_eq!(hits.load(Ordering::Relaxed), 1);

        // Second fetch hits local disk cache without touching upstream!
        let r2 = agent
            .get(&url)
            .set("X-DMRun-Token", bridge.token())
            .call()
            .unwrap();
        assert_eq!(r2.header("X-DMRun-Cache"), Some("disk-hit"));
        assert_eq!(hits.load(Ordering::Relaxed), 1);

        // Invalidating `icons/test.png` forces a fresh upstream fetch.
        bridge.invalidate_cached_assets(&["icons/test.png".to_string()]);
        let _r3 = agent
            .get(&url)
            .set("X-DMRun-Token", bridge.token())
            .call()
            .unwrap();
        assert_eq!(hits.load(Ordering::Relaxed), 2);

        // Upstream 204 on `__dmrun_cache_xhr=1` passes through as 204.
        let r204 = agent
            .get(&format!(
                "{}/cache/scope1/pending.json?__dmrun_cache_xhr=1",
                bridge.base_url()
            ))
            .set("X-DMRun-Token", bridge.token())
            .call()
            .unwrap();
        assert_eq!(r204.status(), 204);

        bridge.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn storage_seeds_splurt_v5_and_persists_atomically_across_restarts() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let root = temp_test_dir("storage");
        let storage_dir = root.join("storage");
        let server_url = "http://127.0.0.1:8390".to_string();

        {
            let bridge = UiBridgeServer::start(
                rt.handle(),
                UiBridgeConfig {
                    shell_bundle_dir: None,
                    cache_dir: Some(root.join("cache")),
                    storage_dir: Some(storage_dir.clone()),
                    remote_server_url: Some(server_url.clone()),
                },
            )
            .unwrap();

            // Seeded chat-state must match SPLURT v5 schema.
            let snap = bridge.storage_snapshot();
            let chat_raw = snap.get("chat-state").and_then(Value::as_str).unwrap();
            let chat: Value = serde_json::from_str(chat_raw).unwrap();
            assert_eq!(chat["version"], 5);
            assert_eq!(chat["currentPageId"], "main");
            assert_eq!(chat["pageById"]["main"]["acceptedTypes"]["rlooc"], true);
            assert_eq!(chat["pageById"]["main"]["acceptedTypes"]["localchat"], true);

            // Persist a key via HTTP PUT /api/storage.
            let agent = ureq::AgentBuilder::new().build();
            let put_resp = agent
                .put(&format!("{}/api/storage", bridge.base_url()))
                .set("X-DMRun-Token", bridge.token())
                .send_json(serde_json::json!({"key": "tgui-theme", "value": "ntos"}))
                .unwrap();
            assert_eq!(put_resp.status(), 200);
            bridge.shutdown();
        }

        // Restart bridge on same storage_dir + server_url -> value survives!
        let bridge2 = UiBridgeServer::start(
            rt.handle(),
            UiBridgeConfig {
                shell_bundle_dir: None,
                cache_dir: Some(root.join("cache")),
                storage_dir: Some(storage_dir),
                remote_server_url: Some(server_url),
            },
        )
        .unwrap();
        assert_eq!(
            bridge2.storage_snapshot().get("tgui-theme").and_then(Value::as_str),
            Some("ntos")
        );
        bridge2.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ws_buffers_pre_shell_ready_and_roundtrips_all_events() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let root = temp_test_dir("ws-roundtrip");
        let mut bridge = UiBridgeServer::start(
            rt.handle(),
            UiBridgeConfig {
                shell_bundle_dir: None,
                cache_dir: Some(root.join("cache")),
                storage_dir: Some(root.join("storage")),
                remote_server_url: Some("http://127.0.0.1:8390".to_string()),
            },
        )
        .unwrap();

        // Queue startup packets BEFORE Shell even connects or sends shell_ready!
        bridge.send_init("http://127.0.0.1:8390", "SPLURT", "Tester", "zh-Hans", "0.2.0");
        bridge.send_server_packet(&serde_json::json!({
            "t": "browse",
            "options": "window=nova_title_browser",
            "html": "<div>Lobby</div>"
        }));
        bridge.send_mode(NativeMode::InGame);
        bridge.send_submap_ops(&serde_json::json!({
            "character_preview_map": { "ops": [], "width": 128.0, "height": 128.0, "iconSize": 32 }
        }));

        let ws_url = bridge.ws_url();
        let bad_ws_url = format!("ws://127.0.0.1:{}/ws?token=wrong", bridge.port());

        rt.block_on(async {
            // Unauthorized WS must be rejected.
            assert!(tokio_tungstenite::connect_async(&bad_ws_url).await.is_err());

            // Authorized WS connects cleanly.
            let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();

            // Send shell_ready -> should flush all 4 buffered messages in exact FIFO order!
            ws.send(Message::Text(r#"{"t":"shell_ready"}"#.into()))
                .await
                .unwrap();

            let mut received_tags = Vec::new();
            for _ in 0..4 {
                let frame = tokio::time::timeout(Duration::from_secs(2), ws.next())
                    .await
                    .unwrap()
                    .unwrap()
                    .unwrap();
                let Message::Text(txt) = frame else {
                    panic!("expected text frame");
                };
                let v: Value = serde_json::from_str(&txt).unwrap();
                received_tags.push(v["t"].as_str().unwrap().to_string());
            }
            assert_eq!(
                received_tags,
                vec!["native_init", "browse", "native_mode", "native_submap_ops"]
            );

            let reboot = serde_json::json!({"t":"reboot","warm":true,"previous_boot":123,"retry_after_ms":40,"jitter_ms":250});
            bridge.send_server_packet(&reboot);
            bridge.send_acoustic_pulse(crate::audio::AcousticPulseMsg {
                sector:2, intensity:204, diffusion:51, category:"impact", duration_ms:550,
            });
            for expected in [reboot,serde_json::json!({"t":"acoustic_pulse","sector":2,
                "intensity":0.8,"diffusion":0.2,"category":"impact","duration_ms":550})] {
                let frame = tokio::time::timeout(Duration::from_secs(2),ws.next()).await.unwrap().unwrap().unwrap();
                assert_eq!(serde_json::from_str::<Value>(frame.to_text().unwrap()).unwrap(),expected);
            }
            // Send Shell -> Rust events across the contract.
            let inbound = [
                r#"{"t":"stage_rect","x":0,"y":0,"w":900,"h":860,"dpr":2.0,"physX":0,"physY":0,"physW":1800,"physH":1720}"#,
                r#"{"t":"stage_focus","focused":true}"#,
                r#"{"t":"map_pointer","kind":"down","x":12.5,"y":34.5,"button":0,"buttons":1,"deltaY":0,"shift":true,"ctrl":false,"alt":false}"#,
                r#"{"t":"map_key","kind":"down","code":"KeyW","key":"w","shift":false,"ctrl":false,"alt":false,"repeat":false}"#,
                r#"{"t":"topic","href":"?src=1;action=ready","window":"nova_title_browser"}"#,
                r#"{"t":"command","text":"Say \"hello\""}"#,
                r#"{"t":"winset_sync","control":"tgui_say","params":"is-visible=false"}"#,
                r#"{"t":"winget_reply","id":7,"values":{"map.size":"900x860"}}"#,
                r#"{"t":"prompt_reply","id":8,"value":"Yes"}"#,
                r#"{"t":"context_menu_select","id":99,"proc":"examine","holder":99,"verb":"examine","target":"99"}"#,
                r#"{"t":"measure_reply","id":10,"width":112,"height":24}"#,
                r#"{"t":"render_icon_reply","id":11,"dataUrl":"data:image/png;base64,AAAA","png":"AAAA"}"#,
                r#"{"t":"storage_set","key":"prefs-v1","value":"{\"dark\":true}"}"#,
                r#"{"t":"open_external","url":"https://wiki.example.test"}"#,
                r#"{"t":"native_action","action":"toggle_f3","payload":{}}"#,
            ];
            for msg in inbound {
                ws.send(Message::Text(msg.into())).await.unwrap();
            }
            assert!(bridge.is_shell_ready());
        });

        let mut events = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            events.extend(bridge.poll_events());
            if events.iter().any(|e| {
                matches!(e, UiBridgeEvent::NativeAction { action, .. } if action == "toggle_f3")
            }) || std::time::Instant::now() >= deadline
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(events.iter().any(|e| matches!(e, UiBridgeEvent::ShellReady)));
        assert!(events.iter().any(|e| matches!(
            e,
            UiBridgeEvent::StageRect {
                phys_w: 1800,
                phys_h: 1720,
                ..
            }
        )));
        assert!(events.iter().any(|e| matches!(
            e,
            UiBridgeEvent::ContextMenuSelect {
                id: 99,
                proc,
                holder: Some(99),
                ..
            } if proc == "examine"
        )));
        assert!(events.iter().any(|e| matches!(
            e,
            UiBridgeEvent::MeasureReply {
                id: 10,
                width,
                height
            } if (width - 112.0).abs() < 0.01 && (height - 24.0).abs() < 0.01
        )));
        assert!(events.iter().any(|e| matches!(
            e,
            UiBridgeEvent::RenderIconReply { id: 11, png, .. } if png == "AAAA"
        )));
        assert!(events.iter().any(|e| matches!(
            e,
            UiBridgeEvent::NativeAction { action, .. } if action == "toggle_f3"
        )));
        // `storage_set` persisted automatically!
        assert_eq!(
            bridge.storage_snapshot().get("prefs-v1").and_then(Value::as_str),
            Some(r#"{"dark":true}"#)
        );

        bridge.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn auto_discovers_and_serves_built_native_shell_bundle_when_present() {
        let built_dir = PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../client/dist/native-shell"
        ));
        if !built_dir.join("index.html").exists() {
            return;
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        let root = temp_test_dir("built-bundle");
        let bridge = UiBridgeServer::start(
            rt.handle(),
            UiBridgeConfig {
                shell_bundle_dir: None,
                cache_dir: Some(root.join("cache")),
                storage_dir: Some(root.join("storage")),
                remote_server_url: None,
            },
        )
        .unwrap();
        let agent = ureq::AgentBuilder::new().build();
        let html = agent
            .get(&bridge.url())
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(html.contains("/native-shell.css"));
        assert!(html.contains("/native-shell.js"));

        let js = agent
            .get(&format!("{}/native-shell.js", bridge.base_url()))
            .set("X-DMRun-Token", bridge.token())
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(js.len() > 10_000, "expected full built native-shell bundle, got {} bytes", js.len());

        let css = agent
            .get(&format!("{}/native-shell.css", bridge.base_url()))
            .set("X-DMRun-Token", bridge.token())
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(css.contains("transparent"));

        bridge.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn v2_outbound_helpers_and_frameless_actions_roundtrip() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let root = temp_test_dir("v2-bridge");
        let mut bridge = UiBridgeServer::start(
            rt.handle(),
            UiBridgeConfig {
                shell_bundle_dir: None,
                cache_dir: Some(root.join("cache")),
                storage_dir: Some(root.join("storage")),
                remote_server_url: None,
            },
        )
        .unwrap();

        // Buffer outbound v2 messages before shell_ready (intentionally pass tagless objects to
        // verify the helpers ALWAYS inject the required `"t"` wire discriminator!).
        bridge.send_window_state(true, false, true, true, false);
        bridge.send_settings_state(&serde_json::json!({ "themeMode": "dark", "uiScale": 1.0 }));
        bridge.send_telemetry(&serde_json::json!({ "fps": 144.0, "drawCalls": 2 }));
        bridge.send_launcher_state(&serde_json::json!({ "version": "0.1.0", "favorites": [] }));
        bridge.send_launcher_toast("Ready", "success");
        bridge.send_launcher_auth_feedback("https://play.example.org/", "Code sent", false, Some(60));
        bridge.send_updater_state(&crate::updater::UpdaterStatePayload::checking("0.1.0"));

        let ws_url = bridge.ws_url();
        let received = rt.block_on(async {
            let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
            ws.send(Message::Text(r#"{"t":"shell_ready"}"#.into()))
                .await
                .unwrap();
            ws.send(Message::Text(
                r#"{"t":"native_action","action":"window_resize","payload":{"dir":"se"}}"#.into(),
            ))
            .await
            .unwrap();
            ws.send(Message::Text(
                r#"{"t":"native_action","action":"set_telemetry_stream","payload":{"enabled":true}}"#
                    .into(),
            ))
            .await
            .unwrap();

            let mut out = Vec::new();
            for _ in 0..7 {
                if let Some(Ok(Message::Text(txt))) =
                    tokio::time::timeout(Duration::from_secs(2), ws.next())
                        .await
                        .unwrap()
                {
                    let val: Value = serde_json::from_str(&txt).unwrap();
                    out.push(val);
                }
            }
            out
        });

        assert_eq!(received.len(), 7);
        assert_eq!(received[0]["t"], "window_state");
        assert_eq!(received[0]["maximized"], true);
        assert_eq!(received[0]["frameless"], true);
        assert_eq!(received[0]["isGameWindow"], false);
        assert_eq!(received[1]["t"], "native_settings_state");
        assert_eq!(received[1]["themeMode"], "dark");
        assert_eq!(received[2]["t"], "native_telemetry");
        assert_eq!(received[2]["drawCalls"], 2);
        assert_eq!(received[3]["t"], "launcher_state");
        assert_eq!(received[3]["version"], "0.1.0");
        assert_eq!(received[4]["t"], "launcher_toast");
        assert_eq!(received[4]["severity"], "success");
        assert_eq!(received[5]["t"], "launcher_auth_feedback");
        assert_eq!(received[5]["cooldownSecs"], 60);
        assert_eq!(received[6]["t"], "updater_state");
        assert_eq!(received[6]["status"], "checking");
        assert_eq!(received[6]["currentVersion"], "0.1.0");

        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let mut events = Vec::new();
        while events.len() < 3 && std::time::Instant::now() < deadline {
            events.extend(bridge.poll_events());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(events.iter().any(|e| matches!(
            e,
            UiBridgeEvent::NativeAction { action, payload }
                if action == "window_resize" && payload["dir"] == "se"
        )));
        assert!(events.iter().any(|e| matches!(
            e,
            UiBridgeEvent::NativeAction { action, payload }
                if action == "set_telemetry_stream" && payload["enabled"] == true
        )));

        bridge.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn launcher_auth_success_close_and_pick_path_events_round_trip() {
        let root = temp_test_dir("auth-close-pick");
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut bridge = UiBridgeServer::start(
            rt.handle(),
            UiBridgeConfig {
                shell_bundle_dir: None,
                cache_dir: Some(root.join("cache")),
                storage_dir: Some(root.join("storage")),
                remote_server_url: None,
            },
        )
        .unwrap();

        bridge.send_launcher_auth_success_close("https://play.example.org/", "Signed in as Alice");
        let ws_url = bridge.ws_url();
        let received = rt.block_on(async {
            let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
            ws.send(Message::Text(r#"{"t":"shell_ready"}"#.into()))
                .await
                .unwrap();
            ws.send(Message::Text(
                r#"{"t":"launcher_pick_path","target":"studio_workspace","kind":"folder","initialDir":"/tmp"}"#
                    .into(),
            ))
            .await
            .unwrap();
            ws.send(Message::Text(r#"{"t":"launcher_close_auth_modal"}"#.into()))
                .await
                .unwrap();

            let msg = tokio::time::timeout(Duration::from_secs(2), ws.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let Message::Text(txt) = msg else {
                panic!("expected text message");
            };
            serde_json::from_str::<Value>(&txt).unwrap()
        });

        assert_eq!(received["t"], "launcher_auth_feedback");
        assert_eq!(received["closeModal"], true);
        assert_eq!(received["isError"], false);
        assert_eq!(received["message"], "Signed in as Alice");

        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let mut events = Vec::new();
        while events.len() < 3 && std::time::Instant::now() < deadline {
            events.extend(bridge.poll_events());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(events.iter().any(|e| matches!(
            e,
            UiBridgeEvent::NativeAction { action, payload }
                if action == "launcher_pick_path"
                    && payload["target"] == "studio_workspace"
                    && payload["kind"] == "folder"
        )));
        assert!(events.iter().any(|e| matches!(
            e,
            UiBridgeEvent::NativeAction { action, .. } if action == "launcher_close_auth_modal"
        )));

        bridge.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn subpath_server_lobby_wallpaper_not_poisoned_by_display_zero_icon_and_revalidates() {
        assert_eq!(
            normalize_remote_base_url("https://station.example.org/play/"),
            Some("https://station.example.org/play".to_string())
        );
        assert_eq!(
            normalize_remote_base_url("https://station.example.org/play/index.html?autologin=a#b"),
            Some("https://station.example.org/play".to_string())
        );

        let rt = tokio::runtime::Runtime::new().unwrap();
        let root = temp_test_dir("subpath-lobby");
        let scope = "11111111-2222-3333-4444-555555555555";
        let gif_bytes: Vec<u8> = vec![
            b'G', b'I', b'F', b'8', b'9', b'a', 0x01, 0x00, 0x01, 0x00, 0x80, 0x00, 0x00, 0x3b,
        ];
        let png_bytes: Vec<u8> = vec![
            0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d,
        ];

        let version = Arc::new(AtomicU64::new(1));
        let saw_inferred_dest = Arc::new(AtomicBool::new(false));
        let saw_revalidation = Arc::new(AtomicBool::new(false));

        let ver_srv = Arc::clone(&version);
        let dest_srv = Arc::clone(&saw_inferred_dest);
        let reval_srv = Arc::clone(&saw_revalidation);
        let gif_srv = gif_bytes.clone();
        let png_srv = png_bytes.clone();

        let mock_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mock_port = mock_listener.local_addr().unwrap().port();
        mock_listener.set_nonblocking(true).unwrap();
        rt.spawn(async move {
            let listener = TcpListener::from_std(mock_listener).unwrap();
            loop {
                let Ok((mut s, _)) = listener.accept().await else {
                    break;
                };
                let ver = Arc::clone(&ver_srv);
                let dest_flag = Arc::clone(&dest_srv);
                let reval_flag = Arc::clone(&reval_srv);
                let gif = gif_srv.clone();
                let png = png_srv.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let Ok(Some(end)) = read_http_headers(&mut s, &mut buf).await else {
                        return;
                    };
                    let Some(req) = parse_http_head(&buf[..end]) else {
                        return;
                    };
                    if req.path == format!("/play/cache/{scope}/loading_screen.gif") {
                        if req.headers.get("sec-fetch-dest").map(String::as_str) == Some("image") {
                            dest_flag.store(true, Ordering::Relaxed);
                        }
                        let v = ver.load(Ordering::Relaxed);
                        let etag = format!("\"lobby-v{v}\"");
                        if req.headers.get("if-none-match").map(String::as_str)
                            == Some(etag.as_str())
                        {
                            reval_flag.store(true, Ordering::Relaxed);
                            let _ = write_http_response(
                                &mut s,
                                304,
                                "Not Modified",
                                "image/gif",
                                &[("ETag", etag.as_str())],
                                &[],
                                false,
                            )
                            .await;
                            return;
                        }
                        // Deliberately advertise `image/gif` even for v2 PNG bytes, matching
                        // DM `browse(png_file, "file=loading_screen.gif;display=0")`.
                        let payload = if v == 1 { &gif[..] } else { &png[..] };
                        let _ = write_http_response(
                            &mut s,
                            200,
                            "OK",
                            "image/gif",
                            &[("ETag", etag.as_str()), ("Cache-Control", "no-cache")],
                            payload,
                            false,
                        )
                        .await;
                    } else {
                        let _ = write_http_response(
                            &mut s,
                            404,
                            "Not Found",
                            "text/plain",
                            &[],
                            b"not found",
                            false,
                        )
                        .await;
                    }
                });
            }
        });

        let bridge = UiBridgeServer::start(
            rt.handle(),
            UiBridgeConfig {
                shell_bundle_dir: None,
                cache_dir: Some(root.join("cache")),
                storage_dir: Some(root.join("storage")),
                remote_server_url: Some(format!("http://127.0.0.1:{mock_port}/play/")),
            },
        )
        .unwrap();
        bridge.set_cache_scope(scope);

        // Simulate `browse(icon_datum, "file=loading_screen.gif;display=0")` arriving as
        // UTF-8 `"/icon"` or `""`: must NEVER poison `memory_assets["loading_screen.gif"]`!
        assert!(!bridge.register_browse_display_zero_text("loading_screen.gif", "/icon"));
        assert!(!bridge.register_browse_display_zero_text("loading_screen.gif", ""));
        // Genuine text files via `display=0;file=...` still cache cleanly.
        assert!(bridge.register_browse_display_zero_text("manifest.json", r#"{"ok":true}"#));

        let agent = ureq::AgentBuilder::new().build();
        let lobby_url = format!("{}/cache/{scope}/loading_screen.gif", bridge.base_url());

        // 1. First fetch proxies to `/play/cache/<scope>/loading_screen.gif` with inferred
        //    `Sec-Fetch-Dest: image` and returns the real GIF bytes (NOT `b"/icon"`!).
        let r1 = agent.get(&lobby_url).call().unwrap();
        assert_eq!(r1.status(), 200);
        assert_eq!(r1.header("Content-Type"), Some("image/gif"));
        let mut b1 = Vec::new();
        r1.into_reader().read_to_end(&mut b1).unwrap();
        assert_eq!(b1, gif_bytes);
        assert!(saw_inferred_dest.load(Ordering::Relaxed));

        // 2. Second fetch sends `If-None-Match: "lobby-v1"` and serves cached GIF on 304.
        let r2 = agent.get(&lobby_url).call().unwrap();
        assert_eq!(r2.status(), 200);
        assert_eq!(r2.header("X-DMRun-Cache"), Some("revalidated-hit"));
        let mut b2 = Vec::new();
        r2.into_reader().read_to_end(&mut b2).unwrap();
        assert_eq!(b2, gif_bytes);
        assert!(saw_revalidation.load(Ordering::Relaxed));

        // 3. Round starts -> server updates `loading_screen.gif` to a PNG with ETag `"lobby-v2"`.
        //    Bridge detects the new ETag, fetches fresh PNG bytes, and sniffs `image/png`!
        version.store(2, Ordering::Relaxed);
        let r3 = agent.get(&lobby_url).call().unwrap();
        assert_eq!(r3.status(), 200);
        assert_eq!(r3.header("Content-Type"), Some("image/png"));
        let mut b3 = Vec::new();
        r3.into_reader().read_to_end(&mut b3).unwrap();
        assert_eq!(b3, png_bytes);

        // 4. Unscoped `/cache/loading_screen.gif` automatically retries with known `cache_scope`.
        let unscoped = agent
            .get(&format!("{}/cache/loading_screen.gif", bridge.base_url()))
            .call()
            .unwrap();
        assert_eq!(unscoped.status(), 200);
        assert_eq!(unscoped.header("Content-Type"), Some("image/png"));
        let mut b4 = Vec::new();
        unscoped.into_reader().read_to_end(&mut b4).unwrap();
        assert_eq!(b4, png_bytes);

        // 5. Switching remote server clears per-session `memory_assets` (`manifest.json`).
        bridge.set_remote_server(None);
        let miss = agent
            .get(&format!("{}/cache/{scope}/manifest.json", bridge.base_url()))
            .call();
        assert!(matches!(miss, Err(ureq::Error::Status(404, _))));

        bridge.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn studio_proxy_forwards_spa_api_strips_frame_headers_injects_auth_and_streams_sse() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let root = temp_test_dir("studio-proxy");
        let expected_studio_token = "studio-secret-token-999";

        let mock_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let studio_port = mock_listener.local_addr().unwrap().port();
        mock_listener.set_nonblocking(true).unwrap();
        rt.spawn(async move {
            let listener = TcpListener::from_std(mock_listener).unwrap();
            loop {
                let Ok((mut s, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let Ok(Some(end)) = read_http_headers(&mut s, &mut buf).await else {
                        return;
                    };
                    let Some(mut req) = parse_http_head(&buf[..end]) else {
                        return;
                    };
                    let content_len = req
                        .headers
                        .get("content-length")
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or(0);
                    let mut body = buf.split_off(end);
                    while body.len() < content_len {
                        let mut tmp = [0u8; 4096];
                        match s.read(&mut tmp).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => body.extend_from_slice(&tmp[..n]),
                        }
                    }
                    body.truncate(content_len);
                    req.body = body;

                    let authed = req.headers.get("authorization").map(String::as_str)
                        == Some("Bearer studio-secret-token-999");

                    if req.path == "/" {
                        let _ = write_http_response(
                            &mut s,
                            200,
                            "OK",
                            "text/html; charset=utf-8",
                            &[
                                ("X-Frame-Options", "DENY"),
                                ("Content-Security-Policy", "frame-ancestors 'none'"),
                                ("Cache-Control", "no-cache"),
                            ],
                            b"<!doctype html><title>DMRun Studio</title>",
                            false,
                        )
                        .await;
                    } else if req.path == "/world.js" && req.method == "GET" && authed && req.query.is_empty() {
                        let _ = write_http_response(
                            &mut s, 200, "OK", "text/javascript", &[], b"window.worldLoaded = true;", false,
                        ).await;
                    } else if req.path == "/api/v1/atelier/dmm/export" && authed
                        && req.method == "POST" && !req.headers.contains_key(AUTH_HEADER_NAME)
                        && req.headers.get("accept").is_some_and(|value| value == "application/octet-stream")
                    {
                        let _ = write_http_response(
                            &mut s, 200, "OK", "application/octet-stream", &[], b"// QA map\r\n", false,
                        ).await;
                    } else if (req.path == "/api/v1/atelier/dmi/save"
                        || (req.path == "/api/v1/atelier/world" && req.query.is_empty()
                            && req.headers.get("content-type").is_some_and(|ct| ct == "application/json")))
                        && req.method == "POST"
                    {
                        if !authed {
                            let _ = write_http_response(
                                &mut s,
                                401,
                                "Unauthorized",
                                "application/json",
                                &[],
                                br#"{"ok":false,"error":"unauthorized"}"#,
                                false,
                            )
                            .await;
                            return;
                        }
                        let echoed = String::from_utf8_lossy(&req.body).to_string();
                        let resp_body = format!(r#"{{"ok":true,"saved":{echoed}}}"#);
                        let _ = write_http_response(
                            &mut s,
                            200,
                            "OK",
                            "application/json; charset=utf-8",
                            &[("X-Frame-Options", "SAMEORIGIN")],
                            resp_body.as_bytes(),
                            false,
                        )
                        .await;
                    } else if req.path == "/api/v1/instances/alpha/logs/stream" {
                        if !authed {
                            let _ = write_http_response(
                                &mut s,
                                401,
                                "Unauthorized",
                                "application/json",
                                &[],
                                br#"{"ok":false}"#,
                                false,
                            )
                            .await;
                            return;
                        }
                        let sse_head = concat!(
                            "HTTP/1.1 200 OK\r\n",
                            "Content-Type: text/event-stream; charset=utf-8\r\n",
                            "Cache-Control: no-cache\r\n",
                            "X-Frame-Options: DENY\r\n",
                            "Connection: close\r\n\r\n"
                        );
                        let _ = s.write_all(sse_head.as_bytes()).await;
                        let _ = s
                            .write_all(b"event: log\ndata: {\"line\":\"boot\"}\n\n")
                            .await;
                        let _ = s.flush().await;
                        tokio::time::sleep(Duration::from_millis(15)).await;
                        let _ = s
                            .write_all(b"event: telemetry\ndata: {\"players\":3}\n\n")
                            .await;
                        let _ = s.flush().await;
                    } else {
                        let _ = write_http_response(
                            &mut s,
                            404,
                            "Not Found",
                            "application/json",
                            &[],
                            br#"{"ok":false}"#,
                            false,
                        )
                        .await;
                    }
                });
            }
        });

        let bridge = UiBridgeServer::start(
            rt.handle(),
            UiBridgeConfig {
                shell_bundle_dir: None,
                cache_dir: Some(root.join("cache")),
                storage_dir: Some(root.join("storage")),
                remote_server_url: None,
            },
        )
        .unwrap();
        bridge.set_studio_upstream(
            Some(format!("http://127.0.0.1:{studio_port}")),
            Some(expected_studio_token.to_string()),
        );

        let agent = ureq::AgentBuilder::new().redirects(0).build();
        let cookie_hdr = format!("dmrun_tok={}", bridge.token());

        // 1. Unauthenticated requests to `/studio-proxy/*` & `/api/v1/*` are blocked (403).
        assert!(matches!(
            agent.get(&format!("{}/studio-proxy/", bridge.base_url())).call(),
            Err(ureq::Error::Status(403, _))
        ));
        assert!(matches!(
            agent
                .post(&format!("{}/api/v1/atelier/dmi/save", bridge.base_url()))
                .send_string("{}"),
            Err(ureq::Error::Status(403, _))
        ));

        // 2. Bare `/studio-proxy` redirects cleanly to `/studio-proxy/`.
        let redir = agent
            .get(&format!("{}/studio-proxy?persona=dmi", bridge.base_url()))
            .set("Cookie", &cookie_hdr)
            .call()
            .unwrap();
        assert_eq!(redir.status(), 307);
        assert_eq!(redir.header("Location"), Some("/studio-proxy/?persona=dmi"));

        // 3. `/studio-proxy/` strips `X-Frame-Options` & `Content-Security-Policy` AND still
        //    authenticates via `Cookie: dmrun_tok=...` even if an unrelated `?token=` is present.
        let spa = agent
            .get(&format!(
                "{}/studio-proxy/?persona=atelier-dmi&tool=dmi&token=unrelated",
                bridge.base_url()
            ))
            .set("Cookie", &cookie_hdr)
            .call()
            .unwrap();
        assert_eq!(spa.status(), 200);
        assert!(spa.header("X-Frame-Options").is_none());
        assert!(spa.header("Content-Security-Policy").is_none());
        let html = spa.into_string().unwrap();
        assert!(html.contains("DMRun Studio"));

        // 4. `POST /api/v1/atelier/dmi/save` injects `Authorization: Bearer <studio_token>` and
        //    forwards JSON request & response bodies cleanly.
        let save = agent
            .post(&format!("{}/api/v1/atelier/dmi/save", bridge.base_url()))
            .set("Cookie", &cookie_hdr)
            .set("Content-Type", "application/json")
            .send_string(r#"{"path":"icons/test.dmi"}"#)
            .unwrap();
        assert_eq!(save.status(), 200);
        assert!(save.header("X-Frame-Options").is_none());
        let saved_json: Value = save.into_json().unwrap();
        assert_eq!(saved_json["ok"], true);
        assert_eq!(saved_json["saved"]["path"], "icons/test.dmi");

        // The nested world editor uses the SPA prefix for the script, but
        // sends JSON playtest commands to the root API. Neither path carries
        // the bridge token upstream.
        let script = agent
            .get(&format!("{}/studio-proxy/world.js?dmrun_tok={}", bridge.base_url(), bridge.token()))
            .call()
            .unwrap();
        assert_eq!(script.header("Content-Type"), Some("text/javascript"));
        assert_eq!(script.into_string().unwrap(), "window.worldLoaded = true;");
        let world: Value = agent
            .post(&format!("{}/api/v1/atelier/world", bridge.base_url()))
            .set("X-DMRun-Token", bridge.token())
            .set("Content-Type", "application/json")
            .send_string(r#"{"op":"load","map":"Deck A\nDeck B"}"#)
            .unwrap()
            .into_json()
            .unwrap();
        assert_eq!(world["saved"]["map"], "Deck A\nDeck B");
        let dmm = agent
            .post(&format!("{}/api/v1/atelier/dmm/export", bridge.base_url()))
            .set("X-DMRun-Token", bridge.token())
            .set("Content-Type", "application/json")
            .set("Accept", "application/octet-stream")
            .send_string(r#"{"map":"fixture"}"#)
            .unwrap();
        assert_eq!(dmm.header("Content-Type"), Some("application/octet-stream"));
        assert_eq!(dmm.into_string().unwrap(), "// QA map\r\n");

        // 5. SSE log stream passes through live events with `text/event-stream`.
        let sse = agent
            .get(&format!(
                "{}/api/v1/instances/alpha/logs/stream?token=client-side-tok",
                bridge.base_url()
            ))
            .set("Cookie", &cookie_hdr)
            .set("Accept", "text/event-stream")
            .call()
            .unwrap();
        assert_eq!(sse.status(), 200);
        assert!(sse
            .header("Content-Type")
            .unwrap_or("")
            .starts_with("text/event-stream"));
        assert!(sse.header("X-Frame-Options").is_none());
        let sse_text = sse.into_string().unwrap();
        assert!(sse_text.contains("event: log"));
        assert!(sse_text.contains("event: telemetry"));

        // 6. `studio_embed_open` and `studio_embed_close` round-trip over WS.
        let proxy_url = bridge.studio_proxy_url("atelier-dmi");
        assert!(proxy_url.contains("/studio-proxy/?embed=1&persona=atelier-dmi&tool=dmi"));
        assert!(proxy_url.contains(&format!("dmrun_tok={}", bridge.token())));
        assert!(proxy_url.ends_with("#atelier"));
        bridge.send_studio_embed_open(
            &proxy_url,
            "atelier-dmi",
            "DMRun Atelier · DMI",
            "http://127.0.0.1:8400/?token=abc&tool=dmi#atelier",
        );
        bridge.send_studio_embed_close();

        let ws_url = bridge.ws_url();
        let frames = rt.block_on(async {
            let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
            ws.send(Message::Text(r#"{"t":"shell_ready"}"#.into()))
                .await
                .unwrap();
            let mut out = Vec::new();
            for _ in 0..2 {
                let frame = tokio::time::timeout(Duration::from_secs(2), ws.next())
                    .await
                    .unwrap()
                    .unwrap()
                    .unwrap();
                let Message::Text(txt) = frame else {
                    panic!("expected text frame");
                };
                out.push(serde_json::from_str::<Value>(&txt).unwrap());
            }
            out
        });
        assert_eq!(frames[0]["t"], "studio_embed_open");
        assert_eq!(frames[0]["url"], proxy_url);
        assert_eq!(frames[0]["persona"], "atelier-dmi");
        assert_eq!(frames[0]["title"], "DMRun Atelier · DMI");
        assert_eq!(
            frames[0]["rawUrl"],
            "http://127.0.0.1:8400/?token=abc&tool=dmi#atelier"
        );
        assert_eq!(frames[1]["t"], "studio_embed_close");

        bridge.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn studio_proxy_auth_survives_clobbered_cookies_and_strips_bridge_token_upstream() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let root = temp_test_dir("studio-proxy-cookie-isolation");
        let expected_studio_token = "upstream-studio-secret-777";
        let leaked_bridge_token = Arc::new(AtomicBool::new(false));
        let leaked_srv = Arc::clone(&leaked_bridge_token);

        let mock_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let studio_port = mock_listener.local_addr().unwrap().port();
        mock_listener.set_nonblocking(true).unwrap();
        rt.spawn(async move {
            let listener = TcpListener::from_std(mock_listener).unwrap();
            loop {
                let Ok((mut s, _)) = listener.accept().await else {
                    break;
                };
                let leaked_flag = Arc::clone(&leaked_srv);
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let Ok(Some(end)) = read_http_headers(&mut s, &mut buf).await else {
                        return;
                    };
                    let Some(req) = parse_http_head(&buf[..end]) else {
                        return;
                    };
                    if req.query.contains("dmrun_tok") {
                        leaked_flag.store(true, Ordering::Relaxed);
                    }
                    let authed = req.headers.get("authorization").map(String::as_str)
                        == Some("Bearer upstream-studio-secret-777");
                    if req.path == "/" {
                        let html = concat!(
                            "<!doctype html><html><head><title>DMRun Studio</title>",
                            "<link rel=\"icon\" href=\"./assets/dmrun-studio-mark.svg\">",
                            "<link rel=\"stylesheet\" href=\"./app.css\">",
                            "<script defer src=\"./app.js\"></script>",
                            "</head><body><div id=\"studio\"></div></body></html>"
                        );
                        let _ = write_http_response(
                            &mut s,
                            200,
                            "OK",
                            "text/html; charset=utf-8",
                            &[("ETag", "\"v1\"")],
                            html.as_bytes(),
                            false,
                        )
                        .await;
                    } else if req.path == "/app.js" {
                        let _ = write_http_response(
                            &mut s,
                            200,
                            "OK",
                            "application/javascript; charset=utf-8",
                            &[],
                            b"console.log('studio-ready');",
                            false,
                        )
                        .await;
                    } else if req.path == "/api/v1/instances" {
                        if !authed {
                            let _ = write_http_response(
                                &mut s,
                                401,
                                "Unauthorized",
                                "application/json",
                                &[],
                                br#"{"ok":false}"#,
                                false,
                            )
                            .await;
                            return;
                        }
                        let _ = write_http_response(
                            &mut s,
                            200,
                            "OK",
                            "application/json; charset=utf-8",
                            &[],
                            br#"{"ok":true,"instances":[]}"#,
                            false,
                        )
                        .await;
                    } else if req.path == "/api/v1/atelier/dmi/image" {
                        if !authed {
                            let _ = write_http_response(
                                &mut s,
                                401,
                                "Unauthorized",
                                "application/json",
                                &[],
                                br#"{"ok":false}"#,
                                false,
                            )
                            .await;
                            return;
                        }
                        let png = [0x89u8, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
                        let _ = write_http_response(&mut s, 200, "OK", "image/png", &[], &png, false)
                            .await;
                    } else {
                        let _ = write_http_response(
                            &mut s,
                            404,
                            "Not Found",
                            "text/plain",
                            &[],
                            b"not found",
                            false,
                        )
                        .await;
                    }
                });
            }
        });

        let bridge = UiBridgeServer::start(
            rt.handle(),
            UiBridgeConfig {
                shell_bundle_dir: None,
                cache_dir: Some(root.join("cache")),
                storage_dir: Some(root.join("storage")),
                remote_server_url: None,
            },
        )
        .unwrap();
        bridge.set_studio_upstream(
            Some(format!("http://127.0.0.1:{studio_port}")),
            Some(expected_studio_token.to_string()),
        );

        let agent = ureq::AgentBuilder::new().redirects(0).build();
        let proxy_url = bridge.studio_proxy_url("dmi");
        let proxy_no_hash = proxy_url.split('#').next().unwrap();

        // 1. Opening `studio_proxy_url` with NO cookies OR with a CLOBBERED `dmrun_tok`
        //    from another loopback window must still succeed (never 403!).
        let resp = agent
            .get(proxy_no_hash)
            .set("Cookie", "dmrun_tok=stale-token-from-other-window")
            .call()
            .unwrap();
        assert_eq!(resp.status(), 200);
        // Must refresh both port-scoped and compat cookies with SameSite=Lax.
        let cookies = resp.all("Set-Cookie");
        assert!(cookies.iter().any(|c| c.contains(&format!(
            "dmrun_tok_{}={}",
            bridge.port(),
            bridge.token()
        )) && c.contains("SameSite=Lax")));
        assert!(cookies
            .iter()
            .any(|c| c.contains(&format!("dmrun_tok={}", bridge.token()))));
        // Transformed HTML omits stale upstream ETag and propagates bridge token cleanly.
        assert!(resp.header("ETag").is_none());
        let html = resp.into_string().unwrap();
        assert!(html.contains(&format!(
            r#"<meta name="dmrun-bridge-token" content="{}">"#,
            bridge.token()
        )));
        assert!(html.contains(&format!(r#"src="./app.js?dmrun_tok={}""#, bridge.token())));
        assert!(html.contains(&format!(r#"href="./app.css?dmrun_tok={}""#, bridge.token())));

        // 2. Port-scoped cookie survives even when the shared `dmrun_tok` cookie was clobbered
        //    by another `dmrun-client` window on a different 127.0.0.1 port.
        let clobbered_cookie = format!(
            "dmrun_tok=other-port-token; dmrun_tok_{}={}",
            bridge.port(),
            bridge.token()
        );
        let api_via_port_cookie = agent
            .get(&format!("{}/api/v1/instances", bridge.base_url()))
            .set("Cookie", &clobbered_cookie)
            .call()
            .unwrap();
        assert_eq!(api_via_port_cookie.status(), 200);

        // 3. Duplicate `dmrun_tok` cookies where the first is stale and the second is valid succeed.
        let dup_cookie = format!("dmrun_tok=stale-first; dmrun_tok={}", bridge.token());
        let api_via_dup_cookie = agent
            .get(&format!("{}/api/v1/instances", bridge.base_url()))
            .set("Cookie", &dup_cookie)
            .call()
            .unwrap();
        assert_eq!(api_via_dup_cookie.status(), 200);

        // 4. Even with ZERO cookies, subresources (`/studio-proxy/app.js?dmrun_tok=...`),
        //    header-authed API (`X-DMRun-Token`), and query-authed `<img>` URLs all succeed!
        let js = agent
            .get(&format!(
                "{}/studio-proxy/app.js?dmrun_tok={}",
                bridge.base_url(),
                bridge.token()
            ))
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(js.contains("studio-ready"));

        let api_hdr = agent
            .get(&format!("{}/api/v1/instances", bridge.base_url()))
            .set("X-DMRun-Token", bridge.token())
            .call()
            .unwrap();
        assert_eq!(api_hdr.status(), 200);

        let img_query = agent
            .get(&format!(
                "{}/api/v1/atelier/dmi/image?path=icons/a.dmi&dmrun_tok={}",
                bridge.base_url(),
                bridge.token()
            ))
            .call()
            .unwrap();
        assert_eq!(img_query.status(), 200);

        // 5. Security invariants: bridge token NEVER leaked to upstream Studio, and
        //    requests with wrong/missing credentials still fail with 403!
        assert!(
            !leaked_bridge_token.load(Ordering::Relaxed),
            "dmrun_tok must be stripped before forwarding to upstream Studio"
        );
        assert!(matches!(
            agent
                .get(&format!("{}/studio-proxy/", bridge.base_url()))
                .set("Cookie", "dmrun_tok=wrong-token")
                .call(),
            Err(ureq::Error::Status(403, _))
        ));

        bridge.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn hero_station_routes_serve_webp_and_png_with_cache_control_and_head() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let root = temp_test_dir("hero-station");
        let bundle_dir = root.join("bundle");
        let bundle_assets = bundle_dir.join("assets");
        std::fs::create_dir_all(&bundle_assets).unwrap();

        // Minimal valid RIFF/WEBP and PNG signatures for deterministic MIME sniffing.
        let fake_webp = b"RIFF\x18\x00\x00\x00WEBPVP8 \x0c\x00\x00\x00hero-webp-ok";
        let fake_png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDRhero-png-ok";
        std::fs::write(bundle_dir.join("hero-station.webp"), fake_webp).unwrap();
        std::fs::write(bundle_assets.join("hero-station.png"), fake_png).unwrap();

        let bridge = UiBridgeServer::start(
            rt.handle(),
            UiBridgeConfig {
                shell_bundle_dir: Some(bundle_dir),
                cache_dir: Some(root.join("cache")),
                storage_dir: Some(root.join("storage")),
                remote_server_url: None,
            },
        )
        .unwrap();

        let agent = ureq::AgentBuilder::new().build();

        // 1. Read-only GET /hero-station.webp succeeds without cookies/token and returns image/webp.
        let resp_webp = agent
            .get(&format!("{}/hero-station.webp", bridge.base_url()))
            .call()
            .unwrap();
        assert_eq!(resp_webp.status(), 200);
        assert_eq!(resp_webp.header("Content-Type"), Some("image/webp"));
        assert_eq!(
            resp_webp.header("Cache-Control"),
            Some("public, max-age=86400")
        );
        let mut webp_body = Vec::new();
        resp_webp.into_reader().read_to_end(&mut webp_body).unwrap();
        assert_eq!(webp_body.as_slice(), fake_webp);

        // 2. Read-only HEAD /hero-station.webp returns empty body + exact Content-Length.
        let head_webp = agent
            .head(&format!("{}/hero-station.webp", bridge.base_url()))
            .call()
            .unwrap();
        assert_eq!(head_webp.status(), 200);
        assert_eq!(head_webp.header("Content-Type"), Some("image/webp"));
        assert_eq!(
            head_webp.header("Content-Length"),
            Some(fake_webp.len().to_string().as_str())
        );

        // 3. Read-only GET /assets/hero-station.png returns image/png + Cache-Control.
        let resp_png = agent
            .get(&format!("{}/assets/hero-station.png", bridge.base_url()))
            .call()
            .unwrap();
        assert_eq!(resp_png.status(), 200);
        assert_eq!(resp_png.header("Content-Type"), Some("image/png"));
        assert_eq!(
            resp_png.header("Cache-Control"),
            Some("public, max-age=86400")
        );
        let mut png_body = Vec::new();
        resp_png.into_reader().read_to_end(&mut png_body).unwrap();
        assert_eq!(png_body.as_slice(), fake_png);

        // 4. Read-only HEAD /assets/hero-station.png returns exact Content-Length.
        let head_png = agent
            .head(&format!("{}/assets/hero-station.png", bridge.base_url()))
            .call()
            .unwrap();
        assert_eq!(head_png.status(), 200);
        assert_eq!(head_png.header("Content-Type"), Some("image/png"));
        assert_eq!(
            head_png.header("Content-Length"),
            Some(fake_png.len().to_string().as_str())
        );

        // 5. Mutating unauthenticated POST to /assets/hero-station.png is still rejected (403).
        assert!(matches!(
            agent
                .post(&format!("{}/assets/hero-station.png", bridge.base_url()))
                .send_string("x"),
            Err(ureq::Error::Status(403, _))
        ));

        bridge.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn release_mode_prefers_embedded_shell_over_stale_disk_sidecars_and_stamps_launcher_mode() {
        // Release builds must NOT search sibling `exe_dir/assets/native-shell` on disk so
        // binary-only `dmrpatch-v1` delta updates atomically update the Launcher UI.
        assert!(resolve_shell_bundle_dirs(None, None, false).is_empty());
        assert_eq!(
            resolve_shell_bundle_dirs(Some(Path::new("/custom/ui")), None, false),
            vec![PathBuf::from("/custom/ui")]
        );
        assert_eq!(
            resolve_shell_bundle_dirs(None, Some("/env/ui"), false),
            vec![PathBuf::from("/env/ui")]
        );

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let root = temp_test_dir("launcher-mode-stamp");
        let shell_dir = root.join("shell");
        std::fs::create_dir_all(&shell_dir).unwrap();
        std::fs::write(
            shell_dir.join("index.html"),
            r#"<!doctype html><html data-theme="dark"><body data-native-mode="ingame"></body></html>"#,
        )
        .unwrap();

        let bridge = UiBridgeServer::start(
            rt.handle(),
            UiBridgeConfig {
                shell_bundle_dir: Some(shell_dir),
                cache_dir: Some(root.join("cache")),
                storage_dir: Some(root.join("storage")),
                ..Default::default()
            },
        )
        .unwrap();

        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(3))
            .build();
        let launcher_html = agent
            .get(&bridge.url_for_mode(NativeMode::Launcher))
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(
            launcher_html.contains(r#"data-native-mode="launcher""#),
            "expected launcher mode stamped in HTML, got: {launcher_html}"
        );

        let ingame_html = agent
            .get(&bridge.url_for_mode(NativeMode::InGame))
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(
            ingame_html.contains(r#"data-native-mode="ingame""#),
            "expected ingame mode preserved in HTML, got: {ingame_html}"
        );
        assert!(!ingame_html.contains("data-style"));

        bridge.set_theme_style(crate::config::ThemeStyle::Flat);
        let flat_html = agent
            .get(&bridge.url_for_mode(NativeMode::InGame))
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(
            flat_html.contains(r#"<html data-style="flat" data-theme="dark">"#),
            "expected flat style stamped in HTML, got: {flat_html}"
        );

        bridge.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn hashed_cache_disk_key_strips_ephemeral_session_scope_uuid() {
        assert_eq!(
            canonical_hashed_cache_disk_path(
                "/cache/7f21a9e3-44a1-4932-8a5c-112233445566/3661ee6e6d84aad0520845edf4737ab3-spawnpanel_atom_data.json"
            ),
            "/cache/_hashed/3661ee6e6d84aad0520845edf4737ab3-spawnpanel_atom_data.json"
        );
        assert_eq!(
            canonical_hashed_cache_disk_path(
                "/cache/99999999-aaaa-bbbb-cccc-dddddddddddd/3661ee6e6d84aad0520845edf4737ab3-spawnpanel_atom_data.json"
            ),
            "/cache/_hashed/3661ee6e6d84aad0520845edf4737ab3-spawnpanel_atom_data.json"
        );
        // Unhashed mutable cache paths keep their full path intact.
        assert_eq!(
            canonical_hashed_cache_disk_path("/cache/scope-1/loading_screen.gif"),
            "/cache/scope-1/loading_screen.gif"
        );
        assert_eq!(
            canonical_hashed_cache_disk_path("/rsc/icons/effects/blood.dmi"),
            "/rsc/icons/effects/blood.dmi"
        );
    }

    #[test]
    fn memory_assets_cache_enforces_byte_cap_and_preserves_recent_assets() {
        let make_asset = |len: usize, fill: u8| MemoryAsset {
            bytes: Arc::from(vec![fill; len]),
            content_type: "application/octet-stream".to_string(),
        };

        // 1. Unit test bounded eviction, alias cleanup, re-insertion promotion, and invalidation.
        let mut cache = MemoryAssetCache::new(1024);
        cache.insert("Dir/Old1.png".to_string(), make_asset(400, 1));
        cache.insert("Dir/Old2.png".to_string(), make_asset(400, 2));
        assert_eq!(cache.total_bytes(), 800);
        assert_eq!(cache.len(), 2);
        assert!(cache.get("Dir/Old1.png").is_some());
        assert!(cache.get("dir/old1.png").is_some());
        assert!(cache.get("old1.png").is_some());

        // Inserting 400 B exceeds 1024 B -> Old1 is evicted cleanly (including its aliases).
        cache.insert("Dir/New1.png".to_string(), make_asset(400, 3));
        assert_eq!(cache.total_bytes(), 800);
        assert!(cache.get("Dir/Old1.png").is_none());
        assert!(cache.get("dir/old1.png").is_none());
        assert!(cache.get("old1.png").is_none());
        assert!(cache.get("Dir/Old2.png").is_some());
        assert!(cache.get("Dir/New1.png").is_some());

        // Re-inserting Old2 updates its payload and promotes it ahead of New1.
        cache.insert("Dir/Old2.png".to_string(), make_asset(300, 4));
        assert_eq!(cache.total_bytes(), 700);
        // Inserting 450 B now evicts New1 (oldest) while keeping promoted Old2 + New2.
        cache.insert("Dir/New2.png".to_string(), make_asset(450, 5));
        assert_eq!(cache.total_bytes(), 750);
        assert!(cache.get("Dir/New1.png").is_none());
        assert_eq!(cache.get("Dir/Old2.png").unwrap().bytes[0], 4);
        assert_eq!(cache.get("Dir/New2.png").unwrap().bytes[0], 5);

        // Single asset larger than max_bytes is skipped without exceeding the budget.
        cache.insert("Dir/TooBig.bin".to_string(), make_asset(2048, 9));
        assert_eq!(cache.total_bytes(), 750);
        assert!(cache.get("Dir/TooBig.bin").is_none());

        // Invalidation reclaims exact bytes.
        cache.invalidate_matching(&["old2.png".to_string()]);
        assert_eq!(cache.total_bytes(), 450);
        assert!(cache.get("Dir/Old2.png").is_none());
        assert!(cache.get("Dir/New2.png").is_some());

        // 2. Verify live UiBridgeServer enforces the 32 MiB MAX_MEMORY_ASSETS_BYTES budget.
        assert_eq!(MAX_MEMORY_ASSETS_BYTES, 32 * 1024 * 1024);
        let rt = tokio::runtime::Runtime::new().unwrap();
        let root = temp_test_dir("memory-assets-cap");
        let bridge = UiBridgeServer::start(
            rt.handle(),
            UiBridgeConfig {
                shell_bundle_dir: None,
                cache_dir: Some(root.join("cache")),
                storage_dir: Some(root.join("storage")),
                remote_server_url: None,
            },
        )
        .unwrap();

        let chunk_14m = 14 * 1024 * 1024;
        bridge.register_browse_rsc_bytes("asset_a.bin", vec![0xAA; chunk_14m], None);
        bridge.register_browse_rsc_bytes("asset_b.bin", vec![0xBB; chunk_14m], None);
        assert_eq!(bridge.shared.memory_assets.read().total_bytes(), 2 * chunk_14m);

        // Third 14 MiB upload pushes past 32 MiB -> evicts asset_a.bin, keeping asset_b + asset_c!
        bridge.register_browse_rsc_bytes("asset_c.bin", vec![0xCC; chunk_14m], None);
        assert!(
            bridge.shared.memory_assets.read().total_bytes() <= MAX_MEMORY_ASSETS_BYTES,
            "memory_assets must never exceed 32 MiB cap"
        );
        assert!(bridge.shared.lookup_memory_asset("asset_a.bin").is_none());
        assert!(bridge.shared.lookup_memory_asset("asset_b.bin").is_some());
        assert!(bridge.shared.lookup_memory_asset("asset_c.bin").is_some());

        bridge.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn send_session_reset_purges_buffered_game_packets_and_preserves_host_state() {
        let mut out = OutboundState::new();
        out.send_or_buffer(r#"{"t":"window_state","maximized":false}"#.to_string());
        out.send_or_buffer(r#"{"t":"browse","options":"window=statbrowser","html":"<div/>"}"#.to_string());
        out.send_or_buffer(r#"{"t":"native_settings_state","themeMode":"dark"}"#.to_string());
        out.send_or_buffer(r#"{"t":"winset","control":"statbrowser","params":"is-visible=true"}"#.to_string());
        out.send_or_buffer(r#"{"t":"native_init","serverName":"Old"}"#.to_string());
        out.clear_session_buffered();
        out.send_or_buffer(r#"{"t":"native_session_reset"}"#.to_string());

        let tags: Vec<String> = out
            .buffered
            .iter()
            .filter_map(|raw| {
                serde_json::from_str::<serde_json::Value>(raw)
                    .ok()
                    .and_then(|v| v.get("t").and_then(|t| t.as_str()).map(str::to_string))
            })
            .collect();
        assert_eq!(
            tags,
            vec![
                "window_state".to_string(),
                "native_settings_state".to_string(),
                "native_session_reset".to_string(),
            ]
        );
    }

    #[test]
    fn outbound_ws_channel_sheds_telemetry_under_backpressure_and_bounds_queue() {
        let mut out = OutboundState::new();
        let (tx, mut rx) = mpsc::channel::<String>(MAX_WS_OUTBOUND_QUEUE);
        out.attach_ws(tx);
        let _ = out.mark_ready_and_flush();

        // Fill half the queue with real chat messages so remaining capacity hits the telemetry reserve.
        for i in 0..WS_OUTBOUND_TELEMETRY_RESERVE {
            out.send_or_buffer(format!(r#"{{"t":"chat","text":"line {i}"}}"#));
        }
        // Coalescable telemetry frames are shed immediately while real UI messages still pass.
        out.send_or_buffer(r#"{"t":"native_telemetry","fps":60}"#.to_string());
        out.send_or_buffer(r#"{"t":"native_status","ping":10}"#.to_string());
        out.send_or_buffer(r#"{"t":"acoustic_pulse","sector":1}"#.to_string());
        assert_eq!(out.dropped_backpressure, 3);

        // Non-telemetry chat messages continue filling the reserved upper half up to MAX_WS_OUTBOUND_QUEUE.
        for i in 0..WS_OUTBOUND_TELEMETRY_RESERVE {
            out.send_or_buffer(format!(r#"{{"t":"chat","text":"reserved {i}"}}"#));
        }
        assert_eq!(out.dropped_backpressure, 3);

        // Beyond MAX_WS_OUTBOUND_QUEUE, additional frames drop cleanly instead of OOMing.
        out.send_or_buffer(r#"{"t":"chat","text":"overflow"}"#.to_string());
        assert_eq!(out.dropped_backpressure, 4);

        let mut drained = 0usize;
        while rx.try_recv().is_ok() {
            drained += 1;
        }
        assert_eq!(drained, MAX_WS_OUTBOUND_QUEUE);
    }

    #[test]
    fn studio_proxy_marks_remote_upstreams_via_meta_tag() {
        assert!(!is_remote_studio_upstream(""));
        assert!(!is_remote_studio_upstream("http://127.0.0.1:8394"));
        assert!(!is_remote_studio_upstream("http://localhost:8394/studio"));
        assert!(!is_remote_studio_upstream("http://[::1]:8394"));
        assert!(is_remote_studio_upstream("https://studio.spacestation14cn.com"));
        assert!(is_remote_studio_upstream("http://10.0.0.5:8394"));

        let sample = br#"<!doctype html><html><head><link rel="stylesheet" href="./app.css"></head><body><script src="./app.js"></script></body></html>"#;

        let local_html = String::from_utf8(inject_studio_bridge_auth_html(sample, "tok123", false)).unwrap();
        assert!(local_html.contains(r#"<meta name="dmrun-bridge-token" content="tok123">"#));
        assert!(!local_html.contains("dmrun-studio-remote"));
        assert!(local_html.contains(r#"href="./app.css?dmrun_tok=tok123""#));
        assert!(local_html.contains(r#"src="./app.js?dmrun_tok=tok123""#));

        let remote_html = String::from_utf8(inject_studio_bridge_auth_html(sample, "tok123", true)).unwrap();
        assert!(remote_html.contains(r#"<meta name="dmrun-bridge-token" content="tok123">"#));
        assert!(remote_html.contains(r#"<meta name="dmrun-studio-remote" content="1">"#));
        let head_end = remote_html.find("</head>").unwrap();
        assert!(remote_html[..head_end].contains(r#"<meta name="dmrun-studio-remote" content="1">"#));
        assert!(remote_html.contains(r#"src="./app.js?dmrun_tok=tok123""#));
    }

    #[test]
    fn ui_bridge_invokes_wake_callback_on_shell_ready_and_map_key() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let tmp = std::env::temp_dir().join(format!(
            "dmrun_wake_test_{}",
            ATOMIC_TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let mut handle = UiBridgeServer::start(
            rt.handle(),
            UiBridgeConfig {
                cache_dir: Some(tmp.join("cache")),
                storage_dir: Some(tmp.join("storage")),
                ..Default::default()
            },
        )
        .unwrap();
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let wakes_cb = Arc::clone(&wakes);
        handle.set_wake_callback(Some(Arc::new(move || {
            wakes_cb.fetch_add(1, Ordering::AcqRel);
        })));

        let ws_url = handle.ws_url();
        rt.block_on(async move {
            let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
            ws.send(Message::Text(r#"{"t":"shell_ready"}"#.into()))
                .await
                .unwrap();
            ws.send(Message::Text(
                r#"{"t":"map_key","kind":"down","code":"KeyW","key":"w","shift":false,"ctrl":false,"alt":false,"repeat":false}"#
                    .into(),
            ))
            .await
            .unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            while wakes.load(Ordering::Acquire) < 2 && std::time::Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert!(
                wakes.load(Ordering::Acquire) >= 2,
                "expected wake callback for shell_ready and map_key, got {}",
                wakes.load(Ordering::Acquire)
            );
            let _ = ws.close(None).await;
        });

        let events = handle.poll_events();
        assert!(events.iter().any(|e| matches!(e, UiBridgeEvent::ShellReady)));
        assert!(events.iter().any(|e| matches!(e, UiBridgeEvent::MapKey { code, .. } if code == "KeyW")));
        handle.shutdown();
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn proxy_returns_http_200_immediately_while_disk_cache_writes_async_with_bounded_concurrency() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .unwrap();
        let root = temp_test_dir("async-disk-cache");
        let upstream_hits = Arc::new(AtomicU64::new(0));
        let hits_srv = Arc::clone(&upstream_hits);

        let mock_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mock_port = mock_listener.local_addr().unwrap().port();
        mock_listener.set_nonblocking(true).unwrap();
        rt.spawn(async move {
            let listener = TcpListener::from_std(mock_listener).unwrap();
            loop {
                let Ok((mut s, _)) = listener.accept().await else {
                    break;
                };
                let hits_inner = Arc::clone(&hits_srv);
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let Ok(Some(end)) = read_http_headers(&mut s, &mut buf).await else {
                        return;
                    };
                    let Some(req) = parse_http_head(&buf[..end]) else {
                        return;
                    };
                    hits_inner.fetch_add(1, Ordering::Relaxed);
                    let payload = format!("asset-body:{}", req.path);
                    let _ = write_http_response(
                        &mut s,
                        200,
                        "OK",
                        "application/octet-stream",
                        &[],
                        payload.as_bytes(),
                        false,
                    )
                    .await;
                });
            }
        });

        let bridge = UiBridgeServer::start(
            rt.handle(),
            UiBridgeConfig {
                shell_bundle_dir: None,
                cache_dir: Some(root.join("cache")),
                storage_dir: Some(root.join("storage")),
                remote_server_url: Some(format!("http://127.0.0.1:{mock_port}")),
            },
        )
        .unwrap();

        // Simulate a slow Windows Defender + NTFS disk write (220 ms per write).
        bridge
            .shared
            .test_disk_write_delay_ms
            .store(220, Ordering::Relaxed);

        let agent = ureq::AgentBuilder::new().build();
        let url = format!("{}/rsc/tgui/bundle_a.js", bridge.base_url());

        // 1. First fetch MUST return HTTP 200 immediately (far faster than the 220 ms disk write!).
        let t0 = std::time::Instant::now();
        let r1 = agent.get(&url).call().unwrap();
        let elapsed = t0.elapsed();
        assert_eq!(r1.status(), 200);
        assert_eq!(r1.into_string().unwrap(), "asset-body:/rsc/tgui/bundle_a.js");
        assert!(
            elapsed < Duration::from_millis(150),
            "HTTP 200 must not block on 220ms async disk write (took {:?})",
            elapsed
        );
        assert_eq!(upstream_hits.load(Ordering::Relaxed), 1);

        // 2. Immediate second request while disk write is still in progress hits pending RAM
        //    cache in O(1) with ZERO extra upstream hits!
        let r2 = agent.get(&url).call().unwrap();
        assert_eq!(r2.status(), 200);
        assert_eq!(r2.header("X-DMRun-Cache"), Some("disk-hit"));
        assert_eq!(r2.into_string().unwrap(), "asset-body:/rsc/tgui/bundle_a.js");
        assert_eq!(upstream_hits.load(Ordering::Relaxed), 1);

        // 3. Burst of 14 distinct assets completes HTTP responses quickly while background disk
        //    writes stay capped <= MAX_CONCURRENT_DISK_CACHE_WRITES (8).
        let burst_start = std::time::Instant::now();
        for i in 0..14 {
            let u = format!("{}/rsc/tgui/burst_{i}.js", bridge.base_url());
            let r = agent.get(&u).call().unwrap();
            assert_eq!(r.status(), 200);
        }
        assert!(
            burst_start.elapsed() < Duration::from_millis(500),
            "14 HTTP responses must not wait serially on 220ms disk writes (took {:?})",
            burst_start.elapsed()
        );

        // Wait for async disk writes to settle and verify file persisted to disk + concurrency cap.
        let disk_key = format!("http://127.0.0.1:{mock_port}|/rsc/tgui/bundle_a.js");
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        while std::time::Instant::now() < deadline {
            if bridge.shared.read_disk_cache_with_etag(&disk_key).is_some()
                && bridge.shared.pending_disk_writes.read().entries.is_empty()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let persisted = bridge
            .shared
            .read_disk_cache_with_etag(&disk_key)
            .expect("background writer must persist asset to disk");
        assert_eq!(persisted.2, b"asset-body:/rsc/tgui/bundle_a.js");
        assert!(
            bridge.shared.test_max_concurrent_disk_writes.load(Ordering::SeqCst)
                <= MAX_CONCURRENT_DISK_CACHE_WRITES as u64,
            "background disk writes exceeded semaphore limit: {}",
            bridge.shared.test_max_concurrent_disk_writes.load(Ordering::SeqCst)
        );

        bridge.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn prompt_upload_proxy_enforces_auth_forwards_raw_body_and_strips_bridge_token() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let root = temp_test_dir("prompt-upload-proxy");
        let received = Arc::new(Mutex::new(Vec::<(String, Vec<u8>)>::new()));
        let received_srv = Arc::clone(&received);

        let mock_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mock_port = mock_listener.local_addr().unwrap().port();
        mock_listener.set_nonblocking(true).unwrap();
        rt.spawn(async move {
            let listener = TcpListener::from_std(mock_listener).unwrap();
            loop {
                let Ok((mut s, _)) = listener.accept().await else {
                    break;
                };
                let rec = Arc::clone(&received_srv);
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let Ok(Some(end)) = read_http_headers(&mut s, &mut buf).await else {
                        return;
                    };
                    let Some(req) = parse_http_head(&buf[..end]) else {
                        return;
                    };
                    let content_len = req
                        .headers
                        .get("content-length")
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or(0);
                    let mut body = buf.split_off(end);
                    while body.len() < content_len {
                        let mut tmp = [0u8; 4096];
                        let Ok(n) = s.read(&mut tmp).await else { return };
                        if n == 0 { break; }
                        body.extend_from_slice(&tmp[..n]);
                    }
                    body.truncate(content_len);
                    rec.lock().push((req.raw_target.clone(), body.clone()));

                    if req.query.contains("oversize=1") {
                        let _ = write_http_response(
                            &mut s,
                            413,
                            "Payload Too Large",
                            "application/json",
                            &[],
                            br#"{"ok":false,"error":"file exceeds maximum allowed size"}"#,
                            false,
                        )
                        .await;
                    } else {
                        let resp = format!(r#"{{"ok":true,"name":"clip.ogg","size":{}}}"#, body.len());
                        let _ = write_http_response(
                            &mut s,
                            200,
                            "OK",
                            "application/json",
                            &[],
                            resp.as_bytes(),
                            false,
                        )
                        .await;
                    }
                });
            }
        });

        let bridge = UiBridgeServer::start(
            rt.handle(),
            UiBridgeConfig {
                shell_bundle_dir: None,
                cache_dir: Some(root.join("cache")),
                storage_dir: Some(root.join("storage")),
                remote_server_url: Some(format!("http://127.0.0.1:{mock_port}")),
            },
        )
        .unwrap();

        let agent = ureq::AgentBuilder::new().build();

        // 1. Unauthenticated POST must be rejected with 403 and never reach upstream.
        let unauth = agent
            .post(&format!(
                "{}/api/prompt-upload?id=42&token=tok123&name=clip.ogg",
                bridge.base_url()
            ))
            .send_bytes(b"OggS-audio");
        assert!(matches!(unauth, Err(ureq::Error::Status(403, _))));
        assert!(received.lock().is_empty());

        // 2. Non-POST method with auth returns 405.
        let bad_method = agent
            .get(&format!(
                "{}/api/prompt-upload?id=42&token=tok123&name=clip.ogg",
                bridge.base_url()
            ))
            .set("X-DMRun-Token", bridge.token())
            .call();
        assert!(matches!(bad_method, Err(ureq::Error::Status(405, _))));

        // 3. Authenticated POST forwards exact raw bytes + query with `dmrun_tok` stripped.
        let payload = b"OggS-test-binary-\x00\xff-clip";
        let ok = agent
            .post(&format!(
                "{}/api/prompt-upload?id=42&token=tok123&name=clip.ogg&dmrun_tok={}",
                bridge.base_url(),
                bridge.token()
            ))
            .send_bytes(payload)
            .unwrap();
        assert_eq!(ok.status(), 200);
        let ok_json: Value = ok.into_json().unwrap();
        assert_eq!(ok_json, serde_json::json!({"ok": true, "name": "clip.ogg", "size": payload.len()}));
        {
            let guard = received.lock();
            assert_eq!(guard.len(), 1);
            assert_eq!(guard[0].0, "/api/prompt-upload?id=42&token=tok123&name=clip.ogg");
            assert!(!guard[0].0.contains(bridge.token()));
            assert_eq!(guard[0].1, payload);
        }

        // 4. Upstream non-200 status (e.g. 413) + JSON body are passed through verbatim.
        let err = agent
            .post(&format!(
                "{}/api/prompt-upload?id=42&token=tok123&name=big.ogg&oversize=1",
                bridge.base_url()
            ))
            .set("X-DMRun-Token", bridge.token())
            .send_bytes(b"big");
        match err {
            Err(ureq::Error::Status(413, resp)) => {
                let err_json: Value = resp.into_json().unwrap();
                assert_eq!(
                    err_json,
                    serde_json::json!({"ok": false, "error": "file exceeds maximum allowed size"})
                );
            }
            other => panic!("expected 413 passthrough, got: {other:?}"),
        }

        // 5. PromptMsg JSON decoder preserves upload_token and max_bytes.
        let parsed = crate::protocol::ServerPacket::from_value(serde_json::json!({
            "t": "prompt",
            "id": 99,
            "kind": "sound",
            "message": "Pick sound",
            "title": "Sound",
            "choices": [],
            "labels": [],
            "cancelable": true,
            "default": null,
            "upload_token": "deadbeef",
            "max_bytes": 16777216,
        }));
        match parsed {
            crate::protocol::ServerPacket::Prompt(p) => {
                assert_eq!(p.id, 99);
                assert_eq!(p.kind, "sound");
                assert_eq!(p.upload_token.as_deref(), Some("deadbeef"));
                assert_eq!(p.max_bytes, Some(16_777_216));
            }
            other => panic!("expected Prompt packet, got {other:?}"),
        }

        bridge.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn inspector_wire_roundtrip() {
    let command = serde_json::json!({"t":"inspect","id":42});
    assert!(matches!(
        parse_shell_event("inspect", &command),
        Some(UiBridgeEvent::Inspect { id: 42 })
    ));
    assert_eq!(
        serde_json::to_value(crate::protocol::ClientPacket::Inspect { id: 42 }).unwrap(),
        command
    );
    assert!(crate::protocol::is_ui_bridge_packet_tag("inspect_reply"));
}
