//! Transport: plain HTTP for the client bundle and resources, WebSocket (JSON
//! messages) for the game session. Our own protocol, not BYOND's.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError, TrySendError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use tungstenite::{Error as WsError, Message};

use crate::byond_native::browser_resource::{Catalog, Event as ResourceEvent};

pub(crate) mod admission;
mod admin;
pub(crate) mod diagnostics;
#[cfg(test)]
pub(crate) fn admin_serve_for_test(
    req: tiny_http::Request,
    admin: Option<Arc<crate::hot_reload::Admin>>,
) {
    admin::serve(req, admin, None, LiveServerBranding::default());
}
mod deflate;
mod http_asset;
mod media_opt;
pub(crate) mod ss14;
mod tile_atlas;
pub(crate) use http_asset::AssetCdn;
mod outbound;
mod view_rescue;
#[cfg(feature = "view-quic")]
pub(crate) mod view_rescue_quic;
#[cfg(feature = "view-quic")]
mod view_rescue_datagram;
use outbound::{BrowserOut, FlushedView, Kind, Next};
pub(crate) use outbound::ViewStart;
pub use outbound::WsTelemetry;

/// Release bundles put the browser next to dmrun; Cargo builds use the source tree.
/// Also checks `DMRUN_CLIENT_DIR` and `<cwd>/client` so symlinked atomic releases
/// (e.g. `/opt/dmrun/dmrun -> /opt/dmrun/releases/<id>/dmrun` with `WorkingDirectory=/opt/dmrun`)
/// always resolve `/opt/dmrun/client/index.html` cleanly.
///
/// When `DMRUN_CLIENT_DIR` is explicitly configured, always honor that path even if
/// `index.html` is temporarily absent at boot (rather than falling back to the build
/// machine's `CARGO_MANIFEST_DIR` for the lifetime of the process).
pub(crate) fn client_dir() -> PathBuf {
    if let Ok(override_dir) = std::env::var("DMRUN_CLIENT_DIR") {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if !p.join("index.html").is_file() {
                eprintln!(
                    "[http] warning: DMRUN_CLIENT_DIR={} does not contain index.html (keeping configured path)",
                    p.display()
                );
            }
            return p;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let client = exe.with_file_name("client");
        if client.join("index.html").is_file() {
            return client;
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let client = cwd.join("client");
        if client.join("index.html").is_file() {
            return client;
        }
    }
    // Prefer an existing runtime `<exe>/client` or `<cwd>/client` directory over the
    // compile-time build tree if `index.html` is restored later without restarting.
    if let Ok(exe) = std::env::current_exe() {
        let client = exe.with_file_name("client");
        if client.is_dir() {
            eprintln!(
                "[http] warning: {} exists but is missing index.html (keeping runtime client dir)",
                client.display()
            );
            return client;
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let client = cwd.join("client");
        if client.is_dir() {
            eprintln!(
                "[http] warning: {} exists but is missing index.html (keeping runtime client dir)",
                client.display()
            );
            return client;
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../client")
}

/// Pre-parsed, immutable SS14 appearance payload shared zero-copy across all SS14
/// clients and identical rows sharing a `CachedAppearance`.
#[derive(Debug)]
pub struct Ss14AppData {
    /// Monotonic `CachedAppearance` identity; equal `uid` implies byte-identical appearance JSON.
    pub uid: u64,
    /// Shared raw appearance JSON slice (no retained `serde_json::Value` DOM tree).
    pub raw_json: Arc<str>,
    /// Precomputed FNV-1a hash of `raw_json` bytes for zero-parse raw-cache lookups across UIDs.
    pub raw_hash: u64,
    pub step_xy: (f32, f32),
    pub has_img_flag: bool,
    pub img_json_loc: Option<u32>,
}

/// Pre-extracted immutable SS14 world atom / `client.image` row shared zero-copy across peers.
#[derive(Debug)]
pub struct Ss14AtomRowData {
    pub id: u32,
    pub x: i32,
    pub y: i32,
    pub rank: u8,
    pub name: Box<str>,
    pub app: Arc<Ss14AppData>,
    pub glide: f32,
    pub is_image: bool,
    pub image_loc_id: Option<u32>,
    pub image_anchor_x: f32,
    pub image_anchor_y: f32,
    pub image_mouse: Option<u8>,
    pub image_loc_plane: Option<i32>,
}

/// Pre-extracted immutable SS14 screen / HUD row shared zero-copy across peers.
#[derive(Debug)]
pub struct Ss14ScreenRowData {
    pub id: u32,
    pub screen_loc: Box<str>,
    pub name: Box<str>,
    pub app: Arc<Ss14AppData>,
}

/// Position/sub-tile-step-only update for an SS14 movable whose OpenDream `DreamAppearance`
/// (`dir`, `glide`, `pixel_offset`, overlays, etc.) is completely unchanged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ss14PoseUpdate {
    pub id: u32,
    pub x: i32,
    pub y: i32,
    pub step_x: f32,
    pub step_y: f32,
}

/// Zero-JSON structured view packet sent directly from `view.rs` Phase 2 workers to `dmrun-ss14`.
#[derive(Debug)]
pub struct Ss14ViewPacket {
    pub is_delta: bool,
    pub cx: i32,
    pub cy: i32,
    pub cz: i32,
    pub rx: i32,
    pub ry: i32,
    pub tick_lag: f32,
    pub world_time: Option<f32>,
    pub eye_id: u32,
    pub eye_step: [f32; 2],
    pub eye_pixel: [f32; 2],
    pub sight_flags: i32,
    pub edge_forget: Vec<(i32, i32)>,
    pub removed_atoms: Vec<u32>,
    pub removed_screen: Vec<u32>,
    pub pose_deltas: Vec<Ss14PoseUpdate>,
    pub atoms: Vec<Arc<Ss14AtomRowData>>,
    pub screen: Vec<Arc<Ss14ScreenRowData>>,
}

/// One queued outbound message: UTF-8 JSON for browsers, or a native BYOND
/// message body `(kind, body)` for a DreamSeeker session. The native transport
/// owns framing and RUNSUB encryption; the VM only produces body bytes.
#[derive(Debug)]
pub enum WsPayload {
    Json(String),
    /// Shared pre-serialized JSON broadcast (e.g. chat/output) avoiding per-peer `String` clones.
    SharedJson(Arc<str>),
    Native(u16, Vec<u8>),
    /// Shared pre-encoded native BYOND frame body (e.g. broadcast chat/output/browse/link)
    /// so many DreamSeeker connections reuse one encoded body without per-client JSON parsing.
    NativeShared(u16, Arc<[u8]>),
    /// Takes one slot of the bounded socket queue however many frames it holds
    NativeBatch(Vec<(u16, Vec<u8>)>),
    BrowserResource(crate::byond_native::browser_resource::Event),
    /// Outbound `browse_rsc` asset for an SS14/OpenDream client session.
    Ss14BrowseResource {
        filename: String,
        data: Arc<[u8]>,
    },
    /// Structured zero-JSON view frame for an SS14/OpenDream client session.
    Ss14View(Box<Ss14ViewPacket>),
}

impl WsPayload {
    /// Approximate queued memory footprint used to bound stalled native sockets.
    pub(crate) fn queued_bytes(&self) -> usize {
        match self {
            Self::Json(text) => text.len(),
            Self::SharedJson(text) => text.len(),
            Self::Native(_, body) => body.len().saturating_add(16),
            Self::NativeShared(_, body) => body.len().saturating_add(16),
            Self::NativeBatch(frames) => frames.iter().fold(
                frames
                    .len()
                    .saturating_mul(std::mem::size_of::<(u16, Vec<u8>)>()),
                |acc, (_, body)| acc.saturating_add(body.len()),
            ),
            Self::BrowserResource(event) => match event {
                ResourceEvent::Announced(frames) => frames.iter().fold(
                    frames
                        .len()
                        .saturating_mul(std::mem::size_of::<(u16, Vec<u8>)>()),
                    |acc, (_, body)| acc.saturating_add(body.len()),
                ),
                ResourceEvent::Request(bytes) | ResourceEvent::Ack(bytes) => bytes.len(),
                ResourceEvent::InterfaceReady => 0,
            },
            Self::Ss14BrowseResource { filename, data } => {
                filename.len().saturating_add(data.len())
            }
            Self::Ss14View(pkt) => std::mem::size_of::<Ss14ViewPacket>()
                .saturating_add(pkt.atoms.len().saturating_mul(std::mem::size_of::<Arc<Ss14AtomRowData>>()))
                .saturating_add(pkt.screen.len().saturating_mul(std::mem::size_of::<Arc<Ss14ScreenRowData>>()))
                .saturating_add(pkt.pose_deltas.len().saturating_mul(std::mem::size_of::<Ss14PoseUpdate>()))
                .saturating_add(pkt.removed_atoms.len().saturating_mul(std::mem::size_of::<u32>()))
                .saturating_add(pkt.removed_screen.len().saturating_mul(std::mem::size_of::<u32>())),
        }
    }
}

/// Entering a mob alone can queue hundreds of small messages, so only their size counts.
pub(crate) const MAX_NATIVE_QUEUED_BYTES: usize = 16 * 1024 * 1024;
const NATIVE_ITEM_BYTES: usize = 64;

struct NativeSocketState {
    queued_bytes: AtomicUsize,
    queued_views: AtomicUsize,
    closed: AtomicBool,
    max_bytes: usize,
}

pub(crate) struct QueuedBytesGuard {
    bytes: usize,
    views: usize,
    state: Arc<NativeSocketState>,
}

impl Drop for QueuedBytesGuard {
    fn drop(&mut self) {
        let prev = self.state.queued_bytes.fetch_sub(self.bytes, Ordering::AcqRel);
        debug_assert!(prev >= self.bytes, "native queued_bytes underflow");
        self.state.queued_views.fetch_sub(self.views, Ordering::AcqRel);
    }
}

pub(crate) struct NativeQueueItem {
    pub(crate) payload: WsPayload,
    _guard: QueuedBytesGuard,
}

impl NativeQueueItem {
    pub(crate) fn into_parts(self) -> (WsPayload, QueuedBytesGuard) {
        (self.payload, self._guard)
    }
}

#[derive(Clone)]
pub(crate) struct NativeSocketSender {
    tx: Sender<NativeQueueItem>,
    socket: Arc<TcpStream>,
    state: Arc<NativeSocketState>,
}

impl NativeSocketSender {
    fn close(&self) {
        self.state.closed.store(true, Ordering::Release);
        // Dropping an ordered frame would corrupt the native baseline.
        let _ = self.socket.shutdown(Shutdown::Both);
    }

    fn try_reserve(&self, bytes: usize) -> bool {
        let mut current = self.state.queued_bytes.load(Ordering::Acquire);
        loop {
            let Some(next) = current.checked_add(bytes) else {
                return false;
            };
            if next > self.state.max_bytes {
                return false;
            }
            match self.state.queued_bytes.compare_exchange_weak(
                current,
                next,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return true,
                Err(observed) => current = observed,
            }
        }
    }

    fn send(&self, p: WsPayload) -> Result<(), std::sync::mpsc::SendError<WsPayload>> {
        if self.state.closed.load(Ordering::Acquire) {
            return Err(std::sync::mpsc::SendError(p));
        }
        let bytes = p.queued_bytes().saturating_add(NATIVE_ITEM_BYTES);
        let views = usize::from(matches!(p, WsPayload::NativeBatch(_)));
        if !self.try_reserve(bytes) {
            self.close();
            return Err(std::sync::mpsc::SendError(p));
        }
        self.state.queued_views.fetch_add(views, Ordering::AcqRel);
        let item = NativeQueueItem {
            payload: p,
            _guard: QueuedBytesGuard {
                bytes,
                views,
                state: Arc::clone(&self.state),
            },
        };
        self.tx.send(item).map_err(|e| {
            self.close();
            std::sync::mpsc::SendError(e.0.payload)
        })
    }
}

pub(crate) struct NativeSocketReceiver {
    rx: Receiver<NativeQueueItem>,
    state: Arc<NativeSocketState>,
}

impl NativeSocketReceiver {
    pub(crate) fn recv(&self) -> Result<NativeQueueItem, std::sync::mpsc::RecvError> {
        self.rx.recv()
    }

    pub(crate) fn try_recv(&self) -> Result<NativeQueueItem, TryRecvError> {
        self.rx.try_recv()
    }
}

impl Drop for NativeSocketReceiver {
    fn drop(&mut self) {
        self.state.closed.store(true, Ordering::Release);
    }
}

/// Where a session's outbound messages go.
#[derive(Clone)]
enum OutSink {
    Browser(Arc<BrowserOut>),
    #[cfg(test)]
    Text(Sender<String>),
    Payload(NativeSender),
}

#[derive(Clone)]
pub(crate) enum NativeSender {
    Local(Sender<WsPayload>),
    Socket(NativeSocketSender),
}
impl From<Sender<WsPayload>> for NativeSender {
    fn from(tx: Sender<WsPayload>) -> Self {
        Self::Local(tx)
    }
}
impl NativeSender {
    pub(crate) fn socket_channel(socket: Arc<TcpStream>) -> (Self, NativeSocketReceiver) {
        Self::socket_channel_with_limit(socket, MAX_NATIVE_QUEUED_BYTES)
    }

    fn socket_channel_with_limit(socket: Arc<TcpStream>, max_bytes: usize) -> (Self, NativeSocketReceiver) {
        let (tx, rx) = channel();
        let state = Arc::new(NativeSocketState {
            queued_bytes: AtomicUsize::new(0),
            queued_views: AtomicUsize::new(0),
            closed: AtomicBool::new(false),
            max_bytes,
        });
        (
            Self::Socket(NativeSocketSender {
                tx,
                socket,
                state: Arc::clone(&state),
            }),
            NativeSocketReceiver { rx, state },
        )
    }

    #[cfg(test)]
    pub(crate) fn queued_bytes(&self) -> usize {
        match self {
            Self::Local(_) => 0,
            Self::Socket(inner) => inner.state.queued_bytes.load(Ordering::Acquire),
        }
    }

    fn queued_views(&self) -> usize {
        match self {
            Self::Local(_) => 0,
            Self::Socket(inner) => inner.state.queued_views.load(Ordering::Acquire),
        }
    }

    fn is_closed(&self) -> bool {
        match self {
            Self::Local(_) => false,
            Self::Socket(inner) => inner.state.closed.load(Ordering::Acquire),
        }
    }

    pub(crate) fn send(&self, p: WsPayload) -> Result<(), std::sync::mpsc::SendError<WsPayload>> {
        match self {
            Self::Local(tx) => tx.send(p),
            Self::Socket(inner) => inner.send(p),
        }
    }

    fn send_frames(&self, frames: Vec<(u16, Vec<u8>)>) -> bool {
        if frames.is_empty() {
            return !self.is_closed();
        }
        match self {
            Self::Local(tx) => frames.into_iter().all(|(kind, body)| tx.send(WsPayload::Native(kind, body)).is_ok()),
            Self::Socket(inner) => inner.send(WsPayload::NativeBatch(frames)).is_ok(),
        }
    }
}

/// Outgoing message sender that wakes the owning browser session immediately.
#[derive(Clone)]
pub struct WsOut {
    sink: OutSink,
    native_catalog: Option<Arc<std::sync::Mutex<Catalog>>>,
    ss14: bool,
    auth_verified: bool,
    supports_sight_turf: bool,
    byond_hub_info: Option<Arc<crate::byond_auth::HubApprovedInfo>>,
}

impl WsOut {
    pub(crate) fn set_byond_hub_info(&mut self, info: crate::byond_auth::HubApprovedInfo) {
        self.byond_hub_info = Some(Arc::new(info));
    }

    pub(crate) fn byond_hub_info(&self) -> Option<&crate::byond_auth::HubApprovedInfo> {
        self.byond_hub_info.as_deref()
    }

    pub(crate) fn auth_verified(&self) -> bool {
        self.auth_verified
    }
    pub(crate) fn ckey_owned_by_http_auth(&self) -> bool {
        matches!(&self.sink, OutSink::Browser(out) if out.ckey_owned_by_http_auth)
    }
    /// Native views the socket has not taken yet.
    pub(crate) fn queued_native_views(&self) -> usize {
        match &self.sink {
            OutSink::Payload(tx) => tx.queued_views(),
            _ => 0,
        }
    }
    pub(crate) fn close_with_reason(&self, reason: &'static str) {
        match &self.sink {
            OutSink::Browser(out) => out.close_with_reason(reason),
            #[cfg(test)]
            OutSink::Text(tx) => {
                let _ = tx.send(CLOSE.to_owned());
            }
            OutSink::Payload(tx) => {
                let _ = tx.send(WsPayload::Json(CLOSE.to_owned()));
            }
        }
    }
    pub(crate) fn rejoin_from(&self) -> Option<u64> {
        match &self.sink { OutSink::Browser(out) => out.rejoin_from, _ => None }
    }
    pub(crate) fn resume_ticket(&self) -> Option<uuid::Uuid> {
        match &self.sink { OutSink::Browser(out) => out.resume, _ => None }
    }

    #[inline]
    pub fn send(&self, msg: String) -> Result<(), std::sync::mpsc::SendError<String>> {
        match &self.sink {
            OutSink::Browser(out) => match message_type(&msg).as_deref() {
                Some("view") => self.send_view_msg(false, msg),
                Some("view_delta" | "vdelta") => self.send_view_msg(true, msg),
                Some("clock" | "stats" | "server_stats") => out.send(Kind::Telemetry, msg),
                Some("statpanels") => out.send(Kind::Bulk(outbound::BulkKind::StatPanels), msg),
                Some("verbs") => out.send(Kind::Bulk(outbound::BulkKind::Verbs), msg),
                Some("browse" | "output" | "msg" | "font_resource" | "preload") => {
                    out.send(Kind::Bulk(outbound::BulkKind::Ui), msg)
                }
                Some("winset" | "winclone") => out
                    .send_event_ordered(Kind::Event, outbound::Payload::Text(msg), true)
                    .map_err(|p| std::sync::mpsc::SendError(p.into_text())),
                Some("flick") => out.send(Kind::ViewBarrier, msg),
                _ => out.send(Kind::Event, msg),
            },
            #[cfg(test)]
            OutSink::Text(tx) => tx.send(msg),
            OutSink::Payload(tx) => {
                if self.ss14 && is_ss14_ignored_message_type(message_type(&msg).as_deref()) {
                    return Ok(());
                }
                tx.send(WsPayload::Json(msg)).map_err(|e| match e.0 {
                    WsPayload::Json(msg) => std::sync::mpsc::SendError(msg),
                    _ => unreachable!("only JSON was sent"),
                })
            }
        }
    }

    pub(crate) fn broadcast_event(&self, msg: &Arc<str>) {
        match &self.sink {
            OutSink::Browser(out) => {
                let (kind, follow_ui) = match message_type(msg).as_deref() {
                    Some("clock" | "stats" | "server_stats") => (Kind::Telemetry, false),
                    Some("statpanels") => (Kind::Bulk(outbound::BulkKind::StatPanels), false),
                    Some("verbs") => (Kind::Bulk(outbound::BulkKind::Verbs), false),
                    Some("browse" | "output" | "msg" | "font_resource" | "preload") => {
                        (Kind::Bulk(outbound::BulkKind::Ui), false)
                    }
                    Some("winset" | "winclone") => (Kind::Event, true),
                    Some("flick") => (Kind::ViewBarrier, false),
                    _ => (Kind::Event, false),
                };
                let _ = out.send_event_ordered(kind, outbound::Payload::Shared(msg.clone()), follow_ui);
            }
            OutSink::Payload(tx) if self.ss14 => {
                if is_ss14_ignored_message_type(message_type(msg).as_deref()) {
                    return;
                }
                let _ = tx.send(WsPayload::SharedJson(Arc::clone(msg)));
            }
            _ => {
                let _ = self.send(msg.to_string());
            }
        }
    }

    pub(crate) fn compact_views(&self) -> bool {
        matches!(&self.sink, OutSink::Browser(out) if out.compact_views)
    }

    pub(crate) fn layer_cache(&self) -> bool {
        matches!(&self.sink, OutSink::Browser(out) if out.layer_cache)
    }

    pub(crate) fn order_runs(&self) -> bool {
        matches!(&self.sink, OutSink::Browser(out) if out.order_runs)
    }

    pub(crate) fn edge_guard(&self) -> bool {
        self.ss14 || matches!(&self.sink, OutSink::Browser(out) if out.edge_guard)
    }

    pub(crate) fn sight_shade(&self) -> bool {
        matches!(&self.sink, OutSink::Browser(out) if out.sight_shade.load(Ordering::Relaxed))
    }

    pub(crate) fn set_sight_shade(&self, enabled: bool) -> bool {
        match &self.sink {
            OutSink::Browser(out) => out.sight_shade.swap(enabled, Ordering::Relaxed) != enabled,
            _ => false,
        }
    }

    /// Whether this WebSocket client negotiated `?sight_turf=1` (`EXTRA_SIGHT_TURF_OPAQUE` in DMRB).
    pub(crate) fn supports_sight_turf(&self) -> bool {
        self.supports_sight_turf
    }

    pub(crate) fn pose_deltas(&self) -> bool {
        matches!(&self.sink, OutSink::Browser(out) if out.pose_deltas)
    }

    pub(crate) fn is_browser_socket(&self) -> bool {
        matches!(&self.sink, OutSink::Browser(_))
    }
    pub(crate) fn ext2(&self) -> bool {
        matches!(&self.sink,OutSink::Browser(o) if o.ext2)
    }
    pub(crate) fn pending_views(&self) -> usize {
        match &self.sink {
            OutSink::Browser(o) => o.pending_views(),
            _ => 0,
        }
    }
    pub(crate) fn waiting_for_full(&self) -> bool {
        matches!(&self.sink,OutSink::Browser(o) if o.waiting_for_full())
    }
    #[cfg(test)]
    pub(crate) fn test_browser() -> Self {
        let mut out = BrowserOut::new(true, true, true);
        out.view_binary = true;
        Self {
            sink: OutSink::Browser(Arc::new(out)),
            native_catalog: None,
            ss14: false,
            auth_verified: false,
            supports_sight_turf: false,
            byond_hub_info: None,
        }
    }
    #[cfg(test)]
    pub(crate) fn clear_test_views(&self) {
        if let OutSink::Browser(o) = &self.sink {
            o.clear_test_views();
        }
    }
    #[cfg(test)]
    #[allow(dead_code)]
    pub(crate) fn drain_test_browser(&self) -> Vec<String> {
        let OutSink::Browser(out) = &self.sink else {
            return Vec::new();
        };
        let mut all = Vec::new();
        let mut batch = Vec::new();
        while matches!(out.next_batch(&mut batch, 64), Next::Ready) {
            for msg in batch.drain(..) {
                all.push(msg.payload.into_text());
            }
            out.finish_write();
        }
        all
    }
    #[cfg(test)]
    pub(crate) fn test_browser_ext2() -> Self {
        let mut out = BrowserOut::new(true, true, true);
        out.view_binary = true;
        out.ext2 = true;
        Self {
            sink: OutSink::Browser(Arc::new(out)),
            native_catalog: None,
            ss14: false,
            auth_verified: false,
            supports_sight_turf: false,
            byond_hub_info: None,
        }
    }
    #[cfg(test)]
    pub(crate) fn test_browser_full() -> Self {
        let mut out = BrowserOut::new(true, true, true);
        out.view_binary = true;
        out.edge_guard = true;
        out.sight_shade.store(true, Ordering::Relaxed);
        out.ext2 = true;
        Self {
            sink: OutSink::Browser(Arc::new(out)),
            native_catalog: None,
            ss14: false,
            auth_verified: false,
            supports_sight_turf: true,
            byond_hub_info: None,
        }
    }

    /// Whether this WebSocket client negotiated binary views.
    pub(crate) fn view_binary(&self) -> bool {
        matches!(&self.sink, OutSink::Browser(out) if out.view_binary)
    }

    /// Whether this WebSocket session wraps every outbound frame in persistent raw-DEFLATE.
    pub(crate) fn ws_deflate(&self) -> bool {
        matches!(&self.sink, OutSink::Browser(out) if out.ws_deflate)
    }

    pub(crate) fn set_view_capture(&self, capture: u32) {
        if let OutSink::Browser(out) = &self.sink { out.set_capture(capture); }
    }

    pub(crate) fn view_start(&self) -> Option<ViewStart> {
        match &self.sink { OutSink::Browser(out) => out.view_start(), _ => None }
    }

    pub(crate) fn send_view_traced(&self, is_delta: bool, payload: String, start: Option<ViewStart>, moving: bool) -> Result<(), std::sync::mpsc::SendError<String>> {
        match &self.sink {
            OutSink::Browser(out) => out.send_view(if is_delta { Kind::Delta } else { Kind::Full }, payload, start, moving),
            _ => self.send(payload),
        }
    }

    /// Queue a binary `DMRB` v1 view frame on a browser WebSocket sink.
    pub(crate) fn send_view_binary(&self, is_delta: bool, payload: Vec<u8>, start: Option<ViewStart>, moving: bool) -> Result<(), std::sync::mpsc::SendError<Vec<u8>>> {
        match &self.sink {
            OutSink::Browser(out) => out.send_view_binary(if is_delta { Kind::Delta } else { Kind::Full }, payload, start, moving),
            _ => Ok(()),
        }
    }

    /// Queue a serialized browser view without inspecting its JSON type.
    pub fn send_view_msg(&self, is_delta: bool, payload: String) -> Result<(), std::sync::mpsc::SendError<String>> {
        self.send_view_traced(is_delta, payload, None, true)
    }

    /// Take a pending request for a fresh full view once the writer has drained
    /// its backlog. The caller should invalidate its snapshot and send a full
    /// view even if the world view is unchanged. Deltas are skipped until a
    /// new full view is accepted, regardless of whether this flag was taken.
    #[allow(dead_code)] // Additive hook for VM and bridge view producers.
    pub fn take_needs_full_resync(&self) -> bool {
        matches!(&self.sink, OutSink::Browser(out) if out.take_needs_full_resync())
    }

    /// Non-browser sinks report zeroes.
    pub fn telemetry(&self) -> WsTelemetry {
        match &self.sink {
            OutSink::Browser(out) => out.telemetry(),
            _ => WsTelemetry::default(),
        }
    }

    /// Sum queue sizes and dropped views, and take the largest write timings
    /// across the supplied connections.
    #[allow(dead_code)] // Additive hook for server diagnostics.
    pub fn aggregate_telemetry<'a>(connections: impl IntoIterator<Item = &'a Self>) -> WsTelemetry {
        let mut sample = WsTelemetry::default();
        for connection in connections {
            sample.accumulate(connection.telemetry());
        }
        sample
    }

    /// Queue one native BYOND message body. Only a session opened by the
    /// native transport is marked native; browsers never receive these.
    #[inline]
    pub fn send_native(&self, kind: u16, body: Vec<u8>) -> bool {
        let OutSink::Payload(tx) = &self.sink else { return false };
        tx.send(WsPayload::Native(kind, body)).is_ok()
    }

    /// Queue one shared pre-encoded native BYOND message body.
    #[inline]
    pub(crate) fn send_native_shared(&self, kind: u16, body: Arc<[u8]>) -> bool {
        let OutSink::Payload(tx) = &self.sink else { return false };
        tx.send(WsPayload::NativeShared(kind, body)).is_ok()
    }

    /// Queue an ordered run of native bodies, such as one map view update
    pub fn send_native_frames(&self, frames: Vec<(u16, Vec<u8>)>) -> bool {
        let OutSink::Payload(tx) = &self.sink else { return false };
        tx.send_frames(frames)
    }

    pub(crate) fn send_browser_resource(&self, alias: &str, asset: std::sync::Arc<crate::byond_native::browser_resource::Asset>) {
        if let (OutSink::Payload(tx), Some(catalog)) = (&self.sink, &self.native_catalog) {
            let mut catalog = catalog.lock().unwrap();
            match catalog.publish(asset, Some(alias)) {
                Ok((_, frames)) => { let _ = tx.send(WsPayload::BrowserResource(ResourceEvent::Announced(frames))); }
                Err(e) => eprintln!("[browse_rsc] native resource omitted: {e}"),
            }
        }
    }

    pub(crate) fn generated_icon_slot(&self, root: &Path, path: &str) -> Option<u32> {
        let OutSink::Payload(tx) = &self.sink else { return None };
        let mut catalog = self.native_catalog.as_ref()?.lock().unwrap();
        let (slot, frames) = catalog.generated_icon(root, path)?;
        if !frames.is_empty() {
            tx.send(WsPayload::BrowserResource(ResourceEvent::Announced(frames))).ok()?;
        }
        Some(slot)
    }

    /// Whether this sink belongs to a native DreamSeeker session.
    #[inline]
    pub fn is_native(&self) -> bool {
        self.native_catalog.is_some()
    }

    /// Whether this sink belongs to an SS14/OpenDream session.
    #[inline]
    pub fn is_ss14(&self) -> bool {
        self.ss14
    }

    /// Queue a `browse_rsc` file for an SS14/OpenDream client session.
    pub(crate) fn send_ss14_browse_resource(&self, filename: &str, data: Arc<[u8]>) {
        if !self.ss14 {
            return;
        }
        if let OutSink::Payload(tx) = &self.sink {
            let _ = tx.send(WsPayload::Ss14BrowseResource {
                filename: filename.to_owned(),
                data,
            });
        }
    }

    /// Queue a structured zero-JSON view frame for an SS14/OpenDream client session.
    #[inline]
    pub(crate) fn send_ss14_view(&self, pkt: Box<Ss14ViewPacket>) -> bool {
        if !self.ss14 {
            return false;
        }
        let OutSink::Payload(tx) = &self.sink else { return false };
        tx.send(WsPayload::Ss14View(pkt)).is_ok()
    }

    /// Construct an outbound channel for an SS14/OpenDream client session.
    pub(crate) fn from_ss14(tx: Sender<WsPayload>, auth_verified: bool) -> Self {
        Self {
            sink: OutSink::Payload(NativeSender::Local(tx)),
            native_catalog: None,
            ss14: true,
            auth_verified,
            supports_sight_turf: false,
            byond_hub_info: None,
        }
    }

    /// Browser/test text channel. Kept synchronous so existing tests observe
    /// queued messages immediately after the VM sends them.
    #[cfg(test)]
    pub(crate) fn from_channel(tx: Sender<String>) -> Self {
        Self { sink: OutSink::Text(tx), native_catalog: None, ss14: false, auth_verified: false, supports_sight_turf: false, byond_hub_info: None }
    }

    /// Native channel: the transport thread reads bodies and writes RUNSUB
    /// frames; JSON payloads keep the text/UI adapter behavior.
    #[cfg(test)]
    pub(crate) fn from_native_channel(tx: Sender<WsPayload>) -> Self {
        Self::with_native_catalog(tx, Default::default())
    }

    pub(crate) fn with_native_catalog(tx: impl Into<NativeSender>, catalog: Arc<std::sync::Mutex<Catalog>>) -> Self {
        Self { sink: OutSink::Payload(tx.into()), native_catalog: Some(catalog), ss14: false, auth_verified: false, supports_sight_turf: false, byond_hub_info: None }
    }
}

#[inline]
fn is_ss14_ignored_message_type(kind: Option<&str>) -> bool {
    matches!(
        kind,
        Some("clock" | "stats" | "server_stats" | "preload" | "map_format")
    )
}

fn message_type(text: &str) -> Option<std::borrow::Cow<'_, str>> {
    use std::borrow::Cow;

    // VM view rows use a fixed prefix. Avoid parsing the view on the tick loop.
    if let Some((kind, _)) = text.strip_prefix("{\"t\":\"").and_then(|rest| rest.split_once('"')) {
        if !kind.contains('\\') {
            return Some(Cow::Borrowed(kind));
        }
    }
    parse_message_type(text)
}

fn parse_message_type(text: &str) -> Option<std::borrow::Cow<'_, str>> {
    use std::borrow::Cow;
    if !text.trim_start().starts_with('{') {
        return None;
    }
    #[derive(Deserialize)]
    struct MessageType<'a> {
        #[serde(borrow)]
        t: Cow<'a, str>,
    }
    serde_json::from_str::<MessageType<'_>>(text).ok().map(|value| value.t)
}

