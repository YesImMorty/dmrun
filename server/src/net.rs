//! Transport: plain HTTP for the client bundle and resources, WebSocket (JSON
//! messages) for the game session. Our own protocol, not BYOND's.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError, TrySendError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use tungstenite::{Error as WsError, Message};

use crate::byond_native::browser_resource::{Catalog, Event as ResourceEvent};

pub(crate) mod admission;
mod admin;
#[cfg(test)]
pub(crate) fn admin_serve_for_test(
    req: tiny_http::Request,
    admin: Option<Arc<crate::hot_reload::Admin>>,
) {
    admin::serve(req, admin, None);
}
mod deflate;
mod http_asset;
mod media_opt;
mod tile_atlas;
pub(crate) use http_asset::AssetCdn;
mod outbound;
mod view_rescue;
#[cfg(feature = "view-quic")]
pub(crate) mod view_rescue_quic;
#[cfg(feature = "view-quic")]
mod view_rescue_datagram;
use outbound::{BrowserOut, FlushedView, Kind, Next, ViewStart};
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

/// One queued outbound message: UTF-8 JSON for browsers, or a native BYOND
/// message body `(kind, body)` for a DreamSeeker session. The native transport
/// owns framing and RUNSUB encryption; the VM only produces body bytes.
#[derive(Debug)]
pub enum WsPayload {
    Json(String),
    Native(u16, Vec<u8>),
    BrowserResource(crate::byond_native::browser_resource::Event),
}

/// Where a session's outbound messages go.
#[derive(Clone)]
enum OutSink {
    Browser(Arc<BrowserOut>),
    #[cfg(test)]
    Text(Sender<String>),
    Payload(Sender<WsPayload>),
}

/// Outgoing message sender that wakes the owning browser session immediately.
#[derive(Clone)]
pub struct WsOut {
    sink: OutSink,
    native_catalog: Option<Arc<std::sync::Mutex<Catalog>>>,
    auth_verified: bool,
    supports_sight_turf: bool,
}

impl WsOut {
    pub(crate) fn auth_verified(&self) -> bool {
        self.auth_verified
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
                _ => out.send(Kind::Event, msg),
            },
            #[cfg(test)]
            OutSink::Text(tx) => tx.send(msg),
            OutSink::Payload(tx) => tx.send(WsPayload::Json(msg)).map_err(|e| match e.0 {
                WsPayload::Json(msg) => std::sync::mpsc::SendError(msg),
                _ => unreachable!("only JSON was sent"),
            }),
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
        matches!(&self.sink, OutSink::Browser(out) if out.edge_guard)
    }

    pub(crate) fn sight_shade(&self) -> bool {
        matches!(&self.sink, OutSink::Browser(out) if out.sight_shade)
    }

    /// Whether this WebSocket client negotiated `?sight_turf=1` (`EXTRA_SIGHT_TURF_OPAQUE` in DMRB).
    pub(crate) fn supports_sight_turf(&self) -> bool {
        self.supports_sight_turf
    }

    pub(crate) fn pose_deltas(&self) -> bool {
        matches!(&self.sink, OutSink::Browser(out) if out.pose_deltas)
    }

    /// Whether this WebSocket client negotiated `?view=bin` (`DMRB` v1 binary views).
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

    /// Browser/test text channel. Kept synchronous so existing tests observe
    /// queued messages immediately after the VM sends them.
    #[cfg(test)]
    pub(crate) fn from_channel(tx: Sender<String>) -> Self {
        Self { sink: OutSink::Text(tx), native_catalog: None, auth_verified: false, supports_sight_turf: false }
    }

    /// Native channel: the transport thread reads bodies and writes RUNSUB
    /// frames; JSON payloads keep the text/UI adapter behavior.
    #[cfg(test)]
    pub(crate) fn from_native_channel(tx: Sender<WsPayload>) -> Self {
        Self::with_native_catalog(tx, Default::default())
    }

    pub(crate) fn with_native_catalog(tx: Sender<WsPayload>, catalog: Arc<std::sync::Mutex<Catalog>>) -> Self {
        Self { sink: OutSink::Payload(tx), native_catalog: Some(catalog), auth_verified: false, supports_sight_turf: false }
    }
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
    Input { conn: u64, text: String },
    Disconnect { conn: u64 },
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

pub fn spawn_ws(bind: std::net::SocketAddr, events: Sender<NetEvent>, next_conn: Arc<AtomicU64>) -> anyhow::Result<()> {
    let listener = TcpListener::bind(bind)?;
    thread::Builder::new().name("dmrun-ws-accept".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let conn = next_conn.fetch_add(1, Ordering::Relaxed);
            let events = events.clone();
            if let Some(handshake) = admission::handshake() {
                let _ = thread::Builder::new()
                    .name("dmrun-ws-session".into())
                    .spawn(move || serve_ws(stream, conn, events, handshake));
            }
        }
    })?;
    Ok(())
}

const MAX_WS_INPUT: usize = 1 << 20;
const WS_FRAGMENT: usize = 16 * 1024;
const COMPRESSED_FRAGMENT: usize = 4096;

fn ws_config() -> tungstenite::protocol::WebSocketConfig {
    tungstenite::protocol::WebSocketConfig {
        write_buffer_size: WS_FRAGMENT,
        max_message_size: Some(MAX_WS_INPUT),
        max_frame_size: Some(MAX_WS_INPUT),
        ..Default::default()
    }
}

use dmrun_core::http_listener::{HANDSHAKE_TIMEOUT, WRITE_TIMEOUT};

fn reserve_ws(query: &str, address: std::net::IpAddr)
    -> Option<(Option<admission::Slot>, Option<view_rescue::AuxSlot>)>
{
    if query_param(query, "rescue") == "aux" {
        Some((None, Some(view_rescue::AuxSlot::reserve()?)))
    } else {
        Some((Some(admission::reserve(address)?), None))
    }
}

fn serve_ws(stream: TcpStream, conn: u64, events: Sender<NetEvent>, handshake: admission::Handshake) {
    if stream.set_nodelay(true).is_err()
        || stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT)).is_err()
        || stream.set_write_timeout(Some(WRITE_TIMEOUT)).is_err()
    {
        return;
    }
    let peer = stream.peer_addr().map(|a| a.ip()).ok();
    let Ok(reader_tcp) = stream.try_clone() else { return };
    let mut query = String::new();
    let mut ip = None;
    let mut slot = None;
    let tcp_ws = TcpWsStream { writer: stream, channel: None };
    let Ok(mut ws) = tungstenite::accept_hdr_with_config(tcp_ws, |req: &tungstenite::handshake::server::Request, resp| {
        query = req.uri().query().unwrap_or("").to_string();
        let forwarded = req.headers().get_all("x-forwarded-for").iter().last()
            .or_else(|| req.headers().get("x-real-ip")).and_then(|v| v.to_str().ok());
        let address = admission::address(peer, forwarded);
        slot = reserve_ws(&query, address);
        if slot.is_none() {
            return Err(tungstenite::http::Response::builder().status(429).body(Some("Player limit reached".into())).unwrap());
        }
        ip = Some(address);
        Ok(resp)
    }, Some(ws_config())) else { return };
    let Ok(shutdown_sock) = reader_tcp.try_clone() else { return };
    let (reader, worker) = spawn_reader(reader_tcp);
    ws.get_mut().channel = Some(reader);
    let Some((_player, aux)) = slot else { return; };
    drop(handshake);
    let via_quic_bridge = query_param(&query, "quic") == "1" && peer.is_some_and(|p| p.is_loopback());
    ws_session(ws, query, ip.unwrap(), conn, events, aux, via_quic_bridge);
    let _ = shutdown_sock.shutdown(Shutdown::Both);
    let _ = worker.join();
}

fn spawn_reader<R: Read + Send + 'static>(mut reader: R) -> (ChannelRead, thread::JoinHandle<()>) {
    let (tx, incoming) = std::sync::mpsc::sync_channel(32);
    let stopped = Arc::new(AtomicBool::new(false));
    let reader_stopped = stopped.clone();
    let session_thread = thread::current();
    let worker = thread::spawn(move || {
        while !reader_stopped.load(Ordering::Relaxed) {
            let mut data = vec![0; 8192];
            match reader.read(&mut data) {
                Ok(0) => break,
                Ok(n) => {
                    data.truncate(n);
                    if tx.send(Ok(data)).is_err() {
                        break;
                    }
                    session_thread.unpark();
                }
                Err(e) if matches!(e.kind(), io::ErrorKind::Interrupted | io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => continue,
                Err(e) => {
                    let _ = tx.send(Err(e));
                    break;
                }
            }
        }
        drop(tx);
        session_thread.unpark();
    });
    (ChannelRead { incoming, pending: io::Cursor::new(Vec::new()), stopped }, worker)
}

fn ws_session<S: Read + Write>(mut ws: tungstenite::WebSocket<S>, query: String,
    address: std::net::IpAddr, conn: u64, events: Sender<NetEvent>, aux: Option<view_rescue::AuxSlot>, via_quic_bridge: bool) {
    if let Some(aux) = aux {
        return view_rescue::serve(ws, address, aux, via_quic_bridge);
    }
    let _ws_metric_guard = crate::metrics::WsConnGuard::new();
    let view_param = query_param(&query, "view");
    let view_binary = matches!(view_param.as_str(), "bin" | "binary");
    let mut token = query_param(&query, "token");
    let mut watch = None;
    let mut rescue_binding = None;
    let wants_rescue = !view_binary && view_rescue::enabled() && query_param(&query, "rescue") == "main";
    let mut auth_verified = false;
    let key = if let Some(auth) = crate::auth::get() {
        let session = query_param(&query, "session");
        if !session.is_empty() { token = session; }
        let Ok(key) = auth.game_key(&token) else {
            eprintln!("[ws-close] conn={conn} key=- bin={view_binary} reason=session_expired");
            let _ = ws.send(Message::Text(r#"{"t":"denied","reason":"session_expired"}"#.into()));
            let _ = ws.close(None);
            return;
        };
        if wants_rescue { rescue_binding = Some(view_rescue::binding(&token)); }
        watch = Some((auth, std::mem::take(&mut token), key.clone(), Instant::now()+Duration::from_secs(5)));
        auth_verified = true;
        key
    } else {
        let session = query_param(&query, "session");
        let auth_token = if !session.is_empty() {
            Some(session)
        } else if token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
            Some(std::mem::take(&mut token))
        } else {
            None
        };
        if let (Some(auth), Some(auth_token)) = (crate::auth::http_service(), auth_token) {
            let Ok(key) = auth.game_key(&auth_token) else {
                eprintln!("[ws-close] conn={conn} key=- bin={view_binary} reason=session_expired");
                let _ = ws.send(Message::Text(r#"{"t":"denied","reason":"session_expired"}"#.into()));
                let _ = ws.close(None);
                return;
            };
            if wants_rescue { rescue_binding = Some(view_rescue::binding(&auth_token)); }
            token.clear();
            watch = Some((auth, auth_token, key.clone(), Instant::now()+Duration::from_secs(5)));
            auth_verified = true;
            key
        } else {
            if wants_rescue && address.is_loopback() { rescue_binding = Some(view_rescue::binding("")); }
            query_param(&query, "key")
        }
    };
    let log_key = if key.is_empty() { "-".to_string() } else { key.clone() };
    let mut codec = if query_param(&query, "compress") == "deflate" {
        match deflate::Encoder::new() {
            Ok(codec) => {
                ws.set_config(|config| config.write_buffer_size = COMPRESSED_FRAGMENT);
                Some(codec)
            }
            Err(error) => { eprintln!("[net] using text frames: {error}"); None }
        }
    } else { None };
    let mut outbound = BrowserOut::new(
        view_binary || query_param(&query, "appearances") == "cache",
        view_binary || query_param(&query, "order") == "runs",
        view_binary || query_param(&query, "layers") == "cache",
    );
    outbound.resume = query_param(&query,"resume").parse().ok();
    outbound.edge_guard = query_param(&query, "edge") == "guard";
    outbound.sight_shade = query_param(&query, "sight") == "shade";
    outbound.pose_deltas = query_param(&query, "poses") == "1"
        || (view_binary && query_param(&query, "poses") != "0");
    outbound.view_binary = view_binary;
    outbound.ws_deflate = codec.is_some();
    let supports_sight_turf = query_param(&query, "sight_turf") == "1";
    let outbound = Arc::new(outbound);
    let out = WsOut {
        sink: OutSink::Browser(outbound.clone()),
        native_catalog: None,
        auth_verified,
        supports_sight_turf,
    };
    let login = Login {
        key,
        locale: match query_param(&query, "locale") {
            l if l.is_empty() => "en".to_string(),
            l => l,
        },
        token,
        cid: query_param(&query, "cid").chars().filter(char::is_ascii_digit).take(10).collect(),
        address: address.to_string(),
        view_delta: view_param == "delta" || view_binary,
    };
    if events.send(NetEvent::Connect { conn, login, out }).is_err() {
        eprintln!("[ws-close] conn={conn} key={log_key} bin={view_binary} reason=events_closed");
        return;
    }
    let mut rescue: Option<view_rescue::Offer> = None;
    let mut rescue_seq = 0u32;
    let mut numbered = false;
    let mut replay = Vec::new();
    let mut next_offer = Instant::now();
    #[allow(unused_mut)]
    let mut rescue_capable = serde_json::json!({ "t": "rescue_capable" });
    #[cfg(feature = "view-quic")]
    if query_param(&query, "viewQuic") == "1" {
        if let Some(offer) = view_rescue_quic::offer() { rescue_capable["quic"] = offer.clone(); }
    }
    let use_quic = rescue_capable.get("quic").is_some();
    if rescue_binding.is_some() {
        if let Err(err) = write_text(&mut ws, &mut codec, &outbound, rescue_capable.to_string()) {
            eprintln!("[ws-close] conn={conn} key={log_key} bin={view_binary} reason=rescue_write_err:{err}");
            outbound.finish_session();
            let _ = events.send(NetEvent::Disconnect { conn });
            return;
        }
    }
    let mut last_write = Instant::now();
    let mut ping_deadline = None;
    const INTERVAL: Duration = Duration::from_secs(25);
    let mut batch = Vec::with_capacity(16);
    let mut measured = Vec::new();
    let mut reports = std::collections::VecDeque::<FlushedView>::new();
    let mut next_report = Instant::now();
    let close_reason: String;
    'session: loop {
        numbered |= rescue.as_ref().is_some_and(|offer| offer.feed.paired.load(Ordering::Acquire));
        if rescue.as_ref().is_some_and(view_rescue::Offer::retired) { rescue = None; }
        if let Some((auth, token, key, deadline)) = &mut watch {
            if Instant::now() >= *deadline {
                if auth.game_key(token).as_ref() != Ok(key) {
                    close_reason = "session_expired".to_string();
                    let _ = ws.send(Message::Text(r#"{"t":"denied","reason":"session_expired"}"#.into()));
                    let _ = ws.close(None);
                    break;
                }
                *deadline = Instant::now()+Duration::from_secs(5);
            }
        }
        let mut would_block = false;
        for _ in 0..64 {
            match ws.read() {
                Ok(Message::Text(t)) => {
                    if t.as_str() == r#"{"t":"rescue_open"}"# {
                        if let Some(binding) = rescue_binding {
                            let now = Instant::now();
                            if now >= next_offer && rescue.is_none() {
                                next_offer = now + Duration::from_secs(3);
                                if let Some(offer) = view_rescue::Offer::new(binding, use_quic) {
                                    let text = serde_json::json!({ "t": "rescue_offer", "ticket": offer.ticket.to_string() }).to_string();
                                    rescue = Some(offer);
                                    if let Err(err) = write_text(&mut ws, &mut codec, &outbound, text) {
                                        close_reason = format!("write_err:{err}");
                                        break 'session;
                                    }
                                }
                            }
                        }
                    } else if let Some(pong) = ping_reply(t.as_str()) {
                        if let Err(err) = write_text(&mut ws, &mut codec, &outbound, pong) {
                            close_reason = format!("write_err:{err}");
                            break 'session;
                        }
                    } else if events.send(NetEvent::Input { conn, text: t.to_string() }).is_err() {
                        close_reason = "events_closed".to_string();
                        break 'session;
                    }
                }
                Ok(Message::Pong(data)) if data == b"dmrun" => { ping_deadline = None; }
                Ok(Message::Close(frame)) => {
                    close_reason = match frame {
                        Some(f) if !f.reason.is_empty() => format!("client_close({:?}:{})", f.code, f.reason),
                        Some(f) => format!("client_close({:?})", f.code),
                        None => "client_close".to_string(),
                    };
                    let _ = ws.flush();
                    break 'session;
                }
                Ok(_) => {}
                Err(WsError::Io(e)) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    would_block = true;
                    break;
                }
                Err(err) => {
                    close_reason = format!("read_err:{err}");
                    break 'session;
                }
            }
        }
        if ping_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            close_reason = "ping_timeout".to_string();
            let _ = ws.close(None);
            break;
        }
        // Revisit reads after a bounded batch, even while producers keep the
        // queue nonempty. No queue lock is held during socket I/O.
        match outbound.next_batch(&mut batch, 16) {
            Next::Ready => {
                let start = Instant::now();
                numbered |= rescue.as_ref().is_some_and(|offer| offer.feed.paired.load(Ordering::Acquire));
                let keep = rescue.as_ref().is_some_and(|offer| offer.feed.attached.load(Ordering::Acquire));
                let written = batch.drain(..).try_for_each(|message| {
                    match message.payload {
                        outbound::Payload::Text(raw_text) => {
                            let text = if numbered {
                                rescue_seq = rescue_seq.checked_add(1).ok_or(WsError::ConnectionClosed)?;
                                let (wrapped, record) = view_rescue::wrap(rescue_seq, raw_text, start, keep, message.moving);
                                if keep { replay.push(record); }
                                wrapped
                            } else {
                                raw_text
                            };
                            if let Some(view) = message.view {
                                let write_start = Instant::now();
                                let mut encoded = write_start;
                                queue_text_marked(&mut ws, &mut codec, text, Some(&mut encoded))?;
                                measured.push((view, write_start, encoded));
                                Ok(())
                            } else {
                                queue_text(&mut ws, &mut codec, text)
                            }
                        }
                        outbound::Payload::Binary(bytes) => {
                            queue_binary_marked(&mut ws, &mut codec, bytes, None)
                        }
                    }
                }).and_then(|()| ws.flush());
                let flushed = Instant::now();
                outbound.record_write(flushed.duration_since(start));
                outbound.finish_write();
                if let Err(err) = written {
                    close_reason = format!("write_err:{err}");
                    break 'session;
                }
                if let Some(offer) = &rescue { offer.feed.commit(replay.drain(..), flushed); }
                for (view, write_start, encoded) in measured.drain(..) {
                    if reports.len() == 128 { reports.pop_front(); }
                    reports.push_back(view.flushed(write_start, encoded, flushed));
                }
                last_write = flushed;
            }
            Next::Close { overloaded } => {
                use tungstenite::protocol::{frame::coding::CloseCode, CloseFrame};
                close_reason = if overloaded { "overloaded".to_string() } else { "server_close".to_string() };
                let reason = overloaded.then(|| CloseFrame {
                    code: CloseCode::Again,
                    reason: "WebSocket event backlog exceeded".into(),
                });
                let _ = ws.close(reason);
                let _ = ws.flush();
                break 'session;
            }
            Next::Idle if would_block => {
                let now = Instant::now();
                let capture = outbound.capture();
                reports.retain(|report| report.capture == capture);
                // Give game traffic priority. Do not wait for a report or add it
                // to the game FIFO when that FIFO still has work.
                if !reports.is_empty() && now >= next_report {
                    let packet = serde_json::json!({ "t": "movement_transport", "capture": capture, "samples": reports });
                    reports.clear();
                    if let Err(err) = queue_text(&mut ws, &mut codec, packet.to_string()).and_then(|()| ws.flush()) {
                        close_reason = format!("write_err:{err}");
                        break;
                    }
                    next_report = Instant::now() + Duration::from_millis(250);
                    continue;
                }
                if ping_deadline.is_none() && now >= last_write + INTERVAL {
                    if let Err(err) = ws.send(Message::Ping(b"dmrun".to_vec())) {
                        close_reason = format!("write_err:{err}");
                        break;
                    }
                    last_write = now;
                    ping_deadline = Some(now + INTERVAL);
                }
                let mut deadline = ping_deadline.unwrap_or(last_write + INTERVAL);
                if !reports.is_empty() { deadline = deadline.min(next_report); }
                if let Some(expiry) = rescue.as_ref().and_then(view_rescue::Offer::idle_deadline) { deadline = deadline.min(expiry); }
                if let Some((_,_,_,check)) = &watch { deadline = deadline.min(*check); }
                thread::park_timeout(deadline.saturating_duration_since(now));
            }
            Next::Idle => {}
        }
    }
    eprintln!("[ws-close] conn={conn} key={log_key} bin={view_binary} reason={close_reason}");
    outbound.finish_session();
    drop(ws);
    let _ = events.send(NetEvent::Disconnect { conn });
}

// The protocol writer retains its largest frame buffer for the connection.
// Fragment large messages so a login asset cannot size every later write.
fn queue_text<S: Read + Write>(ws: &mut tungstenite::WebSocket<S>, codec: &mut Option<deflate::Encoder>, text: String) -> tungstenite::Result<()> {
    queue_text_marked(ws, codec, text, None)
}

fn queue_text_marked<S: Read + Write>(
    ws: &mut tungstenite::WebSocket<S>, codec: &mut Option<deflate::Encoder>, text: String,
    mut encoded: Option<&mut Instant>,
) -> tungstenite::Result<()> {
    use tungstenite::protocol::frame::{coding::{Data, OpCode}, Frame};
    if let Some(codec) = codec {
        return codec.frames(&text, |bytes, first, last| {
            if last {
                if let Some(encoded) = encoded.take() { *encoded = Instant::now(); }
            }
            if first && last { return ws.write(Message::Binary(bytes)); }
            let op = if first { Data::Binary } else { Data::Continue };
            ws.write(Message::Frame(Frame::message(bytes, OpCode::Data(op), last)))
        });
    }
    if text.len() <= WS_FRAGMENT {
        if let Some(encoded) = encoded { *encoded = Instant::now(); }
        return ws.write(Message::Text(text));
    }
    let chunks = text.as_bytes().chunks(WS_FRAGMENT);
    let count = chunks.len();
    for (i, bytes) in chunks.enumerate() {
        let op = if i == 0 { Data::Text } else { Data::Continue };
        let frame = Frame::message(bytes.to_vec(), OpCode::Data(op), i + 1 == count);
        if i + 1 == count {
            if let Some(encoded) = encoded.take() { *encoded = Instant::now(); }
        }
        ws.write(Message::Frame(frame))?;
    }
    Ok(())
}

fn queue_binary_marked<S: Read + Write>(
    ws: &mut tungstenite::WebSocket<S>,
    codec: &mut Option<deflate::Encoder>,
    bytes: Vec<u8>,
    mut encoded: Option<&mut Instant>,
) -> tungstenite::Result<()> {
    use tungstenite::protocol::frame::{coding::{Data, OpCode}, Frame};
    if let Some(codec) = codec {
        return codec.frames_bytes(&bytes, |chunk, first, last| {
            if last {
                if let Some(encoded) = encoded.take() { *encoded = Instant::now(); }
            }
            if first && last { return ws.write(Message::Binary(chunk)); }
            let op = if first { Data::Binary } else { Data::Continue };
            ws.write(Message::Frame(Frame::message(chunk, OpCode::Data(op), last)))
        });
    }
    if bytes.len() <= WS_FRAGMENT {
        if let Some(encoded) = encoded { *encoded = Instant::now(); }
        return ws.write(Message::Binary(bytes));
    }
    let chunks = bytes.chunks(WS_FRAGMENT);
    let count = chunks.len();
    for (i, chunk) in chunks.enumerate() {
        let op = if i == 0 { Data::Binary } else { Data::Continue };
        let frame = Frame::message(chunk.to_vec(), OpCode::Data(op), i + 1 == count);
        if i + 1 == count {
            if let Some(encoded) = encoded.take() { *encoded = Instant::now(); }
        }
        ws.write(Message::Frame(frame))?;
    }
    Ok(())
}

fn write_text<S: Read + Write>(ws: &mut tungstenite::WebSocket<S>, codec: &mut Option<deflate::Encoder>, out: &BrowserOut, text: String) -> tungstenite::Result<()> {
    let start = Instant::now();
    let result = queue_text(ws, codec, text).and_then(|()| ws.flush());
    out.record_write(start.elapsed());
    result
}

struct ChannelRead {
    incoming: Receiver<io::Result<Vec<u8>>>,
    pending: io::Cursor<Vec<u8>>,
    stopped: Arc<AtomicBool>,
}

impl Drop for ChannelRead {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
    }
}