/// A browser MouseMove reports the current pointer position. Require a
/// valid message before replacing a pending update with it.
pub(crate) fn is_pointer_update(text: &str) -> bool {
    message_type(text).as_deref() == Some("mouse_move")
        && parse_message_type(text).as_deref() == Some("mouse_move")
}

fn ping_reply(text: &str) -> Option<String> {
    if message_type(text).as_deref() != Some("ping") {
        return None;
    }
    let mut ping: serde_json::Map<String, serde_json::Value> = serde_json::from_str(text).ok()?;
    if ping.get("t").and_then(serde_json::Value::as_str) != Some("ping") {
        return None;
    }
    ping.retain(|key, _| matches!(key.as_str(), "id" | "ts"));
    ping.insert("t".into(), "pong".into());
    Some(serde_json::Value::Object(ping).to_string())
}

/// Public client version advertised by DreamSeeker in its version hello.
#[derive(Clone, Copy)]
pub(crate) struct ByondVersion {
    pub major: u32,
    pub build: u16,
}

pub enum NetEvent {
    Connect { conn: u64, login: Login, out: WsOut },
    Admission { conn: u64, denial: Option<String> },
    CheckNativeLogin {
        conn: u64,
        key: String,
        cid: String,
        peer: std::net::IpAddr,
        version: ByondVersion,
        reply: Sender<Result<(crate::world::AdmittedGuest, crate::world::NativeAuthPolicy), String>>,
    },
    NativeReady { guest: crate::world::AdmittedGuest, out: WsOut },
    CheckNativeUpload {
        conn: u64,
        filename: String,
        file_len: u32,
        on_decision: Box<dyn FnOnce(bool) + Send>,
    },
    Input { conn: u64, text: String },
    Disconnect { conn: u64 },
    /// Answered as soon as the world handles events again.
    #[cfg(unix)]
    Turn(Sender<()>),
    Topic { query: crate::byond::IncomingTopic, address: String, reply: TopicReply },
    Mapping {
        cmd: crate::world::mapping_mode::MappingCmd,
        reply: Sender<crate::world::mapping_mode::MappingReply>,
    },
}

/// What a connecting browser says about itself.
///
/// Native DreamSeeker sessions reuse this shape with Guest defaults; the
/// transport identity (`WsOut::is_native`) is what `ClientConn.native` branches
/// on, so no browser-only field is overloaded to mean "native".
pub struct Login {
    pub key: String,
    pub locale: String,
    /// The secret that proves the key belongs to this browser (see accounts.rs).
    pub token: String,
    /// A random id the browser keeps (BYOND's client.computer_id).
    pub cid: String,
    /// The peer's IP address (or a local reverse proxy's X-Forwarded-For).
    pub address: String,
    /// The client can reconstruct incremental view updates.
    pub view_delta: bool,
}

/// Sent through a connection's channel: close it after the queued messages.
pub const CLOSE: &str = "\u{0}close";

fn query_param(q: &str, name: &str) -> String {
    q.split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| percent_decode(v))
        .unwrap_or_default()
}

fn percent_decode(s: &str) -> String {
    decode(s, true)
}

/// A URL path segment: `+` is a literal plus there.
fn path_decode(s: &str) -> String {
    decode(s, false)
}

fn decode(s: &str, plus_is_space: bool) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 3 <= b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                let v = (h * 16 + l) as u8;
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if plus_is_space && b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The same worker serializes file requests and the final Topic reply on the socket.
#[derive(Clone)]
pub(crate) struct TopicReply(Sender<TopicAction>);

enum TopicAction {
    Import(Sender<String>),
    Done(crate::byond::TopicResult),
}

impl TopicReply {
    pub(crate) fn import(&self) -> std::sync::mpsc::Receiver<String> {
        let (tx, rx) = channel();
        let _ = self.0.send(TopicAction::Import(tx));
        rx
    }

    pub(crate) fn send(&self, value: crate::byond::TopicResult) -> Result<(), ()> {
        self.0.send(TopicAction::Done(value)).map_err(|_| ())
    }
}

// A 516 Export contains no Hub password proof. On Linux the kernel can
// independently identify a connection held by the dmrun process that launched
// the receiver. Never grant Master based on the peer's advertised port.
#[cfg(target_os = "linux")]
fn parent_world_socket(socket: &TcpStream) -> bool {
    use std::os::unix::fs::MetadataExt;
    use std::net::SocketAddr;
    fn endpoint(address: SocketAddr) -> String {
        let words = match address.ip() {
            std::net::IpAddr::V4(ip) => vec![u32::from_ne_bytes(ip.octets())],
            std::net::IpAddr::V6(ip) => ip.octets().chunks_exact(4)
                .map(|word| u32::from_ne_bytes(word.try_into().unwrap())).collect(),
        };
        let ip: String = words.iter().map(|word| format!("{word:08X}")).collect();
        format!("{ip}:{:04X}", address.port())
    }

    let (Ok(peer), Ok(local)) = (socket.peer_addr(), socket.local_addr()) else { return false };
    if !peer.ip().is_loopback() { return false; }
    let parent = format!("/proc/{}", unsafe { libc::getppid() });
    let (Ok(exe), Ok(launcher)) = (std::fs::metadata("/proc/self/exe"), std::fs::metadata(format!("{parent}/exe"))) else {
        return false;
    };
    if (exe.dev(), exe.ino()) != (launcher.dev(), launcher.ino()) { return false; }
    let table = if local.is_ipv4() { "/proc/net/tcp" } else { "/proc/net/tcp6" };
    let Ok(rows) = std::fs::read_to_string(table) else { return false };
    let (source, destination) = (endpoint(peer), endpoint(local));
    let inode = rows.lines().skip(1).find_map(|row| {
        let mut cols = row.split_ascii_whitespace().skip(1);
        if cols.next()? != source || cols.next()? != destination || cols.next()? != "01" { return None; }
        cols.nth(5)
    });
    let Some(inode) = inode.filter(|&i| i != "0") else { return false };
    let link = std::path::PathBuf::from(format!("socket:[{inode}]"));
    std::fs::read_dir(format!("{parent}/fd")).is_ok_and(|fds| fds.flatten().any(|fd| {
        std::fs::read_link(fd.path()).is_ok_and(|target| target == link)
    }))
}

#[cfg(not(target_os = "linux"))]
fn parent_world_socket(_: &TcpStream) -> bool { false }

/// The shared native listener has already consumed the two-byte signature.
pub(crate) fn serve_byond_topic(mut stream: TcpStream, prefix: &[u8], events: Sender<NetEvent>) -> io::Result<()> {
    use crate::byond;
    let timeout = Some(std::time::Duration::from_secs(5));
    stream.set_nodelay(true)?;
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    let mut signature = [0; 2];
    match prefix {
        [] => stream.read_exact(&mut signature)?,
        [a, b] => signature = [*a, *b],
        _ => return Err(io::Error::new(io::ErrorKind::InvalidInput, "unexpected Topic prefix length")),
    }
    let key = match signature {
        byond::SIGNATURE => None,
        byond::WORLD_HANDSHAKE => Some(byond::accept_world_handshake(&mut stream, signature)?),
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "not a BYOND Topic socket")),
    };
    let master = parent_world_socket(&stream);
    let mut prefix = if key.is_none() { &signature[..] } else { &[] };
    loop {
        let mut reader = (&mut prefix).chain(&mut stream);
        let frame = match key {
            Some(key) => byond::read_encrypted_frame(&mut reader, key),
            None => byond::read_wire_frame(&mut reader),
        };
        let (kind, body) = match frame {
            Ok(frame) => frame,
            Err(e) if matches!(e.kind(), io::ErrorKind::UnexpectedEof | io::ErrorKind::WouldBlock
                | io::ErrorKind::TimedOut | io::ErrorKind::ConnectionReset) => return Ok(()),
            Err(e) => return Err(e),
        };
        if kind != u16::from_be_bytes(byond::SIGNATURE) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "expected a Topic request"));
        }
        let result = match byond::decode_request(&body) {
            Ok(mut topic) => {
                topic.master = master;
                dispatch_topic(&mut stream, key, topic, &events)?
            }
            Err(_) => byond::TopicResult::Null,
        };
        stream.write_all(&match key {
            Some(key) => byond::encode_encrypted_response(&result, key)?,
            None => byond::encode_response(&result)?,
        })?;
    }
}

fn dispatch_topic(stream: &mut TcpStream, key: Option<u32>, query: crate::byond::IncomingTopic, events: &Sender<NetEvent>) -> io::Result<crate::byond::TopicResult> {
    let ip = stream.peer_addr()?.ip();
    let address = match query.port {
        0 => ip.to_string(),
        port => std::net::SocketAddr::new(ip, port).to_string(),
    };
    let mut offer = query.file.map(|file| (file, query.query.clone(), query.port));
    let (reply, rx) = channel();
    events.send(NetEvent::Topic { query, address, reply: TopicReply(reply) })
        .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "VM Topic channel closed"))?;
    loop {
        match rx.recv_timeout(std::time::Duration::from_secs(30)) {
            Ok(TopicAction::Import(tx)) => {
                if let Some((file, query, port)) = offer.take() {
                    let _ = tx.send(crate::byond::receive_file(stream, key, file, &query, port)?);
                }
            }
            Ok(TopicAction::Done(result)) => return Ok(result),
            Err(_) => return Err(io::Error::new(io::ErrorKind::TimedOut, "VM Topic reply unavailable")),
        }
    }
}

const MAX_CONCURRENT_TOPICS: usize = 64;

fn try_acquire_topic_slot(active: &Arc<std::sync::atomic::AtomicUsize>) -> Option<TopicSlot> {
    let prev = active.fetch_add(1, Ordering::AcqRel);
    if prev >= MAX_CONCURRENT_TOPICS {
        active.fetch_sub(1, Ordering::AcqRel);
        return None;
    }
    Some(TopicSlot(active.clone()))
}

struct TopicSlot(Arc<std::sync::atomic::AtomicUsize>);
impl Drop for TopicSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

pub fn spawn_byond_topic(bind: std::net::SocketAddr, events: Sender<NetEvent>) -> anyhow::Result<()> {
    let listener = TcpListener::bind(bind)?;
    let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    thread::Builder::new().name("dmrun-topic-accept".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let Some(slot) = try_acquire_topic_slot(&active) else { continue };
            let events = events.clone();
            let _ = thread::Builder::new().name("dmrun-topic-req".into()).spawn(move || {
                let _slot = slot;
                let _ = serve_byond_topic(stream, &[], events);
            });
        }
    })?;
    Ok(())
}

mod websocket;
pub use websocket::spawn_ws;
use websocket::{http_address, upgrade_ws, COMPRESSED_FRAGMENT};

pub(crate) use dmrun_core::http_listener::http_listener;

mod movement_trace;
mod icon_frame;
pub(crate) use dmrun_core::media_path::safe_join;

fn dmi_meta(path: &Path) -> anyhow::Result<String> {
    let bytes = CachedFile::from(path.to_owned()).read_vec(dm::dmi::MAX_PNG_BYTES)?;
    dmi_meta_bytes(&bytes)
}

fn dmi_meta_bytes(bytes: &[u8]) -> anyhow::Result<String> {
    let (width, _, meta) = dm::dmi::Metadata::inspect(bytes)?;
    let mut states = serde_json::Map::new();
    for st in &meta.states {
        // The browser indexes one standing state per name. A movement-only
        // state remains available when that name has no standing variant.
        if states.get(&st.name).is_some_and(|state: &serde_json::Value| st.movement || state["movement"] == false) {
            continue;
        }
        let frames = st.frames.count();
        let delays: Vec<f32> = (0..frames).map(|i| st.frames.delay(i)).collect();
        states.insert(st.name.clone(), serde_json::json!({
            "o": st.offset, "d": st.dirs.count(), "f": frames, "delays": delays,
            "loop": st.loop_, "rewind": st.rewind, "movement": st.movement,
        }));
    }
    if states.is_empty() {
        // A plain PNG is one frame, occupying the entire decoded image.
        states.insert("".into(), serde_json::json!({
            "o": 0, "d": 1, "f": 1, "delays": [], "loop": 0, "rewind": false, "movement": false,
        }));
    }
    Ok(serde_json::json!({
        "w": meta.width,
        "h": meta.height,
        "cols": width as u32 / meta.width,
        "states": states,
    })
    .to_string())
}

/// Straight RGBA pixels preserve channel values even at very low alpha. Canvas
/// image decoding can quantize them through premultiplication before matrices.
fn raw_rgba(path: &Path) -> anyhow::Result<Vec<u8>> {
    let bytes = CachedFile::from(path.to_owned()).read_vec(dm::dmi::MAX_PNG_BYTES)?;
    let (bitmap, _) = dm::dmi::Metadata::from_bytes(&bytes)?;
    let mut data = Vec::with_capacity(8 + bitmap.buffer.len() * 4);
    data.extend_from_slice(&(bitmap.width as u32).to_le_bytes());
    data.extend_from_slice(&(bitmap.height as u32).to_le_bytes());
    for pixel in bitmap.buffer {
        data.extend_from_slice(&[pixel.r, pixel.g, pixel.b, pixel.a]);
    }
    Ok(data)
}

/// A file of the game the client may fetch: only media (icons, images,
/// sounds, fonts). The game directory also holds its config (database
/// passwords, admin lists) and player saves, which must not be served.
pub(crate) fn is_media(path: &Path) -> bool {
    const MEDIA: &[&str] = &["dmi", "png", "jpg", "jpeg", "gif", "bmp", "ttf", "otf", "woff", "woff2"];
    has_extension(path, MEDIA) || is_audio(path)
}

pub(crate) fn is_audio(path: &Path) -> bool {
    const AUDIO: &[&str] = &[
        "ogg", "wav", "mp3", "flac", "mid", "midi",
        // BYOND tracker music: ProTracker, FastTracker II, Scream Tracker 3,
        // Impulse Tracker, and OXM (XM with Ogg Vorbis samples).
        "mod", "xm", "s3m", "it", "oxm",
    ];
    has_extension(path, AUDIO)
}

fn has_extension(path: &Path, allowed: &[&str]) -> bool {
    path.extension().and_then(|ext| ext.to_str())
        .is_some_and(|ext| allowed.iter().any(|allowed| ext.eq_ignore_ascii_case(allowed)))
}

fn game_resource(root: &Path, rel: &str) -> Option<PathBuf> {
    if !is_media(Path::new(rel)) { return None; }
    safe_join(root, rel, true).filter(|p| is_media(p) && p.is_file())
}

/// Pixel and metadata URLs address an entire atlas. Frame selectors belong
/// to the scoped cache route, which returns a cropped PNG.
fn selects_icon_frame(url: &str) -> bool {
    url.split_once('?').is_some_and(|(_, query)| query.split(['&', '?']).any(|part| {
        let key = part.split_once('=').map_or(part, |(key, _)| key);
        matches!(percent_decode(key).to_ascii_lowercase().as_str(),
            "frame" | "dir" | "width" | "height" | "w" | "h" | "state" | "movement")
    }))
}