impl Read for ChannelRead {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pending.position() as usize == self.pending.get_ref().len() {
            match self.incoming.try_recv() {
                Ok(Ok(data)) => self.pending = io::Cursor::new(data),
                Ok(Err(e)) => return Err(e),
                Err(TryRecvError::Empty) => return Err(io::ErrorKind::WouldBlock.into()),
                Err(TryRecvError::Disconnected) => return Ok(0),
            }
        }
        self.pending.read(buf)
    }
}

struct TcpWsStream {
    writer: TcpStream,
    channel: Option<ChannelRead>,
}

impl Read for TcpWsStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match &mut self.channel {
            Some(ch) => ch.read(buf),
            None => self.writer.read(buf),
        }
    }
}

impl Write for TcpWsStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> { self.writer.write(buf) }
    fn flush(&mut self) -> io::Result<()> { self.writer.flush() }
}

// tiny-http owns separate socket halves. A bounded reader thread lets the
// websocket loop send immediately while the peer is idle, without buffering an
// unlimited amount of incoming data.
struct UpgradedStream {
    channel: ChannelRead,
    writer: Box<dyn Write + Send>,
}
impl Read for UpgradedStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.channel.read(buf)
    }
}
impl Write for UpgradedStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> { self.writer.write(buf) }
    fn flush(&mut self) -> io::Result<()> { self.writer.flush() }
}

fn http_address(req: &tiny_http::Request, peer: Option<std::net::IpAddr>) -> std::net::IpAddr {
    let headers = req.headers();
    let forwarded = headers.iter().rev().find(|h| h.field.equiv("X-Forwarded-For"))
        .or_else(|| headers.iter().find(|h| h.field.equiv("X-Real-IP")));
    admission::address(peer, forwarded.map(|h| h.value.as_str()))
}

fn upgrade_ws(req: tiny_http::Request, events: Sender<NetEvent>, conn: u64, handshake: admission::Handshake) {
    let mut builder = tungstenite::handshake::server::Request::builder()
        .method(req.method().as_str()).uri(req.url())
        .version(if req.http_version().1 >= 1 { tungstenite::http::Version::HTTP_11 } else { tungstenite::http::Version::HTTP_10 });
    for header in req.headers() {
        builder = builder.header(header.field.as_str().as_str(), header.value.as_str());
    }
    let response = builder.body(()).ok().and_then(|r| tungstenite::handshake::server::create_response(&r).ok());
    let Some(response) = response else {
        let _ = req.respond(tiny_http::Response::from_string("invalid WebSocket handshake").with_status_code(400));
        return;
    };
    let peer = req.remote_addr().map(|addr| addr.ip());
    let query = req.url().split_once('?').map(|(_, q)| q.to_string()).unwrap_or_default();
    let address = http_address(&req, peer);
    let Some((_player, aux)) = reserve_ws(&query, address) else {
        let _ = req.respond(tiny_http::Response::from_string("Player limit reached").with_status_code(429));
        return;
    };
    drop(handshake);
    let mut upgrade = tiny_http::Response::empty(101);
    for (name, value) in response.headers() {
        if name.as_str() != "connection" && name.as_str() != "upgrade" {
            if let Ok(header) = tiny_http::Header::from_bytes(name.as_str(), value.as_bytes()) {
                upgrade = upgrade.with_header(header);
            }
        }
    }
    let (reader, writer) = req.upgrade_split("websocket", upgrade);
    let (channel, worker) = spawn_reader(reader);
    let stream = UpgradedStream { channel, writer };
    let ws = tungstenite::WebSocket::from_raw_socket(stream, tungstenite::protocol::Role::Server, Some(ws_config()));
    let via_quic_bridge = query_param(&query, "quic") == "1" && peer.is_some_and(|p| p.is_loopback());
    ws_session(ws, query, address, conn, events, aux, via_quic_bridge);
    // With an inherited read timeout, even a half-open peer cannot retain
    // the raw reader after the session exits.
    #[cfg(target_os = "linux")]
    let _ = worker.join();
    #[cfg(not(target_os = "linux"))]
    drop(worker);
}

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
    const MEDIA: &[&str] = &[
        "dmi", "png", "jpg", "jpeg", "gif", "bmp",
        "ogg", "wav", "mp3", "mid", "midi",
        // BYOND tracker music: ProTracker, FastTracker II, Scream Tracker 3,
        // Impulse Tracker, and OXM (XM with Ogg Vorbis samples).
        "mod", "xm", "s3m", "it", "oxm",
        "ttf", "otf", "woff", "woff2",
    ];
    path.extension().and_then(|ext| ext.to_str())
        .is_some_and(|ext| MEDIA.iter().any(|allowed| ext.eq_ignore_ascii_case(allowed)))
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
const MAX_ATLAS_BYTES: u64 = tile_atlas::MAX_SOURCE as u64;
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

pub(crate) fn invalidate_assets() {
    ATLAS_METADATA.lock().unwrap().clear();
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

fn meta_batch(root: &Path, paths: Vec<String>) -> Vec<u8> {
    const MAX_META_BYTES: usize = 4 * 1024 * 1024;
    let mut budget = 64 * 1024 * 1024;
    let mut result = vec![b'{'];
    let mut seen = crate::fast::HashSet::default();
    for name in paths {
        if !seen.insert(name.clone()) {
            continue;
        }
        let Some((file, len)) = batch_atlas(root, &name) else { continue };
        let Some(meta) = cached_atlas_metadata(file, len, &mut budget) else { continue };
        let key = serde_json::to_vec(&name).unwrap();
        if result.len() + key.len() + meta.len() + 3 > MAX_META_BYTES {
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
    result
}

// One little-endian byte length per path, followed by that many image bytes
// (original PNG or negotiated lossless WebP with embedded DMId chunk).
// Zero marks a missing, oversized or out-of-budget member.
fn atlas_batch(root: &Path, paths: Vec<String>, prefer_webp: bool) -> Vec<u8> {
    const MAX_ATLAS_BATCH_BYTES: usize = 8 * 1024 * 1024;
    let mut result = Vec::new();
    for name in paths {
        let start = result.len();
        result.extend([0; 4]);
        let Some((file, len)) = batch_atlas(root, &name) else { continue };
        if len > MAX_ATLAS_BYTES {
            continue;
        }
        let mut raw = vec![0u8; len as usize];
        if file.take(len).read_exact(&mut raw).is_err() {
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
        if result.len() + payload.len() > MAX_ATLAS_BATCH_BYTES {
            continue;
        }
        result.extend_from_slice(payload);
        result[start..start + 4].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    }
    result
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
    let bytes = if metadata { meta_batch(root, paths) } else { atlas_batch(root, paths, prefer_webp) };
    if !metadata {
        if let Some(wire) = tile_dir.and_then(|dir| tile_atlas::batch(dir, &bytes)) {
            http_asset::respond_gzip(req, wire, tile_atlas::MIME);
            return;
        }
    }
    // A partial batch can contain an icon that appears later in the round.
    let version = http_asset::digest(&bytes);
    let body = tiny_http::Response::from_data(bytes)
        .with_header(http_asset::header("X-Content-Type-Options", "nosniff"));
    http_asset::respond(req, body.boxed(), mime, &version);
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
            Self::Gateway(open) => match open(&path_decode(raw_path))? {
                None => Ok(Missing),
                Some(CacheEntry::File(file)) => {
                    let len = file.metadata()?.len();
                    published(CachedFile::archive(Arc::new(file), 0, len)?, &path_decode(raw_path))
                }
                Some(CacheEntry::Icon(path)) => Ok(Ready(OpenedEntry::Icon(path))),
            },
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
const MAX_PENDING_CACHE_REQUESTS: usize = 128;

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

/// Optional self-describing community branding fields merged into `GET /status`
/// when configured via `DMRUN_SERVER_*` environment variables.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ServerBranding {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tagline: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub banner_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codebase: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

impl ServerBranding {
    pub(crate) fn from_env() -> Self {
        let mut branding = Self::from_lookup(|name| crate::settings::env_var(name).ok());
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
        if self.banner_url.is_none() {
            self.banner_url = fallback.banner_url.clone();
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

    pub(crate) fn from_lookup(mut lookup: impl FnMut(&str) -> Option<String>) -> Self {
        let non_empty = |val: Option<String>| {
            val.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
        };
        let tags = lookup("DMRUN_SERVER_TAGS")
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        Self {
            name: non_empty(lookup("DMRUN_SERVER_NAME")),
            tagline: non_empty(lookup("DMRUN_SERVER_TAGLINE")),
            banner_url: non_empty(lookup("DMRUN_SERVER_BANNER_URL")),
            codebase: non_empty(lookup("DMRUN_SERVER_CODEBASE")),
            language: non_empty(lookup("DMRUN_SERVER_LANGUAGE")),
            tags,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.tagline.is_none()
            && self.banner_url.is_none()
            && self.codebase.is_none()
            && self.language.is_none()
            && self.tags.is_empty()
    }

    pub(crate) fn apply(&self, data: &mut serde_json::Value) {
        if self.is_empty() {
            return;
        }
        if let (Some(dst), Ok(serde_json::Value::Object(fields))) =
            (data.as_object_mut(), serde_json::to_value(self))
        {
            for (k, v) in fields {
                dst.insert(k, v);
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

pub const DEFAULT_HUB_URL: &str = "https://dmrun.org";
pub const DEFAULT_HUB_TOKEN_FILE: &str = "data/dmrun-hub-token.json";
const DEFAULT_HUB_HEARTBEAT_SECS: u64 = 45;
const HUB_HEARTBEAT_TTL_MS: u64 = 180_000;
const HUB_HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(5);
const HUB_CLAIM_TIMEOUT: Duration = Duration::from_secs(10);
const HUB_HEARTBEAT_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

/// Configuration for outbound `POST <hub>/api/v1/servers/heartbeat` and automatic
/// one-click `POST <hub>/api/v1/servers/claim` registration matching `services/cf-hub`
/// directory JSON schema v1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubHeartbeatConfig {
    pub hub_base_url: String,
    pub claim_url: String,
    pub heartbeat_url: String,
    pub token: Option<String>,
    pub token_file: PathBuf,
    pub token_file_display: String,
    pub server_id: String,
    pub server_name: Option<String>,
    pub public_url: String,
    pub public_url_is_fallback: bool,
    pub web_url: Option<String>,
    pub tagline: String,
    pub banner_url: Option<String>,
    pub codebase: String,
    pub language: String,
    pub tags: Vec<String>,
    pub max_players: u64,
    pub auth_mode: String,
    pub pubkey_auth: bool,
    pub sso_label: Option<String>,
    pub interval: Duration,
    pub ttl_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HubCliArg {
    Auto,
    Url(String),
}

pub(crate) fn parse_hub_cli_args(args: &[String]) -> Vec<HubCliArg> {
    let mut results = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--hub" {
            if let Some(next) = args.get(i + 1) {
                let is_val = !next.starts_with('-')
                    && (next.eq_ignore_ascii_case("auto")
                        || next.starts_with("http://")
                        || next.starts_with("https://")
                        || !next.ends_with(".dme"));
                if is_val {
                    for part in next.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                        if part.eq_ignore_ascii_case("auto") {
                            results.push(HubCliArg::Auto);
                        } else {
                            results.push(HubCliArg::Url(part.to_owned()));
                        }
                    }
                    i += 2;
                    continue;
                }
            }
            results.push(HubCliArg::Auto);
        } else if let Some(val) = arg.strip_prefix("--hub=") {
            let trimmed = val.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
                results.push(HubCliArg::Auto);
            } else {
                for part in trimmed.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    if part.eq_ignore_ascii_case("auto") {
                        results.push(HubCliArg::Auto);
                    } else {
                        results.push(HubCliArg::Url(part.to_owned()));
                    }
                }
            }
        }
        i += 1;
    }
    results
}

fn split_csv_urls(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn cli_flag_value(args: &[String], flag: &str) -> anyhow::Result<Option<String>> {
    let prefix = format!("{flag}=");
    for (i, arg) in args.iter().enumerate() {
        if arg == flag {
            let val = args
                .get(i + 1)
                .filter(|v| !v.starts_with("--"))
                .ok_or_else(|| anyhow::anyhow!("{flag} requires a value"))?;
            return Ok(Some(val.clone()));
        }
        if let Some(val) = arg.strip_prefix(&prefix) {
            if val.trim().is_empty() {
                anyhow::bail!("{flag} requires a non-empty value");
            }
            return Ok(Some(val.to_owned()));
        }
    }
    Ok(None)
}

/// Normalize a Hub base URL (or full heartbeat URL) to `<origin>[/subpath]/api/v1/servers/heartbeat`.
pub fn normalize_hub_heartbeat_url(raw: &str) -> anyhow::Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 512
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
        || !(trimmed.starts_with("http://") || trimmed.starts_with("https://"))
    {
        anyhow::bail!("invalid Hub URL '{trimmed}' (expected http:// or https:// URL)");
    }
    let mut parsed = url::Url::parse(trimmed)
        .map_err(|e| anyhow::anyhow!("invalid Hub URL '{trimmed}': {e}"))?;
    if !parsed.has_host() || !parsed.username().is_empty() || parsed.password().is_some() {
        anyhow::bail!("invalid Hub URL '{trimmed}' (must have a host and no embedded credentials)");
    }
    parsed.set_query(None);
    parsed.set_fragment(None);
    let clean_path = parsed.path().trim_end_matches('/');
    let next_path = if clean_path.ends_with("/api/v1/servers/heartbeat") {
        clean_path.to_owned()
    } else if clean_path.ends_with("/api/v1/servers/claim") {
        format!(
            "{}/heartbeat",
            clean_path.trim_end_matches("/claim")
        )
    } else if clean_path.ends_with("/api/v1/servers") {
        format!("{clean_path}/heartbeat")
    } else if clean_path.is_empty() {
        "/api/v1/servers/heartbeat".to_owned()
    } else {
        format!("{clean_path}/api/v1/servers/heartbeat")
    };
    parsed.set_path(&next_path);
    Ok(parsed.to_string())
}

pub fn hub_claim_url_from_heartbeat(heartbeat_url: &str) -> String {
    if let Some(prefix) = heartbeat_url.strip_suffix("/heartbeat") {
        format!("{prefix}/claim")
    } else {
        format!("{}/api/v1/servers/claim", heartbeat_url.trim_end_matches('/'))
    }
}

pub fn hub_base_url_from_heartbeat(heartbeat_url: &str) -> String {
    heartbeat_url
        .strip_suffix("/api/v1/servers/heartbeat")
        .unwrap_or_else(|| heartbeat_url.trim_end_matches('/'))
        .to_owned()
}

fn validate_public_http_url(raw: &str, label: &str) -> anyhow::Result<String> {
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

fn is_valid_hub_server_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    (2..=64).contains(&bytes.len())
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Derive a CF Hub compatible server ID matching `^[a-zA-Z0-9][a-zA-Z0-9._-]{1,63}$`.
pub fn sanitize_hub_server_id(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(64));
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_') {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 64 {
            break;
        }
    }
    let trimmed = out.trim_matches('-').to_owned();
    if is_valid_hub_server_id(&trimmed) {
        trimmed
    } else if !trimmed.is_empty() && trimmed.as_bytes()[0].is_ascii_alphanumeric() {
        format!("srv-{trimmed}")
    } else {
        format!("srv-{}", trimmed.trim_start_matches(|c: char| !c.is_ascii_alphanumeric()))
            .trim_end_matches('-')
            .to_owned()
    }
}

impl HubHeartbeatConfig {
    /// Resolve all configured Federated Multi-Hub heartbeat configs from CLI args +
    /// environment variables + `dmrun.toml` + active auth config.
    /// Precedence: CLI flags > Environment variables > `dmrun.toml`/`config.toml` > defaults.
    pub fn from_args_env_and_toml_all(
        args: &[String],
        http_port: u16,
        dme_dir: &Path,
        dme_stem: &str,
        auth_cfg: &serde_json::Value,
        toml_cfg: &crate::DmrunTomlConfig,
        env_hub_url_snapshot: Option<String>,
    ) -> anyhow::Result<Vec<Self>> {
        Self::from_sources_with_toml_all(
            args,
            |key| {
                if key == "DMRUN_HUB_URL" {
                    env_hub_url_snapshot.clone()
                } else {
                    crate::settings::env_var(key).ok()
                }
            },
            http_port,
            dme_dir,
            dme_stem,
            auth_cfg,
            toml_cfg,
        )
    }

    /// Build the primary Hub heartbeat config from CLI args + environment variables + `dmrun.toml`.
    /// Precedence: CLI flags > Environment variables > `dmrun.toml`/`config.toml` > defaults.
    #[allow(dead_code)]
    pub fn from_args_env_and_toml(
        args: &[String],
        http_port: u16,
        dme_dir: &Path,
        dme_stem: &str,
        auth_cfg: &serde_json::Value,
        toml_cfg: &crate::DmrunTomlConfig,
        env_hub_url_snapshot: Option<String>,
    ) -> anyhow::Result<Option<Self>> {
        Ok(Self::from_args_env_and_toml_all(
            args,
            http_port,
            dme_dir,
            dme_stem,
            auth_cfg,
            toml_cfg,
            env_hub_url_snapshot,
        )?
        .into_iter()
        .next())
    }

    /// Build Hub heartbeat config from CLI args + environment variables + active auth config.
    /// Returns `Ok(None)` when neither `--hub` nor `DMRUN_HUB_URL`/`DMRUN_HUB_URLS` is set.
    #[allow(dead_code)]
    pub fn from_args_and_env(
        args: &[String],
        http_port: u16,
        dme_stem: &str,
        auth_cfg: &serde_json::Value,
    ) -> anyhow::Result<Option<Self>> {
        let default_toml = crate::DmrunTomlConfig::default();
        Ok(Self::from_sources_with_toml_all(
            args,
            |key| crate::settings::env_var(key).ok(),
            http_port,
            Path::new("."),
            dme_stem,
            auth_cfg,
            &default_toml,
        )?
        .into_iter()
        .next())
    }

    #[cfg(test)]
    pub(crate) fn from_sources(
        args: &[String],
        lookup: impl FnMut(&str) -> Option<String>,
        http_port: u16,
        dme_stem: &str,
        auth_cfg: &serde_json::Value,
    ) -> anyhow::Result<Option<Self>> {
        let default_toml = crate::DmrunTomlConfig::default();
        Self::from_sources_with_toml(
            args,
            lookup,
            http_port,
            Path::new("."),
            dme_stem,
            auth_cfg,
            &default_toml,
        )
    }

    #[cfg(test)]
    pub(crate) fn from_sources_with_toml(
        args: &[String],
        lookup: impl FnMut(&str) -> Option<String>,
        http_port: u16,
        dme_dir: &Path,
        dme_stem: &str,
        auth_cfg: &serde_json::Value,
        toml_cfg: &crate::DmrunTomlConfig,
    ) -> anyhow::Result<Option<Self>> {
        Ok(Self::from_sources_with_toml_all(
            args, lookup, http_port, dme_dir, dme_stem, auth_cfg, toml_cfg,
        )?
        .into_iter()
        .next())
    }

    pub(crate) fn from_sources_with_toml_all(
        args: &[String],
        mut lookup: impl FnMut(&str) -> Option<String>,
        http_port: u16,
        dme_dir: &Path,
        dme_stem: &str,
        auth_cfg: &serde_json::Value,
        toml_cfg: &crate::DmrunTomlConfig,
    ) -> anyhow::Result<Vec<Self>> {
        let non_empty = |val: Option<String>| {
            val.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
        };

        if args.iter().any(|a| a == "--no-hub") {
            return Ok(Vec::new());
        }

        let mut env_hub_urls = Vec::new();
        if let Some(raw) = non_empty(lookup("DMRUN_HUB_URLS")) {
            env_hub_urls.extend(split_csv_urls(&raw));
        }
        if let Some(raw) = non_empty(lookup("DMRUN_HUB_URL")) {
            env_hub_urls.extend(split_csv_urls(&raw));
        }
        let env_hub_enabled = non_empty(lookup("DMRUN_HUB_ENABLED")).and_then(|v| {
            if matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on") {
                Some(true)
            } else if matches!(v.to_ascii_lowercase().as_str(), "0" | "false" | "no" | "off") {
                Some(false)
            } else {
                None
            }
        });
        let toml_hub_urls = toml_cfg.hub.configured_urls();

        let resolve_auto_url = |raw: &str| -> String {
            if raw.eq_ignore_ascii_case("auto") {
                DEFAULT_HUB_URL.to_owned()
            } else {
                raw.to_owned()
            }
        };

        let cli_hub_args = parse_hub_cli_args(args);
        let mut raw_hubs: Vec<String> = Vec::new();
        if !cli_hub_args.is_empty() {
            for cli_arg in cli_hub_args {
                match cli_arg {
                    HubCliArg::Url(u) => raw_hubs.push(resolve_auto_url(&u)),
                    HubCliArg::Auto => {
                        let non_auto_env: Vec<String> = env_hub_urls
                            .iter()
                            .filter(|v| !v.eq_ignore_ascii_case("auto"))
                            .cloned()
                            .collect();
                        if !non_auto_env.is_empty() {
                            raw_hubs.extend(non_auto_env);
                        } else if !toml_hub_urls.is_empty() {
                            raw_hubs.extend(toml_hub_urls.iter().map(|u| resolve_auto_url(u)));
                        } else {
                            raw_hubs.push(DEFAULT_HUB_URL.to_owned());
                        }
                    }
                }
            }
        } else if !env_hub_urls.is_empty() {
            raw_hubs.extend(env_hub_urls.iter().map(|u| resolve_auto_url(u)));
        } else if env_hub_enabled == Some(true) {
            if !toml_hub_urls.is_empty() {
                raw_hubs.extend(toml_hub_urls.iter().map(|u| resolve_auto_url(u)));
            } else {
                raw_hubs.push(DEFAULT_HUB_URL.to_owned());
            }
        } else if env_hub_enabled == Some(false) {
            return Ok(Vec::new());
        } else if toml_cfg.hub.is_enabled() {
            if !toml_hub_urls.is_empty() {
                raw_hubs.extend(toml_hub_urls.iter().map(|u| resolve_auto_url(u)));
            } else {
                raw_hubs.push(DEFAULT_HUB_URL.to_owned());
            }
        } else {
            return Ok(Vec::new());
        }

        let mut normalized_hubs: Vec<(String, String, String)> = Vec::new();
        for raw_hub in raw_hubs {
            let heartbeat_url = normalize_hub_heartbeat_url(&raw_hub)?;
            if normalized_hubs
                .iter()
                .any(|(_, _, hb)| hb.eq_ignore_ascii_case(&heartbeat_url))
            {
                continue;
            }
            let claim_url = hub_claim_url_from_heartbeat(&heartbeat_url);
            let hub_base_url = hub_base_url_from_heartbeat(&heartbeat_url);
            normalized_hubs.push((hub_base_url, claim_url, heartbeat_url));
        }
        if normalized_hubs.is_empty() {
            return Ok(Vec::new());
        }

        let token = match cli_flag_value(args, "--hub-token")? {
            Some(v) => non_empty(Some(v)),
            None => non_empty(lookup("DMRUN_HUB_HEARTBEAT_SECRET"))
                .or_else(|| non_empty(lookup("DMRUN_HUB_TOKEN")))
                .or_else(|| non_empty(toml_cfg.hub.token.clone())),
        };

        let token_file_raw = match cli_flag_value(args, "--hub-token-file")? {
            Some(v) => non_empty(Some(v)),
            None => non_empty(lookup("DMRUN_HUB_TOKEN_FILE"))
                .or_else(|| non_empty(toml_cfg.hub.token_file.clone())),
        }
        .unwrap_or_else(|| DEFAULT_HUB_TOKEN_FILE.to_owned());
        let token_file_path = PathBuf::from(&token_file_raw);
        let token_file = if token_file_path.is_absolute() {
            token_file_path
        } else {
            dme_dir.join(&token_file_path)
        };

        let server_name = match cli_flag_value(args, "--server-name")? {
            Some(v) => non_empty(Some(v)),
            None => non_empty(lookup("DMRUN_SERVER_NAME"))
                .or_else(|| non_empty(toml_cfg.server.name.clone())),
        };

        let explicit_id = match cli_flag_value(args, "--server-id")? {
            Some(v) => non_empty(Some(v)),
            None => non_empty(lookup("DMRUN_SERVER_ID"))
                .or_else(|| non_empty(toml_cfg.server.id.clone())),
        };
        let server_id = if let Some(id) = explicit_id {
            anyhow::ensure!(
                is_valid_hub_server_id(&id),
                "invalid server id '{id}' (must match ^[a-zA-Z0-9][a-zA-Z0-9._-]{{1,63}}$)"
            );
            id
        } else {
            let seed = server_name
                .as_deref()
                .filter(|s| s.chars().any(|c| c.is_ascii_alphanumeric()))
                .unwrap_or(dme_stem);
            let derived = sanitize_hub_server_id(seed);
            if is_valid_hub_server_id(&derived) {
                derived
            } else {
                format!("dmrun-{http_port}")
            }
        };

        let explicit_public_url = match cli_flag_value(args, "--public-url")? {
            Some(v) => non_empty(Some(v)),
            None => non_empty(lookup("DMRUN_PUBLIC_URL"))
                .or_else(|| non_empty(lookup("DMRUN_SERVER_ADDRESS")))
                .or_else(|| non_empty(toml_cfg.server.public_url.clone())),
        };
        let (public_url, public_url_is_fallback) = match explicit_public_url {
            Some(u) => (validate_public_http_url(&u, "--public-url")?, false),
            None => (format!("http://127.0.0.1:{http_port}/"), true),
        };

        let explicit_web_url = match cli_flag_value(args, "--web-url")? {
            Some(v) => non_empty(Some(v)),
            None => non_empty(lookup("DMRUN_WEB_URL"))
                .or_else(|| non_empty(lookup("DMRUN_SERVER_WEB_URL")))
                .or_else(|| non_empty(toml_cfg.server.web_url.clone())),
        };
        let web_url = match explicit_web_url {
            Some(u) => Some(validate_public_http_url(&u, "--web-url")?),
            None => None,
        };

        let tagline = non_empty(lookup("DMRUN_SERVER_TAGLINE"))
            .or_else(|| non_empty(toml_cfg.server.tagline.clone()))
            .unwrap_or_default();
        let banner_url = match non_empty(lookup("DMRUN_SERVER_BANNER_URL"))
            .or_else(|| non_empty(toml_cfg.server.banner_url.clone()))
        {
            Some(u) => Some(validate_public_http_url(&u, "banner_url")?),
            None => None,
        };
        let codebase = non_empty(lookup("DMRUN_SERVER_CODEBASE"))
            .or_else(|| non_empty(toml_cfg.server.codebase.clone()))
            .unwrap_or_else(|| "unknown".into());
        let language = non_empty(lookup("DMRUN_SERVER_LANGUAGE"))
            .or_else(|| non_empty(toml_cfg.server.language.clone()))
            .unwrap_or_else(|| "en".into());
        let tags: Vec<String> = match non_empty(lookup("DMRUN_SERVER_TAGS")) {
            Some(raw) => raw
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 32)
                .take(12)
                .map(str::to_owned)
                .collect(),
            None => toml_cfg
                .server
                .tags
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty() && s.len() <= 32)
                .take(12)
                .map(str::to_owned)
                .collect(),
        };

        let cli_max_players = cli_flag_value(args, "--max-players")?
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|&n| n > 0);
        let env_max_players = non_empty(lookup("DMRUN_SERVER_MAX_PLAYERS"))
            .or_else(|| non_empty(lookup("DMRUN_MAX_PLAYERS")))
            .and_then(|v| v.parse::<u64>().ok());
        let max_players = cli_max_players
            .or(env_max_players)
            .or(toml_cfg.server.max_players)
            .unwrap_or(0);

        let auth_mode = auth_cfg
            .get("mode")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("legacy")
            .to_owned();
        let pubkey_auth = auth_cfg
            .get("pubkey_auth")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let sso_label = non_empty(lookup("DMRUN_SSO_LABEL"))
            .or_else(|| non_empty(lookup("DMRUN_SSO_FEEDBACK_LABEL")))
            .or_else(|| {
                auth_cfg
                    .get("sso")
                    .and_then(|s| s.get("label"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            })
            .or_else(|| non_empty(toml_cfg.sso.label.clone()));

        let heartbeat_secs = non_empty(lookup("DMRUN_HUB_HEARTBEAT_SECS"))
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&n| n > 0)
            .or_else(|| toml_cfg.hub.heartbeat_secs.filter(|&n| n > 0))
            .unwrap_or(DEFAULT_HUB_HEARTBEAT_SECS)
            .clamp(5, 240);

        let out = normalized_hubs
            .into_iter()
            .map(|(hub_base_url, claim_url, heartbeat_url)| Self {
                hub_base_url,
                claim_url,
                heartbeat_url,
                token: token.clone(),
                token_file: token_file.clone(),
                token_file_display: token_file_raw.clone(),
                server_id: server_id.clone(),
                server_name: server_name.clone(),
                public_url: public_url.clone(),
                public_url_is_fallback,
                web_url: web_url.clone(),
                tagline: tagline.clone(),
                banner_url: banner_url.clone(),
                codebase: codebase.clone(),
                language: language.clone(),
                tags: tags.clone(),
                max_players,
                auth_mode: auth_mode.clone(),
                pubkey_auth,
                sso_label: sso_label.clone(),
                interval: Duration::from_secs(heartbeat_secs),
                ttl_ms: HUB_HEARTBEAT_TTL_MS,
            })
            .collect();

        Ok(out)
    }

    /// Resolve the browser-playable `web_url` advertised in Hub claim & heartbeat payloads:
    /// prefers explicit `--web-url`/`DMRUN_WEB_URL`/`[server].web_url`, otherwise defaults to
    /// `public_url` when a non-fallback `http(s)://` address is configured.
    pub fn effective_web_url(&self) -> Option<&str> {
        if let Some(u) = self.web_url.as_deref() {
            return Some(u);
        }
        if !self.public_url_is_fallback
            && (self.public_url.starts_with("http://") || self.public_url.starts_with("https://"))
        {
            return Some(self.public_url.as_str());
        }
        None
    }

    pub(crate) fn build_claim_payload(&self, live_name: Option<&str>, players: u64) -> serde_json::Value {
        let resolved_name = self
            .server_name
            .as_deref()
            .or_else(|| live_name.map(str::trim).filter(|s| !s.is_empty()))
            .unwrap_or(self.server_id.as_str());
        serde_json::json!({
            "id": self.server_id,
            "name": resolved_name,
            "address": self.public_url,
            "web_url": self.effective_web_url(),
            "tagline": self.tagline,
            "banner_url": self.banner_url,
            "codebase": self.codebase,
            "language": self.language,
            "tags": self.tags,
            "players": players,
            "max_players": self.max_players,
            "auth_mode": self.auth_mode,
            "pubkey_auth": self.pubkey_auth,
            "sso_label": self.sso_label,
        })
    }

    pub(crate) fn build_payload(&self, live_name: Option<&str>, players: u64, online: bool) -> serde_json::Value {
        let resolved_name = self
            .server_name
            .as_deref()
            .or_else(|| live_name.map(str::trim).filter(|s| !s.is_empty()))
            .unwrap_or(self.server_id.as_str());
        serde_json::json!({
            "id": self.server_id,
            "name": resolved_name,
            "address": self.public_url,
            "web_url": self.effective_web_url(),
            "tagline": self.tagline,
            "banner_url": self.banner_url,
            "codebase": self.codebase,
            "language": self.language,
            "tags": self.tags,
            "players": players,
            "max_players": self.max_players,
            "auth_mode": self.auth_mode,
            "pubkey_auth": self.pubkey_auth,
            "sso_label": self.sso_label,
            "online": online,
            "ttl_ms": self.ttl_ms,
        })
    }
}

static HUB_TOKEN_FILE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static HUB_TOKEN_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct HubTokenStore {
    schema_version: u32,
    #[serde(default)]
    tokens: std::collections::BTreeMap<String, HubTokenEntry>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
struct HubTokenEntry {
    hub_url: String,
    server_id: String,
    server_token: String,
    claimed_at: u64,
}

fn hub_token_store_key(hub_base_url: &str, server_id: &str) -> String {
    format!("{}|{}", hub_base_url.trim_end_matches('/'), server_id)
}

pub(crate) fn load_cached_hub_token(
    token_file: &Path,
    hub_base_url: &str,
    server_id: &str,
) -> Option<String> {
    let _guard = HUB_TOKEN_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let raw = std::fs::read_to_string(token_file).ok()?;
    let store: HubTokenStore = serde_json::from_str(&raw).ok()?;
    let key = hub_token_store_key(hub_base_url, server_id);
    store
        .tokens
        .get(&key)
        .map(|entry| entry.server_token.trim().to_owned())
        .filter(|tok| !tok.is_empty())
}

pub(crate) fn save_cached_hub_token(
    token_file: &Path,
    hub_base_url: &str,
    server_id: &str,
    server_token: &str,
) -> anyhow::Result<()> {
    let _guard = HUB_TOKEN_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut store: HubTokenStore = std::fs::read_to_string(token_file)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    store.schema_version = 1;
    let claimed_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let key = hub_token_store_key(hub_base_url, server_id);
    store.tokens.insert(
        key,
        HubTokenEntry {
            hub_url: hub_base_url.trim_end_matches('/').to_owned(),
            server_id: server_id.to_owned(),
            server_token: server_token.to_owned(),
            claimed_at,
        },
    );

    if let Some(parent) = token_file.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }

    let serialized = serde_json::to_string_pretty(&store)?;
    let seq = HUB_TOKEN_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        ".{}.tmp.{}.{seq}",
        token_file
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("dmrun-hub-token.json"),
        std::process::id()
    );
    let tmp_path = token_file.with_file_name(tmp_name);

    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp_path)?;
        f.write_all(serialized.as_bytes())?;
        f.write_all(b"\n")?;
        f.sync_all()?;
        std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp_path)?;
        f.write_all(serialized.as_bytes())?;
        f.write_all(b"\n")?;
        f.sync_all()?;
    }

    if let Err(err) = std::fs::rename(&tmp_path, token_file) {
        #[cfg(windows)]
        {
            let _ = std::fs::remove_file(token_file);
            if let Err(err2) = std::fs::rename(&tmp_path, token_file) {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(anyhow::anyhow!(
                    "rename token file {}: {err}; retry: {err2}",
                    token_file.display()
                ));
            }
        }
        #[cfg(not(windows))]
        {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err.into());
        }
    }
    Ok(())
}