const MAX_BATCH_QUERY: usize = 7000;
const MAX_META_PATHS: usize = 256;
const MAX_ATLAS_PATHS: usize = 48;
const MAX_ATLAS_BATCH_BYTES: usize = 8 * 1024 * 1024;
const MAX_ATLAS_BATCH_SOURCE_BYTES: u64 = MAX_ATLAS_BATCH_BYTES as u64;
const ATLAS_BATCH_MIME: &str = "application/vnd.dmrun.atlas-batch";

fn batch_paths(query: &str, max_paths: usize) -> Result<Vec<String>, u16> {
    if query.len() > MAX_BATCH_QUERY || query.split('&').take(max_paths + 1).count() > max_paths {
        return Err(413);
    }
    query.split('&').map(|part| {
        let path = path_decode(part.strip_prefix("path=").ok_or(400u16)?);
        if path.split('/').any(|part| matches!(part, "" | "." | ".."))
            || path.contains(['\\', ':'])
            || path.chars().any(char::is_control)
            || !is_atlas(Path::new(&path))
        {
            return Err(400);
        }
        Ok(path)
    }).collect()
}

fn is_atlas(path: &Path) -> bool {
    path.extension().and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("dmi") || ext.eq_ignore_ascii_case("png"))
}

fn batch_atlas(root: &Path, name: &str) -> Option<(File, u64)> {
    let path = safe_join(root, name, true)?;
    if !is_atlas(&path) {
        return None;
    }
    open_regular(&path).ok().flatten()
}

static ATLAS_METADATA: std::sync::LazyLock<std::sync::Mutex<http_asset::ByteCache>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(http_asset::ByteCache::new(4096, 16 * 1024 * 1024)));

const RSC_MANIFEST_MAGIC: &[u8; 4] = b"DMRM";
const RSC_MANIFEST_VERSION: u16 = 1;
const RSC_MANIFEST_MIME: &str = "application/vnd.dmrun.rsc-manifest";
const MAX_RSC_MANIFEST_ENTRIES: usize = 200_000;

static RSC_MANIFEST: std::sync::LazyLock<std::sync::Mutex<Option<(PathBuf, Arc<[u8]>, String)>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(None));

pub(crate) fn invalidate_assets() {
    ATLAS_METADATA.lock().unwrap().clear();
    *RSC_MANIFEST.lock().unwrap() = None;
    http_asset::invalidate();
    media_opt::invalidate();
    tile_atlas::invalidate();
}

fn cached_atlas_metadata(file: File, len: u64, budget: &mut u64) -> Option<Arc<[u8]>> {
    if len > dm::dmi::MAX_PNG_BYTES as u64 || len > *budget {
        return None;
    }
    let version = http_asset::file_version(&file, 0, len).ok()?;
    if let Some(hit) = ATLAS_METADATA.lock().unwrap().get(&version) {
        return Some(hit);
    }
    *budget -= len;
    let mut source = vec![0; len as usize];
    file.take(len).read_exact(&mut source).ok()?;
    let metadata: Arc<[u8]> = dmi_meta_bytes(&source).ok()?.into_bytes().into();
    ATLAS_METADATA.lock().unwrap().insert(version, metadata.clone());
    Some(metadata)
}

fn meta_batch(root: &Path, paths: Vec<String>) -> (Vec<u8>, bool) {
    const MAX_META_BYTES: usize = 4 * 1024 * 1024;
    let mut budget = 64 * 1024 * 1024;
    let mut result = vec![b'{'];
    let mut seen = crate::fast::HashSet::default();
    let mut all_present = !paths.is_empty();
    for name in paths {
        if !seen.insert(name.clone()) {
            continue;
        }
        let Some((file, len)) = batch_atlas(root, &name) else {
            all_present = false;
            continue;
        };
        let Some(meta) = cached_atlas_metadata(file, len, &mut budget) else {
            all_present = false;
            continue;
        };
        let key = serde_json::to_vec(&name).unwrap();
        if result.len() + key.len() + meta.len() + 3 > MAX_META_BYTES {
            all_present = false;
            continue;
        }
        if result.len() > 1 {
            result.push(b',');
        }
        result.extend(key);
        result.push(b':');
        result.extend_from_slice(&meta);
    }
    result.push(b'}');
    (result, all_present)
}

// One little-endian byte length per path, followed by that many image bytes
// (original PNG or negotiated lossless WebP with embedded DMId chunk).
// Zero marks a missing, oversized or out-of-budget member.
// Returns `(wire_bytes, all_present)` where `all_present` is true only when
// every requested path resolved to a non-empty slot.
fn atlas_batch(root: &Path, paths: Vec<String>, prefer_webp: bool) -> (Vec<u8>, bool) {
    let mut result = Vec::new();
    let mut all_present = !paths.is_empty();
    for name in paths {
        let start = result.len();
        result.extend([0; 4]);
        let Some((file, len)) = batch_atlas(root, &name) else {
            all_present = false;
            continue;
        };
        if len == 0 || len > MAX_ATLAS_BATCH_SOURCE_BYTES {
            all_present = false;
            continue;
        }
        let mut raw = vec![0u8; len as usize];
        if file.take(len).read_exact(&mut raw).is_err() {
            all_present = false;
            continue;
        }
        let is_dmi = Path::new(&name)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("dmi"));
        let optimized = if prefer_webp {
            media_opt::optimize_atlas_bytes(root, &raw, is_dmi)
        } else {
            None
        };
        let payload: &[u8] = optimized.as_deref().unwrap_or(&raw);
        if payload.is_empty()
            || payload.len() > MAX_ATLAS_BATCH_BYTES
            || result.len().saturating_add(payload.len()) > MAX_ATLAS_BATCH_BYTES
        {
            all_present = false;
            continue;
        }
        result.extend_from_slice(payload);
        result[start..start + 4].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    }
    (result, all_present)
}

fn respond_batch(req: tiny_http::Request, root: &Path, metadata: bool, tile_dir: Option<&Path>) {
    let (limit, mime) = if metadata { (MAX_META_PATHS, "application/json") } else { (MAX_ATLAS_PATHS, ATLAS_BATCH_MIME) };
    let query = req.url().split_once('?').map_or("", |(_, q)| q);
    if !matches!(req.method(), tiny_http::Method::Get | tiny_http::Method::Head) {
        let _ = req.respond(empty_cors(405).with_header(http_asset::header("Allow", "GET, HEAD")));
        return;
    }
    let paths = match batch_paths(query, limit) {
        Ok(paths) => paths,
        Err(status) => { let _ = req.respond(empty_cors(status)); return; }
    };
    let prefer_webp = !metadata && tile_dir.is_none() && media_opt::accepts_webp(&req);
    let (bytes, all_present) = if metadata {
        meta_batch(root, paths)
    } else {
        atlas_batch(root, paths, prefer_webp)
    };
    // A partial batch can contain an icon that appears later in the round, so only
    // complete batches (zero missing/skipped slots) are cacheable by shared proxies.
    let cache_control = if all_present {
        http_asset::COMPLETE_BATCH_CACHE_CONTROL
    } else {
        "no-cache"
    };
    if !metadata {
        if let Some(wire) = tile_dir.and_then(|dir| tile_atlas::batch(dir, &bytes)) {
            http_asset::respond_gzip_with_cache_control(req, wire, tile_atlas::MIME, cache_control);
            return;
        }
    }
    let version = http_asset::digest(&bytes);
    let body = tiny_http::Response::from_data(bytes)
        .with_header(http_asset::header("X-Content-Type-Options", "nosniff"));
    http_asset::respond_with_cache_control(req, body.boxed(), mime, &version, cache_control);
}

fn rsc_manifest_path_hash(rel_path: &str) -> u64 {
    use sha2::Digest;
    let norm = rel_path
        .trim()
        .replace('\\', "/")
        .trim_start_matches('/')
        .to_ascii_lowercase();
    let digest = sha2::Sha256::digest(norm.as_bytes());
    u64::from_le_bytes(digest[..8].try_into().unwrap())
}

fn rsc_manifest_version_hash(len: u64, modified: std::time::SystemTime) -> u64 {
    use sha2::Digest;
    let dur = modified
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let mut h = sha2::Sha256::new();
    h.update(len.to_le_bytes());
    h.update(dur.as_secs().to_le_bytes());
    h.update(dur.subsec_nanos().to_le_bytes());
    let digest = h.finalize();
    let v = u64::from_le_bytes(digest[..8].try_into().unwrap());
    if v == 0 { 1 } else { v }
}

fn rsc_manifest_skip_dir(name: &str, depth: usize) -> bool {
    if name.is_empty() || name.starts_with('.') {
        return true;
    }
    if matches!(
        name,
        "node_modules" | "target" | "dmrun-cache" | "__pycache__"
    ) {
        return true;
    }
    depth == 0 && name.eq_ignore_ascii_case("data")
}

fn build_rsc_manifest(root: &Path) -> (Arc<[u8]>, String) {
    let mut entries: std::collections::BTreeMap<u64, u64> = std::collections::BTreeMap::new();
    let canon_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut stack: Vec<(PathBuf, String, usize)> = vec![(canon_root, String::new(), 0)];

    while let Some((dir, prefix, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            if entries.len() >= MAX_RSC_MANIFEST_ENTRIES {
                break;
            }
            let file_name = entry.file_name();
            let Some(name) = file_name.to_str() else {
                continue;
            };
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            let rel = if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{prefix}/{name}")
            };
            let path = entry.path();
            if ft.is_symlink() {
                // Match `safe_join(..., allow_root_links = true)`: allow top-level linked
                // resource directories, never follow nested symlinks.
                if depth > 0 || rsc_manifest_skip_dir(name, depth) {
                    continue;
                }
                let Ok(target) = path.canonicalize() else {
                    continue;
                };
                if target.is_dir() {
                    stack.push((target, rel, depth + 1));
                } else if target.is_file() && is_media(&target) {
                    if let Ok(meta) = target.metadata() {
                        if let Ok(modified) = meta.modified() {
                            insert_manifest_entry(&mut entries, &rel, meta.len(), modified);
                        }
                    }
                }
            } else if ft.is_dir() {
                if !rsc_manifest_skip_dir(name, depth) {
                    stack.push((path, rel, depth + 1));
                }
            } else if ft.is_file() && is_media(&path) {
                if let Ok(meta) = entry.metadata() {
                    if let Ok(modified) = meta.modified() {
                        insert_manifest_entry(&mut entries, &rel, meta.len(), modified);
                    }
                }
            }
        }
    }

    let mut out = Vec::with_capacity(12 + entries.len() * 16);
    out.extend_from_slice(RSC_MANIFEST_MAGIC);
    out.extend_from_slice(&RSC_MANIFEST_VERSION.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for (ph, vh) in entries {
        out.extend_from_slice(&ph.to_le_bytes());
        out.extend_from_slice(&vh.to_le_bytes());
    }
    let version = http_asset::digest(&out);
    (Arc::from(out), version)
}

fn insert_manifest_entry(
    entries: &mut std::collections::BTreeMap<u64, u64>,
    rel: &str,
    len: u64,
    modified: std::time::SystemTime,
) {
    let ph = rsc_manifest_path_hash(rel);
    let vh = rsc_manifest_version_hash(len, modified);
    entries
        .entry(ph)
        .and_modify(|prev| {
            use sha2::Digest;
            let mut h = sha2::Sha256::new();
            let (lo, hi) = if *prev <= vh { (*prev, vh) } else { (vh, *prev) };
            h.update(lo.to_le_bytes());
            h.update(hi.to_le_bytes());
            let d = h.finalize();
            let mixed = u64::from_le_bytes(d[..8].try_into().unwrap());
            *prev = if mixed == 0 { 1 } else { mixed };
        })
        .or_insert(vh);
}

fn cached_rsc_manifest(root: &Path) -> (Arc<[u8]>, String) {
    let key = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    {
        let guard = RSC_MANIFEST.lock().unwrap();
        if let Some((cached_root, bytes, version)) = guard.as_ref() {
            if cached_root == &key {
                return (Arc::clone(bytes), version.clone());
            }
        }
    }
    let (bytes, version) = build_rsc_manifest(&key);
    let mut guard = RSC_MANIFEST.lock().unwrap();
    *guard = Some((key, Arc::clone(&bytes), version.clone()));
    (bytes, version)
}

fn respond_rsc_manifest(req: tiny_http::Request, root: &Path) {
    if !matches!(req.method(), tiny_http::Method::Get | tiny_http::Method::Head) {
        let _ = req.respond(empty_cors(405).with_header(http_asset::header("Allow", "GET, HEAD")));
        return;
    }
    let (bytes, version) = cached_rsc_manifest(root);
    let body = tiny_http::Response::from_data(bytes.as_ref().to_vec())
        .with_header(http_asset::header("X-Content-Type-Options", "nosniff"));
    http_asset::respond(req, body.boxed(), RSC_MANIFEST_MIME, &version);
}

fn content_type(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "html" | "htm" => "text/html; charset=utf-8",
        "json" => "application/json",
        "txt" => "text/plain; charset=utf-8",
        "png" | "dmi" => "image/png",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "wasm" => "application/wasm",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "jpg" | "jpeg" => "image/jpeg",
        "ico" | "cur" => "image/x-icon",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "mid" | "midi" => "audio/midi",
        "mod" => "audio/x-mod",
        "xm" | "oxm" => "audio/x-xm",
        "s3m" => "audio/x-s3m",
        "it" => "audio/x-it",
        _ => "application/octet-stream",
    }
}

/// Runtime browser code (the tracker worklet, and the libopenmpt npm package).
/// Only JS/WASM and only inside a fixed directory: public code, not game data.
fn code_asset(root: &Path, rel: &str) -> Option<PathBuf> {
    let ext = rel.rsplit_once('.')?.1.to_ascii_lowercase();
    matches!(ext.as_str(), "js" | "wasm").then(|| safe_join(root, rel, false)).flatten()
}

use std::fs::File;
pub(crate) use dmrun_core::cached_file::{open_regular, CachedFile, ResourcePool};
#[cfg(test)]
use dmrun_core::cached_file::MEMORY_SNAPSHOT_LIMIT;

pub type RscCache = Arc<std::sync::Mutex<crate::fast::HashMap<String, crate::fast::HashMap<String, CachedFile>>>>;

pub enum CacheEntry {
    File(std::fs::File),
    Icon(PathBuf),
    Unpublished,
}

pub enum CacheFiles {
    World(RscCache, crate::fast::HashMap<String, String>),
    Gateway(Box<dyn Fn(&str) -> io::Result<Option<CacheEntry>> + Send>),
}

/// Refine image MIME types by magic bytes when a game publishes e.g. a PNG/JPEG/WebP under
/// an extension like `loading_screen.gif` alongside `X-Content-Type-Options: nosniff`.
fn sniff_image_content_type(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some("image/webp")
    } else if head.starts_with(b"BM") {
        Some("image/bmp")
    } else {
        None
    }
}