type HubStop = (std::sync::Mutex<bool>, std::sync::Condvar);

/// Handle to one or more background Hub heartbeat threads; sends best-effort `online: false`
/// heartbeats to every configured Hub in parallel on clean shutdown without blocking the VM tick loop.
pub struct HubHeartbeatHandle {
    stop: Arc<HubStop>,
    workers: Vec<thread::JoinHandle<()>>,
}

impl HubHeartbeatHandle {
    fn request_stop((lock, cv): &HubStop) {
        *lock.lock().unwrap() = true;
        cv.notify_all();
    }

    pub fn shutdown(&mut self) {
        Self::request_stop(&self.stop);
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

impl Drop for HubHeartbeatHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn read_live_status_snapshot(status: &ServerStatus) -> (Option<String>, u64) {
    let raw = status.lock().unwrap().clone();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
        let name = v
            .get("name")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let players = v.get("players").and_then(serde_json::Value::as_u64).unwrap_or(0);
        return (name, players);
    }
    (None, 0)
}

enum ClaimError {
    AlreadyClaimed(String),
    Transient(String),
}

fn post_hub_claim(
    agent: &ureq::Agent,
    claim_url: &str,
    payload: &serde_json::Value,
) -> std::result::Result<String, ClaimError> {
    let req = agent
        .post(claim_url)
        .set("Content-Type", "application/json")
        .set("Accept", "application/json");
    match req.send_string(&payload.to_string()) {
        Ok(resp) => {
            let body = resp
                .into_string()
                .map_err(|e| ClaimError::Transient(format!("read claim response: {e}")))?;
            let json: serde_json::Value = serde_json::from_str(&body)
                .map_err(|e| ClaimError::Transient(format!("parse claim JSON: {e}")))?;
            let token = json
                .get("server_token")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ClaimError::Transient("claim response missing server_token".into()))?;
            Ok(token.to_owned())
        }
        Err(ureq::Error::Status(409, resp)) => {
            let body = resp.into_string().unwrap_or_default();
            let brief = body.trim();
            Err(ClaimError::AlreadyClaimed(if brief.is_empty() {
                "HTTP 409 Conflict".into()
            } else {
                format!("HTTP 409: {}", &brief[..brief.floor_char_boundary(160.min(brief.len()))])
            }))
        }
        Err(ureq::Error::Status(code, resp)) => {
            let body = resp.into_string().unwrap_or_default();
            let brief = body.trim();
            Err(ClaimError::Transient(if brief.is_empty() {
                format!("HTTP {code}")
            } else {
                format!("HTTP {code}: {}", &brief[..brief.floor_char_boundary(160.min(brief.len()))])
            }))
        }
        Err(ureq::Error::Transport(err)) => Err(ClaimError::Transient(format!("transport error: {err}"))),
    }
}

fn post_hub_heartbeat(
    agent: &ureq::Agent,
    heartbeat_url: &str,
    token: Option<&str>,
    payload: &serde_json::Value,
) -> std::result::Result<u16, String> {
    let mut req = agent
        .post(heartbeat_url)
        .set("Content-Type", "application/json")
        .set("Accept", "application/json");
    if let Some(tok) = token {
        req = req.set("Authorization", &format!("Bearer {tok}"));
    }
    match req.send_string(&payload.to_string()) {
        Ok(resp) => Ok(resp.status()),
        Err(ureq::Error::Status(code, resp)) => {
            let body = resp.into_string().unwrap_or_default();
            let brief = body.trim();
            if brief.is_empty() {
                Err(format!("HTTP {code}"))
            } else {
                Err(format!("HTTP {code}: {}", &brief[..brief.floor_char_boundary(160.min(brief.len()))]))
            }
        }
        Err(ureq::Error::Transport(err)) => Err(format!("transport error: {err}")),
    }
}

fn build_hub_agent(url: &str, timeout: Duration) -> ureq::Agent {
    let is_loopback = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .is_some_and(|h| h == "localhost" || h == "127.0.0.1" || h == "::1" || h == "[::1]");
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(timeout)
        .timeout_read(timeout)
        .timeout_write(timeout)
        .timeout(timeout)
        .user_agent("DMRun-Server/0.1");
    if is_loopback {
        builder = builder.try_proxy_from_env(false);
    }
    builder.build()
}

/// Spawn independent non-blocking background heartbeat/claim threads for one or more
/// federated CF Hubs. Each Hub maintains its own claimed token keyed by `(hub_url, server_id)`
/// in `cfg.token_file`, retries independently with exponential backoff, and receives a
/// best-effort `online: false` heartbeat in parallel on clean shutdown.
pub fn spawn_hub_heartbeats(
    cfgs: Vec<HubHeartbeatConfig>,
    status: ServerStatus,
) -> HubHeartbeatHandle {
    start_hub_workers(cfgs, status, Arc::new(HubStop::default()))
}

fn start_hub_workers(
    cfgs: Vec<HubHeartbeatConfig>,
    status: ServerStatus,
    stop: Arc<HubStop>,
) -> HubHeartbeatHandle {
    if let Some(first) = cfgs.first() {
        if first.public_url_is_fallback {
            eprintln!(
                "[hub] warning: --public-url / DMRUN_PUBLIC_URL not set; advertising fallback address {}",
                first.public_url
            );
        }
    }

    let mut workers = Vec::with_capacity(cfgs.len());

    for (idx, cfg) in cfgs.into_iter().enumerate() {
        let stop_worker = Arc::clone(&stop);
        let status_worker = status.clone();
        let thread_name = if idx == 0 {
            "dmrun-hub-heartbeat".to_owned()
        } else {
            format!("dmrun-hub-heartbeat-{}", idx + 1)
        };
        let worker = thread::Builder::new()
            .name(thread_name)
            .spawn(move || {
                run_hub_heartbeat_loop(cfg, status_worker, stop_worker);
            })
            .expect("spawn dmrun-hub-heartbeat thread");
        workers.push(worker);
    }

    HubHeartbeatHandle { stop, workers }
}

/// Bind only the serving world's workers to its lifecycle. Library callers
/// of spawn_hub_heartbeats still control their independent handles.
pub(crate) fn spawn_world_heartbeats(
    cfgs: Vec<HubHeartbeatConfig>,
    status: ServerStatus,
) -> HubHeartbeatHandle {
    // Register before spawning. A new thread may run after the old world
    // has already sealed admission, even if the caller saw Ready.
    let stop = Arc::new(HubStop::default());
    *probe().hub_stop.lock().unwrap() = Some(Arc::downgrade(&stop));
    if probe().phase() == ProbePhase::ShuttingDown {
        HubHeartbeatHandle::request_stop(&stop);
    }
    start_hub_workers(cfgs, status, stop)
}

/// Spawn a single background Hub heartbeat thread (convenience wrapper around [`spawn_hub_heartbeats`]).
#[allow(dead_code)]
pub fn spawn_hub_heartbeat(cfg: HubHeartbeatConfig, status: ServerStatus) -> HubHeartbeatHandle {
    spawn_hub_heartbeats(vec![cfg], status)
}

fn run_hub_heartbeat_loop(
    cfg: HubHeartbeatConfig,
    status: ServerStatus,
    stop_worker: Arc<HubStop>,
) {
    let agent = build_hub_agent(&cfg.heartbeat_url, HUB_HEARTBEAT_TIMEOUT);
    let claim_agent = build_hub_agent(&cfg.claim_url, HUB_CLAIM_TIMEOUT);
    let mut active_token: Option<String> = cfg.token.clone();
    if active_token.is_none() {
        if let Some(cached) =
            load_cached_hub_token(&cfg.token_file, &cfg.hub_base_url, &cfg.server_id)
        {
            eprintln!(
                "[hub] loaded cached token for '{}' on {} from {}",
                cfg.server_id, cfg.hub_base_url, cfg.token_file_display
            );
            active_token = Some(cached);
        }
    }
    let mut registered_once = false;
    let mut consecutive_failures: u32 = 0;

    loop {
        let (live_name, players) = read_live_status_snapshot(&status);
        // A stop can predate the first iteration or arrive while reading
        // the snapshot. Never hold this lock across a network request.
        if *stop_worker.0.lock().unwrap() {
            break;
        }
        let wait_dur = if active_token.is_none() {
            let claim_payload = cfg.build_claim_payload(live_name.as_deref(), players);
            match post_hub_claim(&claim_agent, &cfg.claim_url, &claim_payload) {
                Ok(server_token) => {
                    if let Err(err) = save_cached_hub_token(
                        &cfg.token_file,
                        &cfg.hub_base_url,
                        &cfg.server_id,
                        &server_token,
                    ) {
                        eprintln!(
                            "[hub] Registered with DMRun Hub ({}) (warning: failed to save token to {}: {err})",
                            cfg.hub_base_url, cfg.token_file_display
                        );
                    } else {
                        eprintln!(
                            "[hub] Registered with DMRun Hub ({}) and saved token to {}",
                            cfg.hub_base_url, cfg.token_file_display
                        );
                    }
                    active_token = Some(server_token);
                    registered_once = true;
                    consecutive_failures = 0;
                    cfg.interval
                }
                Err(ClaimError::AlreadyClaimed(err)) => {
                    consecutive_failures = consecutive_failures.saturating_add(1);
                    if consecutive_failures == 1 || consecutive_failures.is_power_of_two() {
                        eprintln!(
                            "[hub] server id '{}' is already claimed on {} ({err}); supply --hub-token / [hub].token or choose a different server id",
                            cfg.server_id, cfg.hub_base_url
                        );
                    }
                    cfg.interval
                }
                Err(ClaimError::Transient(err)) => {
                    consecutive_failures = consecutive_failures.saturating_add(1);
                    if consecutive_failures == 1 || consecutive_failures.is_power_of_two() {
                        eprintln!(
                            "[hub] self-claim failed for '{}' at {} (attempt #{consecutive_failures}): {err}",
                            cfg.server_id, cfg.claim_url
                        );
                    }
                    let backoff_secs = (15u64)
                        .saturating_mul(1u64 << (consecutive_failures.saturating_sub(1).min(2)));
                    Duration::from_secs(backoff_secs).min(cfg.interval)
                }
            }
        } else {
            let payload = cfg.build_payload(live_name.as_deref(), players, true);
            match post_hub_heartbeat(
                &agent,
                &cfg.heartbeat_url,
                active_token.as_deref(),
                &payload,
            ) {
                Ok(_) => {
                    if !registered_once {
                        eprintln!(
                            "[hub] registered server '{}' ({}) -> {}",
                            cfg.server_id, cfg.public_url, cfg.heartbeat_url
                        );
                        registered_once = true;
                    } else if consecutive_failures > 0 {
                        eprintln!(
                            "[hub] heartbeat recovered for '{}' on {} after {} failure(s)",
                            cfg.server_id, cfg.hub_base_url, consecutive_failures
                        );
                    }
                    consecutive_failures = 0;
                    cfg.interval
                }
                Err(err) => {
                    consecutive_failures = consecutive_failures.saturating_add(1);
                    // Log first error and exponential powers of two to avoid stderr floods.
                    if consecutive_failures == 1 || consecutive_failures.is_power_of_two() {
                        eprintln!(
                            "[hub] heartbeat failed for '{}' on {} (attempt #{consecutive_failures}): {err}",
                            cfg.server_id, cfg.hub_base_url
                        );
                    }
                    let backoff_secs = (15u64)
                        .saturating_mul(1u64 << (consecutive_failures.saturating_sub(1).min(2)));
                    Duration::from_secs(backoff_secs).min(cfg.interval)
                }
            }
        };

        let (lock, cv) = &*stop_worker;
        let guard = lock.lock().unwrap();
        if *guard {
            break;
        }
        let (guard, _) = cv.wait_timeout(guard, wait_dur).unwrap();
        if *guard {
            break;
        }
    }

    // Best-effort offline announcement on clean shutdown (only when we hold a token).
    if let Some(tok) = active_token.as_deref() {
        let (live_name, _) = read_live_status_snapshot(&status);
        let offline_payload = cfg.build_payload(live_name.as_deref(), 0, false);
        let shutdown_agent =
            build_hub_agent(&cfg.heartbeat_url, HUB_HEARTBEAT_SHUTDOWN_TIMEOUT);
        match post_hub_heartbeat(
            &shutdown_agent,
            &cfg.heartbeat_url,
            Some(tok),
            &offline_payload,
        ) {
            Ok(_) => eprintln!(
                "[hub] sent offline heartbeat for '{}' to {}",
                cfg.server_id, cfg.hub_base_url
            ),
            Err(err) => eprintln!(
                "[hub] best-effort offline heartbeat skipped for '{}' on {}: {err}",
                cfg.server_id, cfg.hub_base_url
            ),
        }
    }
}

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
            "boot": crate::BOOT_TIME.get().copied().unwrap_or(0),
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