enum OpenedEntry {
    Body(tiny_http::ResponseBox, String, Option<&'static str>),
    Icon(PathBuf),
}

enum CacheLookup {
    Ready(OpenedEntry),
    Unpublished,
    Missing,
}

/// Open once for both the validator and the transfer. File-backed resources
/// remain streamed, including slices that share one archive descriptor.
fn published(file: CachedFile, alias: &str) -> io::Result<CacheLookup> {
    use sha2::Digest;
    let file = if let CachedFile::Path(path) = file {
        let (handle, len) = open_regular(&path)?.ok_or(io::ErrorKind::NotFound)?;
        CachedFile::archive(Arc::new(handle), 0, len)?
    } else { file };
    let mut version = match &file {
        CachedFile::Bytes(bytes) => http_asset::digest(bytes),
        CachedFile::Archive(s) => http_asset::file_version(&s.file, s.offset, s.remaining)?,
        CachedFile::Path(_) => unreachable!(),
    };
    // A browse alias is game-supplied. Only grant shared immutable caching
    // when its advertised digest actually describes the published bytes.
    if let Some(hash) = http_asset::named_hash(alias) {
        let actual = if hash.len() == 32 {
            let mut md5 = md5::Md5::new();
            io::copy(&mut file.reader()?.0, &mut md5)?;
            format!("{:x}", md5.finalize())
        } else if matches!(file, CachedFile::Bytes(_)) {
            version.clone()
        } else {
            let mut sha = sha2::Sha256::new();
            io::copy(&mut file.reader()?.0, &mut sha)?;
            format!("{:x}", sha.finalize())
        };
        if actual.eq_ignore_ascii_case(hash) { version = format!("{actual}.{version}"); }
    }
    let sniffed_mime = if content_type(alias).starts_with("image/") {
        file.reader().ok().and_then(|(mut r, _)| {
            let mut head = [0u8; 12];
            let mut n = 0;
            while n < head.len() {
                match r.read(&mut head[n..]) {
                    Ok(0) => break,
                    Ok(k) => n += k,
                    Err(_) => return None,
                }
            }
            sniff_image_content_type(&head[..n])
        })
    } else {
        None
    };
    let (reader, len) = file.reader()?;
    let body = tiny_http::Response::new(200.into(), vec![], reader, usize::try_from(len).ok(), None);
    Ok(CacheLookup::Ready(OpenedEntry::Body(body, version, sniffed_mime)))
}

impl CacheFiles {
    fn open(&self, root: &Path, raw_path: &str) -> io::Result<CacheLookup> {
        use CacheLookup::*;
        match self {
            Self::World(files, icons) => {
                let Some((scope, alias)) = raw_path.split_once('/') else { return Ok(Missing) };
                let decoded = path_decode(alias);
                let cached = {
                    let scopes = files.lock().unwrap();
                    let Some(entries) = scopes.get(scope) else { return Ok(Missing) };
                    entries.get(&decoded).or_else(|| {
                        // Some game HTML builds a path using a form encoder.
                        if alias.contains('+') { entries.get(&percent_decode(alias)) } else { None }
                    }).cloned()
                };
                if let Some(cached) = cached {
                    return published(cached, &decoded);
                }
                Ok(icons.get(&decoded).and_then(|path| game_resource(root, path))
                    .map_or(Unpublished, |path| Ready(OpenedEntry::Icon(path))))
            }
            Self::Gateway(open) => {
                let Some((scope, alias)) = raw_path.split_once('/') else {
                    return Ok(Missing);
                };
                let decoded_alias = path_decode(alias);
                let decoded_path = format!("{scope}/{decoded_alias}");
                let first = open(&decoded_path)?;
                let resolved = match first {
                    Some(CacheEntry::File(file)) => Some((CacheEntry::File(file), decoded_alias)),
                    Some(CacheEntry::Icon(path)) => Some((CacheEntry::Icon(path), decoded_alias)),
                    other => {
                        if alias.contains('+') {
                            let form_alias = percent_decode(alias);
                            let form_path = format!("{scope}/{form_alias}");
                            match open(&form_path)? {
                                Some(CacheEntry::File(file)) => Some((CacheEntry::File(file), form_alias)),
                                Some(CacheEntry::Icon(path)) => Some((CacheEntry::Icon(path), form_alias)),
                                Some(CacheEntry::Unpublished) => return Ok(Unpublished),
                                None => {
                                    return Ok(if matches!(other, Some(CacheEntry::Unpublished)) {
                                        Unpublished
                                    } else {
                                        Missing
                                    });
                                }
                            }
                        } else {
                            return Ok(if matches!(other, Some(CacheEntry::Unpublished)) {
                                Unpublished
                            } else {
                                Missing
                            });
                        }
                    }
                };
                match resolved {
                    Some((CacheEntry::File(file), alias_name)) => {
                        let len = file.metadata()?.len();
                        published(CachedFile::archive(Arc::new(file), 0, len)?, &alias_name)
                    }
                    Some((CacheEntry::Icon(path), _)) => Ok(Ready(OpenedEntry::Icon(path))),
                    _ => Ok(Missing),
                }
            }
        }
    }
}

struct PendingCacheRequest {
    request: tiny_http::Request,
    path: String,
    deadline: Instant,
}

const CACHE_POLL: Duration = Duration::from_millis(25);
const CACHE_WAIT: Duration = Duration::from_secs(5);
const MAX_PENDING_CACHE_REQUESTS: usize = 512;

fn waits_for_browser_resource(request: &tiny_http::Request) -> bool {
    // The page can be displayed before a sleeping DM proc publishes its
    // resources. XHR probes and navigations check what has arrived so far.
    request.method() == &tiny_http::Method::Get && request.headers().iter().any(|h|
        h.field.equiv("Sec-Fetch-Dest") && matches!(h.value.as_str(),
            "audio" | "font" | "image" | "script" | "style" | "track" | "video"))
}

fn respond_cache(
    req: tiny_http::Request, path: &str, result: io::Result<CacheLookup>,
    frames: &std::sync::mpsc::SyncSender<(tiny_http::Request, PathBuf)>,
    assets: &http_asset::Workers, trace: bool,
) {
    let status = match result {
        Ok(CacheLookup::Ready(OpenedEntry::Body(body, version, sniffed_mime))) => {
            // Published browse assets may include HTML and script. Direct
            // navigation to them must use an opaque origin.
            let response = body
                .with_header(tiny_http::Header::from_bytes("Content-Security-Policy", "sandbox allow-scripts").unwrap())
                .with_header(tiny_http::Header::from_bytes("X-Content-Type-Options", "nosniff").unwrap());
            let mime = sniffed_mime.unwrap_or_else(|| content_type(&path_decode(path)));
            assets.submit(req, move |req| http_asset::respond(req, response, mime, &version));
            return;
        }
        Ok(CacheLookup::Ready(OpenedEntry::Icon(path))) => {
            let Err(TrySendError::Full((req, _)) | TrySendError::Disconnected((req, _))) = frames.try_send((req, path)) else { return };
            respond_cache_error(req, 503, trace);
            return;
        }
        Ok(CacheLookup::Unpublished) if req.url().split_once('?')
            .is_some_and(|(_, query)| query.split('&').any(|part| part == "__dmrun_cache_xhr=1")) => {
            // A local cache probe may run before any file has been written.
            // The iframe bridge exposes this empty transport response as a cache miss.
            let _ = req.respond(empty_cors(204).with_header(tiny_http::Header::from_bytes("Cache-Control", "no-store").unwrap()));
            return;
        }
        Ok(CacheLookup::Unpublished | CacheLookup::Missing) => 404,
        Err(e) if e.kind() == io::ErrorKind::NotFound => 404,
        Err(_) => 500,
    };
    respond_cache_error(req, status, trace);
}

fn respond_cache_error(req: tiny_http::Request, status: u16, trace: bool) {
    if trace {
        eprintln!("[http-cache-error] {}", serde_json::json!({"status": status, "path": req.url()}));
    }
    let _ = req.respond(empty_cors(status)
        .with_header(tiny_http::Header::from_bytes("Cache-Control", "no-store").unwrap()));
}
/// What the login page shows before connecting (server name, players online),
/// refreshed by the tick loop.
pub type ServerStatus = std::sync::Arc<std::sync::Mutex<String>>;

/// Maximum number of rotating server hero banners accepted per server.
pub(crate) const MAX_SERVER_BANNERS: usize = 12;

/// Split a comma/newline-separated list of banner URLs into trimmed non-empty strings.
pub(crate) fn parse_banner_url_list(raw: &str) -> Vec<String> {
    raw.split([',', '\n', '\r'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Deduplicate and normalize optional primary `banner_url` + optional `banner_urls` list.
///
/// Preserves order with `primary` first, caps at [`MAX_SERVER_BANNERS`], and populates
/// `banner_url` from the first entry when only `banner_urls` is supplied. Returns an empty
/// `banner_urls` vector when zero or one unique URL is configured so single-banner servers
/// keep identical wire payloads.
pub(crate) fn normalize_banner_urls(
    primary: Option<String>,
    urls: Vec<String>,
) -> (Option<String>, Vec<String>) {
    let mut combined: Vec<String> = Vec::new();
    let mut push_unique = |raw: String| {
        let trimmed = raw.trim();
        if trimmed.is_empty() || combined.len() >= MAX_SERVER_BANNERS {
            return;
        }
        if !combined.iter().any(|existing| existing == trimmed) {
            combined.push(trimmed.to_owned());
        }
    };
    if let Some(first) = primary {
        push_unique(first);
    }
    for url in urls {
        push_unique(url);
    }
    let first = combined.first().cloned();
    let list = if combined.len() > 1 { combined } else { Vec::new() };
    (first, list)
}

fn current_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Validate an externally-reachable `http://` or `https://` URL without embedded credentials.
pub(crate) fn validate_public_http_url(raw: &str, label: &str) -> anyhow::Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 512
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
        || !(trimmed.starts_with("http://") || trimmed.starts_with("https://"))
    {
        anyhow::bail!("invalid {label} '{trimmed}' (expected http:// or https:// URL)");
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|e| anyhow::anyhow!("invalid {label} '{trimmed}': {e}"))?;
    if !parsed.has_host() || !parsed.username().is_empty() || parsed.password().is_some() {
        anyhow::bail!("invalid {label} '{trimmed}' (must have a host and no credentials)");
    }
    Ok(parsed.to_string())
}

fn clean_branding_text(raw: &str, field: &str, max_chars: usize) -> Result<Option<String>, String> {
    if raw.chars().any(char::is_control) {
        return Err(format!("{field} must not contain control characters"));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > max_chars {
        return Err(format!(
            "{field} exceeds maximum length of {max_chars} characters"
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

/// Shared live branding state read by `/`, `/status`, `/admin/branding`, and Hub heartbeats.
pub(crate) type LiveServerBranding = Arc<std::sync::RwLock<ServerBranding>>;

/// Partial hot-update payload accepted by `POST /admin/branding`.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct ServerBrandingPatch {
    pub name: Option<String>,
    pub tagline: Option<String>,
    pub banner_url: Option<String>,
    pub banner_urls: Option<Vec<String>>,
    pub banner_rotate_secs: Option<u64>,
    pub codebase: Option<String>,
    pub language: Option<String>,
    pub tags: Option<Vec<String>>,
}

/// Optional self-describing community branding fields merged into `GET /status`
/// when configured via CLI, `DMRUN_SERVER_*` environment variables, `dmrun.toml`,
/// or live `POST /admin/branding` updates.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ServerBranding {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tagline: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub banner_url: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub banner_urls: Vec<String>,
    #[serde(skip)]
    pub banner_rotate_secs: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codebase: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

impl ServerBranding {
    pub(crate) fn from_env() -> Self {
        Self::from_env_and_cli(None)
    }

    pub(crate) fn from_env_and_cli(cli_server_name: Option<&str>) -> Self {
        let mut branding =
            Self::from_lookup_with_cli(cli_server_name, |name| crate::settings::env_var(name).ok());
        if let Some(fallback) = TOML_SERVER_BRANDING.get() {
            branding.merge_fallback(fallback);
        }
        branding
    }

    pub(crate) fn merge_fallback(&mut self, fallback: &Self) {
        if self.name.is_none() {
            self.name = fallback.name.clone();
        }
        if self.tagline.is_none() {
            self.tagline = fallback.tagline.clone();
        }
        if self.banner_url.is_none() && self.banner_urls.is_empty() {
            self.banner_url = fallback.banner_url.clone();
            self.banner_urls = fallback.banner_urls.clone();
        }
        if self.banner_rotate_secs.is_none() {
            self.banner_rotate_secs = fallback.banner_rotate_secs;
        }
        if self.codebase.is_none() {
            self.codebase = fallback.codebase.clone();
        }
        if self.language.is_none() {
            self.language = fallback.language.clone();
        }
        if self.tags.is_empty() && !fallback.tags.is_empty() {
            self.tags = fallback.tags.clone();
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn from_lookup(lookup: impl FnMut(&str) -> Option<String>) -> Self {
        Self::from_lookup_with_cli(None, lookup)
    }

    pub(crate) fn from_lookup_with_cli(
        cli_server_name: Option<&str>,
        mut lookup: impl FnMut(&str) -> Option<String>,
    ) -> Self {
        let non_empty = |val: Option<String>| {
            val.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
        };
        let cli_name = cli_server_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let tags = lookup("DMRUN_SERVER_TAGS")
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let raw_banner_urls = lookup("DMRUN_SERVER_BANNER_URLS")
            .map(|raw| parse_banner_url_list(&raw))
            .unwrap_or_default();
        let (banner_url, banner_urls) =
            normalize_banner_urls(non_empty(lookup("DMRUN_SERVER_BANNER_URL")), raw_banner_urls);
        let banner_rotate_secs = non_empty(lookup("DMRUN_SERVER_BANNER_ROTATE_SECS"))
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&n| n > 0);
        Self {
            name: cli_name.or_else(|| non_empty(lookup("DMRUN_SERVER_NAME"))),
            tagline: non_empty(lookup("DMRUN_SERVER_TAGLINE")),
            banner_url,
            banner_urls,
            banner_rotate_secs,
            codebase: non_empty(lookup("DMRUN_SERVER_CODEBASE")),
            language: non_empty(lookup("DMRUN_SERVER_LANGUAGE")),
            tags,
        }
    }

    pub(crate) fn apply_patch(&mut self, patch: ServerBrandingPatch) -> Result<(), String> {
        let mut next = self.clone();
        if let Some(raw) = patch.name {
            next.name = clean_branding_text(&raw, "name", 128)?;
        }
        if let Some(raw) = patch.tagline {
            next.tagline = clean_branding_text(&raw, "tagline", 240)?;
        }
        if let Some(raw) = patch.codebase {
            next.codebase = clean_branding_text(&raw, "codebase", 64)?;
        }
        if let Some(raw) = patch.language {
            next.language = clean_branding_text(&raw, "language", 32)?;
        }
        if let Some(raw_tags) = patch.tags {
            let mut cleaned: Vec<String> = Vec::new();
            for raw in raw_tags {
                if raw.chars().any(char::is_control) {
                    return Err("tags must not contain control characters".into());
                }
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if trimmed.chars().count() > 32 {
                    return Err("each tag exceeds maximum length of 32 characters".into());
                }
                if !cleaned.iter().any(|existing| existing == trimmed) {
                    if cleaned.len() >= 12 {
                        return Err("tags may contain at most 12 items".into());
                    }
                    cleaned.push(trimmed.to_owned());
                }
            }
            next.tags = cleaned;
        }
        match (patch.banner_url, patch.banner_urls) {
            (primary_opt, Some(list)) => {
                let primary = match primary_opt {
                    Some(raw) => {
                        let trimmed = raw.trim();
                        if trimmed.is_empty() {
                            None
                        } else {
                            Some(
                                validate_public_http_url(trimmed, "banner_url")
                                    .map_err(|e| e.to_string())?,
                            )
                        }
                    }
                    None => None,
                };
                let mut validated = Vec::with_capacity(list.len());
                for raw in list {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    validated.push(
                        validate_public_http_url(trimmed, "banner_urls")
                            .map_err(|e| e.to_string())?,
                    );
                }
                let (banner_url, banner_urls) = normalize_banner_urls(primary, validated);
                next.banner_url = banner_url;
                next.banner_urls = banner_urls;
            }
            (Some(raw), None) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    next.banner_url = None;
                    next.banner_urls.clear();
                } else {
                    let validated = validate_public_http_url(trimmed, "banner_url")
                        .map_err(|e| e.to_string())?;
                    next.banner_url = Some(validated);
                    next.banner_urls.clear();
                }
            }
            (None, None) => {}
        }
        if let Some(secs) = patch.banner_rotate_secs {
            next.banner_rotate_secs = (secs > 0).then_some(secs);
        }
        *self = next;
        Ok(())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.tagline.is_none()
            && self.banner_url.is_none()
            && self.banner_urls.is_empty()
            && self.codebase.is_none()
            && self.language.is_none()
            && self.tags.is_empty()
    }

    pub(crate) fn active_banner_url_at(&self, unix_secs: u64) -> Option<&str> {
        if self.banner_urls.len() > 1 {
            if let Some(rotate) = self.banner_rotate_secs.filter(|&n| n > 0) {
                let idx = ((unix_secs / rotate) as usize) % self.banner_urls.len();
                return Some(self.banner_urls[idx].as_str());
            }
        }
        self.banner_url.as_deref()
    }

    pub(crate) fn active_banner_url(&self) -> Option<&str> {
        self.active_banner_url_at(current_unix_secs())
    }

    pub(crate) fn apply(&self, data: &mut serde_json::Value) {
        self.apply_at(data, current_unix_secs());
    }

    pub(crate) fn apply_at(&self, data: &mut serde_json::Value, unix_secs: u64) {
        if self.is_empty() {
            return;
        }
        if let (Some(dst), Ok(serde_json::Value::Object(fields))) =
            (data.as_object_mut(), serde_json::to_value(self))
        {
            for (k, v) in fields {
                dst.insert(k, v);
            }
            if let Some(active) = self.active_banner_url_at(unix_secs) {
                dst.insert("banner_url".into(), serde_json::Value::String(active.to_owned()));
            }
        }
    }
}

static TOML_SERVER_BRANDING: std::sync::OnceLock<ServerBranding> = std::sync::OnceLock::new();

pub(crate) fn set_toml_server_branding(branding: ServerBranding) {
    if !branding.is_empty() {
        let _ = TOML_SERVER_BRANDING.set(branding);
    }
}

mod hub_sync;
pub use hub_sync::*;

/// BYOND 516 can call world.Export() over HTTP when the encrypted world
/// protocol is unavailable. The world's own Topic() checks still decide
/// whether the request is authorized; the transport adds no trust.
fn respond_http_topic(req: tiny_http::Request, events: Sender<NetEvent>) {
    let query = req.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
    let address = http_address(&req, req.remote_addr().map(|addr| addr.ip())).to_string();
    let (reply, rx) = channel();
    let query = crate::byond::IncomingTopic { query, ..Default::default() };
    let result = events.send(NetEvent::Topic { query, address, reply: TopicReply(reply) })
        .ok()
        .and_then(|_| rx.recv_timeout(std::time::Duration::from_secs(30)).ok());
    let body = match result {
        Some(TopicAction::Done(crate::byond::TopicResult::Text(text))) => text,
        Some(TopicAction::Done(crate::byond::TopicResult::Number(n))) => n.to_string().into_bytes(),
        _ => Vec::new(),
    };
    let response = tiny_http::Response::from_data(body)
        .with_header(tiny_http::Header::from_bytes("Content-Type", "text/plain; charset=utf-8").unwrap())
        .with_status_code(200);
    let _ = req.respond(response);
}

pub(super) fn empty_cors(status: u16) -> tiny_http::Response<std::io::Empty> {
    tiny_http::Response::empty(status)
        .with_header(tiny_http::Header::from_bytes("Access-Control-Allow-Origin", "*").unwrap())
}

fn auth_response(req: tiny_http::Request, status: u16, body: serde_json::Value) {
    let response = tiny_http::Response::from_string(body.to_string()).with_status_code(status)
        .with_header(http_asset::header("Content-Type","application/json"))
        .with_header(http_asset::header("Cache-Control","no-store"))
        .with_header(http_asset::header("X-Content-Type-Options","nosniff"));
    let response = if status == 503 {response.with_header(http_asset::header("Retry-After","1"))} else {response};
    let _ = req.respond(response);
}

/// Lifecycle phase reported by `/readyz`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ProbePhase {
    Booting = 0,
    Ready = 1,
    ShuttingDown = 2,
}

/// Liveness and readiness state with lock-free reads for `/healthz` and `/readyz`.
pub struct ProbeState {
    started_at: Instant,
    phase: AtomicU8,
    players: AtomicU64,
    tick: AtomicU64,
    tick_lag_us: AtomicU64,
    hub_stop: std::sync::Mutex<Option<std::sync::Weak<HubStop>>>,
}

impl ProbeState {
    pub fn new() -> Self {
        Self {
            started_at: Instant::now(),
            phase: AtomicU8::new(ProbePhase::Booting as u8),
            players: AtomicU64::new(0),
            tick: AtomicU64::new(0),
            tick_lag_us: AtomicU64::new(100_000),
            hub_stop: std::sync::Mutex::new(None),
        }
    }

    pub fn reset_for_new_round(&self){self.set_booting();self.update_tick(0,0,100.0);}
    pub fn set_booting(&self) {
        self.phase.store(ProbePhase::Booting as u8, Ordering::Release);
    }

    pub fn set_ready(&self, players: u64, tick: u64, tick_lag_ms: f64) {
        self.update_tick(players, tick, tick_lag_ms);
        self.phase.store(ProbePhase::Ready as u8, Ordering::Release);
    }

    #[inline]
    pub fn update_tick(&self, players: u64, tick: u64, tick_lag_ms: f64) {
        self.players.store(players, Ordering::Relaxed);
        self.tick.store(tick, Ordering::Relaxed);
        let us = (tick_lag_ms.max(0.0) * 1000.0).round() as u64;
        self.tick_lag_us.store(us, Ordering::Relaxed);
    }

    pub fn set_shutting_down(&self) {
        self.phase
            .store(ProbePhase::ShuttingDown as u8, Ordering::Release);
        // exec skips Drop. Wake the old round's workers in the existing
        // reboot notice interval. Never make a restart wait on a remote Hub.
        let stop = self.hub_stop.lock().unwrap().take().and_then(|weak| weak.upgrade());
        if let Some(stop) = stop {
            HubHeartbeatHandle::request_stop(&stop);
        }
    }

    pub fn notify_hub_refresh(&self) -> bool {
        let stop = self
            .hub_stop
            .lock()
            .unwrap()
            .as_ref()
            .and_then(std::sync::Weak::upgrade);
        if let Some(stop) = stop {
            HubHeartbeatHandle::request_refresh(&stop);
            true
        } else {
            false
        }
    }

    pub fn phase(&self) -> ProbePhase {
        match self.phase.load(Ordering::Acquire) {
            1 => ProbePhase::Ready,
            2 => ProbePhase::ShuttingDown,
            _ => ProbePhase::Booting,
        }
    }

    pub fn healthz_json(&self) -> serde_json::Value {
        let uptime_secs = (self.started_at.elapsed().as_secs_f64() * 1000.0).round() / 1000.0;
        let mut body = serde_json::json!({
            "status": "ok",
            "pid": std::process::id(),
            "uptime_secs": uptime_secs,
            "boot": crate::BOOT_TIME.load(std::sync::atomic::Ordering::Acquire),
        });
        if let Some(deployment) = crate::rollout::status() {
            body["deployment"] = deployment;
        }
        body
    }

    pub fn readyz_payload(&self, shutdown_requested: bool) -> (u16, serde_json::Value) {
        let phase = if shutdown_requested {
            ProbePhase::ShuttingDown
        } else {
            self.phase()
        };
        match phase {
            ProbePhase::Ready if admission::verifying() => (
                503,
                serde_json::json!({
                    "ready": false, "phase": "verifying",
                    "players": self.players.load(Ordering::Relaxed),
                    "tick": self.tick.load(Ordering::Relaxed),
                }),
            ),
            ProbePhase::Ready => {
                let lag_ms =
                    (self.tick_lag_us.load(Ordering::Relaxed) as f64 / 1000.0 * 100.0).round()
                        / 100.0;
                (
                    200,
                    serde_json::json!({
                        "ready": true,
                        "players": self.players.load(Ordering::Relaxed),
                        "tick": self.tick.load(Ordering::Relaxed),
                        "tick_lag_ms": lag_ms,
                    }),
                )
            }
            ProbePhase::Booting => (
                503,
                serde_json::json!({
                    "ready": false,
                    "phase": "booting",
                }),
            ),
            ProbePhase::ShuttingDown => (
                503,
                serde_json::json!({
                    "ready": false,
                    "phase": "shutting_down",
                }),
            ),
        }
    }
}

static PROBE: std::sync::OnceLock<ProbeState> = std::sync::OnceLock::new();

pub fn probe() -> &'static ProbeState {
    PROBE.get_or_init(ProbeState::new)
}

fn serve_probe(req: tiny_http::Request, state: &ProbeState, shutdown_requested: bool) {
    if !matches!(req.method(), tiny_http::Method::Get | tiny_http::Method::Head) {
        let _ = req.respond(
            tiny_http::Response::empty(405)
                .with_header(http_asset::header("Allow", "GET, HEAD"))
                .with_header(http_asset::header("Cache-Control", "no-store")),
        );
        return;
    }
    let path = req.url().split('?').next().unwrap_or("");
    let (status, body) = match path {
        "/healthz" => (200, state.healthz_json()),
        "/readyz" => state.readyz_payload(shutdown_requested),
        _ => (404, serde_json::json!({"error": "not found"})),
    };
    auth_response(req, status, body);
}

pub(crate) fn auth_request(req: tiny_http::Request, auth: Option<&crate::auth::Auth>) {
    crate::auth::handle_http_request(req, auth, |req| {
        http_address(req, req.remote_addr().map(|a| a.ip())).to_string()
    });
}

mod http_routes;
mod replays;
pub use http_routes::spawn_http;
pub(crate) use http_routes::spawn_http_with_branding;

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn rsc_batch_serves_large_dmi_sheets_up_to_limit_and_skips_oversized() {
        let root = tempfile::tempdir().unwrap();
        // Mirror production >4 MiB DMI sheets (screen_full.dmi 6.60 MB, station_explosion.dmi 5.04 MB)
        // plus an oversized >8 MiB file that must still be skipped with len = 0.
        let screen_full_bytes = vec![0x5au8; 6_754_272];
        let explosion_bytes = vec![0x4bu8; 5_161_668];
        let huge_bytes = vec![0x3cu8; MAX_ATLAS_BATCH_BYTES + 1];
        std::fs::write(root.path().join("screen_full.dmi"), &screen_full_bytes).unwrap();
        std::fs::write(root.path().join("station_explosion.dmi"), &explosion_bytes).unwrap();
        std::fs::write(root.path().join("huge.dmi"), &huge_bytes).unwrap();

        let (single, all_present) = atlas_batch(root.path(), vec!["screen_full.dmi".into()], false);
        assert!(all_present);
        assert_eq!(single.len(), 4 + screen_full_bytes.len());
        assert_eq!(&single[..4], &(screen_full_bytes.len() as u32).to_le_bytes());
        assert_eq!(&single[4..], screen_full_bytes.as_slice());

        let (single_exp, exp_present) =
            atlas_batch(root.path(), vec!["station_explosion.dmi".into()], false);
        assert!(exp_present);
        assert_eq!(single_exp.len(), 4 + explosion_bytes.len());
        assert_eq!(&single_exp[..4], &(explosion_bytes.len() as u32).to_le_bytes());

        // Oversized (>8 MiB) member is skipped with len = 0 and marks the batch partial.
        let (mixed, mixed_present) = atlas_batch(
            root.path(),
            vec!["screen_full.dmi".into(), "huge.dmi".into()],
            false,
        );
        assert!(!mixed_present);
        assert_eq!(mixed.len(), 4 + screen_full_bytes.len() + 4);
        assert_eq!(&mixed[..4], &(screen_full_bytes.len() as u32).to_le_bytes());
        assert_eq!(&mixed[4..4 + screen_full_bytes.len()], screen_full_bytes.as_slice());
        assert_eq!(&mixed[4 + screen_full_bytes.len()..], &[0, 0, 0, 0]);

        // Two >4 MiB raw files whose combined wire size exceeds 8 MiB: first fits, second skips cleanly.
        let (over_budget, over_budget_present) = atlas_batch(
            root.path(),
            vec!["screen_full.dmi".into(), "station_explosion.dmi".into()],
            false,
        );
        assert!(!over_budget_present);
        assert_eq!(over_budget.len(), 4 + screen_full_bytes.len() + 4);
        assert_eq!(&over_budget[4 + screen_full_bytes.len()..], &[0, 0, 0, 0]);
    }

    #[test]
    fn rsc_batch_caches_complete_batches_and_never_caches_partial_batches() {
        let root = tempfile::tempdir().unwrap();
        let icons = root.path().join("icons");
        std::fs::create_dir_all(&icons).unwrap();
        let png = lodepng::encode32(&[lodepng::RGBA::new(255, 0, 0, 255)], 1, 1).unwrap();
        let large_dmi = vec![0x7au8; 5 * 1024 * 1024];
        let oversized_dmi = vec![0x11u8; MAX_ATLAS_BATCH_BYTES + 1];
        std::fs::write(icons.join("present.dmi"), &png).unwrap();
        std::fs::write(icons.join("large.dmi"), &large_dmi).unwrap();
        std::fs::write(icons.join("oversized.dmi"), &oversized_dmi).unwrap();

        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let root_path = root.path().to_path_buf();
        let worker = thread::spawn(move || {
            for req in listener.incoming_requests().take(6) {
                let is_meta = req.url().starts_with("/meta-batch");
                respond_batch(req, &root_path, is_meta, None);
            }
        });
        let call = |url: &str, inm: Option<&str>| {
            let mut req = ureq::get(&format!("http://{addr}{url}"))
                .set("Accept", "application/vnd.dmrun.atlas-batch, image/webp");
            if let Some(etag) = inm {
                req = req.set("If-None-Match", etag);
            }
            let resp = match req.call() {
                Ok(r) | Err(ureq::Error::Status(_, r)) => r,
                Err(e) => panic!("{e}"),
            };
            let status = resp.status();
            let cache_control = resp.header("Cache-Control").map(str::to_owned);
            let vary = resp.header("Vary").map(str::to_owned);
            let etag = resp.header("ETag").map(str::to_owned);
            let mut body = Vec::new();
            resp.into_reader().read_to_end(&mut body).unwrap();
            (status, cache_control, vary, etag, body)
        };

        // 1. Complete /rsc-batch (including a >4 MiB DMI) gets proxy-cacheable Cache-Control + Vary.
        let (status, cc, vary, etag, body) =
            call("/rsc-batch?path=icons/present.dmi&path=icons/large.dmi", None);
        assert_eq!(status, 200);
        assert_eq!(cc.as_deref(), Some(http_asset::COMPLETE_BATCH_CACHE_CONTROL));
        assert_eq!(vary.as_deref(), Some("Accept, Accept-Encoding"));
        let etag = etag.expect("ETag header");
        assert_eq!(body.len(), 4 + png.len() + 4 + large_dmi.len());

        // 2. Conditional GET with matching ETag returns 304 Not Modified and preserves headers.
        let (status, cc, vary, etag2, body) =
            call("/rsc-batch?path=icons/present.dmi&path=icons/large.dmi", Some(&etag));
        assert_eq!(status, 304);
        assert_eq!(cc.as_deref(), Some(http_asset::COMPLETE_BATCH_CACHE_CONTROL));
        assert_eq!(vary.as_deref(), Some("Accept, Accept-Encoding"));
        assert_eq!(etag2.as_deref(), Some(etag.as_str()));
        assert!(body.is_empty());

        // 3. Partial /rsc-batch (missing path -> len = 0) MUST stay no-cache.
        let (status, cc, vary, _, body) =
            call("/rsc-batch?path=icons/present.dmi&path=icons/missing.dmi", None);
        assert_eq!(status, 200);
        assert_eq!(cc.as_deref(), Some("no-cache"));
        assert_eq!(vary.as_deref(), Some("Accept, Accept-Encoding"));
        assert_eq!(&body[4 + png.len()..], &[0, 0, 0, 0]);

        // 4. Partial /rsc-batch (oversized >8 MiB member -> len = 0) MUST stay no-cache.
        let (status, cc, vary, _, body) =
            call("/rsc-batch?path=icons/present.dmi&path=icons/oversized.dmi", None);
        assert_eq!(status, 200);
        assert_eq!(cc.as_deref(), Some("no-cache"));
        assert_eq!(vary.as_deref(), Some("Accept, Accept-Encoding"));
        assert_eq!(&body[4 + png.len()..], &[0, 0, 0, 0]);

        // 5. Complete /meta-batch is proxy-cacheable, partial /meta-batch stays no-cache.
        let (status, cc, _, _, _) = call("/meta-batch?path=icons/present.dmi", None);
        assert_eq!(status, 200);
        assert_eq!(cc.as_deref(), Some(http_asset::COMPLETE_BATCH_CACHE_CONTROL));

        let (status, cc, _, _, _) =
            call("/meta-batch?path=icons/present.dmi&path=icons/missing.dmi", None);
        assert_eq!(status, 200);
        assert_eq!(cc.as_deref(), Some("no-cache"));

        worker.join().unwrap();
    }

    #[test]
    fn rsc_batch_resolves_gags_percent_encoded_hash_filenames() {
        let root = tempfile::tempdir().unwrap();
        let gags_dir = root.path().join("data").join("dmrun-rsc");
        std::fs::create_dir_all(&gags_dir).unwrap();
        let filename = "0004b6cb-gags-tablet-#4C76C8#FFE243.dmi";
        let rel = format!("data/dmrun-rsc/{filename}");
        let payload = b"synthetic-gags-dmi-payload".to_vec();
        std::fs::write(gags_dir.join(filename), &payload).unwrap();

        let query_plain_slash =
            "path=data/dmrun-rsc/0004b6cb-gags-tablet-%234C76C8%23FFE243.dmi";
        let query_encoded_slash =
            "path=data%2Fdmrun-rsc%2F0004b6cb-gags-tablet-%234C76C8%23FFE243.dmi";
        assert_eq!(batch_paths(query_plain_slash, MAX_ATLAS_PATHS), Ok(vec![rel.clone()]));
        assert_eq!(batch_paths(query_encoded_slash, MAX_ATLAS_PATHS), Ok(vec![rel]));

        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let root_path = root.path().to_path_buf();
        let worker = thread::spawn(move || {
            for req in listener.incoming_requests().take(2) {
                respond_batch(req, &root_path, false, None);
            }
        });
        for query in [query_plain_slash, query_encoded_slash] {
            let resp = ureq::get(&format!("http://{addr}/rsc-batch?{query}")).call().unwrap();
            assert_eq!(resp.status(), 200);
            assert_eq!(
                resp.header("Cache-Control"),
                Some(http_asset::COMPLETE_BATCH_CACHE_CONTROL)
            );
            assert_eq!(resp.header("Vary"), Some("Accept, Accept-Encoding"));
            let mut body = Vec::new();
            resp.into_reader().read_to_end(&mut body).unwrap();
            assert_eq!(body.len(), 4 + payload.len());
            assert_eq!(&body[..4], &(payload.len() as u32).to_le_bytes());
            assert_eq!(&body[4..], payload.as_slice());
        }
        worker.join().unwrap();
    }

    #[test]
    fn raw_pixels_preserve_low_alpha_color_channels() {
        let path = std::env::temp_dir().join(format!("dmrun-raw-pixels-{}.png", std::process::id()));
        lodepng::encode32_file(&path, &[lodepng::RGBA::new(246, 17, 31, 9)], 1, 1).unwrap();
        assert_eq!(raw_rgba(&path).unwrap(), [1, 0, 0, 0, 1, 0, 0, 0, 246, 17, 31, 9]);
        let metadata: serde_json::Value = serde_json::from_str(&dmi_meta(&path).unwrap()).unwrap();
        assert_eq!(metadata, serde_json::json!({
            "w": 1, "h": 1, "cols": 1, "states": {
                "": {"o": 0, "d": 1, "f": 1, "delays": [], "loop": 0, "rewind": false, "movement": false}
            }
        }));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn dmi_metadata_exports_timing_and_prefers_the_standing_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("animation.dmi");
        let mut encoder = lodepng::Encoder::new();
        encoder.info_png_mut().add_text("Description", "\
# BEGIN DMI
version = 4.0
    width = 1
    height = 1
state = \"looping\"
    frames = 2
state = \"once\"
    loop = 1
    frames = 2
state = \"twice\"
    movement = 1
    frames = 2
state = \"twice\"
    frames = 3
    loop = 2
    rewind = 1
    delay = 1,2,0.5
state = \"walking\"
    movement = 1
    frames = 2
# END DMI
").unwrap();
        let pixel = lodepng::RGBA::new(255, 255, 255, 255);
        std::fs::write(&path, encoder.encode(&[pixel; 11], 11, 1).unwrap()).unwrap();
        let meta: serde_json::Value = serde_json::from_str(&dmi_meta(&path).unwrap()).unwrap();
        assert_eq!(meta["states"]["looping"]["loop"], 0);
        assert_eq!(meta["states"]["once"]["loop"], 1);
        assert_eq!(meta["states"]["twice"], serde_json::json!({
            "o": 6, "d": 1, "f": 3, "loop": 2, "rewind": true, "movement": false, "delays": [1.0, 2.0, 0.5]
        }));
        assert_eq!(meta["states"]["walking"]["movement"], true);
        let (batch_bytes, all_present) = meta_batch(dir.path(), vec!["animation.dmi".into()]);
        assert!(all_present);
        let batch: serde_json::Value = serde_json::from_slice(&batch_bytes).unwrap();
        assert_eq!(batch, serde_json::json!({"animation.dmi": meta}));
    }

    #[test]
    fn dmi_metadata_publishes_unescaped_state_names() {
        let mut encoder = lodepng::Encoder::new();
        encoder.info_png_mut().add_text("Description", r#"# BEGIN DMI
version = 4.0
    width = 1
    height = 1
state = "q\"q"
state = "b\\b"
# END DMI
"#).unwrap();
        let bytes = encoder.encode(&[lodepng::RGBA::new(255, 255, 255, 255); 2], 2, 1).unwrap();
        let meta: serde_json::Value = serde_json::from_str(&dmi_meta_bytes(&bytes).unwrap()).unwrap();
        assert_eq!(meta["states"][r#"q"q"#]["o"], 0);
        assert_eq!(meta["states"][r"b\b"]["o"], 1);
    }

    #[test]
    fn scoped_cache_prefers_literal_plus_over_form_encoded_space() {
        let dir = tempfile::tempdir().unwrap();
        let files = RscCache::default();
        let cache = CacheFiles::World(files.clone(), Default::default());
        for (name, contents) in [("a b.css", "space"), ("a+b.css", "plus"), ("c d.css", "legacy")] {
            let file = dir.path().join(name);
            std::fs::write(&file, contents).unwrap();
            files.lock().unwrap().entry("session".to_owned()).or_default().insert(name.to_owned(), file.into());
        }
        for (alias, expected) in [("a+b.css", "plus"), ("a%2Bb.css", "plus"),
                                  ("a%20b.css", "space"), ("c+d.css", "legacy")] {
            let CacheLookup::Ready(OpenedEntry::Body(body, _, _)) = cache.open(dir.path(), &format!("session/{alias}")).unwrap() else { panic!("missing alias") };
            assert_eq!(std::io::read_to_string(body.into_reader()).unwrap(), expected);
        }
        assert!(matches!(cache.open(dir.path(), "other/a+b.css"), Ok(CacheLookup::Missing)));
    }

    #[test]
    fn gateway_cache_returns_unpublished_and_supports_plus_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let mut entries = std::collections::HashMap::<String, PathBuf>::new();
        for (name, contents) in [("a b.css", "space"), ("a+b.css", "plus"), ("c d.css", "legacy")] {
            let file = dir.path().join(name);
            std::fs::write(&file, contents).unwrap();
            entries.insert(name.to_owned(), file);
        }
        let cache = CacheFiles::Gateway(Box::new(move |path| {
            let Some((scope, alias)) = path.split_once('/') else {
                return Ok(None);
            };
            if scope != "session" {
                return Ok(None);
            }
            match entries.get(alias) {
                Some(p) => Ok(Some(CacheEntry::File(std::fs::File::open(p)?))),
                None => Ok(Some(CacheEntry::Unpublished)),
            }
        }));

        // Published aliases match World semantics including literal '+' precedence and '+'->' ' fallback.
        for (alias, expected) in [
            ("a+b.css", "plus"),
            ("a%2Bb.css", "plus"),
            ("a%20b.css", "space"),
            ("c+d.css", "legacy"),
        ] {
            let CacheLookup::Ready(OpenedEntry::Body(body, _, _)) =
                cache.open(dir.path(), &format!("session/{alias}")).unwrap()
            else {
                panic!("missing gateway alias {alias}");
            };
            assert_eq!(std::io::read_to_string(body.into_reader()).unwrap(), expected);
        }
        // Active session with an asset not yet published returns Unpublished (enabling 5s wait & 204 XHR probe).
        assert!(matches!(
            cache.open(dir.path(), "session/tgui-bundle.js"),
            Ok(CacheLookup::Unpublished)
        ));
        assert!(matches!(
            cache.open(dir.path(), "session/pending+asset.js"),
            Ok(CacheLookup::Unpublished)
        ));
        // Unknown session or missing scope separator still returns Missing (immediate 404).
        assert!(matches!(
            cache.open(dir.path(), "unknown/tgui-bundle.js"),
            Ok(CacheLookup::Missing)
        ));
        assert!(matches!(
            cache.open(dir.path(), "no-slash"),
            Ok(CacheLookup::Missing)
        ));
    }


    #[test]
    fn game_media_checks_requested_and_resolved_extensions() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("Icon.PNG"), b"media").unwrap();
        std::fs::write(root.join("config.txt"), b"config").unwrap();
        std::fs::create_dir(root.join("directory.png")).unwrap();
        symlink(root.join("config.txt"), root.join("alias.png")).unwrap();
        symlink(root.join("Icon.PNG"), root.join("alias.txt")).unwrap();
        assert!(game_resource(root, "Icon.PNG").is_some());
        for path in ["config.txt", "alias.png", "alias.txt", "directory.png", "../Icon.PNG"] {
            assert!(game_resource(root, path).is_none(), "{path}");
        }
        for url in ["/rgba/Icon.PNG?frame=-1", "/meta/Icon.PNG?Dir=32", "/rgba/Icon.PNG?%77idth=0"] {
            assert!(selects_icon_frame(url));
        }
        assert!(!selects_icon_frame("/rgba/Icon.PNG?v=5"));
    }

    #[test]
    fn resource_links_stay_within_their_top_level_target() {
        let base = std::env::temp_dir().join(format!("dmrun-resource-path-{}", std::process::id()));
        let root = base.join("game");
        let assets = base.join("assets");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(assets.join("a+b.dmi"), b"icon").unwrap();
        std::fs::write(base.join("secret"), b"secret").unwrap();
        symlink(&assets, root.join("icons")).unwrap();
        symlink(base.join("secret"), assets.join("escape")).unwrap();
        std::fs::write(root.join("local.png"), b"local").unwrap();
        symlink(root.join("local.png"), assets.join("return.png")).unwrap();
        assert_eq!(safe_join(&root, &path_decode("icons/a%2Bb.dmi"), true), Some(assets.join("a+b.dmi").canonicalize().unwrap()));
        assert!(safe_join(&root, "icons/a+b.dmi", false).is_none());
        assert!(safe_join(&root, "icons/escape", true).is_none());
        assert!(safe_join(&root, "icons/return.png", true).is_none());
        assert!(safe_join(&root, &path_decode("icons/%2e%2e/secret"), true).is_none());
        assert!(safe_join(&root, "/etc/passwd", true).is_none());
        std::fs::remove_dir_all(base).unwrap();
    }
}

#[cfg(test)]
mod cached_file_tests {
    use super::*;

    #[test]
    fn pooled_snapshots_share_bytes_until_the_last_owner_leaves() {
        let mut pool = ResourcePool::default();
        let snapshot = || CachedFile::from(Arc::<[u8]>::from(&b"asset"[..]));
        let mut a = snapshot();
        let mut b = snapshot();
        pool.share(&mut a);
        pool.share(&mut b);
        let payload = a.read_limited(5).unwrap();
        assert!(Arc::ptr_eq(&payload, &b.read_limited(5).unwrap()));
        let weak = Arc::downgrade(&payload);
        drop((a, b, payload));
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn overlapping_http_slices_have_independent_offsets_and_lengths() {
        let contents: Vec<_> = (0..6000).map(|i| (i % 251) as u8).collect();
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&contents).unwrap();
        let file = Arc::new(file);
        let files = RscCache::default();
        let cache = CacheFiles::World(files.clone(), Default::default());
        let slices = [("A", 31, 4000), ("B", 500, 3900)];
        let start = std::sync::Barrier::new(slices.len());
        thread::scope(|threads| {
            for (scope, offset, len) in slices {
                let slice = CachedFile::archive(file.clone(), offset, len).unwrap();
                assert!(slice.read_limited(len as usize - 1).is_err());
                files.lock().unwrap().entry(scope.into()).or_default().insert("asset".into(), slice);
                let CacheLookup::Ready(OpenedEntry::Body(body, _, _)) = cache.open(Path::new("."), &format!("{scope}/asset")).unwrap() else {
                    panic!("missing scoped resource");
                };
                assert_eq!(body.data_length(), Some(len as usize));
                let mut reader = body.into_reader();
                let expected = &contents[offset as usize..(offset + len) as usize];
                let start = &start;
                threads.spawn(move || {
                    start.wait();
                    for chunk in expected.chunks(17) {
                        let mut buf = [0; 17];
                        reader.read_exact(&mut buf[..chunk.len()]).unwrap();
                        assert_eq!(&buf[..chunk.len()], chunk);
                        thread::yield_now();
                    }
                    assert_eq!(reader.read(&mut [0]).unwrap(), 0);
                });
            }
        });
        let empty = CachedFile::archive(file.clone(), contents.len() as u64, 0).unwrap();
        assert!(empty.read_limited(0).unwrap().is_empty());
        assert!(CachedFile::archive(file.clone(), u64::MAX, 1).is_err());
        let short = CachedFile::archive(file, contents.len() as u64 - 1, 2).unwrap();
        assert_eq!(short.read_limited(2).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn small_and_large_snapshots_survive_source_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("resource");
        let live = CachedFile::from(path.clone());
        for len in [0, 1, MEMORY_SNAPSHOT_LIMIT as usize, MEMORY_SNAPSHOT_LIMIT as usize + 1] {
            let data = vec![23; len];
            std::fs::write(&path, &data).unwrap();
            let snapshot = CachedFile::snapshot(&path).unwrap();
            std::fs::write(&path, b"new").unwrap();
            assert_eq!(&*live.read_limited(3).unwrap(), b"new");
            assert!(live.read_limited(2).is_err());
            std::fs::remove_file(&path).unwrap();
            assert_eq!(live.read_limited(3).unwrap_err().kind(), io::ErrorKind::NotFound);
            let read = snapshot.read_limited(len).unwrap();
            assert_eq!(&*read, &data);
            if len <= MEMORY_SNAPSHOT_LIMIT as usize {
                assert!(Arc::ptr_eq(&read, &snapshot.clone().read_limited(len).unwrap()));
            } else {
                assert!(matches!(snapshot, CachedFile::Archive(_)));
            }
        }
        assert!(CachedFile::snapshot(dir.path()).is_err());
        assert!(CachedFile::from(dir.path().to_owned()).read_limited(1).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn snapshots_and_native_reads_reject_named_pipes() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipe");
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: name is a valid, NUL-terminated path in the test directory.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        // Keep a writer present so a regression fails instead of hanging.
        let _writer = File::options().read(true).write(true).open(&path).unwrap();
        assert!(CachedFile::snapshot(&path).is_err());
        assert!(CachedFile::from(path).read_limited(32).is_err());
    }

    #[test]
    fn empty_cors_sets_wildcard_origin_header() {
        let res = empty_cors(404);
        assert_eq!(res.status_code().0, 404);
        assert!(res.headers().iter().any(|h| {
            h.field.equiv("Access-Control-Allow-Origin") && h.value.as_str() == "*"
        }));
    }
}


#[cfg(test)]
mod http_input_tests {
    use super::*;

    fn exchange(raw: &[u8], body_status: Option<u16>) -> String {
        let listener = http_listener("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = Arc::new(tiny_http::Server::from_listener(listener, None).unwrap());
        let server_for_handler = server.clone();
        let handler = body_status.map(|status| thread::spawn(move || {
            let server = server_for_handler;
            let mut request = server.recv_timeout(Duration::from_secs(2)).unwrap().unwrap();
            let mut data = String::new();
            let read = request.as_reader().read_to_string(&mut data);
            assert_eq!(read.is_ok(), status == 200);
            if read.is_ok() { assert_eq!(data, "hello"); }
            request.respond(tiny_http::Response::empty(status)).unwrap();
        }));
        let mut client = TcpStream::connect(address).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        for chunk in raw.chunks(2048) {
            if let Err(err) = client.write_all(chunk) {
                assert!(
                    matches!(
                        err.kind(),
                        io::ErrorKind::BrokenPipe
                            | io::ErrorKind::ConnectionReset
                            | io::ErrorKind::ConnectionAborted
                    ),
                    "unexpected write error: {err}"
                );
                break;
            }
        }
        let _ = client.shutdown(Shutdown::Write);
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match client.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                Err(err)
                    if !buf.is_empty()
                        && matches!(
                            err.kind(),
                            io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted
                        ) =>
                {
                    break;
                }
                Err(err) => panic!(
                    "unexpected read error ({err}) with response {:?}",
                    String::from_utf8_lossy(&buf)
                ),
            }
        }
        let response = String::from_utf8(buf).unwrap();
        if let Some(handler) = handler { handler.join().unwrap(); }
        response
    }

    #[test]
    fn http_rejects_oversized_and_malformed_requests_and_reads_valid_chunks() {
        assert!(exchange(b"POST / HTTP/1.1\r\nContent-Length: 18446744073709551615\r\n\r\n", None)
            .starts_with("HTTP/1.1 413"));
        assert!(exchange(b"POST / HTTP/1.1\r\nContent-Length: -1\r\n\r\n", None)
            .starts_with("HTTP/1.1 400"));
        let oversized_header = format!("GET / HTTP/1.1\r\nX-Fill: {}\r\n\r\n", "x".repeat(17 << 10));
        assert!(exchange(oversized_header.as_bytes(), None).starts_with("HTTP/1.1 400"));
        let head = b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n";
        for (chunks, status) in [
            (b"5;note=test\r\nhello\r\n0\r\nX-Trailer: ok\r\n\r\n".as_slice(), 200),
            (b"100001\r\n", 400),
            (b"5\r\nhe", 400),
        ] {
            let response = exchange(&[head.as_slice(), chunks].concat(), Some(status));
            assert!(response.starts_with(&format!("HTTP/1.1 {status}")), "{response}");
        }
    }
}

#[cfg(test)]
mod byond_topic_tests {
    use super::{serve_byond_topic, NetEvent};
    use crate::byond::{
        decode_response, encode_request, encode_wire_frame, encode_world_topic, read_frame,
        read_wire_frame, transfer_prefix, transfer_request, TopicResult, FILE_BLOCK_SIZE,
        RESOURCE_TRANSFER, TOPIC,
    };
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::process::Command;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn plaintext_parent_export_import_and_persistent_followup() {
        const READY: &str = "DMRUN_TEST_TOPIC_CONTROL";
        if let Ok(control) = crate::settings::env_var(READY) {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let mut ready = TcpStream::connect(control).unwrap();
            ready.write_all(&listener.local_addr().unwrap().port().to_be_bytes()).unwrap();
            let (socket, _) = listener.accept().unwrap();
            let (events, rx) = mpsc::channel();
            let net = thread::spawn(|| serve_byond_topic(socket, &[], events).unwrap());
            let NetEvent::Topic { query, address, reply } = rx.recv().unwrap() else { panic!("expected Topic") };
            assert_eq!(query.query, "offer");
            assert_eq!(address, "127.0.0.1:4321");
            assert_eq!(query.master, cfg!(target_os = "linux"));
            assert_eq!(query.keys.unwrap(), ["Alice", "Bob"]);
            let path = reply.import().recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(std::fs::read(path).unwrap(), vec![0x81; FILE_BLOCK_SIZE + 1]);
            reply.send(TopicResult::Number(1.0)).unwrap();
            let NetEvent::Topic { query, reply, .. } = rx.recv().unwrap() else { panic!("expected Topic") };
            assert!(query.file.is_none() && query.keys.is_none());
            reply.send(TopicResult::Null).unwrap();
            net.join().unwrap();
            return;
        }

        let control = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "net::byond_topic_tests::plaintext_parent_export_import_and_persistent_followup"])
            .env(READY, control.local_addr().unwrap().to_string())
            .current_dir(temp.path())
            .spawn()
            .unwrap();
        let mut port = [0; 2];
        control.accept().unwrap().0.read_exact(&mut port).unwrap();
        let mut socket = TcpStream::connect(("127.0.0.1", u16::from_be_bytes(port))).unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let bytes = vec![0x81; FILE_BLOCK_SIZE + 1];
        let id = crate::byond_resources::update_content_id(u32::MAX, &bytes);
        let offer = encode_world_topic("?offer", 4321, Some((id, bytes.len())), &["Alice".into(), "Bob".into()]).unwrap();
        socket.write_all(&encode_wire_frame(TOPIC, &offer).unwrap()).unwrap();
        for index in 0..3 {
            assert_eq!(read_wire_frame(&mut socket).unwrap(), (RESOURCE_TRANSFER, transfer_request(id, index).to_vec()));
            let mut body = transfer_prefix(id, index);
            body.extend(3u32.to_le_bytes());
            if index == 0 {
                body.push(1);
                body.extend((bytes.len() as u32).to_le_bytes());
                body.extend_from_slice(b"\0../input.bin\0\0\0");
            } else {
                let offset = (index - 1) as usize * FILE_BLOCK_SIZE;
                body.extend((offset as u32).to_le_bytes());
                body.extend(&bytes[offset..(offset + FILE_BLOCK_SIZE).min(bytes.len())]);
            }
            socket.write_all(&encode_wire_frame(RESOURCE_TRANSFER, &body).unwrap()).unwrap();
        }
        assert_eq!(decode_response(&read_frame(&mut socket).unwrap()).unwrap(), TopicResult::Number(1.0));
        socket.write_all(&encode_request("?end").unwrap()).unwrap();
        assert_eq!(decode_response(&read_frame(&mut socket).unwrap()).unwrap(), TopicResult::Null);
        drop(socket);
        assert!(child.wait().unwrap().success());
    }
}

#[cfg(test)]
mod probe_tests {
    use super::*;

    #[test]
    fn healthz_and_readyz_reflect_booting_ready_and_shutdown_lifecycle() {
        let state = Arc::new(ProbeState::new());
        let server_state = state.clone();
        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let worker = thread::spawn(move || {
            for req in listener.incoming_requests().take(6) {
                serve_probe(req, &server_state, false);
            }
        });
        let call = |method: &str, path: &str| {
            let resp = match ureq::request(method, &format!("http://{addr}{path}")).call() {
                Ok(r) | Err(ureq::Error::Status(_, r)) => r,
                Err(e) => panic!("{e}"),
            };
            let status = resp.status();
            let body = resp.into_string().unwrap();
            (status, body)
        };

        // 1. /healthz is always 200 OK even during boot.
        let (status, body) = call("GET", "/healthz");
        assert_eq!(status, 200);
        let hz: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(hz["status"], "ok");
        assert_eq!(hz["pid"], std::process::id());
        assert!(hz["uptime_secs"].as_f64().unwrap() >= 0.0);
        assert!(hz.get("boot").is_some());

        // 2. /readyz returns 503 booting before world initialization finishes.
        let (status, body) = call("GET", "/readyz");
        assert_eq!(status, 503);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap(),
            serde_json::json!({"ready": false, "phase": "booting"})
        );

        // 3. Once live & ticking, /readyz returns 200 with players, tick, tick_lag_ms.
        state.set_ready(7, 42, 50.0);
        let (status, body) = call("GET", "/readyz");
        assert_eq!(status, 200);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap(),
            serde_json::json!({"ready": true, "players": 7, "tick": 42, "tick_lag_ms": 50.0})
        );

        // 4. Subsequent tick updates reflect immediately.
        state.update_tick(12, 100, 25.0);
        let (status, body) = call("GET", "/readyz");
        assert_eq!(status, 200);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap(),
            serde_json::json!({"ready": true, "players": 12, "tick": 100, "tick_lag_ms": 25.0})
        );

        // 5. Graceful shutdown switches /readyz back to 503 shutting_down.
        state.set_shutting_down();
        let (status, body) = call("GET", "/readyz");
        assert_eq!(status, 503);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap(),
            serde_json::json!({"ready": false, "phase": "shutting_down"})
        );