pub fn spawn_http(bind: std::net::SocketAddr, client_dir: PathBuf, rsc_root: PathBuf, cache: CacheFiles, skin: String, status: ServerStatus, events: Sender<NetEvent>, next_conn: Arc<AtomicU64>, topic_enabled: bool, cdn: Option<AssetCdn>, admin: Option<Arc<crate::hot_reload::Admin>>) -> anyhow::Result<()> {
    let server = tiny_http::Server::from_listener(http_listener(bind)?, None).map_err(|e| anyhow::anyhow!("{e}"))?;
    #[cfg(feature = "view-quic")]
    if matches!(&cache, CacheFiles::World(..)) {
        if let Err(error) = view_rescue_quic::start() {
            eprintln!("[net] WebTransport unavailable: {error}");
        }
    }
    // Keep password derivation and slow mail transports off the asset-serving thread.
    let (auth_tx,auth_rx) = std::sync::mpsc::sync_channel(16);
    let auth_rx = Arc::new(std::sync::Mutex::new(auth_rx));
    if crate::auth::http_service().is_some() {
        for _ in 0..4 {
            let rx = auth_rx.clone();
            thread::spawn(move || loop {
                let request = rx.lock().unwrap().recv();
                match request {
                    Ok((req, _handshake)) => auth_request(req, crate::auth::http_service()),
                    Err(_) => break,
                }
            });
        }
    }
    let trace_cache = crate::settings::env_var_os("DMRUN_TRACE_HTTP_CACHE").is_some();
    let frames = icon_frame::worker(trace_cache);
    let assets = http_asset::Workers::new();
    let rsc_root = Arc::new(rsc_root);
    let admin_workers = std::sync::OnceLock::new();
    let movement_workers = std::sync::OnceLock::new();
    let movement = (matches!(cache, CacheFiles::World(..)) && movement_trace::Store::is_enabled())
        .then(|| Arc::new(movement_trace::Store::new(&rsc_root)));
    let active_http_topics = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let client = Arc::new(ClientAssets { client_dir, skin, status, cdn, admin: admin.clone(),
        tile_dir: std::env::var_os("DMRUN_TILE_ATLAS_DIR").filter(|v| !v.is_empty()).map(PathBuf::from),
        branding: ServerBranding::from_env() });
    thread::spawn(move || {
        let mut pending: Vec<PendingCacheRequest> = Vec::new();
        let mut next_poll = Instant::now();
        loop {
            let now = Instant::now();
            if !pending.is_empty() && now >= next_poll {
                let mut i = 0;
                while i < pending.len() {
                    let result = cache.open(&rsc_root, &pending[i].path);
                    if matches!(result, Ok(CacheLookup::Unpublished)) && now < pending[i].deadline {
                        i += 1;
                        continue;
                    }
                    let item = pending.swap_remove(i);
                    respond_cache(item.request, &item.path, result, &frames, &assets, trace_cache);
                }
                next_poll = now + CACHE_POLL;
            }
            let req = if pending.is_empty() {
                match server.recv() {
                    Ok(req) => req,
                    Err(_) => break,
                }
            } else {
                match server.recv_timeout(next_poll.saturating_duration_since(Instant::now())) {
                    Ok(Some(req)) => req,
                    Ok(None) => continue,
                    Err(_) => break,
                }
            };
            crate::metrics::global().inc_http_requests();
            let req_path = req.url().split('?').next().unwrap_or("");
            if matches!(req_path, "/healthz" | "/readyz") {
                serve_probe(req, probe(), crate::shutdown::requested());
                continue;
            }
            if req_path == "/metrics" {
                assets.submit(req, |req| crate::metrics::serve_http(req, admission::behind_proxy()));
                continue;
            }
            if req_path == movement_trace::PATH {
                if let Some(store) = movement.as_ref() {
                    let workers = movement_workers.get_or_init(http_asset::Workers::new);
                    let store = store.clone();
                    if let Some(req) = workers.try_submit(req, move |req| store.serve(req)) {
                        movement_trace::respond(req, 503);
                    }
                } else {
                    movement_trace::respond(req, 404);
                }
                continue;
            }
            if req.url().starts_with("/admin/") {
                let workers = admin_workers.get_or_init(http_asset::Workers::new);
                let admin = admin.clone();
                let mapping_tx = matches!(&cache, CacheFiles::World(..)).then(|| events.clone());
                workers.submit(req, move |req| admin::serve(req, admin, mapping_tx));
                continue;
            }
            if req.url().starts_with("/auth/") {
                let http_auth = crate::auth::http_service();
                if http_auth.is_none() || req_path == "/auth/config" {
                    auth_request(req, http_auth);
                } else if let Some(handshake) = admission::handshake() {
                    if let Err(error) = auth_tx.try_send((req, handshake)) {
                        use std::sync::mpsc::TrySendError::{Disconnected, Full};
                        let (Disconnected((req, _)) | Full((req, _))) = error;
                        auth_response(req,503,serde_json::json!({"error":"busy"}));
                    }
                } else {
                    auth_response(req,503,serde_json::json!({"error":"busy"}));
                }
                continue;
            }
            if req.body_length().is_some_and(|len| len > 0)
                || req.headers().iter().any(|h| h.field.equiv("Transfer-Encoding"))
            {
                let _ = req.respond(tiny_http::Response::empty(400));
                continue;
            }
            if req.headers().iter().any(|h| h.field.equiv("Upgrade") && h.value.as_str().eq_ignore_ascii_case("websocket")) {
                let events = events.clone();
                let conn = next_conn.fetch_add(1, Ordering::Relaxed);
                if let Some(handshake) = admission::handshake() {
                    if thread::Builder::new()
                        .name("dmrun-ws-upgrade".into())
                        .spawn(move || upgrade_ws(req, events, conn, handshake))
                        .is_err()
                    {
                        eprintln!("[http] failed to spawn websocket upgrade thread");
                    }
                } else {
                    let _ = req.respond(tiny_http::Response::empty(503));
                }
                continue;
            }
            if topic_enabled && req.url().split('?').next() == Some("/byond-topic") {
                if let Some(slot) = try_acquire_topic_slot(&active_http_topics) {
                    let events = events.clone();
                    let _ = thread::Builder::new()
                        .name("dmrun-http-topic".into())
                        .spawn(move || {
                            let _slot = slot;
                            respond_http_topic(req, events);
                        });
                } else {
                    let _ = req.respond(tiny_http::Response::empty(503));
                }
                continue;
            }
            let url = req.url().split('?').next().unwrap_or("/").to_string();
            if let Some(rest) = url.strip_prefix("/cache/") {
                let result = cache.open(&rsc_root, rest);
                if matches!(result, Ok(CacheLookup::Unpublished)) && waits_for_browser_resource(&req)
                    && pending.len() < MAX_PENDING_CACHE_REQUESTS {
                    pending.push(PendingCacheRequest {
                        request: req, path: rest.to_owned(), deadline: Instant::now() + CACHE_WAIT,
                    });
                } else {
                    respond_cache(req, rest, result, &frames, &assets, trace_cache);
                }
                continue;
            }
            if url == "/favicon.ico" {
                let _ = req.respond(tiny_http::Response::empty(204));
                continue;
            }
            let client = client.clone();
            let root = rsc_root.clone();
            assets.submit(req, move |req| client.respond(req, &url, &root));
        }
    });
    Ok(())
}

fn cdn_game_resource(rel: &str) -> bool {
    if rel.contains(['\\', ':'])
        || !rel.split('/').all(|part| !matches!(part, "" | "." | "..") && !part.chars().any(char::is_control))
    {
        return false;
    }
    let mut parts = rel.split('/');
    let top = parts.next().unwrap_or("");
    let second = parts.next();
    if top.eq_ignore_ascii_case("config") {
        return second.is_some_and(|dir| {
            dir.eq_ignore_ascii_case("title_music") || dir.eq_ignore_ascii_case("jukebox_music")
        }) && parts.next().is_some();
    }
    !matches!(top.to_ascii_lowercase().as_str(), "data" | "tmp")
}

struct ClientAssets {
    tile_dir: Option<PathBuf>,
    client_dir: PathBuf,
    skin: String,
    status: ServerStatus,
    cdn: Option<AssetCdn>,
    admin: Option<Arc<crate::hot_reload::Admin>>,
    branding: ServerBranding,
}

impl ClientAssets {
    fn respond(&self, req: tiny_http::Request, url: &str, rsc_root: &Path) {
        let Self { client_dir, skin, status, cdn, admin, tile_dir, branding } = self;
        let tile_dir = tile_dir.as_deref().filter(|_| tile_atlas::requested(&req));
        if matches!(url, "/meta-batch" | "/rsc-batch") {
            respond_batch(req, rsc_root, url == "/meta-batch", tile_dir);
            return;
        }
        if let Some(rest) = url.strip_prefix("/rsc/") {
            let rel = path_decode(rest);
            let resource = game_resource(rsc_root, &rel);
            if let Some(cdn) = cdn.as_ref().filter(|_| !req.url().contains("?v=") && resource.is_some() && cdn_game_resource(&rel)) {
                cdn.redirect(req, &format!("rsc/{rel}"));
                return;
            }
            let mut opened = resource.and_then(|path| open_regular(&path).ok().flatten());
            if let Some((file, len)) = opened.as_mut() {
                if *len <= tile_atlas::MAX_SOURCE as u64 && is_atlas(Path::new(&rel)) {
                    if let Some(directory) = tile_dir {
                        use std::io::Seek;
                        let mut source = Vec::with_capacity(*len as usize);
                        if (&mut *file).take(*len).read_to_end(&mut source).is_ok() {
                            if let Some(wire) = tile_atlas::single(directory, &source) {
                                http_asset::respond_gzip(req, wire, tile_atlas::MIME);
                                return;
                            }
                        }
                        if file.rewind().is_err() { let _ = req.respond(empty_cors(500)); return; }
                    }
                }
                if is_atlas(Path::new(&rel)) && media_opt::accepts_webp(&req) {
                    let is_dmi = Path::new(&rel)
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("dmi"));
                    if let Some(webp) = media_opt::optimize_atlas_file(rsc_root, file, *len, is_dmi) {
                        let base_version = http_asset::file_version(file, 0, *len)
                            .unwrap_or_else(|_| http_asset::digest(&webp));
                        let version = format!("{base_version}-webp");
                        let wlen = webp.len();
                        let body = tiny_http::Response::new(
                            200.into(),
                            vec![http_asset::header("X-Content-Type-Options", "nosniff")],
                            io::Cursor::new(webp),
                            Some(wlen),
                            None,
                        )
                        .boxed();
                        http_asset::respond(req, body, "image/webp", &version);
                        return;
                    }
                }
                if media_opt::is_optimizable_audio(Path::new(&rel)) {
                    if let Some(target) = media_opt::negotiate_audio(&req) {
                        let ext = Path::new(&rel).extension().and_then(|e| e.to_str()).unwrap_or("");
                        if let Some(audio) = media_opt::optimize_audio_file(rsc_root, file, *len, ext, target) {
                            let base_version = http_asset::file_version(file, 0, *len)
                                .unwrap_or_else(|_| http_asset::digest(&audio));
                            let version = format!("{base_version}-{}", target.suffix());
                            let alen = audio.len();
                            let body = tiny_http::Response::new(
                                200.into(),
                                vec![http_asset::header("X-Content-Type-Options", "nosniff")],
                                io::Cursor::new(audio),
                                Some(alen),
                                None,
                            )
                            .boxed();
                            http_asset::respond(req, body, target.mime(), &version);
                            return;
                        }
                    }
                }
            }
            let response = opened.and_then(|(file, len)| {
                    let len = usize::try_from(len).ok()?;
                    let version = http_asset::file_version(&file, 0, len as u64).ok()?;
                    let body = tiny_http::Response::new(200.into(), vec![http_asset::header("X-Content-Type-Options", "nosniff")],
                        file.take(len as u64), Some(len), None).boxed();
                    Some((body, version))
                });
            match response {
                Some((body, version)) => http_asset::respond(req, body, content_type(&path_decode(rest)), &version),
                None => { let _ = req.respond(empty_cors(404)); }
            }
            return;
        }
        if (url.starts_with("/rgba/") || url.starts_with("/meta/")) && selects_icon_frame(req.url()) {
            let _ = req.respond(empty_cors(400));
            return;
        }
        let (body, ctype): (Option<Vec<u8>>, &str) = if url == "/" {
            let page = std::fs::read(client_dir.join("index.html")).ok().map(|mut page| {
                if let Some(head) = cdn.as_ref().and_then(|_| page.windows(6).position(|tag| tag == b"<head>")) {
                    page.splice(head + 6..head + 6, b"<meta name=dmrun-asset-cdn>".iter().copied());
                }
                page
            });
            (page, "text/html; charset=utf-8")
        } else if matches!(url, "/brand/dmrun-mark.png" | "/brand/dmrun-icon.png") {
            let file = safe_join(client_dir, &url[1..], false).filter(|path| path.is_file());
            if let Some(cdn) = cdn.as_ref().filter(|_| file.is_some()) {
                cdn.redirect(req, &url[1..]);
                return;
            }
            (file.and_then(|p| std::fs::read(p).ok()), "image/png")
        } else if url == "/skin" {
            (Some(admin.as_ref().map_or_else(|| skin.as_bytes().to_vec(), |a| a.skin.read().unwrap().as_bytes().to_vec())), "application/json")
        } else if url == "/status" {
            let mut body = status.lock().unwrap().clone();
            // The cached world snapshot can predate admission or a drain. Preserve
            // the legacy payload while open and sample the live gate on this request.
            let closed_phase = admission::closed_phase();
            if closed_phase.is_some() || admin.is_some() || !branding.is_empty() {
                let mut data = serde_json::from_str(&body).unwrap_or_else(|_| serde_json::json!({}));
                if let Some(admin) = admin {
                    admin.status(&mut data);
                }
                branding.apply(&mut data);
                if let Some(phase) = closed_phase {
                    data["admission_open"] = serde_json::Value::Bool(false);
                    data["admission_phase"] = serde_json::Value::from(phase);
                }
                body = data.to_string();
            }
            (Some(body.into_bytes()), "application/json")
        } else if let Some(rest) = url.strip_prefix("/tracker/") {
            let rest = path_decode(rest);
            (code_asset(&client_dir.join("tracker"), &rest).and_then(|p| std::fs::read(p).ok()), content_type(&rest))
        } else if let Some(rest) = url.strip_prefix("/vendor/tracker/") {
            let rest = path_decode(rest);
            (code_asset(&client_dir.join("node_modules/chiptune3"), &rest).and_then(|p| std::fs::read(p).ok()), content_type(&rest))
        } else if let Some(rest) = url.strip_prefix("/dist/") {
            let rest = path_decode(rest);
            let file = safe_join(&client_dir.join("dist"), &rest, false).filter(|p| p.is_file());
            if let Some(cdn) = cdn.as_ref().filter(|_| !admin.as_ref().is_some_and(|a| a.client_updated()) && file.is_some() && content_type(&rest) == "text/javascript") {
                cdn.redirect(req, &format!("dist/{rest}"));
                return;
            }
            (file.and_then(|p| std::fs::read(p).ok()), content_type(&rest))
        } else if let Some(rest) = url.strip_prefix("/rgba/") {
            let rest = &path_decode(rest);
            (game_resource(rsc_root, rest).and_then(|p| raw_rgba(&p).ok()), "application/octet-stream")
        } else if let Some(rest) = url.strip_prefix("/meta/") {
            let rest = &path_decode(rest);
            (game_resource(rsc_root, rest).and_then(|p| dmi_meta(&p).ok()).map(String::into_bytes), "application/json")
        } else {
            (None, "text/plain")
        };
        match body {
            Some(b) => http_asset::bytes(req, b, ctype),
            None => { let _ = req.respond(tiny_http::Response::from_string("not found").with_status_code(404)); }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn asset_batches_validate_paths_and_preserve_individual_resources() {
        let root = tempfile::tempdir().unwrap();
        let bytes = include_bytes!("../../tests/native/equipment.dmi");
        let atlas = root.path().join("name+#.DMI");
        std::fs::write(&atlas, bytes).unwrap();
        let outside = tempfile::tempdir().unwrap();
        let secret = outside.path().join("secret.txt");
        std::fs::write(&secret, b"private file").unwrap();
        symlink(&secret, root.path().join("outside.dmi")).unwrap();
        std::fs::write(root.path().join("local.txt"), b"private content").unwrap();
        symlink(root.path().join("local.txt"), root.path().join("inside.dmi")).unwrap();

        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let worker = thread::spawn(move || {
            let client = ClientAssets { client_dir: root.path().into(), skin: "{}".into(),
                status: Default::default(), cdn: None, admin: None, tile_dir: None,
                branding: Default::default() };
            for req in listener.incoming_requests().take(10) {
                let path = req.url().split('?').next().unwrap().to_owned();
                client.respond(req, &path, root.path());
            }
        });
        let get = |url: &str, coding: &str| {
            let response = ureq::get(&format!("http://{addr}{url}")).set("Accept-Encoding", coding).call();
            let response = match response {
                Ok(response) | Err(ureq::Error::Status(_, response)) => response,
                Err(err) => panic!("{err}"),
            };
            let status = response.status();
            let encoding = response.header("Content-Encoding").map(str::to_owned);
            let mut bytes = Vec::new();
            response.into_reader().read_to_end(&mut bytes).unwrap();
            (status, encoding, bytes)
        };
        let (status, encoding, encoded) = get(
            "/meta-batch?path=name%2B%23.DMI&path=absent.png&path=outside.dmi&path=inside.dmi", "br");
        assert_eq!((status, encoding.as_deref()), (200, Some("br")));
        let decoded: serde_json::Value = serde_json::from_reader(
            brotli::Decompressor::new(&encoded[..], 4096)).unwrap();
        let (status, _, solo) = get("/meta/name%2B%23.DMI", "identity");
        assert_eq!(status, 200);
        let solo: serde_json::Value = serde_json::from_slice(&solo).unwrap();
        assert_eq!(decoded, serde_json::json!({"name+#.DMI": solo}));
        let (status, _, pack) = get("/rsc-batch?path=outside.dmi&path=name%2B%23.DMI&path=inside.dmi", "identity");
        assert_eq!(status, 200);
        assert_eq!(pack[..4], [0; 4]);
        assert_eq!(pack[4..8], (bytes.len() as u32).to_le_bytes());
        assert_eq!(&pack[8..8+bytes.len()], bytes);
        assert_eq!(pack[8+bytes.len()..], [0; 4]);
        for path in ["config/file.json", "%2e%2e/a.dmi", "foo%5c..%5ca.png", "%2fa.png", "a%00.png"] {
            assert_eq!(get(&format!("/meta-batch?path={path}"), "identity").0, 400);
        }
        let query = vec!["path=x.png"; MAX_META_PATHS + 1].join("&");
        assert_eq!(get(&format!("/meta-batch?{query}"), "identity").0, 413);
        let query = format!("/rsc-batch?path={}.png", "x".repeat(MAX_BATCH_QUERY));
        assert_eq!(get(&query, "identity").0, 413);
        worker.join().unwrap();
    }

    #[test]
    fn rsc_batch_serves_large_dmi_sheets_up_to_limit_and_skips_oversized() {
        let root = tempfile::tempdir().unwrap();
        let smoke_bytes = vec![0x5au8; 2_100_000];
        let huge_bytes = vec![0x3cu8; (MAX_ATLAS_BYTES as usize) + 1];
        std::fs::write(root.path().join("96x96.dmi"), &smoke_bytes).unwrap();
        std::fs::write(root.path().join("huge.dmi"), &huge_bytes).unwrap();

        let single = atlas_batch(root.path(), vec!["96x96.dmi".into()], false);
        assert_eq!(single.len(), 4 + smoke_bytes.len());
        assert_eq!(&single[..4], &(smoke_bytes.len() as u32).to_le_bytes());
        assert_eq!(&single[4..], smoke_bytes.as_slice());

        let mixed = atlas_batch(root.path(), vec!["96x96.dmi".into(), "huge.dmi".into()], false);
        assert_eq!(mixed.len(), 4 + smoke_bytes.len() + 4);
        assert_eq!(&mixed[..4], &(smoke_bytes.len() as u32).to_le_bytes());
        assert_eq!(&mixed[4..4 + smoke_bytes.len()], smoke_bytes.as_slice());
        assert_eq!(&mixed[4 + smoke_bytes.len()..], &[0, 0, 0, 0]);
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
        let batch: serde_json::Value = serde_json::from_slice(&meta_batch(dir.path(), vec!["animation.dmi".into()])).unwrap();
        assert_eq!(batch, serde_json::json!({"animation.dmi": meta}));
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
        client.write_all(raw).unwrap();
        client.shutdown(Shutdown::Write).unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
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
mod websocket_tests {
    use super::*;
    use outbound::{
        MAX_PENDING_EVENTS, MAX_PENDING_EVENT_BYTES, MAX_PENDING_VIEWS, MAX_PENDING_VIEW_BYTES,
    };
    use serde_json::{json, Value};
    use std::net::SocketAddr;
    use std::sync::Barrier;
    use tungstenite::WebSocket;

    fn paused_out() -> (Arc<BrowserOut>, WsOut) {
        let writer = Arc::new(BrowserOut::new(false, false, false));
        let out = WsOut {
            sink: OutSink::Browser(writer.clone()),
            native_catalog: None,
            auth_verified: false,
            supports_sight_turf: false,
        };
        (writer, out)
    }

    fn drain_one(writer: &BrowserOut) -> String {
        let mut batch = Vec::new();
        assert!(matches!(writer.next_batch(&mut batch, 1), Next::Ready));
        let text = batch.pop().unwrap().payload.into_text();
        writer.finish_write();
        text
    }

    #[test]
    fn in_flight_batch_keeps_fifo_and_byte_accounting_until_flush() {
        let (writer, out) = paused_out();
        for text in ["one", "two", "three"] {
            out.send(text.into()).unwrap();
        }
        let mut batch = Vec::new();
        assert!(matches!(writer.next_batch(&mut batch, 2), Next::Ready));
        assert_eq!(batch.iter().map(|message| message.payload.as_text()).collect::<Vec<_>>(), ["one", "two"]);
        assert_eq!(out.telemetry().queued_bytes, 11);
        writer.finish_write();
        assert_eq!(out.telemetry().queued_bytes, 5);
        assert_eq!(drain_one(&writer), "three");
    }

    #[test]
    fn paused_writer_keeps_the_latest_adjacent_full_view() {
        let (writer, out) = paused_out();
        out.send(r#"{"t":"view","frame":1}"#.into()).unwrap();
        let latest = r#"{ "frame": 2, "t": "view" }"#;
        out.send(latest.into()).unwrap();
        assert_eq!(out.telemetry().queued_bytes, latest.len());
        assert_eq!(out.telemetry().dropped_stale_views, 1);
        assert_eq!(drain_one(&writer), latest);
        assert!(matches!(writer.next_batch(&mut Vec::new(), 1), Next::Idle));
        assert_eq!(out.telemetry().queued_bytes, 0);
        assert!(!out.take_needs_full_resync());
    }

    #[test]
    fn game_events_are_fifo_barriers_for_coalescing() {
        let (writer, out) = paused_out();
        let mut expected = Vec::new();
        for (frame, event) in ["flick", "reboot", "chat", "skin", "replaced", "sound"]
            .into_iter()
            .enumerate()
        {
            expected.push(format!(r#"{{"t":"view","frame":{frame}}}"#));
            expected.push(format!(r#"{{"t":"{event}"}}"#));
        }
        expected.push(r#"{"t":"view","frame":10}"#.into());
        expected.push(r#"{"t":"view_delta","frame":11}"#.into());
        expected.push(r#"{"t":"view","frame":12}"#.into());
        for message in &expected {
            out.send(message.clone()).unwrap();
        }
        out.send(CLOSE.into()).unwrap();
        assert!(out.send(r#"{"t":"chat"}"#.into()).is_err());
        for message in expected {
            assert_eq!(drain_one(&writer), message);
        }
        assert_eq!(out.telemetry().dropped_stale_views, 0);
        assert!(matches!(writer.next_batch(&mut Vec::new(), 1), Next::Close { overloaded: false }));
    }

    #[test]
    fn delta_overflow_recovers_only_with_a_new_full_view() {
        let (writer, out) = paused_out();
        let first = r#"{"t":"view","frame":0}"#;
        let flick = r#"{"t":"flick","frame":0}"#;
        let delta = r#"{"t":"vdelta","frame":1}"#;
        out.send(first.into()).unwrap();
        out.send(flick.into()).unwrap();
        let deltas = 4_096;
        for _ in 0..deltas {
            out.send(delta.into()).unwrap();
            assert!(
                out.telemetry().queued_bytes
                    <= first.len() + flick.len() + (MAX_PENDING_VIEWS - 1) * delta.len()
            );
        }
        assert_eq!(out.telemetry().queued_bytes, first.len() + flick.len());
        assert_eq!(out.telemetry().dropped_stale_views, deltas);
        assert!(!out.take_needs_full_resync());
        assert_eq!(drain_one(&writer), first);
        let mut batch = Vec::new();
        assert!(matches!(writer.next_batch(&mut batch, 1), Next::Ready) && batch.len() == 1 && batch[0].payload.as_text() == flick);
        assert_eq!(out.telemetry().queued_bytes, flick.len());
        assert!(!out.take_needs_full_resync());
        writer.finish_write();
        assert!(out.take_needs_full_resync());
        assert!(!out.take_needs_full_resync());

        out.send(delta.into()).unwrap();
        assert!(matches!(writer.next_batch(&mut Vec::new(), 1), Next::Idle));
        let full = r#"{"t":"view","frame":2}"#;
        out.send_view_msg(false, full.into()).unwrap();
        out.send_view_msg(true, delta.into()).unwrap();
        assert_eq!(drain_one(&writer), full);
        assert_eq!(drain_one(&writer), delta);
        assert!(!out.take_needs_full_resync());
    }

    #[test]
    fn view_byte_budget_counts_capacity_and_allows_a_replacement_baseline() {
        let (writer, out) = paused_out();
        let mut oversized = String::with_capacity(MAX_PENDING_VIEW_BYTES + 1);
        oversized.push_str(r#"{"t":"view"}"#);
        out.send(oversized).unwrap();
        assert_eq!(out.telemetry().queued_bytes, 0);
        assert!(out.take_needs_full_resync());

        let mut delta = String::with_capacity(MAX_PENDING_VIEW_BYTES);
        delta.push_str(r#"{"t":"view_delta"}"#);
        out.send(r#"{"t":"view"}"#.into()).unwrap();
        assert_eq!(drain_one(&writer), r#"{"t":"view"}"#);
        // Fill the budget even though the serialized content is small.
        out.send(delta).unwrap();
        assert_eq!(out.telemetry().queued_bytes, MAX_PENDING_VIEW_BYTES);
        let full = r#"{"t":"view","frame":2}"#;
        out.send(full.into()).unwrap();
        assert_eq!(out.telemetry().queued_bytes, full.len());
        assert_eq!(out.telemetry().dropped_stale_views, 2);
        assert!(!out.take_needs_full_resync());
        assert_eq!(drain_one(&writer), full);
    }

    #[test]
    fn event_overload_rejects_new_events_and_drains_every_accepted_event() {
        let (writer, out) = paused_out();
        let mut first = String::with_capacity(MAX_PENDING_EVENT_BYTES);
        first.push_str(r#"{"t":"chat"}"#);
        out.send(first).unwrap();
        let rejected = r#"{"t":"browse"}"#;
        assert_eq!(out.send(rejected.into()).unwrap_err().0, rejected);
        assert_eq!(drain_one(&writer), r#"{"t":"chat"}"#);
        assert!(matches!(writer.next_batch(&mut Vec::new(), 1), Next::Close { overloaded: true }));

        let (writer, out) = paused_out();
        for sequence in 0..MAX_PENDING_EVENTS {
            out.send(format!(r#"{{"t":"chat","sequence":{sequence}}}"#))
                .unwrap();
        }
        assert!(out.send(rejected.into()).is_err());
        for sequence in 0..MAX_PENDING_EVENTS {
            assert_eq!(
                drain_one(&writer),
                format!(r#"{{"t":"chat","sequence":{sequence}}}"#)
            );
        }
        assert!(matches!(writer.next_batch(&mut Vec::new(), 1), Next::Close { overloaded: true }));
        writer.finish_session();
        assert_eq!(out.telemetry().queued_bytes, 0);
    }

    #[test]
    fn telemetry_sums_backlogs_and_takes_maximum_write_times() {
        let (writer_a, a) = paused_out();
        let (writer_b, b) = paused_out();
        for _ in 0..3 {
            a.send(r#"{"t":"view"}"#.into()).unwrap();
        }
        b.send(r#"{"t":"chat"}"#.into()).unwrap();
        writer_a.record_write(Duration::from_millis(21));
        writer_a.record_write(Duration::from_millis(1));
        writer_b.record_write(Duration::from_millis(5));
        let totals = WsOut::aggregate_telemetry([&a, &b]);
        assert_eq!(
            totals,
            WsTelemetry {
                queued_bytes: r#"{"t":"view"}{"t":"chat"}"#.len(),
                dropped_stale_views: 2,
                last_write_ms: 5,
                max_write_stall_ms: 21,
            }
        );
    }

    const IO_TIMEOUT: Duration = Duration::from_secs(8);

    fn connect_ws(addr: SocketAddr, key: &str) -> WebSocket<TcpStream> {
        let stream = TcpStream::connect_timeout(&addr, IO_TIMEOUT).unwrap();
        stream.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
        stream.set_write_timeout(Some(IO_TIMEOUT)).unwrap();
        let url = format!("ws://{addr}/?key={key}&view=delta");
        tungstenite::client(url, stream).unwrap().0
    }

    fn ping(ws: &mut WebSocket<TcpStream>, request: &str, expected: Value) {
        ws.send(Message::Text(request.into())).unwrap();
        let reply = ws.read().unwrap().into_text().unwrap();
        assert_eq!(serde_json::from_str::<Value>(&reply).unwrap(), expected);
    }


    #[test]
    fn large_outbound_text_reassembles_across_utf8_boundaries() {
        use tungstenite::protocol::Role;
        let text = "界".repeat(WS_FRAGMENT + 1);
        let mut server = WebSocket::from_raw_socket(io::Cursor::new(Vec::new()), Role::Server, Some(ws_config()));
        queue_text(&mut server, &mut None, text.clone()).unwrap();
        queue_text(&mut server, &mut None, "next".into()).unwrap();
        server.flush().unwrap();
        server.get_mut().set_position(0);
        let mut client = WebSocket::from_raw_socket(server.get_mut(), Role::Client, None);
        assert_eq!(client.read().unwrap(), Message::Text(text));
        assert_eq!(client.read().unwrap(), Message::Text("next".into()));
    }

    #[test]
    fn websocket_config_limits_frames_and_reassembled_messages() {
        use tungstenite::protocol::{frame::coding::{Data, OpCode}, frame::Frame, Role};
        for fragment in [false, true] {
            let mut client = WebSocket::from_raw_socket(io::Cursor::new(Vec::new()), Role::Client, None);
            if fragment {
                let first = Frame::message(vec![b'a'; MAX_WS_INPUT], OpCode::Data(Data::Text), false);
                let last = Frame::message(vec![b'b'], OpCode::Data(Data::Continue), true);
                client.send(Message::Frame(first)).unwrap();
                client.send(Message::Frame(last)).unwrap();
            } else {
                client.send(Message::Binary(vec![0; MAX_WS_INPUT + 1])).unwrap();
            }
            client.get_mut().set_position(0);
            let mut server = WebSocket::from_raw_socket(client.get_mut(), Role::Server, Some(ws_config()));
            assert!(matches!(server.read(), Err(WsError::Capacity(_))));
        }
    }

    #[test]
    fn transport_capture_follows_the_surviving_view_and_flush() {
        let (writer, out) = paused_out();
        let packet = r#"{"t":"view"}"#;
        out.send_view_traced(false, packet.into(), out.view_start(), true).unwrap();
        assert_eq!(drain_one(&writer), packet);

        out.set_view_capture(1);
        let stale = out.view_start();
        out.set_view_capture(2);
        out.send_view_traced(false, packet.into(), stale, true).unwrap();
        assert_eq!(drain_one(&writer), packet);
        for delta in [false, false, true] {
            out.send_view_traced(delta, packet.into(), out.view_start(), true).unwrap();
        }
        let mut batch = Vec::new();
        assert!(matches!(writer.next_batch(&mut batch, 16), Next::Ready));
        let flush = Instant::now();
        let samples: Vec<_> = batch.into_iter().map(|message| {
            let wire = serde_json::from_str::<Value>(message.payload.as_text()).unwrap();
            let stamp = message.view.unwrap();
            assert_eq!(wire["transportCapture"], 2);
            assert_eq!(wire["transportSeq"], stamp.seq);
            serde_json::to_value(stamp.flushed(flush, flush, flush)).unwrap()
        }).collect();
        assert_eq!(samples.len(), 2);
        assert_eq!(samples[0]["seq"], 2);
        assert_eq!(samples[1]["seq"], 3);
        assert_eq!(samples[0]["flushedMs"], samples[1]["flushedMs"]);
        assert_eq!(samples[1].as_object().unwrap().len(), 6);
        writer.finish_write();
        out.set_view_capture(0);
        assert!(out.view_start().is_none());
        writer.finish_session();
        out.set_view_capture(3);
        assert!(out.view_start().is_none());
    }

    #[test]
    fn idle_session_sends_protocol_ping_and_accepts_pong() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (events, _received) = channel();
        let worker = thread::spawn(move || serve_ws(listener.accept().unwrap().0, 1, events, admission::handshake().unwrap()));
        let mut ws = connect_ws(addr, "Idle");
        ws.get_ref().set_read_timeout(Some(Duration::from_secs(35))).unwrap();
        assert_eq!(ws.read().unwrap(), Message::Ping(b"dmrun".to_vec()));
        ws.flush().unwrap();
        ping(&mut ws, r#"{"t":"ping","id":1}"#, json!({"t":"pong","id":1}));
        ws.close(None).unwrap();
        worker.join().unwrap();
    }

    #[test]
    fn loopback_ping_echo_bypasses_the_tick_and_preserves_ordinary_input() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (events, received) = channel();
        let worker = thread::spawn(move || serve_ws(listener.accept().unwrap().0, 41, events, admission::handshake().unwrap()));
        let mut ws = connect_ws(addr, "Rtt");
        // The application event receiver is intentionally idle during ping.
        ping(
            &mut ws,
            r#"{"t":"ping","id":42,"ts":1234}"#,
            json!({"t":"pong","id":42,"ts":1234}),
        );
        ping(
            &mut ws,
            r#"{ "id": {"a":[null,true,"测试"]}, "t": "ping" }"#,
            json!({"t":"pong","id":{"a":[null,true,"测试"]}}),
        );
        ping(
            &mut ws,
            r#"{"t":"ping","ts":12.5}"#,
            json!({"t":"pong","ts":12.5}),
        );
        for text in [
            r#"{"t":"cmd","command":"north"}"#,
            r#"{"query":"ping","t":"topic"}"#,
            r#"{"t":"winget_reply","value":"ok"}"#,
        ] {
            ws.send(Message::Text(text.into())).unwrap();
        }
        let NetEvent::Connect {
            conn: 41,
            login,
            out,
        } = received.recv_timeout(IO_TIMEOUT).unwrap()
        else {
            panic!("missing connect event")
        };
        assert_eq!(login.key, "Rtt");
        assert!(login.view_delta);
        for expected in [
            r#"{"t":"cmd","command":"north"}"#,
            r#"{"query":"ping","t":"topic"}"#,
            r#"{"t":"winget_reply","value":"ok"}"#,
        ] {
            assert!(
                matches!(received.recv_timeout(IO_TIMEOUT).unwrap(), NetEvent::Input { conn: 41, text } if text == expected)
            );
        }
        out.send(r#"{"t":"chat","text":"hello"}"#.into()).unwrap();
        assert_eq!(
            ws.read().unwrap().into_text().unwrap(),
            r#"{"t":"chat","text":"hello"}"#
        );
        ws.close(None).unwrap();
        assert!(matches!(ws.read().unwrap(), Message::Close(_)));
        assert!(matches!(
            received.recv_timeout(IO_TIMEOUT).unwrap(),
            NetEvent::Disconnect { conn: 41 }
        ));
        // Leave the peer socket open. The dedicated listener must still join
        // its reader on a close handshake.
        worker.join().unwrap();
        assert!(out.send("after close".into()).is_err());
    }

    #[test]
    fn burst_websocket_upgrades_do_not_stall_or_leak_workers() {
        const CLIENTS: usize = 100;
        const COMMANDS: usize = 64;
        let listener = http_listener("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tiny_http::Server::from_listener(listener, None).unwrap();
        let (events, received) = channel();
        let (worker_done, finished) = channel();
        let dispatcher = thread::spawn(move || {
            let mut workers = Vec::new();
            for conn in 0..CLIENTS as u64 {
                let Some(req) = server.recv_timeout(IO_TIMEOUT).unwrap() else {
                    break;
                };
                let events = events.clone();
                let worker_done = worker_done.clone();
                workers.push(thread::spawn(move || {
                    upgrade_ws(req, events, conn, admission::handshake().unwrap());
                    let _ = worker_done.send(conn);
                }));
            }
            workers
        });

        let start = Arc::new(Barrier::new(CLIENTS + 1));
        let clients: Vec<_> = (0..CLIENTS)
            .map(|id| {
                let start = start.clone();
                thread::spawn(move || {
                    start.wait();
                    let mut ws = connect_ws(addr, &format!("Burst{id}"));
                    ping(
                        &mut ws,
                        &json!({"t":"ping","id":id}).to_string(),
                        json!({"t":"pong","id":id}),
                    );
                    for sequence in 0..COMMANDS {
                        let command = json!({"t":"cmd", "verb":"sequence", "arg":sequence});
                        ws.send(Message::Text(command.to_string().into())).unwrap();
                    }
                    ws
                })
            })
            .collect();
        let started = Instant::now();
        start.wait();
        let sockets: Vec<_> = clients
            .into_iter()
            .map(|client| client.join().unwrap())
            .collect();
        assert!(
            started.elapsed() < IO_TIMEOUT,
            "burst took {:?}",
            started.elapsed()
        );
        let mut logins = std::collections::HashSet::new();
        let mut received_commands = std::collections::HashMap::new();
        for _ in 0..CLIENTS * (COMMANDS + 1) {
            match received.recv_timeout(IO_TIMEOUT).unwrap() {
                NetEvent::Connect { conn, login, .. } => {
                    assert!(logins.insert(login.key));
                    assert!(received_commands.insert(conn, 0).is_none());
                }
                NetEvent::Input { conn, text } => {
                    let command: serde_json::Value = serde_json::from_str(&text).unwrap();
                    let sequence = received_commands.get_mut(&conn).unwrap();
                    assert_eq!(command["t"], "cmd");
                    assert_eq!(command["verb"], "sequence");
                    assert_eq!(command["arg"].as_u64().unwrap(), *sequence);
                    *sequence += 1;
                }
                _ => panic!("unexpected event during the command burst"),
            }
        }
        assert_eq!(received_commands.len(), CLIENTS);
        assert!(received_commands.values().all(|&count| count == COMMANDS as u64));
        drop(sockets);
        for _ in 0..CLIENTS {
            assert!(matches!(
                received.recv_timeout(IO_TIMEOUT).unwrap(),
                NetEvent::Disconnect { .. }
            ));
            finished
                .recv_timeout(IO_TIMEOUT)
                .expect("upgrade worker did not exit");
        }
        for worker in dispatcher.join().unwrap() {
            worker.join().unwrap();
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
    fn status_endpoint_merges_optional_server_branding_and_omits_unset_fields() {
        let empty = ServerBranding::from_lookup(|_| None);
        assert!(empty.is_empty());
        let mut base = serde_json::json!({"name": "Hello Station", "players": 3, "boot": 42});
        empty.apply(&mut base);
        assert_eq!(base, serde_json::json!({"name": "Hello Station", "players": 3, "boot": 42}));

        let full = ServerBranding::from_lookup(|name| match name {
            "DMRUN_SERVER_TAGLINE" => Some("  Heavy RP Space Station  ".into()),
            "DMRUN_SERVER_BANNER_URL" => Some("https://cdn.example/banner.png".into()),
            "DMRUN_SERVER_CODEBASE" => Some("tg".into()),
            "DMRUN_SERVER_LANGUAGE" => Some("zh-Hans".into()),
            "DMRUN_SERVER_TAGS" => Some(" HRP , zh , , tgstation ".into()),
            _ => None,
        });
        assert!(!full.is_empty());
        assert_eq!(full.tagline.as_deref(), Some("Heavy RP Space Station"));
        assert_eq!(full.banner_url.as_deref(), Some("https://cdn.example/banner.png"));
        assert_eq!(full.codebase.as_deref(), Some("tg"));
        assert_eq!(full.language.as_deref(), Some("zh-Hans"));
        assert_eq!(full.tags, vec!["HRP", "zh", "tgstation"]);

        // Live HTTP check over /status both without and with branding.
        let root = tempfile::tempdir().unwrap();
        let status_json = Arc::new(std::sync::Mutex::new(
            serde_json::json!({"name": "OrbitStation", "players": 12, "boot": 999}).to_string(),
        ));
        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let root_path = root.path().to_path_buf();
        let status_clone = status_json.clone();
        let branding_for_server = full.clone();
        let worker = thread::spawn(move || {
            let plain = ClientAssets {
                client_dir: root_path.clone(),
                skin: "{}".into(),
                status: status_clone.clone(),
                cdn: None,
                admin: None,
                tile_dir: None,
                branding: ServerBranding::default(),
            };
            let branded = ClientAssets {
                client_dir: root_path.clone(),
                skin: "{}".into(),
                status: status_clone,
                cdn: None,
                admin: None,
                tile_dir: None,
                branding: branding_for_server,
            };
            let mut reqs = listener.incoming_requests();
            plain.respond(reqs.next().unwrap(), "/status", &root_path);
            branded.respond(reqs.next().unwrap(), "/status", &root_path);
        });
        let agent = ureq::AgentBuilder::new().try_proxy_from_env(false).build();
        let plain_resp: serde_json::Value = serde_json::from_reader(
            agent.get(&format!("http://{addr}/status")).call().unwrap().into_reader(),
        )
        .unwrap();
        assert_eq!(plain_resp, serde_json::json!({"name": "OrbitStation", "players": 12, "boot": 999}));
        assert!(plain_resp.get("tagline").is_none());
        assert!(plain_resp.get("tags").is_none());

        let branded_resp: serde_json::Value = serde_json::from_reader(
            agent.get(&format!("http://{addr}/status")).call().unwrap().into_reader(),
        )
        .unwrap();
        assert_eq!(branded_resp["name"], "OrbitStation");
        assert_eq!(branded_resp["players"], 12);
        assert_eq!(branded_resp["boot"], 999);
        assert_eq!(branded_resp["tagline"], "Heavy RP Space Station");
        assert_eq!(branded_resp["banner_url"], "https://cdn.example/banner.png");
        assert_eq!(branded_resp["codebase"], "tg");
        assert_eq!(branded_resp["language"], "zh-Hans");
        assert_eq!(branded_resp["tags"], serde_json::json!(["HRP", "zh", "tgstation"]));
        worker.join().unwrap();
    }

    #[test]
    fn hub_diagnostics_truncate_multibyte_errors_between_characters() {
        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.server_addr().to_ip().unwrap());
        let mock = thread::spawn(move || {
            for code in [409, 503, 503] {
                let request = listener.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
                request.respond(tiny_http::Response::from_string("重".repeat(90)).with_status_code(code)).unwrap();
            }
        });
        let agent = build_hub_agent(&url, Duration::from_secs(5));
        let body = serde_json::json!({});
        let brief = "重".repeat(53);
        let Err(ClaimError::AlreadyClaimed(message)) = post_hub_claim(&agent, &url, &body) else { panic!("expected a conflict"); };
        assert_eq!(message, format!("HTTP 409: {brief}"));
        let Err(ClaimError::Transient(message)) = post_hub_claim(&agent, &url, &body) else { panic!("expected a retryable error"); };
        assert_eq!(message, format!("HTTP 503: {brief}"));
        assert_eq!(post_hub_heartbeat(&agent, &url, None, &body).unwrap_err(), message);
        mock.join().unwrap();
    }

    #[test]
    fn stopped_hub_worker_never_advertises_a_retiring_world() {
        // A reboot can seal the world before a new worker first runs. With
        // an existing token its only request should be the offline notice.
        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let args = vec![
            "dmrun".into(), "run".into(), "station.dme".into(),
            "--hub".into(), format!("http://{addr}"),
            "--hub-token".into(), "local-test-token".into(),
            "--server-id".into(), "retired-world".into(),
            "--public-url".into(), "https://play.example.org/".into(),
        ];
        let cfg = HubHeartbeatConfig::from_sources(
            &args, |_| None, 8380, "station", &serde_json::json!({}),
        ).unwrap().unwrap();
        let stop = Arc::new(HubStop::default());
        HubHeartbeatHandle::request_stop(&stop);
        let status: ServerStatus = Arc::new(std::sync::Mutex::new("{}".to_string()));
        let worker = thread::spawn(move || run_hub_heartbeat_loop(cfg, status, stop));
        let mut online = Vec::new();
        loop {
            let mut req = listener.recv_timeout(Duration::from_secs(5)).unwrap().expect("offline notice");
            assert_eq!(req.url(), "/api/v1/servers/heartbeat");
            let mut body = String::new();
            req.as_reader().read_to_string(&mut body).unwrap();
            let message: serde_json::Value = serde_json::from_str(&body).unwrap();
            let advertised = message["online"].as_bool().unwrap();
            online.push(advertised);
            req.respond(tiny_http::Response::from_string("{}")).unwrap();
            if !advertised { break; }
            assert_eq!(online.len(), 1, "no ongoing heartbeats after shutdown");
        }
        worker.join().unwrap();
        assert_eq!(online, [false]);
    }

    #[test]
    fn hub_heartbeat_normalizes_urls_and_posts_online_and_offline_payloads() {
        assert_eq!(
            normalize_hub_heartbeat_url("https://hub.dmrun.org").unwrap(),
            "https://hub.dmrun.org/api/v1/servers/heartbeat"
        );
        assert_eq!(
            normalize_hub_heartbeat_url("https://station.example.org/hub/").unwrap(),
            "https://station.example.org/hub/api/v1/servers/heartbeat"
        );
        assert_eq!(
            normalize_hub_heartbeat_url("https://hub.dmrun.org/api/v1/servers").unwrap(),
            "https://hub.dmrun.org/api/v1/servers/heartbeat"
        );
        assert_eq!(
            normalize_hub_heartbeat_url("https://hub.dmrun.org/api/v1/servers/heartbeat").unwrap(),
            "https://hub.dmrun.org/api/v1/servers/heartbeat"
        );
        assert!(normalize_hub_heartbeat_url("ftp://hub.dmrun.org").is_err());

        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let captured = Arc::new(std::sync::Mutex::new(Vec::<(String, Option<String>, serde_json::Value)>::new()));
        let cap_clone = Arc::clone(&captured);
        let mock_hub = thread::spawn(move || {
            for _ in 0..2 {
                let mut req = listener
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap()
                    .expect("expected heartbeat request");
                let url = req.url().to_owned();
                let auth = req
                    .headers()
                    .iter()
                    .find(|h| h.field.equiv("Authorization"))
                    .map(|h| h.value.as_str().to_owned());
                let mut body = String::new();
                req.as_reader().read_to_string(&mut body).unwrap();
                let json: serde_json::Value = serde_json::from_str(&body).unwrap();
                cap_clone.lock().unwrap().push((url, auth, json));
                let _ = req.respond(
                    tiny_http::Response::from_string(r#"{"ok":true}"#).with_status_code(200),
                );
            }
        });

        let args = vec![
            "dmrun".into(),
            "run".into(),
            "station.dme".into(),
            "--hub".into(),
            format!("http://{addr}"),
            "--hub-token".into(),
            "hb-secret-123".into(),
            "--server-id".into(),
            "test-station".into(),
            "--server-name".into(),
            "Test Station CN".into(),
            "--public-url".into(),
            "https://play.example.org/".into(),
            "--max-players".into(),
            "80".into(),
        ];
        let auth_cfg = serde_json::json!({
            "mode": "email-verify",
            "pubkey_auth": true,
            "sso": { "enabled": true, "label": "Community SSO" }
        });
        let mut cfg = HubHeartbeatConfig::from_sources(
            &args,
            |k| match k {
                "DMRUN_SERVER_TAGLINE" => Some("Fast Rust SS13".into()),
                "DMRUN_SERVER_CODEBASE" => Some("tg".into()),
                "DMRUN_SERVER_LANGUAGE" => Some("zh-Hans".into()),
                "DMRUN_SERVER_TAGS" => Some("MRP,CN".into()),
                _ => None,
            },
            8380,
            "station",
            &auth_cfg,
        )
        .unwrap()
        .expect("hub config should be present");
        cfg.interval = Duration::from_secs(60);

        let status: ServerStatus = Arc::new(std::sync::Mutex::new(
            serde_json::json!({"name": "World Live Name", "players": 17}).to_string(),
        ));
        let mut handle = spawn_hub_heartbeat(cfg, status);

        // Wait briefly for initial online heartbeat, then trigger clean shutdown for offline heartbeat.
        let deadline = Instant::now() + Duration::from_secs(3);
        while captured.lock().unwrap().is_empty() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        handle.shutdown();
        mock_hub.join().unwrap();

        let events = captured.lock().unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].0, "/api/v1/servers/heartbeat");
        assert_eq!(events[0].1.as_deref(), Some("Bearer hb-secret-123"));
        assert_eq!(events[0].2["id"], "test-station");
        assert_eq!(events[0].2["name"], "Test Station CN");
        assert_eq!(events[0].2["address"], "https://play.example.org/");
        assert_eq!(events[0].2["players"], 17);
        assert_eq!(events[0].2["max_players"], 80);
        assert_eq!(events[0].2["auth_mode"], "email-verify");
        assert_eq!(events[0].2["pubkey_auth"], true);
        assert_eq!(events[0].2["sso_label"], "Community SSO");
        assert_eq!(events[0].2["online"], true);
        assert_eq!(events[0].2["ttl_ms"], 180_000);

        assert_eq!(events[1].0, "/api/v1/servers/heartbeat");
        assert_eq!(events[1].2["online"], false);
        assert_eq!(events[1].2["players"], 0);
    }

    #[test]
    fn hub_bare_flag_auto_and_toml_precedence() {
        let auth_cfg = serde_json::json!({ "mode": "legacy", "pubkey_auth": false });
        let default_toml = crate::DmrunTomlConfig::default();

        // Bare `--hub` (with no value) defaults to https://dmrun.org
        let bare = HubHeartbeatConfig::from_sources_with_toml(
            &["dmrun".into(), "run".into(), "world.dme".into(), "--hub".into()],
            |_| None,
            8380,
            Path::new("."),
            "world",
            &auth_cfg,
            &default_toml,
        )
        .unwrap()
        .expect("bare --hub should enable hub");
        assert_eq!(bare.hub_base_url, "https://dmrun.org");
        assert_eq!(bare.claim_url, "https://dmrun.org/api/v1/servers/claim");
        assert_eq!(bare.heartbeat_url, "https://dmrun.org/api/v1/servers/heartbeat");
        assert_eq!(bare.token, None);
        assert_eq!(bare.token_file_display, "data/dmrun-hub-token.json");
        assert_eq!(bare.interval, Duration::from_secs(45));

        // `--hub=auto` defaults to https://dmrun.org
        let auto = HubHeartbeatConfig::from_sources_with_toml(
            &["dmrun".into(), "run".into(), "--hub=auto".into(), "world.dme".into()],
            |_| None,
            8380,
            Path::new("."),
            "world",
            &auth_cfg,
            &default_toml,
        )
        .unwrap()
        .expect("--hub=auto should enable hub");
        assert_eq!(auto.hub_base_url, "https://dmrun.org");

        // `[hub] enabled = true` in TOML defaults to https://dmrun.org and populates metadata
        let toml_cfg: crate::DmrunTomlConfig = toml::from_str(
            r#"
[server]
id = "toml-station"
name = "TOML Station"
public_url = "https://play.toml.example/"
tagline = "Declarative config"
codebase = "nova"
language = "zh-Hans"
tags = ["HRP", "CN"]
max_players = 90

[hub]
enabled = true
heartbeat_secs = 30
token_file = "data/my-token.json"

[sso]
label = "TOML SSO"
"#,
        )
        .unwrap();

        let from_toml = HubHeartbeatConfig::from_sources_with_toml(
            &["dmrun".into(), "run".into()],
            |_| None,
            8380,
            Path::new("/srv/game"),
            "world",
            &auth_cfg,
            &toml_cfg,
        )
        .unwrap()
        .expect("toml hub.enabled=true should enable hub");
        assert_eq!(from_toml.hub_base_url, "https://dmrun.org");
        assert_eq!(from_toml.server_id, "toml-station");
        assert_eq!(from_toml.server_name.as_deref(), Some("TOML Station"));
        assert_eq!(from_toml.public_url, "https://play.toml.example/");
        assert_eq!(from_toml.tagline, "Declarative config");
        assert_eq!(from_toml.codebase, "nova");
        assert_eq!(from_toml.language, "zh-Hans");
        assert_eq!(from_toml.tags, vec!["HRP", "CN"]);
        assert_eq!(from_toml.max_players, 90);
        assert_eq!(from_toml.sso_label.as_deref(), Some("TOML SSO"));
        assert_eq!(from_toml.interval, Duration::from_secs(30));
        assert_eq!(from_toml.token_file, PathBuf::from("/srv/game/data/my-token.json"));

        // Env overrides TOML, CLI overrides Env
        let overridden = HubHeartbeatConfig::from_sources_with_toml(
            &[
                "dmrun".into(),
                "run".into(),
                "--server-name".into(),
                "CLI Station".into(),
            ],
            |k| match k {
                "DMRUN_SERVER_NAME" => Some("Env Station".into()),
                "DMRUN_SERVER_CODEBASE" => Some("splurt".into()),
                _ => None,
            },
            8380,
            Path::new("/srv/game"),
            "world",
            &auth_cfg,
            &toml_cfg,
        )
        .unwrap()
        .unwrap();
        assert_eq!(overridden.server_name.as_deref(), Some("CLI Station"));
        assert_eq!(overridden.codebase, "splurt");
        assert_eq!(overridden.language, "zh-Hans");
    }

    #[test]
    fn hub_auto_claim_saves_token_0600_and_reuses_it_on_restart() {
        let dir = tempfile::tempdir().unwrap();
        let token_file = dir.path().join("data/dmrun-hub-token.json");
        let issued_token = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let captured = Arc::new(std::sync::Mutex::new(Vec::<(String, Option<String>, serde_json::Value)>::new()));
        let cap_clone = Arc::clone(&captured);
        let tok_copy = issued_token.to_owned();

        // Expect 4 requests across 2 server lifetimes:
        //   Run 1: POST /api/v1/servers/claim (no auth) -> 201 { server_token }
        //   Run 1 shutdown: POST /api/v1/servers/heartbeat (Bearer <token>, online=false)
        //   Run 2: POST /api/v1/servers/heartbeat (Bearer <token>, online=true) -- reuses saved token!
        //   Run 2 shutdown: POST /api/v1/servers/heartbeat (Bearer <token>, online=false)
        let mock_hub = thread::spawn(move || {
            for _ in 0..4 {
                let mut req = listener
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap()
                    .expect("expected hub request");
                let url = req.url().to_owned();
                let auth = req
                    .headers()
                    .iter()
                    .find(|h| h.field.equiv("Authorization"))
                    .map(|h| h.value.as_str().to_owned());
                let mut body = String::new();
                req.as_reader().read_to_string(&mut body).unwrap();
                let json: serde_json::Value = serde_json::from_str(&body).unwrap();
                cap_clone.lock().unwrap().push((url.clone(), auth, json));
                if url == "/api/v1/servers/claim" {
                    let resp = serde_json::json!({
                        "ok": true,
                        "server_id": "auto-claim-srv",
                        "server_token": tok_copy,
                        "expires_at_ms": 1_800_000_000_000u64,
                    });
                    let _ = req.respond(
                        tiny_http::Response::from_string(resp.to_string()).with_status_code(201),
                    );
                } else {
                    let _ = req.respond(
                        tiny_http::Response::from_string(r#"{"ok":true}"#).with_status_code(200),
                    );
                }
            }
        });

        let toml_cfg: crate::DmrunTomlConfig = toml::from_str(&format!(
            r#"
[server]
id = "auto-claim-srv"
name = "Auto Claim Station"
public_url = "https://auto.example.org/"
tagline = "Zero manual hbsecret"
codebase = "tg"
language = "zh-Hans"
tags = ["CN", "DMRun"]
max_players = 100

[hub]
enabled = true
url = "http://{addr}"
token_file = "data/dmrun-hub-token.json"
heartbeat_secs = 60
"#
        ))
        .unwrap();
        let auth_cfg = serde_json::json!({ "mode": "legacy", "pubkey_auth": false });
        let status: ServerStatus = Arc::new(std::sync::Mutex::new(
            serde_json::json!({"name": "Live Name", "players": 5}).to_string(),
        ));

        // Run 1: auto-claim + offline heartbeat on shutdown
        let cfg1 = HubHeartbeatConfig::from_sources_with_toml(
            &["dmrun".into(), "run".into()],
            |_| None,
            8380,
            dir.path(),
            "station",
            &auth_cfg,
            &toml_cfg,
        )
        .unwrap()
        .unwrap();
        assert_eq!(cfg1.token, None);

        let mut handle1 = spawn_hub_heartbeat(cfg1.clone(), status.clone());
        let deadline = Instant::now() + Duration::from_secs(3);
        while captured.lock().unwrap().is_empty() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        // Wait briefly for token file to finish atomic rename before shutdown.
        let deadline2 = Instant::now() + Duration::from_secs(3);
        while !token_file.is_file() && Instant::now() < deadline2 {
            thread::sleep(Duration::from_millis(20));
        }
        handle1.shutdown();

        assert!(token_file.is_file(), "token file should be persisted");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&token_file).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "token file must be mode 0600");
        }

        // Run 2: restarts with cached token file -> skips /claim, sends heartbeat with Bearer token!
        let mut handle2 = spawn_hub_heartbeat(cfg1, status);
        let deadline3 = Instant::now() + Duration::from_secs(3);
        while captured.lock().unwrap().len() < 3 && Instant::now() < deadline3 {
            thread::sleep(Duration::from_millis(20));
        }
        handle2.shutdown();
        mock_hub.join().unwrap();

        let events = captured.lock().unwrap();
        assert_eq!(events.len(), 4);
        assert_eq!(events[0].0, "/api/v1/servers/claim");
        assert_eq!(events[0].1, None);
        assert_eq!(events[0].2["id"], "auto-claim-srv");
        assert_eq!(events[0].2["name"], "Auto Claim Station");
        assert_eq!(events[0].2["address"], "https://auto.example.org/");
        assert_eq!(events[0].2["max_players"], 100);

        let expected_auth = format!("Bearer {issued_token}");
        assert_eq!(events[1].0, "/api/v1/servers/heartbeat");
        assert_eq!(events[1].1.as_deref(), Some(expected_auth.as_str()));
        assert_eq!(events[1].2["online"], false);

        assert_eq!(events[2].0, "/api/v1/servers/heartbeat");
        assert_eq!(events[2].1.as_deref(), Some(expected_auth.as_str()));
        assert_eq!(events[2].2["online"], true);
        assert_eq!(events[2].2["players"], 5);

        assert_eq!(events[3].0, "/api/v1/servers/heartbeat");
        assert_eq!(events[3].1.as_deref(), Some(expected_auth.as_str()));
        assert_eq!(events[3].2["online"], false);
    }

    #[test]
    fn hub_web_url_precedence_and_payload_declaration() {
        let auth_cfg = serde_json::json!({ "mode": "legacy", "pubkey_auth": false });
        let toml_cfg: crate::DmrunTomlConfig = toml::from_str(
            r#"
[server]
id = "web-station"
name = "Web Station"
public_url = "https://game.example.org/play/"
web_url = "https://toml-web.example.org/play/"

[hub]
enabled = true
url = "https://dmrun.org"
"#,
        )
        .unwrap();

        // 1. TOML web_url is used and included in claim + heartbeat payloads
        let from_toml = HubHeartbeatConfig::from_sources_with_toml(
            &["dmrun".into(), "run".into()],
            |_| None,
            8380,
            Path::new("."),
            "world",
            &auth_cfg,
            &toml_cfg,
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            from_toml.web_url.as_deref(),
            Some("https://toml-web.example.org/play/")
        );
        assert_eq!(
            from_toml.build_claim_payload(None, 3)["web_url"],
            "https://toml-web.example.org/play/"
        );
        assert_eq!(
            from_toml.build_payload(None, 3, true)["web_url"],
            "https://toml-web.example.org/play/"
        );

        // 2. DMRUN_WEB_URL overrides TOML; --web-url overrides DMRUN_WEB_URL
        let from_env = HubHeartbeatConfig::from_sources_with_toml(
            &["dmrun".into(), "run".into()],
            |k| (k == "DMRUN_WEB_URL").then(|| "https://env-web.example.org/".into()),
            8380,
            Path::new("."),
            "world",
            &auth_cfg,
            &toml_cfg,
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            from_env.web_url.as_deref(),
            Some("https://env-web.example.org/")
        );

        let from_cli = HubHeartbeatConfig::from_sources_with_toml(
            &[
                "dmrun".into(),
                "run".into(),
                "--web-url".into(),
                "https://cli-web.example.org/play/".into(),
            ],
            |k| (k == "DMRUN_WEB_URL").then(|| "https://env-web.example.org/".into()),
            8380,
            Path::new("."),
            "world",
            &auth_cfg,
            &toml_cfg,
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            from_cli.web_url.as_deref(),
            Some("https://cli-web.example.org/play/")
        );
        assert_eq!(
            from_cli.build_claim_payload(None, 0)["web_url"],
            "https://cli-web.example.org/play/"
        );

        // 3. Invalid --web-url is rejected
        let bad = HubHeartbeatConfig::from_sources_with_toml(
            &[
                "dmrun".into(),
                "run".into(),
                "--hub".into(),
                "--web-url".into(),
                "byond://not-http.example.org:8382".into(),
            ],
            |_| None,
            8380,
            Path::new("."),
            "world",
            &auth_cfg,
            &crate::DmrunTomlConfig::default(),
        );
        assert!(bad.is_err());

        // 4. Without explicit web_url, non-fallback HTTP(S) public_url is advertised as web_url,
        // while loopback fallback advertises null.
        let inferred = HubHeartbeatConfig::from_sources_with_toml(
            &[
                "dmrun".into(),
                "run".into(),
                "--hub".into(),
                "--public-url".into(),
                "https://station.example.org/play/".into(),
            ],
            |_| None,
            8380,
            Path::new("."),
            "world",
            &auth_cfg,
            &crate::DmrunTomlConfig::default(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(inferred.web_url, None);
        assert_eq!(
            inferred.build_payload(None, 1, true)["web_url"],
            "https://station.example.org/play/"
        );

        let fallback = HubHeartbeatConfig::from_sources_with_toml(
            &["dmrun".into(), "run".into(), "--hub".into()],
            |_| None,
            8380,
            Path::new("."),
            "world",
            &auth_cfg,
            &crate::DmrunTomlConfig::default(),
        )
        .unwrap()
        .unwrap();
        assert!(fallback.build_payload(None, 0, true)["web_url"].is_null());
    }

    #[test]
    fn federated_multi_hub_parses_urls_and_claims_independent_per_hub_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let token_file = dir.path().join("data/dmrun-hub-token.json");
        let auth_cfg = serde_json::json!({ "mode": "legacy", "pubkey_auth": false });

        // 1. Repeatable `--hub` CLI flags & deduplication
        let cli_cfgs = HubHeartbeatConfig::from_sources_with_toml_all(
            &[
                "dmrun".into(),
                "run".into(),
                "station.dme".into(),
                "--hub".into(),
                "https://dmrun.org".into(),
                "--hub".into(),
                "https://hub.example.org/".into(),
                "--hub".into(),
                "https://dmrun.org/api/v1/servers".into(), // duplicate of first after normalization
            ],
            |_| None,
            8380,
            dir.path(),
            "station",
            &auth_cfg,
            &crate::DmrunTomlConfig::default(),
        )
        .unwrap();
        assert_eq!(cli_cfgs.len(), 2);
        assert_eq!(cli_cfgs[0].hub_base_url, "https://dmrun.org");
        assert_eq!(cli_cfgs[1].hub_base_url, "https://hub.example.org");

        // 2. Concurrent independent claim/heartbeat loops against TWO live mock Hubs
        //    configured via `[hub] urls = [...]`, sharing one `data/dmrun-hub-token.json`.
        fn spawn_mock_hub(
            issued_token: &'static str,
        ) -> (
            std::net::SocketAddr,
            Arc<std::sync::Mutex<Vec<(String, Option<String>, serde_json::Value)>>>,
            thread::JoinHandle<()>,
        ) {
            let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
            let addr = listener.server_addr().to_ip().unwrap();
            let captured = Arc::new(std::sync::Mutex::new(Vec::new()));
            let cap_clone = Arc::clone(&captured);
            let handle = thread::spawn(move || {
                for _ in 0..4 {
                    let mut req = listener
                        .recv_timeout(Duration::from_secs(5))
                        .unwrap()
                        .expect("expected federated hub request");
                    let url = req.url().to_owned();
                    let auth = req
                        .headers()
                        .iter()
                        .find(|h| h.field.equiv("Authorization"))
                        .map(|h| h.value.as_str().to_owned());
                    let mut body = String::new();
                    req.as_reader().read_to_string(&mut body).unwrap();
                    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
                    cap_clone.lock().unwrap().push((url.clone(), auth, json));
                    if url == "/api/v1/servers/claim" {
                        let resp = serde_json::json!({
                            "ok": true,
                            "server_id": "fed-station",
                            "server_token": issued_token,
                            "expires_at_ms": 1_800_000_000_000u64,
                        });
                        let _ = req.respond(
                            tiny_http::Response::from_string(resp.to_string()).with_status_code(201),
                        );
                    } else {
                        let _ = req.respond(
                            tiny_http::Response::from_string(r#"{"ok":true}"#).with_status_code(200),
                        );
                    }
                }
            });
            (addr, captured, handle)
        }

        const TOK_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        const TOK_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let (addr_a, cap_a, hub_a) = spawn_mock_hub(TOK_A);
        let (addr_b, cap_b, hub_b) = spawn_mock_hub(TOK_B);

        let toml_cfg: crate::DmrunTomlConfig = toml::from_str(&format!(
            r#"
[server]
id = "fed-station"
name = "Federated Station"
public_url = "https://fed.example.org/play/"
web_url = "https://web.fed.example.org/play/"
max_players = 120

[hub]
enabled = true
urls = ["http://{addr_a}", "http://{addr_b}"]
token_file = "data/dmrun-hub-token.json"
heartbeat_secs = 60
"#
        ))
        .unwrap();

        let cfgs = HubHeartbeatConfig::from_sources_with_toml_all(
            &["dmrun".into(), "run".into()],
            |_| None,
            8380,
            dir.path(),
            "station",
            &auth_cfg,
            &toml_cfg,
        )
        .unwrap();
        assert_eq!(cfgs.len(), 2);

        let status: ServerStatus = Arc::new(std::sync::Mutex::new(
            serde_json::json!({"name": "Fed Live", "players": 14}).to_string(),
        ));

        // Run 1: both Hubs claim concurrently and persist BOTH per-Hub tokens without racing.
        let mut h1 = spawn_hub_heartbeats(cfgs.clone(), status.clone());
        let deadline = Instant::now() + Duration::from_secs(4);
        while (load_cached_hub_token(&token_file, &format!("http://{addr_a}"), "fed-station").is_none()
            || load_cached_hub_token(&token_file, &format!("http://{addr_b}"), "fed-station").is_none())
            && Instant::now() < deadline
        {
            thread::sleep(Duration::from_millis(20));
        }
        h1.shutdown();

        assert_eq!(
            load_cached_hub_token(&token_file, &format!("http://{addr_a}"), "fed-station").as_deref(),
            Some(TOK_A)
        );
        assert_eq!(
            load_cached_hub_token(&token_file, &format!("http://{addr_b}"), "fed-station").as_deref(),
            Some(TOK_B)
        );

        // Run 2: restart skips /claim on BOTH Hubs and authenticates each with its own token!
        let mut h2 = spawn_hub_heartbeats(cfgs, status);
        let deadline2 = Instant::now() + Duration::from_secs(4);
        while (cap_a.lock().unwrap().len() < 3 || cap_b.lock().unwrap().len() < 3)
            && Instant::now() < deadline2
        {
            thread::sleep(Duration::from_millis(20));
        }
        h2.shutdown();
        hub_a.join().unwrap();
        hub_b.join().unwrap();

        for (events, expected_tok) in [
            (cap_a.lock().unwrap(), TOK_A),
            (cap_b.lock().unwrap(), TOK_B),
        ] {
            let expected_auth = format!("Bearer {expected_tok}");
            assert_eq!(events.len(), 4);
            assert_eq!(events[0].0, "/api/v1/servers/claim");
            assert_eq!(events[0].2["web_url"], "https://web.fed.example.org/play/");
            assert_eq!(events[1].0, "/api/v1/servers/heartbeat");
            assert_eq!(events[1].1.as_deref(), Some(expected_auth.as_str()));
            assert_eq!(events[1].2["online"], false);
            assert_eq!(events[2].0, "/api/v1/servers/heartbeat");
            assert_eq!(events[2].1.as_deref(), Some(expected_auth.as_str()));
            assert_eq!(events[2].2["online"], true);
            assert_eq!(events[2].2["web_url"], "https://web.fed.example.org/play/");
            assert_eq!(events[3].0, "/api/v1/servers/heartbeat");
            assert_eq!(events[3].1.as_deref(), Some(expected_auth.as_str()));
            assert_eq!(events[3].2["online"], false);
        }
    }

    #[test]
    fn cdn_game_resource_allows_config_music_and_blocks_other_config_data_tmp() {
        assert!(cdn_game_resource("icons/mob/human.dmi"));
        assert!(cdn_game_resource("config/title_music/lobby.ogg"));
        assert!(cdn_game_resource("config/jukebox_music/track01.mp3"));
        assert!(cdn_game_resource("CONFIG/Title_Music/sub/theme.ogg"));
        assert!(!cdn_game_resource("config/title_music"));
        assert!(!cdn_game_resource("config/admins.txt"));
        assert!(!cdn_game_resource("config/dbconfig.txt"));
        assert!(!cdn_game_resource("data/saves/player.sav"));
        assert!(!cdn_game_resource("tmp/icon.png"));
        assert!(!cdn_game_resource("config/title_music/../admins.txt"));
        assert!(!cdn_game_resource("config\\title_music\\lobby.ogg"));
    }
}