        // 6. Non-GET/HEAD returns 405 Method Not Allowed.
        let (status, _) = call("POST", "/healthz");
        assert_eq!(status, 405);

        worker.join().unwrap();

        // Direct check: shutdown_requested overrides Ready immediately.
        state.set_ready(3, 10, 50.0);
        let (code, payload) = state.readyz_payload(true);
        assert_eq!(code, 503);
        assert_eq!(
            payload,
            serde_json::json!({"ready": false, "phase": "shutting_down"})
        );
    }

    #[test]
    fn ws_out_close_with_reason_tracks_browser_reason_and_preserves_channel_sentinel() {
        let browser = WsOut::test_browser();
        browser.close_with_reason("input_queue_overflow");
        assert!(browser.send(r#"{"t":"chat"}"#.into()).is_err());
        let OutSink::Browser(inner) = &browser.sink else {
            panic!("expected browser sink");
        };
        assert_eq!(inner.close_reason(), Some("input_queue_overflow"));
        assert!(matches!(
            inner.next_batch(&mut Vec::new(), 1),
            Next::Close { overloaded: false }
        ));

        let (tx, rx) = channel();
        let chan = WsOut::from_channel(tx);
        chan.close_with_reason("reboot");
        assert_eq!(rx.try_recv().unwrap(), CLOSE);
    }
}

#[cfg(test)]
mod native_queue_tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn a_view_larger_than_the_socket_queue_keeps_the_session_open() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut peer = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (socket, _) = listener.accept().unwrap();
        let (tx, rx) = NativeSender::socket_channel(Arc::new(socket));
        let tx_probe = tx.clone();
        let out = WsOut::with_native_catalog(tx, Default::default());
        let frames: Vec<_> = (0..1302u16).map(|i| (38, i.to_le_bytes().to_vec())).collect();

        assert!(out.send_native_frames(Vec::new()));
        assert!(rx.try_recv().is_err());

        assert!(out.send_native_frames(frames.clone()));
        assert!(tx_probe.queued_bytes() > 0);
        let item = rx.try_recv().unwrap();
        let WsPayload::NativeBatch(queued) = &item.payload else { panic!("expected one batch") };
        assert_eq!(*queued, frames);
        drop(item);
        assert_eq!(tx_probe.queued_bytes(), 0);
        peer.set_nonblocking(true).unwrap();
        assert_eq!(peer.read(&mut [0; 1]).unwrap_err().kind(), io::ErrorKind::WouldBlock);

        // Dropping the receiver marks the sender closed so even empty batches return false.
        drop(rx);
        assert!(!out.send_native_frames(Vec::new()));
    }

    #[test]
    fn a_burst_of_small_messages_keeps_the_session_open() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let _peer = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (tx, rx) = NativeSender::socket_channel(Arc::new(listener.accept().unwrap().0));
        let out = WsOut::with_native_catalog(tx, Default::default());
        for _ in 0..5000 { assert!(out.send_native(39, b"hello".to_vec())); }
        assert_eq!(out.queued_native_views(), 0);
        for _ in 0..3 { assert!(out.send_native_frames(vec![(38, vec![1])])); }
        assert_eq!(out.queued_native_views(), 3);
        for _ in 0..5001 { drop(rx.try_recv().unwrap()); }
        assert_eq!(out.queued_native_views(), 2);
    }

    #[test]
    fn oversized_queued_bytes_disconnect_stalled_socket_and_release_accounting() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut peer = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let (socket, _) = listener.accept().unwrap();
        let (tx, rx) = NativeSender::socket_channel_with_limit(Arc::new(socket), 256 * 1024);
        let tx_probe = tx.clone();
        let out = WsOut::with_native_catalog(tx, Default::default());

        // Queue batches until just below the byte cap.
        let chunk = || vec![(38, vec![0x5au8; 64 * 1024])];
        assert!(out.send_native_frames(chunk()));
        assert!(out.send_native_frames(chunk()));
        assert!(out.send_native_frames(chunk()));
        let peak = tx_probe.queued_bytes();
        assert!(peak > 192 * 1024 && peak <= 256 * 1024);

        // Next batch exceeds 256 KiB cap: must fail, keep queued_bytes <= cap, and shut down peer.
        assert!(!out.send_native_frames(vec![(38, vec![0x5au8; 80 * 1024])]));
        assert_eq!(tx_probe.queued_bytes(), peak);

        // Subsequent small frames must also be rejected once backpressure closed the session.
        assert!(!out.send_native(24, Vec::new()));
        assert!(!out.send_native_frames(Vec::new()));

        // Peer observes clean EOF from Shutdown::Both.
        let mut buf = [0u8; 1];
        assert_eq!(peer.read(&mut buf).unwrap(), 0);

        // Dropping the receiver with still-queued items returns queued_bytes cleanly to zero.
        drop(rx);
        assert_eq!(tx_probe.queued_bytes(), 0);
    }

    #[test]
    fn default_byte_cap_rejects_flood_of_multi_megabyte_views_without_exceeding_cap() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut peer = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let (socket, _) = listener.accept().unwrap();
        let (tx, rx) = NativeSender::socket_channel(Arc::new(socket));
        let tx_probe = tx.clone();
        let out = WsOut::with_native_catalog(tx, Default::default());

        let mut accepted = 0usize;
        for _ in 0..32 {
            let batch = vec![(38, vec![0x11u8; 1024 * 1024])];
            if out.send_native_frames(batch) {
                accepted += 1;
                assert!(tx_probe.queued_bytes() <= MAX_NATIVE_QUEUED_BYTES);
            } else {
                break;
            }
        }
        assert!(accepted >= 15 && accepted <= 16);
        assert!(tx_probe.queued_bytes() <= MAX_NATIVE_QUEUED_BYTES);
        assert_eq!(peer.read(&mut [0u8; 1]).unwrap(), 0);
        drop(rx);
        assert_eq!(tx_probe.queued_bytes(), 0);
    }
}
