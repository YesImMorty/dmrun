//! Experimental native BYOND 516 guest sessions (DreamSeeker TCP).
//!
//! The transport is shared with original-BYOND client research. Text/UI bodies
//! are produced by the JSON adapter below; native map bodies are produced in the
//! VM (`world::native_view`) and arrive here as `WsPayload::Native`, which this
//! module frames and RUNSUB-encrypts.

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::io::{self, IoSlice, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::byond_resources::{update_content_id, Resources};
use crate::byond::{read_body, read_native_header, runsub_decrypt, runsub_encrypt, runsub_encrypt_into};
use crate::byond_ui::decode_byond_text;
use crate::net::{ByondVersion, NetEvent, WsOut, CLOSE};

pub(crate) mod listener;

#[path = "byond_browser_resource.rs"]
pub(crate) mod browser_resource;

const MAX_FRAME: usize = 16 << 20;
const MAX_QUESTION_TEXT: usize = 4096;
const HANDSHAKE: u16 = 0x0001;
const AUTH: u16 = 0x001a;
const CERT_REQUEST: u16 = 0x001c;
const CERT_REPLY: u16 = 0x0036;
const LOGIN_MESSAGE: u16 = 0x00b6;
const READY: u16 = 0x00b7;
const QUIT: u16 = 0x0000;
const QUIT_AUTH_FAILED: u16 = 9;
const QUIT_BANNED: u16 = 10;
const CERT_REPLY_READ_TIMEOUT: Duration = Duration::from_secs(60);
const HANDSHAKE_WRITE_TIMEOUT: Duration = Duration::from_secs(15);
const PRE_READY_WRITE_TIMEOUT: Duration = Duration::from_secs(60);
const POST_READY_WRITE_TIMEOUT: Duration = Duration::from_secs(15);
const PRE_READY_READ_TIMEOUT_DEFAULT_SECS: u64 = 300;
const PRE_READY_READ_TIMEOUT_MIN_SECS: u64 = 30;
const PRE_READY_READ_TIMEOUT_MAX_SECS: u64 = 1800;
/// Non-member DreamSeeker clients may spend minutes downloading/unpacking
/// `preload_rsc` or sitting on the BYOND ad screen before sending `READY`;
/// default 300s (configurable via `DMRUN_NATIVE_PRE_READY_TIMEOUT_SECS`,
/// clamped to `30..=1800`).
const PRE_READY_READ_TIMEOUT: Duration = Duration::from_secs(PRE_READY_READ_TIMEOUT_DEFAULT_SECS);
const MAX_PRE_READY_UNKNOWN_FRAMES: usize = 32;
const MAX_PRE_READY_TRANSFERS: usize = 16;
const MAX_RESOURCE_ANNOUNCE_SLOTS: usize = 6400;
const MAX_RESOURCE_ANNOUNCE_BYTES: usize = MAX_RESOURCE_ANNOUNCE_SLOTS * 5;
const MAX_RETAINED_BATCH_BUF: usize = 256 * 1024;
const MAX_COALESCED_MESSAGES: usize = 64;
const MAX_COALESCED_BYTES: usize = 512 * 1024;
const INBOUND_READ_BUF_CAPACITY: usize = 64 * 1024;
const MAX_PRE_VIEW_UI_FRAMES: usize = 4096;
const MAX_UPLOAD_CACHE_ENTRIES: usize = 64;
const MAX_UPLOAD_CACHE_BYTES: usize = 64 * 1024 * 1024;
const UPLOAD_DENIED_RESOURCE_ID: u32 = 0xffff;

#[derive(Clone)]
struct PendingUploadPrompt {
    token: String,
    max_bytes: usize,
}

struct InFlightUpload {
    seq: u64,
    hash: u32,
    slot: u32,
    total_packets: u32,
    expected_packet: u32,
    file_len: usize,
    resource_kind: u8,
    filename: String,
    approved: bool,
    buf: Vec<u8>,
}

struct CompletedUpload {
    filename: String,
    bytes: Arc<[u8]>,
}

struct NativeUploads {
    active_prompts: HashMap<u32, PendingUploadPrompt>,
    in_flight: Option<InFlightUpload>,
    next_seq: u64,
    completed: HashMap<u32, CompletedUpload>,
    completed_order: VecDeque<u32>,
    completed_bytes: usize,
}

impl Default for NativeUploads {
    fn default() -> Self {
        Self {
            active_prompts: HashMap::new(),
            in_flight: None,
            next_seq: 1,
            completed: HashMap::new(),
            completed_order: VecDeque::new(),
            completed_bytes: 0,
        }
    }
}

enum UploadOfferAction {
    AllowCheck { seq: u64, filename: String, file_len: u32 },
    Deny { hash: u32, slot: u32 },
    Ignore,
}

#[derive(Debug)]
enum UploadChunkAction {
    RequestNext { hash: u32, slot: u32, next_packet: u32 },
    Complete { hash: u32, resource_kind: u8, filename: String, bytes: Arc<[u8]> },
    Deny { hash: u32, slot: u32 },
    Ignore,
}

fn upload_ack_frame(hash: u32, slot: u32, next_packet: u32) -> (u16, Vec<u8>) {
    let mut body = Vec::with_capacity(13);
    body.extend_from_slice(&hash.to_le_bytes());
    body.extend_from_slice(&slot.to_le_bytes());
    body.push(0);
    body.extend_from_slice(&next_packet.to_le_bytes());
    (crate::byond_ui::RESOURCE_UPLOAD, body)
}

fn upload_deny_frames(hash: u32, slot: u32) -> Vec<(u16, Vec<u8>)> {
    let mut deny = Vec::with_capacity(9);
    deny.extend_from_slice(&hash.to_le_bytes());
    deny.extend_from_slice(&slot.to_le_bytes());
    deny.push(2);
    vec![
        (crate::byond_ui::RESOURCE_UPLOAD, deny),
        (crate::byond_ui::RESOURCE_UPLOAD_ID, UPLOAD_DENIED_RESOURCE_ID.to_le_bytes().to_vec()),
    ]
}

impl NativeUploads {
    fn register_prompt(&mut self, id: u32, token: String, max_bytes: usize) {
        self.active_prompts.insert(id, PendingUploadPrompt { token, max_bytes });
    }

    fn max_allowed_bytes(&self) -> Option<usize> {
        self.active_prompts.values().map(|p| p.max_bytes).max()
    }

    fn store_completed(&mut self, resource_id: u32, filename: String, bytes: Arc<[u8]>) {
        if let Some(prev) = self.completed.remove(&resource_id) {
            self.completed_bytes = self.completed_bytes.saturating_sub(prev.bytes.len());
            self.completed_order.retain(|&id| id != resource_id);
        }
        let len = bytes.len();
        while !self.completed_order.is_empty()
            && (self.completed.len() >= MAX_UPLOAD_CACHE_ENTRIES
                || self.completed_bytes.saturating_add(len) > MAX_UPLOAD_CACHE_BYTES)
        {
            if let Some(old_id) = self.completed_order.pop_front() {
                if let Some(old) = self.completed.remove(&old_id) {
                    self.completed_bytes = self.completed_bytes.saturating_sub(old.bytes.len());
                }
            }
        }
        self.completed_bytes = self.completed_bytes.saturating_add(len);
        self.completed.insert(resource_id, CompletedUpload { filename, bytes });
        self.completed_order.push_back(resource_id);
    }

    /// Parse a `C->S kind=40` (`0x0028`) upload offer (`packet_index == 0`).
    fn handle_offer(&mut self, data: &[u8]) -> UploadOfferAction {
        if data.len() < 23 {
            return UploadOfferAction::Ignore;
        }
        let hash = u32::from_le_bytes(data[0..4].try_into().unwrap());
        let slot = u32::from_le_bytes(data[4..8].try_into().unwrap());
        let packet_index = u32::from_le_bytes(data[8..12].try_into().unwrap());
        let total_packets = u32::from_le_bytes(data[12..16].try_into().unwrap());
        if packet_index != 0 {
            return UploadOfferAction::Ignore;
        }
        let Some(max_bytes) = self.max_allowed_bytes() else {
            return UploadOfferAction::Deny { hash, slot };
        };
        let offer_flag = data[16];
        let file_len = u32::from_le_bytes(data[17..21].try_into().unwrap());
        let resource_kind = data[21];
        let mut name_rest = &data[22..];
        let Some(raw_name) = read_cstr(&mut name_rest, 512) else {
            return UploadOfferAction::Deny { hash, slot };
        };
        let file_len_usize = file_len as usize;
        let max_packets = 1u32.saturating_add(
            u32::try_from(file_len_usize.div_ceil(crate::byond::FILE_BLOCK_SIZE)).unwrap_or(u32::MAX),
        ).saturating_add(2);
        if offer_flag != 1
            || file_len == 0
            || file_len_usize > max_bytes
            || total_packets < 2
            || total_packets > max_packets
        {
            return UploadOfferAction::Deny { hash, slot };
        }
        let filename = raw_name.into_owned();
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        self.in_flight = Some(InFlightUpload {
            seq,
            hash,
            slot,
            total_packets,
            expected_packet: 1,
            file_len: file_len_usize,
            resource_kind,
            filename: filename.clone(),
            approved: false,
            buf: Vec::new(),
        });
        UploadOfferAction::AllowCheck { seq, filename, file_len }
    }

    fn apply_allow_decision(&mut self, seq: u64, allowed: bool) -> Option<crate::net::WsPayload> {
        let Some(flight) = self.in_flight.as_mut() else { return None };
        if flight.seq != seq {
            return None;
        }
        let (hash, slot) = (flight.hash, flight.slot);
        if allowed {
            flight.approved = true;
            let (kind, body) = upload_ack_frame(hash, slot, 1);
            Some(crate::net::WsPayload::Native(kind, body))
        } else {
            self.in_flight = None;
            Some(crate::net::WsPayload::NativeBatch(upload_deny_frames(hash, slot)))
        }
    }

    /// Parse a `C->S kind=40` (`0x0028`) upload data chunk (`packet_index >= 1`).
    fn handle_chunk(&mut self, data: &[u8]) -> UploadChunkAction {
        if data.len() < 20 {
            return UploadChunkAction::Ignore;
        }
        let hash = u32::from_le_bytes(data[0..4].try_into().unwrap());
        let slot = u32::from_le_bytes(data[4..8].try_into().unwrap());
        let packet_index = u32::from_le_bytes(data[8..12].try_into().unwrap());
        let total_packets = u32::from_le_bytes(data[12..16].try_into().unwrap());
        let offset = u32::from_le_bytes(data[16..20].try_into().unwrap()) as usize;
        let payload = &data[20..];

        let Some(flight) = self.in_flight.as_mut() else {
            return UploadChunkAction::Deny { hash, slot };
        };
        if !flight.approved
            || flight.hash != hash
            || flight.slot != slot
            || flight.total_packets != total_packets
            || packet_index != flight.expected_packet
            || offset != flight.buf.len()
            || flight.buf.len().saturating_add(payload.len()) > flight.file_len
        {
            self.in_flight = None;
            return UploadChunkAction::Deny { hash, slot };
        }
        if flight.buf.is_empty() {
            flight.buf.reserve_exact(flight.file_len);
        }
        flight.buf.extend_from_slice(payload);
        if packet_index + 1 < flight.total_packets {
            flight.expected_packet = packet_index + 1;
            return UploadChunkAction::RequestNext { hash, slot, next_packet: packet_index + 1 };
        }
        let completed = self.in_flight.take().unwrap();
        if completed.buf.len() != completed.file_len
            || update_content_id(u32::MAX, &completed.buf) != completed.hash
        {
            return UploadChunkAction::Deny { hash, slot };
        }
        UploadChunkAction::Complete {
            hash: completed.hash,
            resource_kind: completed.resource_kind,
            filename: completed.filename,
            bytes: Arc::from(completed.buf),
        }
    }

    fn resolve_prompt_reply(&mut self, rsc_root: &std::path::Path, msg: &mut serde_json::Value) {
        let Some(prompt_id) = msg["id"].as_u64().and_then(|v| u32::try_from(v).ok()) else {
            return;
        };
        if let Some(resource_id) = msg.get("native_resource_id").and_then(|v| v.as_u64()).and_then(|v| u32::try_from(v).ok()) {
            let prompt = self.active_prompts.remove(&prompt_id);
            let stored = prompt.and_then(|p| {
                let file = self.completed.get(&resource_id)?;
                crate::prompt_upload::store_upload(
                    rsc_root,
                    u64::from(prompt_id),
                    &p.token,
                    &file.filename,
                    &file.bytes,
                )
                .ok()
                .map(|_| p.token)
            });
            *msg = match stored {
                Some(token) => serde_json::json!({"t": "prompt_reply", "id": prompt_id, "value": token}),
                None => serde_json::json!({"t": "prompt_reply", "id": prompt_id, "value": null, "denied": true}),
            };
        } else if msg.get("value").is_some_and(serde_json::Value::is_null) {
            self.active_prompts.remove(&prompt_id);
        }
    }
}

fn is_pre_ready_deferrable_ui(kind: u16) -> bool {
    matches!(
        kind,
        crate::byond_ui::WINSET
            | crate::byond_ui::WINGET
            | crate::byond_ui::WINCLONE
            | crate::byond_ui::BROWSE
            | crate::byond_ui::OUTPUT
            | crate::byond_ui::MEASURE_TEXT
            | crate::byond_ui::ALERT
            | crate::byond_ui::INPUT
    )
}

fn parse_pre_ready_read_timeout(raw: Option<&str>) -> Duration {
    raw.and_then(|s| s.trim().parse::<u64>().ok())
        .map(|s| Duration::from_secs(s.clamp(PRE_READY_READ_TIMEOUT_MIN_SECS, PRE_READY_READ_TIMEOUT_MAX_SECS)))
        .unwrap_or(PRE_READY_READ_TIMEOUT)
}

fn pre_ready_read_timeout() -> Duration {
    let raw = crate::settings::env_var("DMRUN_NATIVE_PRE_READY_TIMEOUT_SECS").ok();
    parse_pre_ready_read_timeout(raw.as_deref())
}

struct Frame {
    sequence: u16,
    kind: u16,
    data: Vec<u8>,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn read_frame<R: Read>(reader: &mut R, has_sequence: bool, key: Option<u32>) -> io::Result<Frame> {
    let sequence = if has_sequence {
        let mut bytes = [0; 2];
        reader.read_exact(&mut bytes)?;
        u16::from_be_bytes(bytes)
    } else {
        0
    };
    let (kind, len) = read_native_header(reader)?;
    if len > MAX_FRAME {
        return Err(invalid("native BYOND frame is too large"));
    }
    let mut data = read_body(reader, len)?;
    if let Some(key) = key {
        data = runsub_decrypt(&data, key)?;
    }
    Ok(Frame { sequence, kind, data })
}

/// Write a framed, RUNSUB-encrypted native BYOND message directly into `buf`
/// with zero per-frame intermediate `Vec<u8>` heap allocation.
fn write_plain_encrypted_into(buf: &mut Vec<u8>, kind: u16, data: &[u8], key: u32) -> io::Result<()> {
    let enc_len = data
        .len()
        .checked_add(1)
        .ok_or_else(|| invalid("native BYOND frame is too large"))?;
    if let Ok(len) = u16::try_from(enc_len) {
        buf.reserve(4 + enc_len);
        buf.extend_from_slice(&kind.to_be_bytes());
        buf.extend_from_slice(&len.to_be_bytes());
    } else {
        let len = u32::try_from(enc_len)
            .map_err(|_| invalid("native BYOND frame is too large"))?;
        buf.reserve(10 + enc_len);
        buf.extend_from_slice(&[0, 0xa0, 0, 6]);
        buf.extend_from_slice(&kind.to_be_bytes());
        buf.extend_from_slice(&len.to_be_bytes());
    }
    runsub_encrypt_into(buf, data, key);
    Ok(())
}

fn write_frame<W: Write>(writer: &mut W, kind: u16, data: &[u8], key: u32) -> io::Result<()> {
    let encrypted = runsub_encrypt(data, key);
    write_plain(writer, kind, &encrypted)
}

fn flush_batch_buf<W: Write>(writer: &mut W, buf: &mut Vec<u8>) -> io::Result<()> {
    if buf.is_empty() {
        return Ok(());
    }
    let write_res = writer.write_all(buf).and_then(|()| writer.flush());
    buf.clear();
    if buf.capacity() > MAX_RETAINED_BATCH_BUF {
        *buf = Vec::new();
    }
    write_res
}

/// Coalesce an ordered batch of native frames into a reusable buffer and submit
/// them in one write/flush pass instead of per-frame syscalls on `TCP_NODELAY`.
#[cfg(test)]
fn write_native_batch<W: Write>(
    writer: &mut W,
    frames: &[(u16, Vec<u8>)],
    key: u32,
    buf: &mut Vec<u8>,
) -> io::Result<()> {
    if frames.is_empty() {
        return Ok(());
    }
    buf.clear();
    let total = frames.iter().fold(0usize, |acc, (_, body)| {
        let overhead = if body.len() < u16::MAX as usize { 5 } else { 11 };
        acc.saturating_add(body.len()).saturating_add(overhead)
    });
    if buf.capacity() < total {
        buf.reserve(total - buf.len());
    }
    for (kind, body) in frames {
        write_plain_encrypted_into(buf, *kind, body, key)?;
    }
    flush_batch_buf(writer, buf)
}

fn write_plain<W: Write>(writer: &mut W, kind: u16, data: &[u8]) -> io::Result<()> {
    let mut header = [0; 10];
    let size = if let Ok(len) = u16::try_from(data.len()) {
        header[..2].copy_from_slice(&kind.to_be_bytes());
        header[2..4].copy_from_slice(&len.to_be_bytes());
        4
    } else {
        let len = u32::try_from(data.len()).map_err(|_| invalid("native BYOND frame is too large"))?;
        header[..4].copy_from_slice(&[0, 0xa0, 0, 6]);
        header[4..6].copy_from_slice(&kind.to_be_bytes());
        header[6..].copy_from_slice(&len.to_be_bytes());
        10
    };
    // TCP_NODELAY is on. Submit the header and body together even for small UI updates.
    let mut buffers = [IoSlice::new(&header[..size]), IoSlice::new(data)];
    let mut pending = &mut buffers[..];
    while !pending.is_empty() {
        match writer.write_vectored(pending) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => IoSlice::advance_slices(&mut pending, n),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn next_sequence(sequence: u16) -> u16 {
    let value = (sequence as u32).wrapping_mul(0x43d4);
    let value = value.wrapping_add((value / 0xfff1) * 15);
    let result = value as u16;
    if result == 0 { 1 } else { result }
}

fn push_string(out: &mut Vec<u8>, text: &str) {
    out.extend(text.as_bytes().iter().copied().filter(|&b| b != 0));
    out.push(0);
}

pub(crate) const T_CLIENT_SETTINGS: u16 = 59;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ClientCapabilities {
    pub click: bool,
    pub dbl_click: bool,
    pub command: bool,
    pub mouse_up: bool,
    pub mouse_down: bool,
    pub mouse_drop: bool,
    pub mouse_drag: bool,
    pub mouse_over: bool,
    pub mouse_move: bool,
    pub mouse_wheel: bool,
    pub hide_popup_menus: bool,
    pub resources: ResourceLoading,
}

/// How client.preload_rsc was compiled. A later assignment only changes the package URL.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ResourceLoading {
    OnDemand,
    #[default]
    Preload,
    PreloadAll,
}

/// DreamDaemon resends the complete settings record when client.perspective,
/// client.show_popup_menus or client.preload_rsc changes. A camera binding alone does not move
/// DreamSeeker's sight origin.
pub(crate) fn client_settings(resource_count: u32, perspective: u8, caps: ClientCapabilities, package_url: &str) -> Vec<u8> {
    // The native auth commands (.weblogin) reach the server only as raw command lines.
    let command = caps.command || crate::auth::get().is_some();
    let on_demand = u8::from(caps.resources == ResourceLoading::OnDemand);
    let preload_all = u8::from(caps.resources == ResourceLoading::PreloadAll);
    let mut policy = vec![u8::from(caps.click), u8::from(caps.dbl_click), 1, 1, 0, 1, on_demand, preload_all];
    policy.extend(resource_count.to_le_bytes());
    policy.extend(caps.flags(command, perspective).to_le_bytes());
    if caps.extended_mouse() != 0 {
        policy.extend(caps.extended_mouse().to_le_bytes());
    }
    policy.extend(516u16.to_le_bytes());
    policy.extend(490u16.to_le_bytes());
    policy.extend([0, 0]);
    push_string(&mut policy, package_url);
    push_string(&mut policy, "Commands");
    policy.push(255);
    policy.extend(1694u32.to_le_bytes());
    policy.extend(516u32.to_le_bytes());
    policy
}

impl ClientCapabilities {
    fn flags(self, command: bool, perspective: u8) -> u32 {
        [
            (self.click, 0x04),
            (self.dbl_click, 0x08),
            (self.resources == ResourceLoading::OnDemand, 0x0800),
            (self.resources == ResourceLoading::PreloadAll, 0x1000),
            (command, 0x4000),
            (self.mouse_up, 0x0020_0000),
            (self.mouse_down, 0x0040_0000),
            (self.mouse_drop, 0x0080_0000),
            (self.mouse_drag, 0x0100_0000),
            (self.mouse_over, 0x0200_0000),
            (perspective & 1 != 0, 0x0800_0000),
            (self.hide_popup_menus, 0x1000_0000),
            (self.extended_mouse() != 0, 0x8000_0000),
        ]
        .into_iter()
        .filter(|&(on, _)| on)
        .fold(0x2100, |flags, (_, bit)| flags | bit)
    }

    fn extended_mouse(self) -> u32 {
        u32::from(self.mouse_move) | u32::from(self.mouse_wheel) << 1
    }
}

fn send_initial<W: Write>(
    writer: &mut W,
    key: u32,
    resources: &Resources,
    caps: ClientCapabilities,
    package_url: &str,
) -> io::Result<()> {
    let mut buf = Vec::new();
    write_plain_encrypted_into(
        &mut buf,
        T_CLIENT_SETTINGS,
        &client_settings(resources.len(), 0, caps, package_url),
        key,
    )?;
    let mut name = Vec::new();
    name.extend_from_slice(&u32::MAX.to_le_bytes());
    push_string(&mut name, "");
    name.extend_from_slice(&0u16.to_le_bytes());
    write_plain_encrypted_into(&mut buf, 239, &name, key)?;
    // Fragment 0x000e into chunks of at most 6,400 slots (32,000 bytes), matching
    // stock DreamDaemon 516.1689 so worlds with >13,107 resources never exceed u16::MAX.
    let announcement = resources.announcement();
    if announcement.is_empty() {
        write_plain_encrypted_into(&mut buf, 14, &[], key)?;
    } else {
        for chunk in announcement.chunks(MAX_RESOURCE_ANNOUNCE_BYTES) {
            write_plain_encrypted_into(&mut buf, 14, chunk, key)?;
        }
    }
    write_plain_encrypted_into(&mut buf, 106, &[4, 0, 0, 0, 0, 0, 0, 0], key)?; // empty default stat panel
    write_plain_encrypted_into(&mut buf, 205, &[], key)?;
    writer.write_all(&buf)
}

/// How DreamSeeker lays out the map and orders what stands on it.
#[derive(Clone, Copy)]
pub struct MapLayout {
    pub icon_size: (u16, u16),
    pub format: u16,
}

impl MapLayout {
    fn body(self) -> Vec<u8> {
        [self.icon_size.0, self.icon_size.1, self.format].map(u16::to_le_bytes).concat()
    }
}

fn send_ready_state<W: Write>(writer: &mut W, key: u32, tick_ms: u32, layout: MapLayout) -> io::Result<()> {
    let lag = u64::from(tick_ms) | (u64::from(tick_ms) << 32);
    write_frame(writer, 55, &lag.to_le_bytes(), key)?;
    write_frame(writer, 200, &layout.body(), key)
}

/// A stock 516.1688 skin definition is the verbatim DMF, hub and custom-skin flag.
struct EntrySkin {
    definition: Vec<u8>,
    hub: String,
    custom: bool,
    map_control: Option<String>,
}

impl EntrySkin {
    fn new(source: Option<String>, hub: String) -> anyhow::Result<Self> {
        let source = source.unwrap_or_default();
        anyhow::ensure!(!source.as_bytes().contains(&0), "native DMF contains a NUL byte");
        anyhow::ensure!(source.len() + hub.len() + 5 <= MAX_FRAME, "native DMF exceeds the frame limit");
        let custom = !source.is_empty();
        let map_control = if custom {
            let skin = crate::skin::parse(&source).map_err(anyhow::Error::msg)?;
            crate::skin::default_map(&skin)
        } else {
            Some("mapwindow.map".to_owned())
        };
        let mut definition = Vec::with_capacity(source.len() + hub.len() + 4);
        push_string(&mut definition, &source);
        push_string(&mut definition, &hub);
        definition.extend(u16::from(custom).to_le_bytes());
        Ok(Self { definition, hub, custom, map_control })
    }
}

static WORLD_NAME: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// DM usually names the world during init, after the listener is already up.
pub fn set_world_name(name: &str) {
    if *WORLD_NAME.read().unwrap_or_else(|e| e.into_inner()) != name {
        *WORLD_NAME.write().unwrap_or_else(|e| e.into_inner()) = name.to_owned();
    }
}

/// Stock 516 world entry after READY. 141 carries output styles, 175 installs
/// the interface, and 114 supplies the world information before Login UI calls.
fn send_world_entry<W: Write>(writer: &mut W, key: u32, world_name: &str, skin: &EntrySkin) -> io::Result<()> {
    write_frame(writer, 141, &[], key)?;
    write_frame(writer, 175, &skin.definition, key)?;
    let mut world = Vec::new();
    push_string(&mut world, world_name);
    push_string(&mut world, "");
    push_string(&mut world, "");
    world.extend([0; 8]);
    world.extend(1u32.to_le_bytes());
    world.push(1);
    push_string(&mut world, &skin.hub);
    world.push(0);
    push_string(&mut world, "default");
    for value in [516u32, 2, 2] { world.extend(value.to_le_bytes()); }
    push_string(&mut world, "d41d8cd98f00b204e9800998ecf8427e");
    world.extend(516u32.to_le_bytes());
    write_frame(writer, 114, &world, key)
}

#[derive(Default)]
struct ListOffers(std::collections::HashMap<u32, (Vec<String>, Option<u32>)>);

impl ListOffers {
    fn handle(&mut self, kind: u16, data: &[u8]) -> Option<crate::net::WsPayload> {
        use crate::net::WsPayload;
        match kind {
            99 | 100 => {
                let (kind, body) = self.answer(kind, data).or_else(|| unanswered(kind))?;
                Some(WsPayload::Native(kind, body))
            }
            98 if data.len() == 10 && data.starts_with(&[0, 0, 0xff, 0xff, 0, 0]) => {
                self.0.remove(&u32::from_le_bytes(data[6..].try_into().ok()?));
                None
            }
            98 if data.len() == 10 && data.starts_with(&[0,6]) => {
                let id = u32::from_le_bytes(data[6..].try_into().ok()?);
                let index = u32::from_le_bytes(data[2..6].try_into().ok()?);
                let (choices, selected) = self.0.get(&id)?;
                if *selected != Some(index) { return None; }
                let value = choices.get(index.checked_sub(1)? as usize)?;
                let reply = serde_json::json!({"t":"prompt_reply","id":id,"value":value});
                self.0.remove(&id);
                Some(WsPayload::Json(reply.to_string()))
            }
            _ => None,
        }
    }

    fn answer(&mut self, kind: u16, mut data: &[u8]) -> Option<(u16, Vec<u8>)> {
        use crate::byond_ui::name_like;
        let asked = read_cstr(&mut data, MAX_QUESTION_TEXT)?;
        if !matches!(data.len(), 6 | 8) { return None; }
        let id = u32::from_le_bytes(data[..4].try_into().ok()?);
        let (choices, selected) = self.0.get_mut(&id)?;
        if kind == 100 {
            const MAX_LIST_OFFER_BYTES: usize = 1 << 20;
            let mut body = vec![0, 0];
            let mut count = 0u16;
            for name in choices.iter().filter(|choice| name_like(choice, &asked).is_some()) {
                if count == u16::MAX || body.len() + name.len() >= MAX_LIST_OFFER_BYTES {
                    break;
                }
                push_string(&mut body, name);
                count += 1;
            }
            body[..2].copy_from_slice(&count.to_le_bytes());
            return Some((LIST_NAMES, body));
        }
        let value = asked.strip_suffix(' ').unwrap_or(&asked);
        let index = choices.iter().position(|choice| choice == value)
            .or_else(|| choices.iter().position(|choice| !value.is_empty() && name_like(choice, value) == Some(true)))? as u32 + 1;
        *selected = Some(index);
        Some(answer(6, index, id))
    }
}

pub(crate) const LIST_NAMES: u16 = 63;

pub(crate) fn answer(kind: u8, id: u32, reference: u32) -> (u16, Vec<u8>) {
    let mut body = vec![kind];
    body.extend(id.to_le_bytes());
    body.extend(reference.to_le_bytes());
    (57, body)
}

/// What DreamDaemon says when nothing fits. DreamSeeker sends no other command until a question is answered.
pub(crate) fn unanswered(question: u16) -> Option<(u16, Vec<u8>)> {
    match question {
        45 | 57 | 99 => Some(answer(0, 0xffff, 0)),
        LIST_NAMES | 100 | 124 => Some((LIST_NAMES, vec![0, 0])),
        _ => None,
    }
}

fn read_cstr<'a>(data: &mut &'a [u8], max_len: usize) -> Option<Cow<'a, str>> {
    let end = data.iter().position(|&b| b == 0)?;
    if end > max_len { return None; }
    let text = decode_byond_text(&data[..end]);
    *data = &data[end + 1..];
    Some(text)
}

fn read_wire_ref(kind: u8, bytes: [u8; 4]) -> Option<serde_json::Value> {
    match kind {
        0 => Some(serde_json::json!({"kind": "null"})),
        1 | 2 => Some(serde_json::json!({"kind": "ref", "id": u32::from_le_bytes(bytes)})),
        3 => Some(serde_json::json!({
            "kind": "turf",
            "x": 1 + u32::from(u16::from_le_bytes([bytes[0], bytes[1]])),
            "y": 1 + u32::from(u16::from_le_bytes([bytes[2], bytes[3]])),
        })),
        _ => None,
    }
}

fn read_wire_arg(data: &mut &[u8], max_str: usize) -> Option<serde_json::Value> {
    let tag = *data.first()?;
    *data = &data[1..];
    match tag {
        0 => {
            if data.len() < 5 { return None; }
            let kind = data[0];
            let bytes = [data[1], data[2], data[3], data[4]];
            *data = &data[5..];
            let named = |name: &str| Some(serde_json::json!({"kind": name, "id": u32::from_le_bytes(bytes)}));
            match kind {
                4 => named("area"),
                6 => named("choice"),
                7 => named("turf_number"),
                _ => read_wire_ref(kind, bytes),
            }
        }
        1 => {
            if data.len() < 4 { return None; }
            let n = f32::from_le_bytes([data[0], data[1], data[2], data[3]]);
            *data = &data[4..];
            n.is_finite().then(|| serde_json::json!({"kind": "num", "v": n}))
        }
        2 => {
            let s = read_cstr(data, max_str)?;
            Some(serde_json::json!({"kind": "text", "v": s}))
        }
        _ => None,
    }
}

/// Zero to sixteen typed arguments to an advertised verb of an obj (`1`), mob (`2`),
/// turf (`3`), area (`4`) or the client (`8`).
pub(crate) fn verb_invocation(data: &[u8]) -> Option<serde_json::Value> {
    if data.len() < 10 || data[..2] != [2, 0] || !matches!(data[4], 1..=4 | 8) { return None; }
    let id = u16::from_le_bytes(data[2..4].try_into().ok()?);
    let mut rest = &data[4..];
    let mut msg = verb_source_and_arguments(&mut rest)?;
    if !rest.is_empty() { return None; }
    msg["t"] = "native_verb".into();
    msg["id"] = id.into();
    Some(msg)
}

/// A question the client asks to fill in a verb argument: 45 and 124 name an atom, 57 and 63 an entry of a list.
fn argument_question(kind: u16, mut data: &[u8]) -> Option<serde_json::Value> {
    let mut msg = serde_json::json!({});
    let list = matches!(kind, 57 | LIST_NAMES);
    let (head, rest) = data.split_at_checked(if list { 6 } else { 4 })?;
    let (number, mask) = head.split_at(head.len() - 4);
    data = rest;
    if list {
        msg = verb_source_and_arguments(&mut data)?;
        msg["list"] = u16::from_le_bytes(number.try_into().ok()?).into();
    }
    msg["mask"] = u32::from_le_bytes(mask.try_into().ok()?).into();
    msg["text"] = read_cstr(&mut data, MAX_QUESTION_TEXT)?.into();
    msg["t"] = "native_question".into();
    msg["kind"] = kind.into();
    data.is_empty().then_some(msg)
}

fn verb_source_and_arguments(data: &mut &[u8]) -> Option<serde_json::Value> {
    let (head, mut rest) = data.split_at_checked(6)?;
    let src_kind = head[0];
    let bytes: [u8; 4] = head[1..5].try_into().ok()?;
    let src = u32::from_le_bytes(bytes);
    let src_ref = match src_kind {
        8 => serde_json::Value::Null,
        4 => serde_json::json!({"kind": "area", "id": src}),
        kind => read_wire_ref(kind, bytes)?,
    };
    let argc = usize::from(head[5]);
    if argc > 16 { return None; }
    let mut args = Vec::with_capacity(argc);
    for _ in 0..argc {
        args.push(read_wire_arg(&mut rest, 2048)?);
    }
    *data = rest;
    Some(serde_json::json!({"src_kind": src_kind, "src": src, "src_ref": src_ref, "args": args}))
}

fn parse_mouse_params(tail: &str, msg: &mut serde_json::Value) -> Option<()> {
    msg["raw_params"] = tail.into();
    if tail.is_empty() {
        return Some(());
    }
    for field in tail.split(';') {
        let (name, value) = field.split_once('=')?;
        match name {
            "icon-x" => msg["ix"] = value.parse::<i32>().ok()?.into(),
            "icon-y" => msg["iy"] = value.parse::<i32>().ok()?.into(),
            "screen-loc" => msg["sl"] = value.into(),
            "button" => msg["button"] = value.into(),
            "shift" | "ctrl" | "alt" => msg[name] = (value == "1").into(),
            _ => {}
        }
    }
    Some(())
}

fn unread_click(kind: u16, data: &[u8]) -> bool {
    kind == crate::byond_client::CLIENT_CMD && matches!(data, [3..=8, 0, ..])
}

pub(crate) fn click_stats() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::settings::env_var_os("DMRUN_NATIVE_CLICK_STATS").is_some())
}

/// Map/control mouse events sent by DreamSeeker 516 (`C>S type 2`, `sub` in
/// `3..=8`). Supports arbitrary map controls (such as secondary `secmap` panes),
/// nullable targets, hover (`sub=8`), drag/drop (`sub=7` `0x0093`/`0x0092`),
/// and wheel (`sub=7` `0x010a`).
fn map_mouse_event(data: &[u8]) -> Option<serde_json::Value> {
    if data.len() < 10 { return None; }
    let sub = u16::from_le_bytes([data[0], data[1]]);
    match sub {
        3 | 4 | 5 | 6 | 8 => {
            if data[2..4] != [255, 255] || data[9] != 3 { return None; }
            let target = read_wire_ref(data[4], [data[5], data[6], data[7], data[8]])?;
            let mut rest = &data[10..];
            let loc = read_wire_arg(&mut rest, 256)?;
            let ctrl_arg = read_wire_arg(&mut rest, 256)?;
            let params_arg = read_wire_arg(&mut rest, 512)?;
            if !rest.is_empty() { return None; }
            if sub == 8 && ctrl_arg["kind"] == "null" { return Some(serde_json::json!({"t": "native_mouse_left"})); }
            let control = if sub == 5 && ctrl_arg["kind"] == "null" {
                serde_json::Value::Null
            } else {
                let c = ctrl_arg.get("v").and_then(|v| v.as_str())?;
                if c.is_empty() { return None; }
                serde_json::Value::String(c.to_owned())
            };
            let tail = if sub == 5 && params_arg["kind"] == "null" {
                ""
            } else {
                params_arg.get("v").and_then(|v| v.as_str())?
            };
            let t = match sub {
                3 => "native_click",
                4 => "native_dblclick",
                5 => "native_mouse_up",
                6 => "native_mouse_down",
                _ => "native_mouse_hover",
            };
            let mut msg = serde_json::json!({
                "t": t,
                "target": target,
                "loc": loc,
                "control": control,
            });
            parse_mouse_params(tail, &mut msg)?;
            Some(msg)
        }
        7 => {
            let proc_id = u16::from_le_bytes([data[2], data[3]]);
            if data[4..9] != [0, 255, 255, 0, 0] { return None; }
            let argc = data[9];
            let mut rest = &data[10..];
            match (proc_id, argc) {
                (0x010a, 6) => {
                    let target = read_wire_arg(&mut rest, 256)?;
                    let dx = read_wire_arg(&mut rest, 0)?;
                    let dy = read_wire_arg(&mut rest, 0)?;
                    let loc = read_wire_arg(&mut rest, 256)?;
                    let ctrl = read_wire_arg(&mut rest, 256)?;
                    let params = read_wire_arg(&mut rest, 512)?;
                    if !rest.is_empty() { return None; }
                    let dx = dx.get("v").and_then(|v| v.as_f64())?;
                    let dy = dy.get("v").and_then(|v| v.as_f64())?;
                    let tail = params.get("v").and_then(|v| v.as_str())?;
                    let mut msg = serde_json::json!({
                        "t": "native_mouse_wheel",
                        "target": target,
                        "dx": dx,
                        "dy": dy,
                        "loc": loc,
                        "control": if ctrl["kind"] == "null" { serde_json::Value::Null } else { ctrl["v"].clone() },
                    });
                    parse_mouse_params(tail, &mut msg)?;
                    Some(msg)
                }
                (0x0093 | 0x0092, 7) => {
                    let src = read_wire_arg(&mut rest, 256)?;
                    let over = read_wire_arg(&mut rest, 256)?;
                    let src_loc = read_wire_arg(&mut rest, 256)?;
                    let over_loc = read_wire_arg(&mut rest, 256)?;
                    let src_ctrl = read_wire_arg(&mut rest, 256)?;
                    let over_ctrl = read_wire_arg(&mut rest, 256)?;
                    let params = read_wire_arg(&mut rest, 512)?;
                    if !rest.is_empty() { return None; }
                    let tail = params.get("v").and_then(|v| v.as_str())?;
                    let mut msg = serde_json::json!({
                        "t": if proc_id == 0x0093 { "native_mouse_drag" } else { "native_mouse_drop" },
                        "src": src,
                        "over": over,
                        "src_loc": src_loc,
                        "over_loc": over_loc,
                        "src_control": src_ctrl["v"],
                        "over_control": over_ctrl["v"],
                    });
                    parse_mouse_params(tail, &mut msg)?;
                    Some(msg)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// What a client message asks the world to do.
pub(crate) fn client_input(kind: u16, data: &[u8]) -> Option<serde_json::Value> {
    match (kind, data) {
        (crate::byond_client::CLIENT_CMD, [0, 0, dir @ (1 | 2 | 4 | 8 | 5 | 6 | 9 | 10), reserved @ .., 255, 255, 0, 0, 0]) if reserved == [0; 2] || reserved == [0; 4] => {
            Some(serde_json::json!({"t":"move", "dir":dir}))
        }
        (crate::byond_client::CLIENT_CMD, data) => verb_invocation(data).or_else(|| map_mouse_event(data)),
        (45 | 57 | LIST_NAMES | 124, data) => argument_question(kind, data),
        (58, data) => command_line(data),
        (crate::byond_media::STAT_TAB, data) => {
            let (_tab_idx, mode, name) = crate::byond_media::decode_stat_tab(data)?;
            Some(serde_json::json!({"t": "statpanel", "name": name, "mode": mode}))
        }
        _ => crate::byond_ui::decode_reply(kind, data),
    }
}

fn topic_input(data: &[u8]) -> serde_json::Value {
    let bytes = data.split(|&b| b == 0).next().unwrap_or(&[]);
    let href = decode_byond_text(bytes);
    serde_json::json!({ "t": "topic", "href": href })
}

fn command_line(data: &[u8]) -> Option<serde_json::Value> {
    let text = decode_byond_text(data);
    let trimmed = text.trim_end_matches(['\r', '\n', '\0']).trim();
    if trimmed.is_empty() { return None; }
    let line: String = trimmed.chars().take(512).collect();
    Some(serde_json::json!({"t": "command", "text": line}))
}

pub(crate) fn native_ui_stats() -> bool {
    static ENABLED: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| crate::settings::env_var_os("DMRUN_NATIVE_UI_STATS").is_some());
    *ENABLED
}

enum JsonOutputAction {
    Close,
    Ignore,
    Frame(u16, Vec<u8>),
}

fn encode_json_output(
    raw: &str,
    offers: &Mutex<ListOffers>,
    uploads: Option<&Mutex<NativeUploads>>,
) -> JsonOutputAction {
    if raw == CLOSE {
        return JsonOutputAction::Close;
    }
    let Ok(msg) = serde_json::from_str::<serde_json::Value>(raw) else {
        return JsonOutputAction::Ignore;
    };
    let Some((kind, body)) = crate::byond_ui::encode_display(&msg) else {
        return JsonOutputAction::Ignore;
    };
    if msg["t"] == "prompt" {
        if msg["kind"] == "list" {
            if let (Some(id), Some(choices)) = (msg["id"].as_u64(), msg["choices"].as_array()) {
                let choices = choices
                    .iter()
                    .map(|value| value.as_str().unwrap_or("").to_owned())
                    .collect();
                offers.lock().unwrap().0.insert(id as u32, (choices, None));
            }
        } else if let (Some(uploads), Some(id), Some(token)) = (
            uploads,
            msg["id"].as_u64().and_then(|v| u32::try_from(v).ok()),
            msg["upload_token"].as_str(),
        ) {
            let max_bytes = msg["max_bytes"]
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .unwrap_or_else(crate::prompt_upload::configured_max_bytes);
            uploads.lock().unwrap().register_prompt(id, token.to_owned(), max_bytes);
        }
    }
    if kind == crate::byond_ui::BROWSE && native_ui_stats() {
        let window = msg["options"].as_str().unwrap_or("").split(';')
            .find_map(|part| part.trim().strip_prefix("window="))
            .filter(|id| id.len() <= 100 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)));
        if let Some(window) = window {
            eprintln!("[native-ui] browse window={window} html_bytes={}", msg["html"].as_str().unwrap_or("").len());
        }
    }
    JsonOutputAction::Frame(kind, body)
}

#[cfg(test)]
fn translate_output(writer: &mut TcpStream, raw: &str, key: u32, offers: &Mutex<ListOffers>) -> io::Result<bool> {
    match encode_json_output(raw, offers, None) {
        JsonOutputAction::Close => {
            write_frame(writer, QUIT, &0u16.to_le_bytes(), key)?;
            Ok(false)
        }
        JsonOutputAction::Ignore => Ok(true),
        JsonOutputAction::Frame(crate::byond_ui::WORLD_REBOOT, body) => {
            write_frame(writer, crate::byond_ui::WORLD_REBOOT, &body, key)?;
            Ok(false)
        }
        JsonOutputAction::Frame(kind, body) => {
            write_frame(writer, kind, &body, key)?;
            Ok(true)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn enqueue_outbound_payload(
    payload: crate::net::WsPayload,
    key: u32,
    lists: &Mutex<ListOffers>,
    uploads: Option<&Mutex<NativeUploads>>,
    browser_resources: &mut browser_resource::Session,
    interface_ready: &mut bool,
    pre_ready_ui: &mut Vec<(u16, Vec<u8>)>,
    batch_buf: &mut Vec<u8>,
) -> io::Result<bool> {
    match payload {
        crate::net::WsPayload::Json(raw) => {
            match encode_json_output(&raw, lists, uploads) {
                JsonOutputAction::Close => {
                    for (kind, body) in pre_ready_ui.drain(..) {
                        write_plain_encrypted_into(batch_buf, kind, &body, key)?;
                    }
                    write_plain_encrypted_into(batch_buf, QUIT, &0u16.to_le_bytes(), key)?;
                    return Ok(false);
                }
                JsonOutputAction::Ignore => {}
                JsonOutputAction::Frame(crate::byond_ui::WORLD_REBOOT, body) => {
                    // Emit WORLD_REBOOT (0x001e) and close socket cleanly without QUIT(0)
                    // so DreamSeeker auto-reconnects to the new round.
                    write_plain_encrypted_into(batch_buf, crate::byond_ui::WORLD_REBOOT, &body, key)?;
                    return Ok(false);
                }
                JsonOutputAction::Frame(kind, body) => {
                    if !*interface_ready && is_pre_ready_deferrable_ui(kind) {
                        if pre_ready_ui.len() < MAX_PRE_VIEW_UI_FRAMES {
                            pre_ready_ui.push((kind, body));
                        } else {
                            // Preserve strict FIFO ordering if the pre-ready cap is hit.
                            for (ui_kind, ui_body) in pre_ready_ui.drain(..) {
                                write_plain_encrypted_into(batch_buf, ui_kind, &ui_body, key)?;
                            }
                            write_plain_encrypted_into(batch_buf, kind, &body, key)?;
                        }
                    } else {
                        write_plain_encrypted_into(batch_buf, kind, &body, key)?;
                    }
                }
            }
        }
        crate::net::WsPayload::BrowserResource(browser_resource::Event::InterfaceReady) => {
            if !*interface_ready {
                *interface_ready = true;
                for (kind, body) in pre_ready_ui.drain(..) {
                    write_plain_encrypted_into(batch_buf, kind, &body, key)?;
                }
                pre_ready_ui.shrink_to_fit();
            }
        }
        crate::net::WsPayload::BrowserResource(event) => {
            for (kind, body) in browser_resources.handle(event)? {
                write_plain_encrypted_into(batch_buf, kind, &body, key)?;
            }
        }
        // Body bytes were produced by the VM's native encoder; framing,
        // sequence-less s2c layout and RUNSUB live here.
        crate::net::WsPayload::Native(kind, body) => {
            write_plain_encrypted_into(batch_buf, kind, &body, key)?;
        }
        crate::net::WsPayload::NativeShared(kind, body) => {
            if !*interface_ready && is_pre_ready_deferrable_ui(kind) {
                if pre_ready_ui.len() < MAX_PRE_VIEW_UI_FRAMES {
                    pre_ready_ui.push((kind, body.to_vec()));
                } else {
                    for (ui_kind, ui_body) in pre_ready_ui.drain(..) {
                        write_plain_encrypted_into(batch_buf, ui_kind, &ui_body, key)?;
                    }
                    write_plain_encrypted_into(batch_buf, kind, &body, key)?;
                }
            } else {
                write_plain_encrypted_into(batch_buf, kind, &body, key)?;
            }
        }
        crate::net::WsPayload::NativeBatch(frames) => {
            for (kind, body) in &frames {
                write_plain_encrypted_into(batch_buf, *kind, body, key)?;
            }
        }
        crate::net::WsPayload::Ss14BrowseResource { .. }
        | crate::net::WsPayload::SharedJson(_)
        | crate::net::WsPayload::Ss14View(_) => {}
    }
    Ok(true)
}

fn run_outbound_loop<W: Write, G>(
    writer: &mut W,
    key: u32,
    lists: &Mutex<ListOffers>,
    uploads: Option<&Mutex<NativeUploads>>,
    browser_resources: &mut browser_resource::Session,
    mut recv_next: impl FnMut() -> Option<(crate::net::WsPayload, G)>,
    mut try_recv_next: impl FnMut() -> Option<(crate::net::WsPayload, G)>,
) -> io::Result<()> {
    let mut batch_buf = Vec::new();
    // Hold queue-accounting guards until `flush_batch_buf` finishes writing to TCP so
    // `queued_native_views` and `queued_bytes` stay accurate while a slow socket blocks.
    let mut batch_guards: Vec<G> = Vec::with_capacity(16);
    // DreamSeeker 516.1689 silently drops WINSET macro creations (`parent=...`)
    // that arrive before it completes skin instantiation and sends C->S kind=25.
    // Buffer pre-ready WINSET/WINGET/WINCLONE frames and flush them right after
    // handling C->S kind=25.
    let mut interface_ready = false;
    let mut pre_ready_ui: Vec<(u16, Vec<u8>)> = Vec::new();
    while let Some((first, first_guard)) = recv_next() {
        batch_guards.push(first_guard);
        let mut keep_open = enqueue_outbound_payload(
            first,
            key,
            lists,
            uploads,
            browser_resources,
            &mut interface_ready,
            &mut pre_ready_ui,
            &mut batch_buf,
        )?;
        let mut drained = 1usize;
        while keep_open
            && drained < MAX_COALESCED_MESSAGES
            && batch_buf.len() < MAX_COALESCED_BYTES
        {
            let Some((next, next_guard)) = try_recv_next() else {
                break;
            };
            batch_guards.push(next_guard);
            drained += 1;
            keep_open = enqueue_outbound_payload(
                next,
                key,
                lists,
                uploads,
                browser_resources,
                &mut interface_ready,
                &mut pre_ready_ui,
                &mut batch_buf,
            )?;
        }
        flush_batch_buf(writer, &mut batch_buf)?;
        batch_guards.clear();
        if !keep_open {
            break;
        }
    }
    Ok(())
}

fn write_login_denial(stream: &mut impl Write, message: &str, key: u32) -> io::Result<()> {
    let mut response = io::BufWriter::new(stream);
    let message = message.split('\0').next().unwrap_or_default();
    if !message.is_empty() {
        let body = format!("Banned by host: {message}\n\0");
        write_frame(&mut response, LOGIN_MESSAGE, body.as_bytes(), key)?;
    }
    write_frame(&mut response, QUIT, &QUIT_BANNED.to_le_bytes(), key)?;
    response.flush()
}

fn write_hub_ban(stream: &mut impl Write, reason: &str, key: u32) -> io::Result<()> {
    let mut response = io::BufWriter::new(stream);
    let reason = reason.split('\0').next().unwrap_or_default();
    if !reason.is_empty() {
        let body = format!("The BYOND hub reports: {reason}\n\0");
        write_frame(&mut response, LOGIN_MESSAGE, body.as_bytes(), key)?;
    }
    write_frame(&mut response, QUIT, &QUIT_BANNED.to_le_bytes(), key)?;
    response.flush()
}

fn write_auth_failure(stream: &mut impl Write, message: Option<&str>, key: u32) -> io::Result<()> {
    let mut response = io::BufWriter::new(stream);
    if let Some(message) = message {
        let clean = message.replace('\0', "");
        if !clean.trim().is_empty() {
            let body = format!("{clean}\n\0");
            write_frame(&mut response, LOGIN_MESSAGE, body.as_bytes(), key)?;
        }
    }
    write_frame(&mut response, QUIT, &QUIT_AUTH_FAILED.to_le_bytes(), key)?;
    response.flush()
}

struct NativeAdmission {
    guest: crate::world::AdmittedGuest,
    hub_verified: bool,
    guard_approved: bool,
    hub_info: Option<crate::byond_auth::HubApprovedInfo>,
}

fn begin_native_entry(
    stream: &mut TcpStream,
    conn: u64,
    events: &Sender<NetEvent>,
    auth: &crate::byond_auth::ParsedAuth,
    version: ByondVersion,
    key: &mut u32,
    expected: &mut u16,
    resources: &Resources,
    caps: ClientCapabilities,
    package_url: &str,
    hub_addr: Option<&str>,
) -> io::Result<Option<NativeAdmission>> {
    begin_native_entry_with_guard(
        stream,
        conn,
        events,
        auth,
        version,
        key,
        expected,
        resources,
        caps,
        package_url,
        hub_addr,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn begin_native_entry_with_guard(
    stream: &mut TcpStream,
    conn: u64,
    events: &Sender<NetEvent>,
    auth: &crate::byond_auth::ParsedAuth,
    version: ByondVersion,
    key: &mut u32,
    expected: &mut u16,
    resources: &Resources,
    caps: ClientCapabilities,
    package_url: &str,
    hub_addr: Option<&str>,
    guard_override: Option<std::result::Result<(), String>>,
) -> io::Result<Option<NativeAdmission>> {
    let peer = crate::net::admission::address(Some(stream.peer_addr()?.ip()), None);
    let (reply, decision) = channel();
    events
        .send(NetEvent::CheckNativeLogin {
            conn,
            key: auth.key.clone(),
            cid: auth.computer_id.clone(),
            peer,
            version,
            reply,
        })
        .map_err(|_| invalid("VM event channel closed"))?;
    // IsBanned may sleep. Detect EOF/QUIT while waiting without consuming a
    // pipelined initialization frame or sending resources ahead of the decision.
    stream.set_nonblocking(true)?;
    loop {
        let result = decision.recv_timeout(Duration::from_millis(100));
        let mut prefix = [0; 4]; // sequence and kind only
        match stream.peek(&mut prefix) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(4) if u16::from_be_bytes([prefix[2], prefix[3]]) == QUIT => return Err(io::ErrorKind::ConnectionAborted.into()),
            Err(e) if e.kind() != io::ErrorKind::WouldBlock => return Err(e),
            _ => {}
        }
        match result {
            Ok(decision) => {
                stream.set_nonblocking(false)?;
                match decision {
                    Ok((guest, policy)) => {
                        let mut hub_verified = false;
                        let mut guard_approved = false;
                        let mut hub_info: Option<crate::byond_auth::HubApprovedInfo> = None;
                        let mut guard_denial: Option<String> = None;
                        let bypass_hub = guard_override.is_some()
                            || crate::auth::get().is_some_and(|a| a.bypass_hub(peer));
                        let require_hub = crate::auth::get().is_some_and(|a| a.require_hub(peer));
                        let should_authenticate =
                            (policy.authenticate || require_hub || bypass_hub) && !auth.is_guest;
                        let needs_hub_cert = if should_authenticate {
                            if bypass_hub {
                                let guard_result = guard_override.or_else(|| {
                                    crate::auth::get().and_then(|a| a.check_byond_guard(auth, peer))
                                });
                                match guard_result {
                                    Some(Ok(())) => {
                                        guard_approved = true;
                                        false
                                    }
                                    Some(Err(msg)) => {
                                        eprintln!(
                                            "[byond-native] byond_guard denied conn={conn} ckey={}, falling back to hub cert_request",
                                            auth.ckey
                                        );
                                        guard_denial = Some(msg);
                                        true
                                    }
                                    None => true,
                                }
                            } else {
                                true
                            }
                        } else {
                            false
                        };
                        if needs_hub_cert {
                            stream.set_read_timeout(Some(CERT_REPLY_READ_TIMEOUT))?;
                            write_frame(stream, CERT_REQUEST, &[0u8], *key)?;
                            let cert = read_frame(stream, true, Some(*key)).map_err(|err| {
                                eprintln!("[byond-native] phase=cert_reply conn={conn} ckey={} err={err}", auth.ckey);
                                io::Error::new(err.kind(), format!("cert_reply: {err}"))
                            })?;
                            if cert.kind == QUIT {
                                return Ok(None);
                            }
                            if cert.kind != CERT_REPLY
                                || cert.sequence != *expected
                                || cert.data.len() < 5
                                || cert.data[0] != 0
                            {
                                eprintln!(
                                    "[byond-native] phase=cert_reply conn={conn} ckey={} invalid reply kind={} len={}",
                                    auth.ckey, cert.kind, cert.data.len()
                                );
                                write_auth_failure(stream, guard_denial.as_deref(), *key)?;
                                return Ok(None);
                            }
                            *expected = next_sequence(*expected);
                            let cert_id = u32::from_le_bytes(cert.data[1..5].try_into().unwrap());
                            let verify = match hub_addr {
                                Some(addr) => crate::byond_auth::verify_certificate_pooled(
                                    addr,
                                    auth.key_id,
                                    cert_id,
                                    &auth.ckey,
                                    guest.address(),
                                    &auth.hwid_hex,
                                    &policy.world_hub,
                                    &policy.world_hub_password,
                                    Duration::from_secs(20),
                                ),
                                None => crate::byond_auth::verify_certificate(
                                    auth.key_id,
                                    cert_id,
                                    &auth.ckey,
                                    guest.address(),
                                    &auth.hwid_hex,
                                    &policy.world_hub,
                                    &policy.world_hub_password,
                                    Duration::from_secs(20),
                                ),
                            };
                            match verify {
                                Ok(crate::byond_auth::HubVerifyResult::Approved(info)) => {
                                    hub_verified = true;
                                    write_frame(stream, CERT_REPLY, &[], *key)?;
                                    // Stock BYOND 516 DreamDaemon & DreamSeeker both advance the
                                    // RUNSUB session key immediately after `S>C 0x0036` using the
                                    // Hub-returned certificate hex string.
                                    *key = crate::byond_auth::rekey_after_cert(*key, &info.cert_key);
                                    hub_info = Some(info);
                                }
                                Ok(crate::byond_auth::HubVerifyResult::HubBanned(reason)) => {
                                    eprintln!("[byond-native] hub ban conn={conn} ckey={}: {reason}", auth.ckey);
                                    write_hub_ban(stream, &reason, *key)?;
                                    return Ok(None);
                                }
                                Ok(crate::byond_auth::HubVerifyResult::Rejected(reason)) => {
                                    eprintln!("[byond-native] hub cert rejected conn={conn} ckey={}: {reason}", auth.ckey);
                                    write_auth_failure(stream, guard_denial.as_deref(), *key)?;
                                    return Ok(None);
                                }
                                Err(err) => {
                                    eprintln!("[byond-native] hub cert verify error conn={conn} ckey={}: {err}", auth.ckey);
                                    write_auth_failure(stream, guard_denial.as_deref(), *key)?;
                                    return Ok(None);
                                }
                            }
                        }
                        stream.set_read_timeout(Some(pre_ready_read_timeout()))?;
                        stream.set_write_timeout(Some(PRE_READY_WRITE_TIMEOUT))?;
                        send_initial(stream, *key, resources, caps, package_url)?;
                        return Ok(Some(NativeAdmission { guest, hub_verified, guard_approved, hub_info }));
                    }
                    Err(message) => {
                        write_login_denial(stream, &message, *key)?;
                        return Ok(None);
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Err(invalid("VM admission channel closed")),
        }
    }
}

fn hello_version(hello: &Frame) -> io::Result<ByondVersion> {
    if hello.kind != HANDSHAKE || !(14..=64).contains(&hello.data.len()) {
        return Err(invalid("expected a native BYOND version packet"));
    }
    // The extended hello places the build after the initial sequence.
    // The previously accepted short form has no complete build field.
    Ok(ByondVersion {
        major: u32::from_le_bytes(hello.data[..4].try_into().unwrap()),
        build: hello.data.get(14..16).map_or(0, |word| u16::from_le_bytes([word[0], word[1]])),
    })
}

fn phase_err(phase: &str, err: io::Error) -> io::Error {
    io::Error::new(err.kind(), format!("{phase}: {err}"))
}

/// Drive the pre-`READY` resource transfer and ad-screen wait loop.
/// Returns `Ok(Some(requested_slots))` on `READY` or `Ok(None)` on `QUIT`.
fn wait_for_ready<S: Read + Write>(
    stream: &mut S,
    key: u32,
    expected: &mut u16,
    resources: &Resources,
) -> io::Result<Option<usize>> {
    let mut transfer = None;
    let mut transfer_count = 0usize;
    let mut requested_slots = 0usize;
    let mut unknown_frames = 0usize;
    loop {
        let packet = read_frame(stream, true, Some(key)).map_err(|e| phase_err("resources", e))?;
        if packet.kind == QUIT {
            return Ok(None);
        }
        if packet.sequence != *expected {
            return Err(invalid("resources: unexpected native initialization sequence"));
        }
        *expected = next_sequence(*expected);
        match packet.kind {
            60 if transfer.is_none() => {
                if transfer_count >= MAX_PRE_READY_TRANSFERS {
                    return Err(invalid("resources: too many pre-READY resource transfers"));
                }
                let batch = resources.transfer(&packet.data)?;
                requested_slots = requested_slots.saturating_add(packet.data.len() / 4);
                write_frame(stream, 159, &batch.offer(), key).map_err(|e| phase_err("resources", e))?;
                transfer_count += 1;
                if !batch.is_finished() {
                    transfer = Some(batch);
                }
            }
            159 => {
                let body = transfer
                    .as_mut()
                    .and_then(|batch| batch.chunk(&packet.data))
                    .ok_or_else(|| invalid("resources: unexpected native resource acknowledgement"))?;
                write_frame(stream, 159, &body, key).map_err(|e| phase_err("resources", e))?;
                if transfer
                    .as_ref()
                    .is_some_and(crate::byond_resources::Transfer::is_finished)
                {
                    // Drop the bundle/file handle as soon as the final chunk is
                    // sent so it is not held during a non-member ad screen wait.
                    transfer = None;
                }
            }
            READY => return Ok(Some(requested_slots)),
            _ => {
                unknown_frames += 1;
                if unknown_frames > MAX_PRE_READY_UNKNOWN_FRAMES {
                    return Err(invalid("resources: too many unexpected pre-READY frames"));
                }
            }
        }
    }
}

fn link_only_allows(kind: u16) -> bool {
    matches!(kind, 58 | 11 | 25)
}

fn native_session(mut stream: TcpStream, handshake: crate::net::admission::Handshake, conn: u64, events: Sender<NetEvent>, initial_view: Arc<std::sync::RwLock<Arc<Vec<u8>>>>, resources: Arc<Resources>, skin: Arc<EntrySkin>, allow_topic: bool, tick_ms: u32, layout: MapLayout, caps: ClientCapabilities, initial_package: Arc<str>, rsc_root: Arc<PathBuf>) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    stream.set_write_timeout(Some(HANDSHAKE_WRITE_TIMEOUT))?;
    let hello = if allow_topic {
        let mut kind = [0u8; 2];
        stream.read_exact(&mut kind).map_err(|e| phase_err("hello", e))?;
        if kind == crate::byond::SIGNATURE || kind == crate::byond::WORLD_HANDSHAKE {
            return crate::net::serve_byond_topic(stream, &kind, events);
        }
        read_frame(&mut kind.as_slice().chain(&mut stream), false, None).map_err(|e| phase_err("hello", e))?
    } else {
        read_frame(&mut stream, false, None).map_err(|e| phase_err("hello", e))?
    };
    let address = crate::net::admission::address(Some(stream.peer_addr()?.ip()), None);
    let _slot = crate::net::admission::reserve(address).ok_or_else(|| invalid("player limit reached"))?;
    drop(handshake);
    let version = hello_version(&hello)?;
    let minor = u32::from_le_bytes(hello.data[4..8].try_into().unwrap());
    let seed = u32::from_le_bytes(hello.data[8..12].try_into().unwrap());
    let base_key = seed.wrapping_add(minor.wrapping_shl(16)).wrapping_add(version.major);
    let sequence = u16::from_le_bytes([hello.data[12], hello.data[13]]);
    let sequence = if sequence == 0 { 1 } else { sequence };

    let mut reply = Vec::with_capacity(23);
    reply.extend_from_slice(&516u32.to_le_bytes());
    reply.extend_from_slice(&490u32.to_le_bytes());
    // Stock 516.1689 hello-world session negotiation.
    reply.extend_from_slice(&[1, 1, 1]);
    reply.extend_from_slice(&0x71bd632fu32.wrapping_neg().to_le_bytes());
    let fold = loop {
        let value = rand::random::<u32>();
        if base_key.wrapping_add(value) != 0 { break value; }
    };
    reply.extend_from_slice(&fold.to_le_bytes());
    reply.extend_from_slice(&0x17db36e3u32.wrapping_neg().to_le_bytes());
    let encrypted_reply = runsub_encrypt(&reply, base_key);
    write_plain(&mut stream, HANDSHAKE, &encrypted_reply).map_err(|e| phase_err("hello", e))?;
    let mut key = base_key.wrapping_add(fold);

    let auth = read_frame(&mut stream, true, Some(key)).map_err(|e| phase_err("auth", e))?;
    if auth.kind != AUTH || auth.sequence != sequence || auth.data.is_empty() || auth.data.len() > 4096 {
        write_frame(&mut stream, QUIT, &6u16.to_le_bytes(), key)?;
        return Err(invalid("auth: invalid native BYOND authentication packet"));
    }
    let parsed_auth = match crate::byond_auth::parse_auth_packet(&auth.data, "") {
        Ok(parsed) => parsed,
        Err(_) if address.is_loopback() => {
            // Preserve local test fixtures that send placeholder loopback bytes
            // as anonymous Guests without claiming a named identity.
            crate::byond_auth::ParsedAuth::anonymous_guest()
        }
        Err(_) => {
            write_frame(&mut stream, QUIT, &6u16.to_le_bytes(), key)?;
            return Err(invalid("auth: invalid native BYOND authentication packet"));
        }
    };
    let mut expected = next_sequence(sequence);
    let Some(NativeAdmission { guest, hub_verified, guard_approved, hub_info }) = begin_native_entry(&mut stream, conn, &events, &parsed_auth, version, &mut key, &mut expected, &resources, caps, &initial_package, None)
        .map_err(|e| if e.to_string().starts_with("cert_reply:") { e } else { phase_err("admission", e) })? else {
        return Ok(());
    };
    let link_only = if let Some(auth) = crate::auth::get().filter(|_| !parsed_auth.is_guest) {
        !auth.native_world_access(&parsed_auth.ckey).map_err(|_| invalid("account storage unavailable"))?
    } else { false };
    // Complete BYOND web one-click verification immediately once Hub verification or
    // CIDR guard approval succeeds so browser polling succeeds without waiting for
    // DreamSeeker's resource transfer, while still retaining the fallback-code
    // message to display in-world after READY.
    let auto_verify_enabled =
        crate::settings::env_var("DMRUN_AUTH_AUTO_VERIFY").ok().as_deref() == Some("1");
    let early_auto_verify_attempted = !link_only && (hub_verified || guard_approved) && auto_verify_enabled;
    let early_auto_verify_msg = if early_auto_verify_attempted {
        crate::auth::get().and_then(|a| a.byond_web_complete_native_with_guard(&parsed_auth, hub_verified, guard_approved, address))
    } else {
        None
    };
    let Some(requested_slots) = wait_for_ready(&mut stream, key, &mut expected, &resources)? else {
        return Ok(());
    };
    if crate::settings::env_var_os("DMRUN_NATIVE_RESOURCE_STATS").is_some() {
        eprintln!("[native-cache] announced={} requested={requested_slots} ready=1", resources.len());
    }
    send_ready_state(&mut stream, key, tick_ms, layout).map_err(|e| phase_err("world_entry", e))?;
    let initial_view=initial_view.read().unwrap().clone();
    write_frame(&mut stream, 62, &initial_view, key).map_err(|e| phase_err("world_entry", e))?;
    let world_name = WORLD_NAME.read().unwrap_or_else(|e| e.into_inner()).clone();
    send_world_entry(&mut stream, key, &world_name, &skin).map_err(|e| phase_err("world_entry", e))?;
    if native_ui_stats() {
        use sha2::{Digest, Sha256};
        eprintln!("[native-ui] skin bytes={} sha256={:x} custom={} map={}",
            skin.definition.len(), Sha256::digest(&skin.definition), skin.custom, skin.map_control.as_deref().unwrap_or(""));
    }
    eprintln!("[byond] native map: static DMI equipment layers, turf grids and movables");

    let (out_tx, out_rx) = crate::net::NativeSender::socket_channel(Arc::new(stream.try_clone()?));
    let catalog = Arc::new(std::sync::Mutex::new(browser_resource::Catalog::new(resources.len())));
    let reader_catalog = catalog.clone();
    let mut browser_resources = browser_resource::Session::new(catalog.clone(), resources.clone());
    let reply_tx = out_tx.clone();
    let lists = Arc::new(Mutex::new(ListOffers::default()));
    let reader_lists = lists.clone();
    let uploads = Arc::new(Mutex::new(NativeUploads::default()));
    let reader_uploads = uploads.clone();
    let reader_rsc_root = rsc_root.clone();
    let mut out = WsOut::with_native_catalog(out_tx, catalog);
    if let Some(info) = hub_info {
        out.set_byond_hub_info(info);
    }
    stream.set_read_timeout(None)?;
    stream.set_write_timeout(Some(POST_READY_WRITE_TIMEOUT))?;
    let mut disconnect_reader = io::BufReader::with_capacity(INBOUND_READ_BUF_CAPACITY, stream.try_clone()?);
    let input_events = events.clone();
    let input_socket = stream.try_clone()?;
    if link_only {
        let message = "A web account owns this game name. To link your own account, enter its .byondlink code here, then reconnect.";
        let _ = out.send(serde_json::json!({"t":"msg","text":message}).to_string());
        drop(out);
    } else {
        if let Some(message) = early_auto_verify_msg.or_else(|| {
            (!early_auto_verify_attempted && auto_verify_enabled)
                .then(|| crate::auth::get().and_then(|a| a.byond_web_complete_native_with_guard(&parsed_auth, hub_verified, guard_approved, address)))
                .flatten()
        }) {
            let _ = out.send(serde_json::json!({"t":"msg","text":message}).to_string());
        }
        events.send(NetEvent::NativeReady { guest, out }).map_err(|_| invalid("VM event channel closed"))?;
    }
    thread::spawn(move || {
        loop {
            match read_frame(&mut disconnect_reader, true, Some(key)) {
                Ok(packet) if packet.kind == QUIT => break,
                Ok(packet) if link_only && !link_only_allows(packet.kind) => continue,
                Ok(packet) if packet.kind == 11 => {
                    // Appearance bindings were already sent with the VM view.
                    if reply_tx.send(crate::net::WsPayload::Native(24, Vec::new())).is_err() { break; }
                }
                Ok(packet) if packet.kind == 25 && packet.data.is_empty() => {
                    if !skin.custom {
                        let layout = b"mainwindow.mainvsplit\0left=mapwindow;right=rpane\0";
                        if reply_tx.send(crate::net::WsPayload::Native(crate::byond_ui::WINSET, layout.to_vec())).is_err() { break; }
                    }
                    if reply_tx.send(crate::net::WsPayload::Native(24, Vec::new())).is_err() { break; }
                    if reply_tx.send(crate::net::WsPayload::BrowserResource(browser_resource::Event::InterfaceReady)).is_err() { break; }
                }
                Ok(packet) if matches!(packet.kind, 60 | 159) => {
                    let event = match packet.kind {
                        60 if packet.data.len() <= 65_535 * 4 => browser_resource::Event::Request(packet.data),
                        159 if packet.data.len() == 13 => browser_resource::Event::Ack(packet.data),
                        _ => break,
                    };
                    if reply_tx.send(crate::net::WsPayload::BrowserResource(event)).is_err() { break; }
                }
                Ok(packet) if packet.kind == crate::byond_ui::RESOURCE_UPLOAD => {
                    let packet_index = packet.data.get(8..12)
                        .map(|b| u32::from_le_bytes(b.try_into().unwrap()));
                    if packet_index == Some(0) {
                        let action = reader_uploads.lock().unwrap().handle_offer(&packet.data);
                        match action {
                            UploadOfferAction::AllowCheck { seq, filename, file_len } => {
                                let cb_uploads = reader_uploads.clone();
                                let cb_tx = reply_tx.clone();
                                let on_decision = Box::new(move |allowed: bool| {
                                    if let Some(payload) = cb_uploads.lock().unwrap().apply_allow_decision(seq, allowed) {
                                        let _ = cb_tx.send(payload);
                                    }
                                });
                                if input_events.send(NetEvent::CheckNativeUpload { conn, filename, file_len, on_decision }).is_err() {
                                    break;
                                }
                            }
                            UploadOfferAction::Deny { hash, slot } => {
                                if reply_tx.send(crate::net::WsPayload::NativeBatch(upload_deny_frames(hash, slot))).is_err() {
                                    break;
                                }
                            }
                            UploadOfferAction::Ignore => {}
                        }
                    } else {
                        let action = reader_uploads.lock().unwrap().handle_chunk(&packet.data);
                        match action {
                            UploadChunkAction::RequestNext { hash, slot, next_packet } => {
                                let (kind, body) = upload_ack_frame(hash, slot, next_packet);
                                if reply_tx.send(crate::net::WsPayload::Native(kind, body)).is_err() {
                                    break;
                                }
                            }
                            UploadChunkAction::Complete { hash, resource_kind, filename, bytes } => {
                                // Hold the catalog lock while enqueuing type-14 + type-41 so
                                // slot numbering stays strictly ordered with DreamSeeker's table.
                                let publish_result = {
                                    let mut cat = reader_catalog.lock().unwrap();
                                    match cat.publish_uploaded(hash, resource_kind, filename.clone(), bytes.clone()) {
                                        Ok((resource_id, mut frames)) => {
                                            frames.push((
                                                crate::byond_ui::RESOURCE_UPLOAD_ID,
                                                resource_id.to_le_bytes().to_vec(),
                                            ));
                                            reader_uploads.lock().unwrap().store_completed(resource_id, filename, bytes);
                                            reply_tx.send(crate::net::WsPayload::NativeBatch(frames)).is_ok()
                                        }
                                        Err(_) => {
                                            reply_tx.send(crate::net::WsPayload::NativeBatch(upload_deny_frames(hash, u32::MAX))).is_ok()
                                        }
                                    }
                                };
                                if !publish_result {
                                    break;
                                }
                            }
                            UploadChunkAction::Deny { hash, slot } => {
                                if reply_tx.send(crate::net::WsPayload::NativeBatch(upload_deny_frames(hash, slot))).is_err() {
                                    break;
                                }
                            }
                            UploadChunkAction::Ignore => {}
                        }
                    }
                }
                Ok(packet) if packet.kind == 129 => {
                    let text = topic_input(&packet.data).to_string();
                    if input_events.send(NetEvent::Input { conn, text }).is_err() { break; }
                }
                Ok(packet) => {
                    if let Some(reply) = reader_lists.lock().unwrap().handle(packet.kind, &packet.data) {
                        match reply {
                            crate::net::WsPayload::Native(..) | crate::net::WsPayload::NativeShared(..) | crate::net::WsPayload::NativeBatch(..) | crate::net::WsPayload::BrowserResource(..) => if reply_tx.send(reply).is_err() { break; },
                            crate::net::WsPayload::Json(text) => if input_events.send(NetEvent::Input { conn, text }).is_err() { break; },
                            crate::net::WsPayload::Ss14BrowseResource { .. }
                            | crate::net::WsPayload::SharedJson(_)
                            | crate::net::WsPayload::Ss14View(_) => {}
                        }
                        continue;
                    }
                    if let Some(mut msg) = client_input(packet.kind, &packet.data) {
                        if msg["t"] == "prompt_reply" {
                            reader_uploads.lock().unwrap().resolve_prompt_reply(&reader_rsc_root, &mut msg);
                        }
                        if msg["t"] == "command" {
                            if let Some(message) = crate::auth::get().and_then(|a| a.native_command_with_guard(
                                msg["text"].as_str()?, &parsed_auth, hub_verified, guard_approved, address)) {
                                let reply = serde_json::json!({"t":"msg","text":message});
                                if reply_tx.send(crate::net::WsPayload::Json(reply.to_string())).is_err() { break; }
                                continue;
                            }
                        }
                        if !link_only && input_events.send(NetEvent::Input { conn, text: msg.to_string() }).is_err() { break; }
                    } else if unread_click(packet.kind, &packet.data) {
                        if click_stats() {
                            eprintln!("[native-click] UNREAD {}", packet.data.iter().take(600).map(|b| format!("{b:02x}")).collect::<String>());
                        }
                    } else if let Some((kind, body)) = unanswered(packet.kind) {
                        if reply_tx.send(crate::net::WsPayload::Native(kind, body)).is_err() { break; }
                    }
                }
                Err(_) => break,
            }
        }
        let _ = input_events.send(NetEvent::Disconnect { conn });
        let _ = input_socket.shutdown(Shutdown::Both);
    });
    let result = run_outbound_loop(
        &mut stream,
        key,
        &lists,
        Some(&uploads),
        &mut browser_resources,
        || out_rx.recv().ok().map(crate::net::NativeQueueItem::into_parts),
        || out_rx.try_recv().ok().map(crate::net::NativeQueueItem::into_parts),
    );
    // The cloned reader owns the disconnect event. Wake it even when a
    // write fails or times out while the peer still holds its end open.
    let _ = stream.shutdown(Shutdown::Both);
    result
}

pub fn spawn(bind: std::net::SocketAddr, events: Sender<NetEvent>, next_conn: Arc<AtomicU64>, initial_view: Arc<std::sync::RwLock<Arc<Vec<u8>>>>, resources: Arc<Resources>, skin_source: Option<String>, world_hub: String, allow_topic: bool, tick_ms: u32, layout: MapLayout, caps: ClientCapabilities, initial_package: String, rsc_root: PathBuf) -> anyhow::Result<()> {
    let skin = Arc::new(EntrySkin::new(skin_source, world_hub)?);
    let initial_package: Arc<str> = initial_package.into();
    let rsc_root = Arc::new(rsc_root);
    let port = listener::GamePort::open(bind)?;
    thread::spawn(move || {
        port.serve(&events, |stream| {
            let Some(handshake) = crate::net::admission::handshake() else { return };
            let conn = next_conn.fetch_add(1, Ordering::Relaxed);
            let events = events.clone();
            let resources = resources.clone();
            let initial_view = initial_view.clone();
            let skin = skin.clone();
            let initial_package = initial_package.clone();
            let rsc_root = rsc_root.clone();
            let _ = thread::Builder::new()
                .name("dmrun-byond-session".into())
                .spawn(move || {
                    if let Err(e) = native_session(stream, handshake, conn, events, initial_view, resources, skin, allow_topic, tick_ms, layout, caps, initial_package, rsc_root) {
                        eprintln!("[byond] native session ended: {e}");
                    }
                });
        });
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn dreamseeker_516_viewport_replies_reach_dm() {
        use crate::byond_ui::{decode_reply, encode_display, WINGET, WINSET};
        use crate::interp::Vm;
        use crate::net::{Login, WsPayload};
        use crate::value::Value;

        let root = tempfile::tempdir().unwrap();
        let room = root.path().join("viewport.dme");
        std::fs::write(&room, r#"
/client/proc/fit_probe()
    var/list/sizes = params2list(winget(src, "mainwindow.split;mapwindow", "size"))
    winset(src, "mainwindow.split", "splitter=74.744")
    var/list/map_size = splittext(winget(src, "mapwindow", "size"), "x")
    return "[sizes["mainwindow.split.size"]]|[sizes["mapwindow.size"]]|[map_size[1]]|[map_size[2]]"
"#).unwrap();
        let (ctx, tree, _) = crate::load(&room, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let (tx, rx) = channel();
        let client = vm.connect(&Login {
            key: "Viewport".into(), locale: "en".into(), address: "127.0.0.1".into(),
            token: String::new(), cid: String::new(), view_delta: false,
        }, WsOut::from_native_channel(tx));
        vm.prompt_seq = 77;
        let pending_frames = || {
            rx.try_iter().filter_map(|payload| {
                let WsPayload::Json(text) = payload else { return None };
                let msg = serde_json::from_str(&text).unwrap();
                encode_display(&msg).filter(|(kind, _)| matches!(*kind, WINSET | WINGET))
            }).collect::<Vec<_>>()
        };
        let result = std::rc::Rc::new(std::cell::RefCell::new(None));
        let task_result = result.clone();
        assert!(vm.run_task(move |vm| {
            *task_result.borrow_mut() = Some(vm.call_proc(Value::Ref(client), "fit_probe", vec![], Value::Null)?);
            Ok(Value::Null)
        }).is_none());
        assert_eq!(pending_frames(), [
            (WINGET, b"mainwindow.split;mapwindow\0size\0\x4e\0\0\0".to_vec()),
        ]);

        // Decrypted bodies captured from DreamSeeker 516.1689 using SPLURT's skin.
        let reply = decode_reply(WINGET, b"mainwindow.split.size=1172x739;mapwindow.size=873x739\0\x4e\0\0\0").unwrap();
        vm.handle_input(client, &reply.to_string());
        vm.prompt_seq = 83;
        for _ in 0..2 { vm.tick(); }
        assert_eq!(pending_frames(), [
            (WINSET, b"mainwindow.split\0splitter=74.744\0".to_vec()),
            (WINGET, b"mapwindow\0size\0\x54\0\0\0".to_vec()),
        ]);
        let reply = decode_reply(WINGET, b"873x739\0\x54\0\0\0").unwrap();
        vm.handle_input(client, &reply.to_string());
        for _ in 0..2 { vm.tick(); }
        let result = result.borrow();
        assert_eq!(&*vm.flat(result.as_ref().unwrap()), "1172x739|873x739|873|739");
    }

    #[test]
    fn framed_writes_survive_short_writes_and_interrupts() {
        struct ShortWriter { bytes: Vec<u8>, interrupted: bool }
        impl Write for ShortWriter {
            fn write(&mut self, data: &[u8]) -> io::Result<usize> {
                if !self.interrupted {
                    self.interrupted = true;
                    return Err(io::ErrorKind::Interrupted.into());
                }
                let count = data.len().min(3);
                self.bytes.extend_from_slice(&data[..count]);
                Ok(count)
            }
            fn flush(&mut self) -> io::Result<()> { Ok(()) }
        }
        for size in [0, 11, 65_534, 65_535] {
            let data = vec![19; size];
            let mut output = ShortWriter { bytes: Vec::new(), interrupted: false };
            write_frame(&mut output, 42, &data, 7).unwrap();
            let mut input = output.bytes.as_slice();
            let frame = read_frame(&mut input, false, Some(7)).unwrap();
            assert_eq!(frame.kind, 42);
            assert_eq!(frame.data, data);
            assert!(input.is_empty());
        }
    }

    #[test]
    fn login_denial_submits_the_fixture_message_and_quit_together() {
        #[derive(Default)]
        struct Output { writes: Vec<usize>, flushes: usize }
        impl Write for Output {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.writes.push(bytes.len());
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                self.flushes += 1;
                Ok(())
            }
        }
        let mut output = Output::default();
        write_login_denial(&mut output, "Account reference room is closed.", 42).unwrap();
        assert_eq!(output.writes, [63]);
        assert_eq!(output.flushes, 1);
    }

    #[test]
    fn native_guest_admission_gates_resources_and_preserves_the_checked_identity() {
        use crate::interp::Vm;

        let root = tempfile::tempdir().unwrap();
        let room = root.path().join("gate.dme");
        std::fs::write(&room, r#"
var/checks = 0
var/check_key
var/check_address
var/check_cid
var/entered = 0
/world/IsBanned(key, address, computer_id, type)
    checks++
    check_key = key
    check_address = address
    check_cid = computer_id
    sleep(2)
    if(checks == 1)
        return list("reason" = "fixture", "desc" = "Account reference room is closed.")
    if(checks == 2)
        return list("reason" = "fixture")
    return null
/client/New()
    if(key == check_key && address == check_address && computer_id == check_cid && length(computer_id) && findtext(key, "Guest-") == 1)
        entered++
    return ..()
"#).unwrap();
        let (ctx, tree, _) = crate::load(&room, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let checks = vm.intern("checks");
        let entered = vm.intern("entered");

        // Exercise the normal entry boundary after transport negotiation. Only
        // the outgoing public settings/close frames are needed for this test.
        for conn in 1..=5 {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (mut socket, _) = listener.accept().unwrap();
            let (events, requests) = channel();
            let version = ByondVersion { major: 516, build: 1689 };
            let auth = crate::byond_auth::ParsedAuth::anonymous_guest();
            let worker = thread::spawn(move || {
                let mut seq = 1;
                let mut key = 42;
                begin_native_entry(&mut socket, conn, &events, &auth, version, &mut key, &mut seq, &Resources::default(), ClientCapabilities::default(), "", None)
            });
            let NetEvent::CheckNativeLogin { conn: requested, key: check_key, cid: check_cid, peer: ip, version, reply } =
                requests.recv_timeout(Duration::from_secs(2)).unwrap() else { panic!("expected admission request") };
            assert_eq!(requested, conn);
            vm.check_native_login(requested, check_key, check_cid, ip, version, reply);
            assert_eq!(vm.globals[&checks].as_num(), Some(conn as f32));
            assert!(vm.clients.is_empty());
            peer.set_nonblocking(true).unwrap();
            assert_eq!(peer.peek(&mut [0]).unwrap_err().kind(), io::ErrorKind::WouldBlock);
            peer.set_nonblocking(false).unwrap();
            if conn == 3 {
                // Leave while IsBanned is asleep. No reader for its eventual approval.
                peer.shutdown(Shutdown::Both).unwrap();
                assert!(worker.join().unwrap().is_err());
                for _ in 0..5 { vm.tick(); }
                assert!(vm.clients.is_empty());
                continue;
            }
            for _ in 0..5 { vm.tick(); }
            let guest = worker.join().unwrap().unwrap();
            assert!(vm.clients.is_empty());
            assert_eq!(vm.globals[&entered].as_num(), Some(0.0));
            if conn <= 2 {
                assert!(guest.is_none());
                let mut wire = Vec::new();
                peer.read_to_end(&mut wire).unwrap();
                let mut response = wire.as_slice();
                if conn == 1 {
                    assert_eq!(response.len(), 63);
                    assert_eq!(&response[..4], &[0, 182, 0, 52]);
                    let message = read_frame(&mut response, false, Some(42)).unwrap();
                    assert_eq!(message.data, b"Banned by host: Account reference room is closed.\n\0");
                }
                assert_eq!(response.len(), 7);
                assert_eq!(&response[..4], &[0, 0, 0, 3]);
                let quit = read_frame(&mut response, false, Some(42)).unwrap();
                assert_eq!(quit.data, [10, 0]);
                assert!(response.is_empty());
            } else {
                let first = read_frame(&mut peer, false, Some(42)).unwrap();
                assert_eq!(first.kind, T_CLIENT_SETTINGS);
                if conn == 4 {
                    // The resource phase ended without READY. Dropping the grant
                    // must leave no client and no reservation in the VM.
                    drop(guest.unwrap());
                    continue;
                }
                let (out, _rx) = channel();
                let (admitted, _, _) = guest.unwrap().guest.enter(&mut vm, WsOut::from_native_channel(out)).unwrap();
                assert_eq!(admitted, conn);
                assert_eq!(vm.globals[&entered].as_num(), Some(1.0));
                assert_eq!(vm.globals[&checks].as_num(), Some(5.0));
            }
        }
    }

    #[test]
    fn client_new_sees_its_own_hello_version_across_pending_admissions() {
        use crate::byond_client::Handshake;
        use crate::interp::Vm;
        use crate::net::Login;
        use crate::value::Value;

        let root = tempfile::tempdir().unwrap();
        let room = root.path().join("version.dme");
        std::fs::write(&room, r#"
/world/IsBanned()
    sleep(1)
    return null
/client
    var/version_in_new
    New()
        version_in_new = "[byond_version].[byond_build]"
        return ..()
"#).unwrap();
        let (ctx, tree, _) = crate::load(&room, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        // Use the client-side hello encoder. Its minor (276) and sequence
        // deliberately differ from the advertised build.
        let mut pending = Vec::new();
        for (i, (major, build, len, expected)) in [
            (516, 1684, 22, "516.1684"),
            (516, 1689, 22, "516.1689"),
            (515, 1647, 22, "515.1647"),
            (516, 1684, 14, "516.0"),
        ].into_iter().enumerate() {
            let mut hello = Handshake::stock(0, 123);
            hello.version = major;
            hello.build = build;
            let mut data = hello.encode();
            data.truncate(len);
            let version = hello_version(&Frame { sequence: 0, kind: HANDSHAKE, data }).unwrap();
            let conn = i as u64 + 1;
            let (reply, decision) = channel();
            vm.check_native_login(conn, String::new(), String::new(), std::net::Ipv4Addr::LOCALHOST.into(), version, reply);
            pending.push((conn, decision, expected));
        }
        assert!(vm.clients.is_empty());
        for _ in 0..3 { vm.tick(); }
        let mut clients = Vec::new();
        for (conn, decision, expected) in pending.into_iter().rev() {
            let (guest, _) = decision.try_recv().unwrap().unwrap();
            let (out, _rx) = channel();
            let (admitted, client, _) = guest.enter(&mut vm, WsOut::from_native_channel(out)).unwrap();
            assert_eq!(admitted, conn);
            clients.push((client, expected.to_owned()));
        }

        let (out, _rx) = channel();
        let browser = Login {
            key: "Browser".into(), locale: "en".into(), token: String::new(), cid: String::new(),
            address: "127.0.0.1".into(), view_delta: false,
        };
        clients.push((vm.connect(&browser, WsOut::from_channel(out)),
            format!("{}.{}", dm::builtins::DM_VERSION, dm::builtins::DM_BUILD)));
        for (client, expected) in clients {
            let seen = vm.get_var(&Value::Ref(client), "version_in_new").unwrap();
            assert_eq!(vm.flat(&seen).as_ref(), expected);
        }
    }

    #[test]
    fn client_settings_follow_the_sight_origin_in_all_four_perspectives() {
        // DD 516.1688 changed only byte 15, bit 3 for perspectives 1 and 3.
        let body = client_settings(23, 0, ClientCapabilities::default(), "");
        assert_eq!(body[8..12], 23u32.to_le_bytes());
        assert_eq!(body[15], 0);
        let mut eye = body.clone();
        eye[15] |= 8;
        assert_eq!(client_settings(23, 1, ClientCapabilities::default(), ""), eye);
        assert_eq!(client_settings(23, 2, ClientCapabilities::default(), ""), body);
        assert_eq!(client_settings(23, 3, ClientCapabilities::default(), ""), eye);
    }

    #[test]
    fn client_settings_match_dreamdaemon_516_1689_for_each_defined_hook() {
        let none = ClientCapabilities::default();
        let click = ClientCapabilities { click: true, ..none };
        let dbl_click = ClientCapabilities { dbl_click: true, ..none };
        let buttons = ClientCapabilities { mouse_up: true, mouse_down: true, mouse_drop: true, mouse_drag: true, ..none };
        let all = ClientCapabilities {
            click: true, dbl_click: true, command: true, mouse_over: true, mouse_move: true, mouse_wheel: true, ..buttons
        };
        let hex = |s: &str| -> Vec<u8> {
            (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
        };
        let tail = "0402ea01000000436f6d6d616e647300ff9e06000004020000";
        for (perspective, caps, head) in [
            (0, none, "00000101000100000100000000210000"),
            (0, ClientCapabilities { click: true, dbl_click: true, ..none }, "0101010100010000010000000c210000"),
            (0, ClientCapabilities { mouse_up: true, mouse_down: true, ..click }, "01000101000100000100000004216000"),
            (0, dbl_click, "00010101000100000100000008210000"),
            (0, ClientCapabilities { hide_popup_menus: true, ..none }, "00000101000100000100000000210010"),
            (0, ClientCapabilities { command: true, ..none }, "00000101000100000100000000610000"),
            (0, ClientCapabilities { click: true, dbl_click: true, ..buttons }, "0101010100010000010000000c21e001"),
            (0, ClientCapabilities { click: true, ..buttons }, "0100010100010000010000000421e001"),
            (0, ClientCapabilities { click: true, dbl_click: true, command: true, ..buttons }, "0101010100010000010000000c61e001"),
            (0, ClientCapabilities { mouse_over: true, ..none }, "00000101000100000100000000210002"),
            (0, ClientCapabilities { mouse_over: true, mouse_move: true, ..none }, "0000010100010000010000000021008201000000"),
            (0, ClientCapabilities { mouse_wheel: true, ..none }, "0000010100010000010000000021008002000000"),
            (0, all, "0101010100010000010000000c61e08303000000"),
            (0, ClientCapabilities { resources: ResourceLoading::OnDemand, ..none }, "00000101000101000100000000290000"),
            (0, ClientCapabilities { resources: ResourceLoading::PreloadAll, ..none }, "00000101000100010100000000310000"),
            (1, all, "0101010100010000010000000c61e08b03000000"),
        ] {
            assert_eq!(client_settings(1, perspective, caps, ""), hex(&format!("{head}{tail}")), "{caps:?}");
        }
    }

    #[test]
    fn list_selection_requires_the_offered_choice_and_matching_confirmation() {
        use crate::net::WsPayload;
        let mut lists = ListOffers::default();
        lists.0.insert(7, (vec!["One".into(), "Two".into()], None));
        let Some(WsPayload::Native(63, body)) = lists.handle(100, b"\0\x07\0\0\0\0\0") else { panic!() };
        assert_eq!(body, b"\x02\0One\0Two\0");
        let refused = |lists: &mut ListOffers, kind, data: &[u8]| {
            let Some(WsPayload::Native(kind, body)) = lists.handle(kind, data) else { panic!() };
            assert_eq!(Some((kind, body)), unanswered(if kind == LIST_NAMES { 100 } else { 99 }));
        };
        refused(&mut lists, 99, b"No \0\x07\0\0\0\0\0\0\0");
        refused(&mut lists, 99, b"\0\x07\0\0\0\0\0\0\0");
        refused(&mut lists, 99, b"One \0\x08\0\0\0\0\0\0\0");
        refused(&mut lists, 99, b"One");
        refused(&mut lists, 100, b"\0\x08\0\0\0\0\0\0\0");
        refused(&mut lists, 100, b"");
        let Some(WsPayload::Native(63, body)) = lists.handle(100, b"t\0\x07\0\0\0\0\0\0\0") else { panic!() };
        assert_eq!(body, b"\x01\0Two\0");
        let Some(WsPayload::Native(57, _)) = lists.handle(99, b"one\0\x07\0\0\0\0\0\0\0") else { panic!() };
        assert!(lists.handle(98, b"\0\x06\x02\0\0\0\x07\0\0\0").is_none());
        let Some(WsPayload::Native(57, body)) = lists.handle(99, b"Two \0\x07\0\0\0\0\0") else { panic!() };
        assert_eq!(body, b"\x06\x02\0\0\0\x07\0\0\0");
        assert!(lists.handle(98, b"\0\x06\x01\0\0\0\x07\0\0\0").is_none());
        let Some(WsPayload::Json(reply)) = lists.handle(98, b"\0\x06\x02\0\0\0\x07\0\0\0") else { panic!() };
        assert_eq!(serde_json::from_str::<serde_json::Value>(&reply).unwrap()["value"], "Two");
        assert!(lists.0.is_empty());

        // Non-CANCELLED [0, 0, ...] packet 98 must not delete a pending offer; exact CANCELLED does.
        lists.0.insert(9, (vec!["Alpha".into()], None));
        assert!(lists.handle(98, b"\0\0\x01\x02\x03\x04\x09\0\0\0").is_none());
        assert!(lists.0.contains_key(&9), "non-CANCELLED packet 98 must leave offer intact");
        assert!(lists.handle(98, b"\0\0\xff\xff\0\0\x09\0\0\0").is_none());
        assert!(!lists.0.contains_key(&9), "exact CANCELLED packet 98 must clear offer");

        // Oversized question strings (> MAX_QUESTION_TEXT) are refused in both ListOffers and argument_question.
        lists.0.insert(10, (vec!["Alpha".into()], None));
        let mut oversized = vec![b'a'; MAX_QUESTION_TEXT + 1];
        oversized.push(0);
        oversized.extend_from_slice(&10u32.to_le_bytes());
        oversized.extend_from_slice(&[0; 4]);
        refused(&mut lists, 99, &oversized);
        refused(&mut lists, 100, &oversized);
        let mut oversized_q45 = 0x123u32.to_le_bytes().to_vec();
        oversized_q45.extend(std::iter::repeat_n(b'a', MAX_QUESTION_TEXT + 1));
        oversized_q45.push(0);
        assert!(argument_question(45, &oversized_q45).is_none());
        assert!(argument_question(124, &oversized_q45).is_none());

        // Packet 100 caps count cleanly at u16::MAX without silent header truncation.
        let many: Vec<String> = (0..(usize::from(u16::MAX) + 10)).map(|_| "a".to_owned()).collect();
        lists.0.insert(11, (many, None));
        let Some(WsPayload::Native(63, body)) = lists.handle(100, b"\0\x0b\0\0\0\0\0") else { panic!() };
        let parsed = crate::byond_ui::list_choices(&body).expect("capped list_choices must stay well-formed");
        assert_eq!(parsed.len(), usize::from(u16::MAX));
    }


    #[test]
    fn native_frame_rejects_short_and_oversized_bodies() {
        let mut valid = 7u16.to_be_bytes().to_vec();
        write_frame(&mut valid, HANDSHAKE, b"body", 1).unwrap();
        for end in 0..valid.len() {
            assert!(read_frame(&mut &valid[..end], true, Some(1)).is_err());
        }
        assert!(read_frame(&mut b"\0\xa0\0\x05".as_slice(), false, None).is_err());
        assert!(read_frame(&mut b"\0\xa0\0\x06\0\x01\xff\xff\xff\xff".as_slice(), false, None).is_err());
        let last = valid.len() - 1;
        valid[last] ^= 1;
        assert!(read_frame(&mut valid.as_slice(), true, Some(1)).is_err());
    }

    #[test]
    fn native_frames_cover_sequences_extensions_and_high_bit_keys() {
        let key = 0x92345678;
        for data in [b"".as_slice(), b"hello\0world", &vec![0x5a; 70000]] {
            let mut bytes = Vec::new();
            write_frame(&mut bytes, 39, data, key).unwrap();
            let frame = read_frame(&mut bytes.as_slice(), false, Some(key)).unwrap();
            assert_eq!(frame.kind, 39);
            assert_eq!(frame.data, data);
        }
        assert_eq!(next_sequence(0xbc7c), 0x77ed);
    }

    #[test]
    fn stock_map_clicks_resolve_movable_ids_and_turf_coordinates() {
        let mut frame = vec![3, 0, 255, 255, 1, 170, 0, 0, 0, 3, 0, 3, 2, 0, 7, 0, 2];
        frame.extend(b"mapwindow.map\0\x02icon-x=15;icon-y=11;left=1;button=left;screen-loc=6:15,8:11\0");
        let msg = map_mouse_event(&frame).unwrap();
        assert_eq!(msg["t"], "native_click");
        assert_eq!(msg["target"]["id"], 170);
        assert_eq!(msg["ix"], 15);
        assert_eq!(msg["sl"], "6:15,8:11");
        assert_eq!(msg["control"], "mapwindow.map");
        frame[4..9].copy_from_slice(&[3, 2, 0, 7, 0]);
        let msg = map_mouse_event(&frame).unwrap();
        assert_eq!((msg["target"]["x"].as_i64(), msg["target"]["y"].as_i64()), (Some(3), Some(8)));
        frame.pop();
        assert!(map_mouse_event(&frame).is_none());
    }

    #[test]
    fn custom_skin_keeps_macros_and_targets_the_game_map() {
        let source = "macro \"keys\"\nwindow \"screen\"\n\telem \"view\"\n\t\ttype = MAP\n\t\tis-default = true\n";
        let skin = EntrySkin::new(Some(source.to_string()), "Example.Game".into()).unwrap();
        assert_eq!(skin.definition, [source.as_bytes(), b"\0Example.Game\0\x01\0"].concat());
        assert_eq!(skin.map_control.as_deref(), Some("screen.view"));
        assert!(skin.custom);
    }

    // DreamDaemon 516.1689.
    #[test]
    fn the_map_format_follows_the_icon_size() {
        for (icon_size, format, stock) in [
            ((32, 32), 0, [0x20, 0, 0x20, 0, 0, 0]),
            ((32, 32), 1, [0x20, 0, 0x20, 0, 1, 0]),
            ((32, 32), 2, [0x20, 0, 0x20, 0, 2, 0]),
            ((48, 32), 0x8000, [0x30, 0, 0x20, 0, 0, 0x80]),
        ] {
            assert_eq!(MapLayout { icon_size, format }.body(), stock);
        }
    }

    #[test]
    fn world_entry_creates_skin_and_world_information() {
        let key = 0x12345678;
        let mut bytes = Vec::new();
        let skin = EntrySkin::new(None, String::new()).unwrap();
        assert_eq!(skin.definition, [0; 4]);
        send_world_entry(&mut bytes, key, "Hello Station", &skin).unwrap();
        let mut input = bytes.as_slice();
        let mut kinds = Vec::new();
        while !input.is_empty() {
            kinds.push(read_frame(&mut input, false, Some(key)).unwrap().kind);
        }
        assert_eq!(kinds, [141, 175, 114]);
    }

    #[test]
    fn stock_capture_b_verbs_commands_and_mouse_events() {
        let hex = |s: &str| -> Vec<u8> {
            (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
        };
        // B[70]: 0-arg client verb ignores uninitialized src_ref.
        let v0 = verb_invocation(&hex("0200100008088a4d0700")).unwrap();
        assert_eq!((v0["id"].as_u64(), v0["src_kind"].as_u64()), (Some(16), Some(8)));
        assert_eq!(v0["args"].as_array().unwrap().len(), 0);

        // B[61]: 5-arg keyDown client verb.
        let v5 = verb_invocation(&hex("02000c0008000000000502570001000030430100003043010000b043010000b043")).unwrap();
        assert_eq!(v5["args"].as_array().unwrap().len(), 5);
        assert_eq!(v5["args"][0]["v"], "W");
        assert_eq!(v5["args"][1]["v"].as_f64(), Some(176.0));
        assert_eq!(v5["args"][3]["v"].as_f64(), Some(352.0));

        // B[71]: 2-arg mob verb.
        let vm = verb_invocation(&hex("02001a000200000000020268656c6c6f20776f726c64000100002842")).unwrap();
        assert_eq!(vm["src_kind"], 2);
        assert_eq!(vm["args"][0]["v"], "hello world");
        assert_eq!(vm["args"][1]["v"].as_f64(), Some(42.0));

        // B[69]: type 58 command line.
        let cmd = command_line(b"unknowncmd foo \"bar baz\"\r\n").unwrap();
        assert_eq!(cmd["text"], "unknowncmd foo \"bar baz\"");

        // B[88], B[89]: secmap hover and mouseup with null target.
        let sec_hover = map_mouse_event(&hex("0800ffff00ffff000003027365636d6170000273637265656e2e7365636d6170000273637265656e2d6c6f633d7365636d61703a313a392c313a3800")).unwrap();
        assert_eq!((sec_hover["t"].as_str(), sec_hover["target"]["kind"].as_str(), sec_hover["control"].as_str()), (Some("native_mouse_hover"), Some("null"), Some("screen.secmap")));
        let sec_up = map_mouse_event(&hex("0500ffff00ffff000003027365636d6170000273637265656e2e7365636d617000026c6566743d313b627574746f6e3d6c6566743b73637265656e2d6c6f633d7365636d61703a313a392c313a3800")).unwrap();
        assert_eq!(sec_up["t"], "native_mouse_up");

        // B[68]: MouseWheel on null control / background.
        let bg_wheel = map_mouse_event(&hex("07000a0100ffff0000060000ffff00000100000000010000f0420000ffff00000000ffff00000200")).unwrap();
        assert_eq!((bg_wheel["t"].as_str(), bg_wheel["dy"].as_f64(), bg_wheel["control"].is_null()), (Some("native_mouse_wheel"), Some(120.0), true));

        // DblClick (sub=4), MouseDown (sub=6), MouseDrag (0x0093), MouseDrop (0x0092).
        let dbl = map_mouse_event(&hex("0400ffff0308000700030003080007000273637265656e2e6d6170000269636f6e2d783d31373b69636f6e2d793d31363b6c6566743d313b627574746f6e3d6c6566743b73637265656e2d6c6f633d373a31372c363a313600")).unwrap();
        assert_eq!(dbl["t"], "native_dblclick");
        let md = map_mouse_event(&hex("0600ffff0308000700030003080007000273637265656e2e6d6170000269636f6e2d783d31373b69636f6e2d793d31363b6c6566743d313b627574746f6e3d6c6566743b73637265656e2d6c6f633d373a31372c363a313600")).unwrap();
        assert_eq!(md["t"], "native_mouse_down");
        let drag = map_mouse_event(&hex("0700930000ffff0000070003080007000001000000000003080007000003050007000273637265656e2e6d6170000273637265656e2e6d6170000269636f6e2d783d31373b69636f6e2d793d31363b6c6566743d313b627574746f6e3d6c6566743b73637265656e2d6c6f633d343a31372c363a313600")).unwrap();
        assert_eq!((drag["t"].as_str(), drag["over"]["kind"].as_str(), drag["over"]["id"].as_u64()), (Some("native_mouse_drag"), Some("ref"), Some(0)));
        let drop = map_mouse_event(&hex("0700920000ffff0000070003080007000001000000000003080007000003050007000273637265656e2e6d6170000273637265656e2e6d6170000269636f6e2d783d31373b69636f6e2d793d31363b6c6566743d313b627574746f6e3d6c6566743b73637265656e2d6c6f633d343a31372c363a313600")).unwrap();
        assert_eq!(drop["t"], "native_mouse_drop");
    }

    #[test]
    fn named_native_login_respects_client_authenticate_and_hub_outcomes() {
        use crate::interp::Vm;
        use crate::value::Value;

        let hwid = [0x12u8; 16];
        let auth_bytes = crate::byond_auth::encode_named_auth("AliceTest", 77, hwid, "").unwrap();
        let parsed = crate::byond_auth::parse_auth_packet(&auth_bytes, "").unwrap();

        // Case 1: /client/authenticate = 0 admits named key directly.
        {
            let root = tempfile::tempdir().unwrap();
            let room = root.path().join("noauth.dme");
            std::fs::write(&room, r#"
/client
    authenticate = 0
"#).unwrap();
            let (ctx, tree, _) = crate::load(&room, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
            vm.boot(&[]).unwrap();

            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (mut socket, _) = listener.accept().unwrap();
            let (events, requests) = channel();
            let version = ByondVersion { major: 516, build: 1689 };
            let auth_copy = parsed.clone();
            let worker = thread::spawn(move || {
                let mut seq = 10;
                let mut key = 99;
                let res = begin_native_entry(&mut socket, 1, &events, &auth_copy, version, &mut key, &mut seq, &Resources::default(), ClientCapabilities::default(), "", None);
                (res, seq)
            });
            let NetEvent::CheckNativeLogin { conn, key, cid, peer: ip, version, reply } = requests.recv_timeout(Duration::from_secs(2)).unwrap() else { panic!() };
            vm.check_native_login(conn, key, cid, ip, version, reply);
            vm.tick();
            let (guest, seq) = worker.join().unwrap();
            assert_eq!(seq, 10);
            let first = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(first.kind, T_CLIENT_SETTINGS);
            let (out, _rx) = channel();
            let NativeAdmission { guest, hub_verified, guard_approved, hub_info } = guest.unwrap().unwrap();
            assert!(!hub_verified);
            assert!(!guard_approved);
            assert!(hub_info.is_none());
            let (_, client, _) = guest.enter(&mut vm, WsOut::from_native_channel(out)).unwrap();
            let client_key = vm.get_var(&Value::Ref(client), "key").unwrap();
            let client_ckey = vm.get_var(&Value::Ref(client), "ckey").unwrap();
            let client_cid = vm.get_var(&Value::Ref(client), "computer_id").unwrap();
            assert_eq!(vm.flat(&client_key).as_ref(), "AliceTest");
            assert_eq!(vm.flat(&client_ckey).as_ref(), "alicetest");
            assert_eq!(vm.flat(&client_cid).as_ref(), parsed.computer_id);
        }

        // Case 2: /client/authenticate = 1 challenges with 0x001c -> 0x0036 and checks Hub.
        for outcome in [0u8, 1u8, 2u8] {
            let root = tempfile::tempdir().unwrap();
            let room = root.path().join("auth.dme");
            std::fs::write(&room, r#"
/client
    authenticate = 1
"#).unwrap();
            let (ctx, tree, _) = crate::load(&room, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
            vm.boot(&[]).unwrap();

            let hub_listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let hub_addr = hub_listener.local_addr().unwrap().to_string();
            let hub_server = thread::spawn(move || {
                let (mut sock, _) = hub_listener.accept().unwrap();
                let mut hdr = [0u8; 4];
                sock.read_exact(&mut hdr).unwrap();
                let len = u16::from_be_bytes([hdr[2], hdr[3]]) as usize;
                let mut body = vec![0u8; len];
                sock.read_exact(&mut body).unwrap();
                let hub_key = 0x5566_7788u32;
                let mut hello = [0u8; 20];
                hello[12..16].copy_from_slice(&hub_key.to_le_bytes());
                let mut f = vec![0x00, 0x42, 0x00, 20];
                f.extend_from_slice(&hello);
                sock.write_all(&f).unwrap();
                sock.read_exact(&mut hdr).unwrap();
                let ack_len = u16::from_be_bytes([hdr[2], hdr[3]]) as usize;
                let mut ack = vec![0u8; ack_len];
                sock.read_exact(&mut ack).unwrap();
                sock.read_exact(&mut hdr).unwrap();
                let vlen = u16::from_be_bytes([hdr[2], hdr[3]]) as usize;
                let mut vbody = vec![0u8; vlen];
                sock.read_exact(&mut vbody).unwrap();
                let _ = crate::byond::runsub_decrypt(&vbody, hub_key).unwrap();
                let resp = match outcome {
                    0 => b"\x010101234567;gender=neuter\0".to_vec(),
                    1 => b"\x00No such certificate.\0".to_vec(),
                    _ => b"\x00Banned by hub; test ban\0".to_vec(),
                };
                let enc = crate::byond::runsub_encrypt(&resp, hub_key);
                let mut rf = Vec::with_capacity(4 + enc.len());
                rf.extend_from_slice(&0x0043u16.to_be_bytes());
                rf.extend_from_slice(&(enc.len() as u16).to_be_bytes());
                rf.extend_from_slice(&enc);
                sock.write_all(&rf).unwrap();
                sock.flush().unwrap();
            });

            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (mut socket, _) = listener.accept().unwrap();
            let (events, requests) = channel();
            let version = ByondVersion { major: 516, build: 1689 };
            let auth_copy = parsed.clone();
            let worker = thread::spawn(move || {
                let mut seq = 10;
                let mut key = 99;
                let res = begin_native_entry(&mut socket, 1, &events, &auth_copy, version, &mut key, &mut seq, &Resources::default(), ClientCapabilities::default(), "", Some(&hub_addr));
                (res, seq, key)
            });
            let NetEvent::CheckNativeLogin { conn, key, cid, peer: ip, version, reply } = requests.recv_timeout(Duration::from_secs(2)).unwrap() else { panic!() };
            vm.check_native_login(conn, key, cid, ip, version, reply);
            vm.tick();

            let challenge = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(challenge.kind, CERT_REQUEST);
            let mut cert_body = [0u8; 5];
            cert_body[1..5].copy_from_slice(&0x1234_5678u32.to_le_bytes());
            let client_frame = crate::byond_client::encode_client_frame(10, CERT_REPLY, &cert_body, 99).unwrap();
            peer.write_all(&client_frame).unwrap();
            peer.flush().unwrap();

            let (guest_res, seq, final_key) = worker.join().unwrap();
            hub_server.join().unwrap();
            let guest = guest_res.unwrap();
            assert_eq!(seq, next_sequence(10));
            match outcome {
                0 => {
                    assert!(guest.as_ref().unwrap().hub_verified);
                    let ack = read_frame(&mut peer, false, Some(99)).unwrap();
                    assert_eq!(ack.kind, CERT_REPLY);
                    assert!(ack.data.is_empty());
                    let expected_key = crate::byond_auth::rekey_after_cert(99, "0101234567");
                    assert_eq!(final_key, expected_key);
                    assert_ne!(final_key, 99);
                    let settings = read_frame(&mut peer, false, Some(expected_key)).unwrap();
                    assert_eq!(settings.kind, T_CLIENT_SETTINGS);
                }
                1 => {
                    assert!(guest.is_none());
                    let quit = read_frame(&mut peer, false, Some(99)).unwrap();
                    assert_eq!(quit.kind, QUIT);
                    assert_eq!(quit.data, QUIT_AUTH_FAILED.to_le_bytes());
                }
                _ => {
                    assert!(guest.is_none());
                    let msg = read_frame(&mut peer, false, Some(99)).unwrap();
                    assert_eq!(msg.kind, LOGIN_MESSAGE);
                    assert_eq!(msg.data, b"The BYOND hub reports: test ban\n\0");
                    let quit = read_frame(&mut peer, false, Some(99)).unwrap();
                    assert_eq!(quit.kind, QUIT);
                    assert_eq!(quit.data, QUIT_BANNED.to_le_bytes());
                }
            }
        }
    }

    #[test]
    fn translate_output_handles_send_page_and_ignores_browser_only_hints() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let (mut socket, _) = listener.accept().unwrap();
        let offers = std::sync::Mutex::new(ListOffers::default());
        let key = 0x1357_9bdfu32;

        // Browser-only hints must cleanly no-op on native sessions without closing or corrupting frames.
        assert!(translate_output(&mut socket, r#"{"t":"missile","icon":"a.dmi","sx":1,"sy":1,"sz":1,"ex":2,"ey":2,"ez":1}"#, key, &offers).unwrap());
        assert!(translate_output(&mut socket, r#"{"t":"preload","file":"a.dmi","keep_time":600}"#, key, &offers).unwrap());
        // Native-supported send_page encodes directly to 0x005f.
        assert!(translate_output(&mut socket, r#"{"t":"send_page","id":0,"msg":"hello","recipients":["Nobody"],"options":""}"#, key, &offers).unwrap());
        let frame = read_frame(&mut peer, false, Some(key)).unwrap();
        assert_eq!(frame.kind, crate::byond_ui::SEND_PAGE);
        assert_eq!(frame.data, b"\x00\x00\x00\x00hello\0\x01\x00Nobody\0\0");
    }

    #[test]
    fn native_batch_coalesces_writes_and_matches_single_frame_wire_bytes() {
        #[derive(Default)]
        struct CountingWriter {
            bytes: Vec<u8>,
            writes: usize,
            flushes: usize,
        }
        impl Write for CountingWriter {
            fn write(&mut self, data: &[u8]) -> io::Result<usize> {
                self.writes += 1;
                self.bytes.extend_from_slice(data);
                Ok(data.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                self.flushes += 1;
                Ok(())
            }
        }

        let key = 0x9234_5678u32;
        let mut frames: Vec<(u16, Vec<u8>)> = (0..1302u16)
            .map(|i| (38, vec![(i & 0xff) as u8, (i >> 8) as u8, 0x42]))
            .collect();
        // Also cover extended >65534-byte framing inside a coalesced batch.
        frames.push((97, vec![0x7au8; 70_000]));

        let mut expected_wire = Vec::new();
        for (kind, body) in &frames {
            write_frame(&mut expected_wire, *kind, body, key).unwrap();
        }

        let mut writer = CountingWriter::default();
        let mut scratch = Vec::new();
        write_native_batch(&mut writer, &frames, key, &mut scratch).unwrap();
        assert_eq!(writer.writes, 1);
        assert_eq!(writer.flushes, 1);
        assert_eq!(writer.bytes, expected_wire);

        // Large scratch buffers (> MAX_RETAINED_BATCH_BUF) are released after flush.
        let huge_frames = vec![(97, vec![0x33u8; MAX_RETAINED_BATCH_BUF + 1024])];
        let mut huge_writer = CountingWriter::default();
        write_native_batch(&mut huge_writer, &huge_frames, key, &mut scratch).unwrap();
        assert_eq!(huge_writer.writes, 1);
        assert_eq!(scratch.capacity(), 0);

        // Empty batch is a complete no-op.
        let mut empty_writer = CountingWriter::default();
        write_native_batch(&mut empty_writer, &[], key, &mut scratch).unwrap();
        assert_eq!(empty_writer.writes, 0);
        assert_eq!(empty_writer.flushes, 0);
    }

    #[test]
    fn pre_ready_read_timeout_is_300s_and_write_timeout_is_60s_while_cert_reply_stays_60s() {
        use crate::interp::Vm;

        let hwid = [0x34u8; 16];
        let auth_bytes = crate::byond_auth::encode_named_auth("AdWatcher", 88, hwid, "").unwrap();
        let parsed = crate::byond_auth::parse_auth_packet(&auth_bytes, "").unwrap();

        // 1. Non-auth path sets PRE_READY_READ_TIMEOUT (300s) and PRE_READY_WRITE_TIMEOUT (60s).
        {
            let root = tempfile::tempdir().unwrap();
            let room = root.path().join("noauth.dme");
            std::fs::write(&room, "/client/authenticate = 0\n").unwrap();
            let (ctx, tree, _) = crate::load(&room, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
            vm.boot(&[]).unwrap();

            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (mut socket, _) = listener.accept().unwrap();
            let (events, requests) = channel();
            let auth_copy = parsed.clone();
            let worker = thread::spawn(move || {
                let mut seq = 10;
                let mut key = 99;
                let res = begin_native_entry(
                    &mut socket,
                    1,
                    &events,
                    &auth_copy,
                    ByondVersion { major: 516, build: 1689 },
                    &mut key,
                    &mut seq,
                    &Resources::default(),
                    ClientCapabilities::default(),
                    "",
                    None,
                );
                (res, socket.read_timeout().unwrap(), socket.write_timeout().unwrap())
            });
            let NetEvent::CheckNativeLogin { conn, key, cid, peer: ip, version, reply } =
                requests.recv_timeout(Duration::from_secs(2)).unwrap()
            else {
                panic!()
            };
            vm.check_native_login(conn, key, cid, ip, version, reply);
            vm.tick();
            let (res, read_timeout, write_timeout) = worker.join().unwrap();
            assert!(res.unwrap().is_some());
            assert_eq!(read_timeout, Some(PRE_READY_READ_TIMEOUT));
            assert_eq!(read_timeout, Some(Duration::from_secs(300)));
            assert_eq!(write_timeout, Some(PRE_READY_WRITE_TIMEOUT));
            assert_eq!(write_timeout, Some(Duration::from_secs(60)));
            let first = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(first.kind, T_CLIENT_SETTINGS);
        }

        // 2. Auth path uses 60s during CERT_REPLY and switches to PRE_READY timeouts (300s read / 60s write) before READY.
        for send_quit_during_cert in [true, false] {
            let root = tempfile::tempdir().unwrap();
            let room = root.path().join("auth.dme");
            std::fs::write(&room, "/client/authenticate = 1\n").unwrap();
            let (ctx, tree, _) = crate::load(&room, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
            vm.boot(&[]).unwrap();

            let hub_listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let hub_addr = hub_listener.local_addr().unwrap().to_string();
            let hub_server = (!send_quit_during_cert).then(|| {
                thread::spawn(move || {
                    let (mut sock, _) = hub_listener.accept().unwrap();
                    let mut hdr = [0u8; 4];
                    sock.read_exact(&mut hdr).unwrap();
                    let len = u16::from_be_bytes([hdr[2], hdr[3]]) as usize;
                    let mut body = vec![0u8; len];
                    sock.read_exact(&mut body).unwrap();
                    let hub_key = 0x5566_7788u32;
                    let mut hello = [0u8; 20];
                    hello[12..16].copy_from_slice(&hub_key.to_le_bytes());
                    let mut f = vec![0x00, 0x42, 0x00, 20];
                    f.extend_from_slice(&hello);
                    sock.write_all(&f).unwrap();
                    sock.read_exact(&mut hdr).unwrap();
                    let ack_len = u16::from_be_bytes([hdr[2], hdr[3]]) as usize;
                    let mut ack = vec![0u8; ack_len];
                    sock.read_exact(&mut ack).unwrap();
                    sock.read_exact(&mut hdr).unwrap();
                    let vlen = u16::from_be_bytes([hdr[2], hdr[3]]) as usize;
                    let mut vbody = vec![0u8; vlen];
                    sock.read_exact(&mut vbody).unwrap();
                    let _ = crate::byond::runsub_decrypt(&vbody, hub_key).unwrap();
                    let enc = crate::byond::runsub_encrypt(b"\x010101234567;gender=neuter\0", hub_key);
                    let mut rf = Vec::with_capacity(4 + enc.len());
                    rf.extend_from_slice(&0x0043u16.to_be_bytes());
                    rf.extend_from_slice(&(enc.len() as u16).to_be_bytes());
                    rf.extend_from_slice(&enc);
                    sock.write_all(&rf).unwrap();
                    sock.flush().unwrap();
                })
            });

            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (mut socket, _) = listener.accept().unwrap();
            let (events, requests) = channel();
            let auth_copy = parsed.clone();
            let worker = thread::spawn(move || {
                let mut seq = 10;
                let mut key = 99;
                let res = begin_native_entry(
                    &mut socket,
                    1,
                    &events,
                    &auth_copy,
                    ByondVersion { major: 516, build: 1689 },
                    &mut key,
                    &mut seq,
                    &Resources::default(),
                    ClientCapabilities::default(),
                    "",
                    Some(&hub_addr),
                );
                (res, socket.read_timeout().unwrap(), socket.write_timeout().unwrap())
            });
            let NetEvent::CheckNativeLogin { conn, key, cid, peer: ip, version, reply } =
                requests.recv_timeout(Duration::from_secs(2)).unwrap()
            else {
                panic!()
            };
            vm.check_native_login(conn, key, cid, ip, version, reply);
            vm.tick();

            let challenge = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(challenge.kind, CERT_REQUEST);
            if send_quit_during_cert {
                let quit_frame = crate::byond_client::encode_client_frame(10, QUIT, &[], 99).unwrap();
                peer.write_all(&quit_frame).unwrap();
                peer.flush().unwrap();
                let (res, read_timeout, _) = worker.join().unwrap();
                assert!(res.unwrap().is_none());
                assert_eq!(read_timeout, Some(CERT_REPLY_READ_TIMEOUT));
                assert_eq!(read_timeout, Some(Duration::from_secs(60)));
            } else {
                let mut cert_body = [0u8; 5];
                cert_body[1..5].copy_from_slice(&0x1234_5678u32.to_le_bytes());
                let cert_frame = crate::byond_client::encode_client_frame(10, CERT_REPLY, &cert_body, 99).unwrap();
                peer.write_all(&cert_frame).unwrap();
                peer.flush().unwrap();
                let (res, read_timeout, write_timeout) = worker.join().unwrap();
                hub_server.unwrap().join().unwrap();
                assert!(res.unwrap().is_some());
                assert_eq!(read_timeout, Some(PRE_READY_READ_TIMEOUT));
                assert_eq!(read_timeout, Some(Duration::from_secs(300)));
                assert_eq!(write_timeout, Some(PRE_READY_WRITE_TIMEOUT));
                assert_eq!(write_timeout, Some(Duration::from_secs(60)));
            }
        }
    }

    #[test]
    fn pre_ready_read_timeout_env_parsing_and_clamping() {
        assert_eq!(parse_pre_ready_read_timeout(None), Duration::from_secs(300));
        assert_eq!(parse_pre_ready_read_timeout(Some("")), Duration::from_secs(300));
        assert_eq!(parse_pre_ready_read_timeout(Some("not-a-number")), Duration::from_secs(300));
        assert_eq!(parse_pre_ready_read_timeout(Some("-10")), Duration::from_secs(300));
        assert_eq!(parse_pre_ready_read_timeout(Some("0")), Duration::from_secs(30));
        assert_eq!(parse_pre_ready_read_timeout(Some("29")), Duration::from_secs(30));
        assert_eq!(parse_pre_ready_read_timeout(Some("30")), Duration::from_secs(30));
        assert_eq!(parse_pre_ready_read_timeout(Some(" 450 ")), Duration::from_secs(450));
        assert_eq!(parse_pre_ready_read_timeout(Some("1800")), Duration::from_secs(1800));
        assert_eq!(parse_pre_ready_read_timeout(Some("1801")), Duration::from_secs(1800));
        assert_eq!(parse_pre_ready_read_timeout(Some("999999")), Duration::from_secs(1800));
    }

    #[test]
    fn wait_for_ready_handles_delayed_ad_screen_timeout_and_unknown_opcode_flood() {
        let key = 0x2468_ace0u32;

        // (a) Delayed client completing resource transfer + 0x0069 ad-screen frame + READY succeeds.
        {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(
                dir.path().join("equipment.dmi"),
                include_bytes!("../../tests/native/equipment.dmi"),
            )
            .unwrap();
            let resources = Resources::load(
                dir.path(),
                vec!["equipment.dmi".into()],
                &dir.path().join("test.rsc"),
                false,
            )
            .unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let (mut server, _) = listener.accept().unwrap();
            server.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let server_res = Arc::new(resources);
            let res_clone = Arc::clone(&server_res);
            let handle = thread::spawn(move || {
                let mut expected = 1u16;
                wait_for_ready(&mut server, key, &mut expected, &res_clone)
            });

            let mut seq = 1u16;
            // Request slot 0, receive offer, ack chunk 1, receive final chunk.
            client
                .write_all(&crate::byond_client::encode_client_frame(seq, 60, &0u32.to_le_bytes(), key).unwrap())
                .unwrap();
            seq = next_sequence(seq);
            let offer = read_frame(&mut client, false, Some(key)).unwrap();
            assert_eq!(offer.kind, 159);
            let mut ack = offer.data[..8].to_vec();
            ack.push(0);
            ack.extend(1u32.to_le_bytes());
            client
                .write_all(&crate::byond_client::encode_client_frame(seq, 159, &ack, key).unwrap())
                .unwrap();
            seq = next_sequence(seq);
            let chunk = read_frame(&mut client, false, Some(key)).unwrap();
            assert_eq!(chunk.kind, 159);

            // Simulate non-member ad-screen delay + 0x0069 frame before READY.
            thread::sleep(Duration::from_millis(50));
            client
                .write_all(&crate::byond_client::encode_client_frame(seq, 0x0069, &[1, 0], key).unwrap())
                .unwrap();
            seq = next_sequence(seq);
            client
                .write_all(&crate::byond_client::encode_client_frame(seq, READY, &[], key).unwrap())
                .unwrap();
            client.flush().unwrap();

            assert_eq!(handle.join().unwrap().unwrap(), Some(1));
        }

        // (b) Silent client exceeding timeout errors cleanly with resources phase prefix.
        {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let _silent_client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (mut server, _) = listener.accept().unwrap();
            server.set_read_timeout(Some(Duration::from_millis(60))).unwrap();
            let mut expected = 1u16;
            let err = wait_for_ready(&mut server, key, &mut expected, &Resources::default()).unwrap_err();
            assert!(
                matches!(err.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut),
                "unexpected error kind: {err}"
            );
            assert!(err.to_string().starts_with("resources:"), "{err}");
        }

        // (c) Flooding unknown opcodes pre-READY is rejected once the cap is exceeded.
        {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (mut server, _) = listener.accept().unwrap();
            server.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let handle = thread::spawn(move || {
                let mut expected = 1u16;
                wait_for_ready(&mut server, key, &mut expected, &Resources::default())
            });

            let mut seq = 1u16;
            for _ in 0..=MAX_PRE_READY_UNKNOWN_FRAMES {
                let frame = crate::byond_client::encode_client_frame(seq, 0x0069, &[], key).unwrap();
                if client.write_all(&frame).is_err() {
                    break;
                }
                seq = next_sequence(seq);
            }
            let _ = client.flush();
            let err = handle.join().unwrap().unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidData);
            assert!(err.to_string().contains("too many unexpected pre-READY frames"), "{err}");
        }
    }

    #[test]
    fn link_only_rejects_resource_transfer_frames() {
        assert!(!link_only_allows(60));
        assert!(!link_only_allows(159));
        assert!(link_only_allows(58));
        assert!(link_only_allows(11));
        assert!(link_only_allows(25));
    }

    #[test]
    fn send_initial_advertises_compiled_preload_rsc_package_url() {
        use crate::interp::Vm;

        let root = tempfile::tempdir().unwrap();
        let dme = root.path().join("pkg.dme");
        std::fs::write(
            &dme,
            "/client/preload_rsc = \"https://cdn.example.com/pkg.zip\"\n/world/maxx = 1\n/world/maxy = 1\n",
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let vm = Vm::new(ctx, tree, root.path().into(), Default::default());
        let caps = vm.native_client_caps();
        let pkg = vm.native_compiled_resource_package();
        assert_eq!(caps.resources, ResourceLoading::OnDemand);
        assert_eq!(pkg, "https://cdn.example.com/pkg.zip");

        let mut wire = Vec::new();
        send_initial(&mut wire, 0x1234_5678, &Resources::default(), caps, &pkg).unwrap();
        let mut cursor = io::Cursor::new(wire);
        let first = read_frame(&mut cursor, false, Some(0x1234_5678)).unwrap();
        assert_eq!(first.kind, T_CLIENT_SETTINGS);
        let advertised = String::from_utf8(
            first.data[22..].split(|&c| c == 0).next().unwrap().to_vec(),
        )
        .unwrap();
        assert_eq!(advertised, "https://cdn.example.com/pkg.zip");
    }

    #[test]
    fn cn_byond_guard_precheck_skips_hub_on_approve_and_falls_back_to_hub_on_deny() {
        use crate::interp::Vm;

        let hwid = [0x56u8; 16];
        let auth_bytes = crate::byond_auth::encode_named_auth("AdminCN", 99, hwid, "").unwrap();
        let parsed = crate::byond_auth::parse_auth_packet(&auth_bytes, "").unwrap();

        let spawn_mock_hub = |resp: &'static [u8]| {
            let hub_listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let hub_addr = hub_listener.local_addr().unwrap().to_string();
            let handle = thread::spawn(move || {
                let (mut sock, _) = hub_listener.accept().unwrap();
                let mut hdr = [0u8; 4];
                sock.read_exact(&mut hdr).unwrap();
                let len = u16::from_be_bytes([hdr[2], hdr[3]]) as usize;
                let mut body = vec![0u8; len];
                sock.read_exact(&mut body).unwrap();
                let hub_key = 0x5566_7788u32;
                let mut hello = [0u8; 20];
                hello[12..16].copy_from_slice(&hub_key.to_le_bytes());
                let mut f = vec![0x00, 0x42, 0x00, 20];
                f.extend_from_slice(&hello);
                sock.write_all(&f).unwrap();
                sock.read_exact(&mut hdr).unwrap();
                let ack_len = u16::from_be_bytes([hdr[2], hdr[3]]) as usize;
                let mut ack = vec![0u8; ack_len];
                sock.read_exact(&mut ack).unwrap();
                sock.read_exact(&mut hdr).unwrap();
                let vlen = u16::from_be_bytes([hdr[2], hdr[3]]) as usize;
                let mut vbody = vec![0u8; vlen];
                sock.read_exact(&mut vbody).unwrap();
                let _ = crate::byond::runsub_decrypt(&vbody, hub_key).unwrap();
                let enc = crate::byond::runsub_encrypt(resp, hub_key);
                let mut rf = Vec::with_capacity(4 + enc.len());
                rf.extend_from_slice(&0x0043u16.to_be_bytes());
                rf.extend_from_slice(&(enc.len() as u16).to_be_bytes());
                rf.extend_from_slice(&enc);
                sock.write_all(&rf).unwrap();
                sock.flush().unwrap();
            });
            (hub_addr, handle)
        };

        let make_vm = |authenticate: u8| {
            let root = tempfile::tempdir().unwrap();
            let room = root.path().join("guard.dme");
            std::fs::write(&room, format!("/client\n    authenticate = {authenticate}\n")).unwrap();
            let (ctx, tree, _) = crate::load(&room, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
            vm.boot(&[]).unwrap();
            (root, vm)
        };

        // 1. CN IP + guard Ok(()) -> skips CERT_REQUEST, returns guard_approved = true, hub_verified = false.
        for authenticate in [0u8, 1u8] {
            let (_root, mut vm) = make_vm(authenticate);
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (mut socket, _) = listener.accept().unwrap();
            let (events, requests) = channel();
            let auth_copy = parsed.clone();
            let worker = thread::spawn(move || {
                let mut seq = 10;
                let mut key = 99;
                let res = begin_native_entry_with_guard(
                    &mut socket,
                    1,
                    &events,
                    &auth_copy,
                    ByondVersion { major: 516, build: 1689 },
                    &mut key,
                    &mut seq,
                    &Resources::default(),
                    ClientCapabilities::default(),
                    "",
                    None,
                    Some(Ok(())),
                );
                (res, seq, key)
            });
            let NetEvent::CheckNativeLogin { conn, key, cid, peer: ip, version, reply } =
                requests.recv_timeout(Duration::from_secs(2)).unwrap()
            else {
                panic!()
            };
            vm.check_native_login(conn, key, cid, ip, version, reply);
            vm.tick();
            let (res, seq, final_key) = worker.join().unwrap();
            assert_eq!(seq, 10);
            assert_eq!(final_key, 99);
            let admission = res.unwrap().unwrap();
            assert!(!admission.hub_verified);
            assert!(admission.guard_approved);
            let first = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(first.kind, T_CLIENT_SETTINGS);
        }

        // 2. CN IP + guard Err("admin_protected...") + mock Hub Approved -> sends CERT_REQUEST,
        // verifies with Hub, rekeys session, returns hub_verified = true, guard_approved = false.
        // Tested with authenticate = 0 to prove CN guard-or-Hub enforcement even when DM leaves authenticate = 0.
        {
            let (_root, mut vm) = make_vm(0);
            let (hub_addr, hub_server) = spawn_mock_hub(b"\x010101234567;gender=neuter\0");
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (mut socket, _) = listener.accept().unwrap();
            let (events, requests) = channel();
            let auth_copy = parsed.clone();
            let worker = thread::spawn(move || {
                let mut seq = 10;
                let mut key = 99;
                let res = begin_native_entry_with_guard(
                    &mut socket,
                    1,
                    &events,
                    &auth_copy,
                    ByondVersion { major: 516, build: 1689 },
                    &mut key,
                    &mut seq,
                    &Resources::default(),
                    ClientCapabilities::default(),
                    "",
                    Some(&hub_addr),
                    Some(Err("admin_protected: please verify via BYOND Hub".into())),
                );
                (res, seq, key)
            });
            let NetEvent::CheckNativeLogin { conn, key, cid, peer: ip, version, reply } =
                requests.recv_timeout(Duration::from_secs(2)).unwrap()
            else {
                panic!()
            };
            vm.check_native_login(conn, key, cid, ip, version, reply);
            vm.tick();

            let challenge = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(challenge.kind, CERT_REQUEST);
            let mut cert_body = [0u8; 5];
            cert_body[1..5].copy_from_slice(&0x1234_5678u32.to_le_bytes());
            let client_frame =
                crate::byond_client::encode_client_frame(10, CERT_REPLY, &cert_body, 99).unwrap();
            peer.write_all(&client_frame).unwrap();
            peer.flush().unwrap();

            let (res, seq, final_key) = worker.join().unwrap();
            hub_server.join().unwrap();
            assert_eq!(seq, next_sequence(10));
            let admission = res.unwrap().unwrap();
            assert!(admission.hub_verified);
            assert!(!admission.guard_approved);
            let ack = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(ack.kind, CERT_REPLY);
            assert!(ack.data.is_empty());
            let expected_key = crate::byond_auth::rekey_after_cert(99, "0101234567");
            assert_eq!(final_key, expected_key);
            let settings = read_frame(&mut peer, false, Some(expected_key)).unwrap();
            assert_eq!(settings.kind, T_CLIENT_SETTINGS);
        }

        // 3. CN IP + guard Err("admin_protected\0...") + mock Hub Rejected -> sends LOGIN_MESSAGE
        // with NUL-stripped guard policy message followed by QUIT(QUIT_AUTH_FAILED), returns Ok(None).
        {
            let (_root, mut vm) = make_vm(1);
            let (hub_addr, hub_server) = spawn_mock_hub(b"\x00No such certificate.\0");
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (mut socket, _) = listener.accept().unwrap();
            let (events, requests) = channel();
            let auth_copy = parsed.clone();
            let worker = thread::spawn(move || {
                let mut seq = 10;
                let mut key = 99;
                begin_native_entry_with_guard(
                    &mut socket,
                    1,
                    &events,
                    &auth_copy,
                    ByondVersion { major: 516, build: 1689 },
                    &mut key,
                    &mut seq,
                    &Resources::default(),
                    ClientCapabilities::default(),
                    "",
                    Some(&hub_addr),
                    Some(Err("admin_protected\0: please verify via BYOND Hub".into())),
                )
            });
            let NetEvent::CheckNativeLogin { conn, key, cid, peer: ip, version, reply } =
                requests.recv_timeout(Duration::from_secs(2)).unwrap()
            else {
                panic!()
            };
            vm.check_native_login(conn, key, cid, ip, version, reply);
            vm.tick();

            let challenge = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(challenge.kind, CERT_REQUEST);
            let mut cert_body = [0u8; 5];
            cert_body[1..5].copy_from_slice(&0x1234_5678u32.to_le_bytes());
            let client_frame =
                crate::byond_client::encode_client_frame(10, CERT_REPLY, &cert_body, 99).unwrap();
            peer.write_all(&client_frame).unwrap();
            peer.flush().unwrap();

            assert!(worker.join().unwrap().unwrap().is_none());
            hub_server.join().unwrap();
            let msg = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(msg.kind, LOGIN_MESSAGE);
            assert_eq!(msg.data, b"admin_protected: please verify via BYOND Hub\n\0");
            let quit = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(quit.kind, QUIT);
            assert_eq!(quit.data, QUIT_AUTH_FAILED.to_le_bytes());
        }

        // 4. CN IP + guard Err("cid_mismatch...") + invalid cert reply -> sends LOGIN_MESSAGE + QUIT_AUTH_FAILED.
        {
            let (_root, mut vm) = make_vm(1);
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (mut socket, _) = listener.accept().unwrap();
            let (events, requests) = channel();
            let auth_copy = parsed.clone();
            let worker = thread::spawn(move || {
                let mut seq = 10;
                let mut key = 99;
                begin_native_entry_with_guard(
                    &mut socket,
                    1,
                    &events,
                    &auth_copy,
                    ByondVersion { major: 516, build: 1689 },
                    &mut key,
                    &mut seq,
                    &Resources::default(),
                    ClientCapabilities::default(),
                    "",
                    None,
                    Some(Err("cid_mismatch: please verify via BYOND Hub".into())),
                )
            });
            let NetEvent::CheckNativeLogin { conn, key, cid, peer: ip, version, reply } =
                requests.recv_timeout(Duration::from_secs(2)).unwrap()
            else {
                panic!()
            };
            vm.check_native_login(conn, key, cid, ip, version, reply);
            vm.tick();

            let challenge = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(challenge.kind, CERT_REQUEST);
            let bad_reply =
                crate::byond_client::encode_client_frame(10, CERT_REPLY, &[1, 0, 0, 0, 0], 99)
                    .unwrap();
            peer.write_all(&bad_reply).unwrap();
            peer.flush().unwrap();

            assert!(worker.join().unwrap().unwrap().is_none());
            let msg = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(msg.kind, LOGIN_MESSAGE);
            assert_eq!(msg.data, b"cid_mismatch: please verify via BYOND Hub\n\0");
            let quit = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(quit.kind, QUIT);
            assert_eq!(quit.data, QUIT_AUTH_FAILED.to_le_bytes());
        }

        // 5. CN IP + guard Err("feedback_bound...") + verify_certificate Err (unreachable Hub) ->
        // sends LOGIN_MESSAGE + QUIT_AUTH_FAILED.
        {
            let (_root, mut vm) = make_vm(1);
            let closed = TcpListener::bind("127.0.0.1:0").unwrap();
            let closed_addr = closed.local_addr().unwrap().to_string();
            drop(closed);
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (mut socket, _) = listener.accept().unwrap();
            let (events, requests) = channel();
            let auth_copy = parsed.clone();
            let worker = thread::spawn(move || {
                let mut seq = 10;
                let mut key = 99;
                begin_native_entry_with_guard(
                    &mut socket,
                    1,
                    &events,
                    &auth_copy,
                    ByondVersion { major: 516, build: 1689 },
                    &mut key,
                    &mut seq,
                    &Resources::default(),
                    ClientCapabilities::default(),
                    "",
                    Some(&closed_addr),
                    Some(Err("feedback_bound: please verify via BYOND Hub".into())),
                )
            });
            let NetEvent::CheckNativeLogin { conn, key, cid, peer: ip, version, reply } =
                requests.recv_timeout(Duration::from_secs(2)).unwrap()
            else {
                panic!()
            };
            vm.check_native_login(conn, key, cid, ip, version, reply);
            vm.tick();

            let challenge = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(challenge.kind, CERT_REQUEST);
            let mut cert_body = [0u8; 5];
            cert_body[1..5].copy_from_slice(&0x1234_5678u32.to_le_bytes());
            let client_frame =
                crate::byond_client::encode_client_frame(10, CERT_REPLY, &cert_body, 99).unwrap();
            peer.write_all(&client_frame).unwrap();
            peer.flush().unwrap();

            assert!(worker.join().unwrap().unwrap().is_none());
            let msg = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(msg.kind, LOGIN_MESSAGE);
            assert_eq!(msg.data, b"feedback_bound: please verify via BYOND Hub\n\0");
            let quit = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(quit.kind, QUIT);
            assert_eq!(quit.data, QUIT_AUTH_FAILED.to_le_bytes());
        }

        // 6. CN IP + guard Err + HubBanned -> preserves write_hub_ban (QUIT_BANNED).
        {
            let (_root, mut vm) = make_vm(1);
            let (hub_addr, hub_server) = spawn_mock_hub(b"\x00Banned by hub; test ban\0");
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (mut socket, _) = listener.accept().unwrap();
            let (events, requests) = channel();
            let auth_copy = parsed.clone();
            let worker = thread::spawn(move || {
                let mut seq = 10;
                let mut key = 99;
                begin_native_entry_with_guard(
                    &mut socket,
                    1,
                    &events,
                    &auth_copy,
                    ByondVersion { major: 516, build: 1689 },
                    &mut key,
                    &mut seq,
                    &Resources::default(),
                    ClientCapabilities::default(),
                    "",
                    Some(&hub_addr),
                    Some(Err("admin_protected".into())),
                )
            });
            let NetEvent::CheckNativeLogin { conn, key, cid, peer: ip, version, reply } =
                requests.recv_timeout(Duration::from_secs(2)).unwrap()
            else {
                panic!()
            };
            vm.check_native_login(conn, key, cid, ip, version, reply);
            vm.tick();

            let challenge = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(challenge.kind, CERT_REQUEST);
            let mut cert_body = [0u8; 5];
            cert_body[1..5].copy_from_slice(&0x1234_5678u32.to_le_bytes());
            let client_frame =
                crate::byond_client::encode_client_frame(10, CERT_REPLY, &cert_body, 99).unwrap();
            peer.write_all(&client_frame).unwrap();
            peer.flush().unwrap();

            assert!(worker.join().unwrap().unwrap().is_none());
            hub_server.join().unwrap();
            let msg = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(msg.kind, LOGIN_MESSAGE);
            assert_eq!(msg.data, b"The BYOND hub reports: test ban\n\0");
            let quit = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(quit.kind, QUIT);
            assert_eq!(quit.data, QUIT_BANNED.to_le_bytes());
        }

        // 7. CN IP + guard Err + client sends QUIT -> returns Ok(None) cleanly without writing LOGIN_MESSAGE/QUIT.
        {
            let (_root, mut vm) = make_vm(1);
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (mut socket, _) = listener.accept().unwrap();
            let (events, requests) = channel();
            let auth_copy = parsed.clone();
            let worker = thread::spawn(move || {
                let mut seq = 10;
                let mut key = 99;
                begin_native_entry_with_guard(
                    &mut socket,
                    1,
                    &events,
                    &auth_copy,
                    ByondVersion { major: 516, build: 1689 },
                    &mut key,
                    &mut seq,
                    &Resources::default(),
                    ClientCapabilities::default(),
                    "",
                    None,
                    Some(Err("admin_protected".into())),
                )
            });
            let NetEvent::CheckNativeLogin { conn, key, cid, peer: ip, version, reply } =
                requests.recv_timeout(Duration::from_secs(2)).unwrap()
            else {
                panic!()
            };
            vm.check_native_login(conn, key, cid, ip, version, reply);
            vm.tick();

            let challenge = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(challenge.kind, CERT_REQUEST);
            let quit_frame = crate::byond_client::encode_client_frame(10, QUIT, &[], 99).unwrap();
            peer.write_all(&quit_frame).unwrap();
            peer.flush().unwrap();

            assert!(worker.join().unwrap().unwrap().is_none());
            let mut trailing = Vec::new();
            peer.read_to_end(&mut trailing).unwrap();
            assert!(trailing.is_empty());
        }
    }

    #[test]
    fn decode_byond_text_cp1252_and_utf8_in_command_and_verb() {
        // Valid UTF-8 fast path.
        assert_eq!(decode_byond_text("KeyDown café ☃".as_bytes()), "KeyDown café ☃");
        // CP1252 high bytes (0x80='€', 0xE9='é', 0xA7='§') must decode cleanly instead of dropping.
        assert_eq!(decode_byond_text(&[0x80, b' ', 0xe9, 0xa7]), "€ é§");

        let cmd = command_line(&[b'K', b'e', b'y', b' ', 0xe9, 0]).unwrap();
        assert_eq!(cmd["t"], "command");
        assert_eq!(cmd["text"], "Key é");

        // Verb invocation (`C->S kind=2` [2, 0, id_lo, id_hi, src_kind=8, ref(4), argc=1, tag=2, cstr]).
        let mut pkt = vec![2, 0, 7, 0, 8, 1, 0, 0, 0, 1, 2];
        pkt.extend_from_slice(&[b'a', 0x80, 0xe9, 0]);
        let msg = verb_invocation(&pkt).expect("CP1252 verb text arg must decode");
        assert_eq!(msg["t"], "native_verb");
        assert_eq!(msg["id"], 7);
        assert_eq!(msg["args"][0]["v"], "a€é");
    }

    #[test]
    fn native_uploads_single_multi_chunk_repeat_deny_and_crc_mismatch() {
        let make_offer = |hash: u32, slot: u32, total_packets: u32, len: u32, kind: u8, name: &str| {
            let mut body = Vec::new();
            body.extend_from_slice(&hash.to_le_bytes());
            body.extend_from_slice(&slot.to_le_bytes());
            body.extend_from_slice(&0u32.to_le_bytes());
            body.extend_from_slice(&total_packets.to_le_bytes());
            body.push(1);
            body.extend_from_slice(&len.to_le_bytes());
            body.push(kind);
            body.extend_from_slice(name.as_bytes());
            body.extend_from_slice(&[0, 0, 0]);
            body
        };
        let make_chunk = |hash: u32, slot: u32, idx: u32, total: u32, offset: u32, payload: &[u8]| {
            let mut body = Vec::new();
            body.extend_from_slice(&hash.to_le_bytes());
            body.extend_from_slice(&slot.to_le_bytes());
            body.extend_from_slice(&idx.to_le_bytes());
            body.extend_from_slice(&total.to_le_bytes());
            body.extend_from_slice(&offset.to_le_bytes());
            body.extend_from_slice(payload);
            body
        };

        let tmp = tempfile::tempdir().unwrap();
        let mut uploads = NativeUploads::default();
        let mut catalog = browser_resource::Catalog::new(0);

        // Offer with no active upload prompt is denied.
        let sample = b"hello dmrun 516.1689\n";
        let sample_hash = update_content_id(u32::MAX, sample);
        assert!(matches!(
            uploads.handle_offer(&make_offer(sample_hash, u32::MAX, 2, sample.len() as u32, 0, "sample.txt")),
            UploadOfferAction::Deny { .. }
        ));

        // 1. Single-chunk upload + AllowUpload(true) + Catalog slot 0 + prompt resolution.
        let tok_10 = crate::prompt_upload::register(10, "file", 1024);
        uploads.register_prompt(10, tok_10.clone(), 1024);
        let UploadOfferAction::AllowCheck { seq, filename, file_len } =
            uploads.handle_offer(&make_offer(sample_hash, u32::MAX, 2, sample.len() as u32, 0, "sample.txt"))
        else {
            panic!("expected AllowCheck");
        };
        assert_eq!(filename, "sample.txt");
        assert_eq!(file_len as usize, sample.len());
        match uploads.apply_allow_decision(seq, true) {
            Some(crate::net::WsPayload::Native(kind, body)) => {
                assert_eq!(kind, crate::byond_ui::RESOURCE_UPLOAD);
                assert_eq!(body.len(), 13);
                assert_eq!(&body[0..4], &sample_hash.to_le_bytes());
                assert_eq!(body[8], 0);
                assert_eq!(&body[9..13], &1u32.to_le_bytes());
            }
            other => panic!("expected upload ack, got {other:?}"),
        }
        let UploadChunkAction::Complete { hash, resource_kind, filename, bytes } =
            uploads.handle_chunk(&make_chunk(sample_hash, u32::MAX, 1, 2, 0, sample))
        else {
            panic!("expected Complete");
        };
        assert_eq!(hash, sample_hash);
        assert_eq!(resource_kind, 0);
        let (slot_0, frames_0) = catalog.publish_uploaded(hash, resource_kind, filename.clone(), bytes.clone()).unwrap();
        assert_eq!(slot_0, 0, "first uploaded resource must land at catalog slot 0 when resources.len()==0");
        assert_eq!(frames_0.len(), 1);
        assert_eq!(frames_0[0].0, crate::byond_ui::RESOURCE_ANNOUNCE);
        uploads.store_completed(slot_0, filename, bytes);

        let mut reply_10 = serde_json::json!({"t": "prompt_reply", "id": 10, "native_resource_id": slot_0});
        uploads.resolve_prompt_reply(tmp.path(), &mut reply_10);
        assert_eq!(reply_10["value"], tok_10);
        let rel_10 = crate::prompt_upload::take_uploaded(10, &tok_10).expect("stored upload");
        assert_eq!(std::fs::read(tmp.path().join(&rel_10)).unwrap(), sample);

        // 2. Repeat upload of same file reuses slot 0 without re-uploading.
        let tok_11 = crate::prompt_upload::register(11, "file", 1024);
        uploads.register_prompt(11, tok_11.clone(), 1024);
        let mut reply_11 = serde_json::json!({"t": "prompt_reply", "id": 11, "native_resource_id": slot_0});
        uploads.resolve_prompt_reply(tmp.path(), &mut reply_11);
        assert_eq!(reply_11["value"], tok_11);
        let rel_11 = crate::prompt_upload::take_uploaded(11, &tok_11).expect("repeat upload");
        assert_eq!(std::fs::read(tmp.path().join(&rel_11)).unwrap(), sample);

        // Re-publishing identical (hash, kind) to catalog deduplicates to slot 0 with 0 extra kind=14 frames.
        let (dup_slot, dup_frames) = catalog
            .publish_uploaded(sample_hash, 0, "sample.txt".into(), Arc::from(&sample[..]))
            .unwrap();
        assert_eq!(dup_slot, 0);
        assert!(dup_frames.is_empty());

        // 3. Multi-chunk upload (total_packets = 3 -> 2 data chunks).
        let big_part_a = b"AAAA_chunk_1_";
        let big_part_b = b"BBBB_chunk_2!";
        let mut big = Vec::new();
        big.extend_from_slice(big_part_a);
        big.extend_from_slice(big_part_b);
        let big_hash = update_content_id(u32::MAX, &big);
        uploads.register_prompt(12, "tok_12".into(), 4096);
        let UploadOfferAction::AllowCheck { seq, .. } =
            uploads.handle_offer(&make_offer(big_hash, u32::MAX, 3, big.len() as u32, 0, "big.bin"))
        else {
            panic!("expected AllowCheck");
        };
        assert!(uploads.apply_allow_decision(seq, true).is_some());
        match uploads.handle_chunk(&make_chunk(big_hash, u32::MAX, 1, 3, 0, big_part_a)) {
            UploadChunkAction::RequestNext { next_packet, .. } => assert_eq!(next_packet, 2),
            other => panic!("expected RequestNext(2), got {other:?}"),
        }
        match uploads.handle_chunk(&make_chunk(big_hash, u32::MAX, 2, 3, big_part_a.len() as u32, big_part_b)) {
            UploadChunkAction::Complete { bytes, .. } => {
                assert_eq!(&*bytes, &big[..]);
                let (slot_1, _) = catalog.publish_uploaded(big_hash, 0, "big.bin".into(), bytes).unwrap();
                assert_eq!(slot_1, 1);
            }
            other => panic!("expected Complete, got {other:?}"),
        }

        // 4. AllowUpload(false) returns deny + 0xffff resource ID and clears prompt.
        uploads.register_prompt(13, "tok_13".into(), 1024);
        let UploadOfferAction::AllowCheck { seq, .. } =
            uploads.handle_offer(&make_offer(sample_hash, u32::MAX, 2, sample.len() as u32, 0, "denied.txt"))
        else {
            panic!("expected AllowCheck");
        };
        match uploads.apply_allow_decision(seq, false) {
            Some(crate::net::WsPayload::NativeBatch(frames)) => {
                assert_eq!(frames.len(), 2);
                assert_eq!(frames[0].0, crate::byond_ui::RESOURCE_UPLOAD);
                assert_eq!(frames[0].1[8], 2);
                assert_eq!(frames[1], (crate::byond_ui::RESOURCE_UPLOAD_ID, 0xffffu32.to_le_bytes().to_vec()));
            }
            other => panic!("expected deny batch, got {other:?}"),
        }
        let mut denied_reply = serde_json::json!({"t": "prompt_reply", "id": 13, "value": null, "denied": true});
        uploads.resolve_prompt_reply(tmp.path(), &mut denied_reply);
        assert_eq!(denied_reply["denied"], true);

        // 5. CRC32 mismatch on chunk completion is rejected.
        uploads.register_prompt(14, "tok_14".into(), 1024);
        let UploadOfferAction::AllowCheck { seq, .. } =
            uploads.handle_offer(&make_offer(0xdead_beef, u32::MAX, 2, 4, 0, "bad.bin"))
        else {
            panic!("expected AllowCheck");
        };
        assert!(uploads.apply_allow_decision(seq, true).is_some());
        assert!(matches!(
            uploads.handle_chunk(&make_chunk(0xdead_beef, u32::MAX, 1, 2, 0, b"nope")),
            UploadChunkAction::Deny { .. }
        ));

        // 6. Oversized file is denied immediately before AllowUpload.
        let mut small_limit = NativeUploads::default();
        small_limit.register_prompt(15, "tok_15".into(), 16);
        assert!(matches!(
            small_limit.handle_offer(&make_offer(sample_hash, u32::MAX, 2, 32, 0, "too_big.bin")),
            UploadOfferAction::Deny { .. }
        ));
    }

    #[test]
    fn wait_for_ready_handles_multi_batch_0x003c_preload_and_transfer_cap() {
        let key = 0x5151_a2a2u32;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("font.ttf"), b"\0\x01\0\0font-bytes").unwrap();
        std::fs::write(
            dir.path().join("equipment.dmi"),
            include_bytes!("../../tests/native/equipment.dmi"),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("beep.wav"),
            include_bytes!("../../tests/native/protocol-probe/beep.wav"),
        )
        .unwrap();
        let resources = Arc::new(
            Resources::load(
                dir.path(),
                vec!["font.ttf".into(), "equipment.dmi".into(), "beep.wav".into()],
                &dir.path().join("test.rsc"),
                false,
            )
            .unwrap(),
        );
        assert_eq!(resources.len(), 3);
        let font_slot = resources.slot("font.ttf").unwrap();
        let icon_slot = resources.slot("equipment.dmi").unwrap();
        let sound_slot = resources.slot("beep.wav").unwrap();

        // (a) Sequential Batch 1 (fonts) then Batch 2 (icons+sounds) then READY succeeds
        //     and accumulates total requested_slots = 1 + 2 = 3.
        {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let (mut server, _) = listener.accept().unwrap();
            server.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let res_clone = Arc::clone(&resources);
            let handle = thread::spawn(move || {
                let mut expected = 1u16;
                wait_for_ready(&mut server, key, &mut expected, &res_clone)
            });

            let mut seq = 1u16;
            for batch in [vec![font_slot], vec![icon_slot, sound_slot]] {
                let req: Vec<u8> = batch.iter().flat_map(|s| s.to_le_bytes()).collect();
                client
                    .write_all(&crate::byond_client::encode_client_frame(seq, 60, &req, key).unwrap())
                    .unwrap();
                seq = next_sequence(seq);
                let offer = read_frame(&mut client, false, Some(key)).unwrap();
                assert_eq!(offer.kind, 159);
                let mut ack = offer.data[..8].to_vec();
                ack.push(0);
                ack.extend(1u32.to_le_bytes());
                client
                    .write_all(&crate::byond_client::encode_client_frame(seq, 159, &ack, key).unwrap())
                    .unwrap();
                seq = next_sequence(seq);
                let chunk = read_frame(&mut client, false, Some(key)).unwrap();
                assert_eq!(chunk.kind, 159);
            }
            client
                .write_all(&crate::byond_client::encode_client_frame(seq, READY, &[], key).unwrap())
                .unwrap();
            client.flush().unwrap();
            assert_eq!(handle.join().unwrap().unwrap(), Some(3));
        }

        // (b) Exceeding MAX_PRE_READY_TRANSFERS is rejected cleanly.
        {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let (mut server, _) = listener.accept().unwrap();
            server.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let res_clone = Arc::clone(&resources);
            let handle = thread::spawn(move || {
                let mut expected = 1u16;
                wait_for_ready(&mut server, key, &mut expected, &res_clone)
            });

            let mut seq = 1u16;
            for _ in 0..MAX_PRE_READY_TRANSFERS {
                client
                    .write_all(
                        &crate::byond_client::encode_client_frame(seq, 60, &font_slot.to_le_bytes(), key)
                            .unwrap(),
                    )
                    .unwrap();
                seq = next_sequence(seq);
                let offer = read_frame(&mut client, false, Some(key)).unwrap();
                let mut ack = offer.data[..8].to_vec();
                ack.push(0);
                ack.extend(1u32.to_le_bytes());
                client
                    .write_all(&crate::byond_client::encode_client_frame(seq, 159, &ack, key).unwrap())
                    .unwrap();
                seq = next_sequence(seq);
                let _chunk = read_frame(&mut client, false, Some(key)).unwrap();
            }
            // One more 0x003c past MAX_PRE_READY_TRANSFERS must error.
            let _ = client.write_all(
                &crate::byond_client::encode_client_frame(seq, 60, &font_slot.to_le_bytes(), key)
                    .unwrap(),
            );
            let _ = client.flush();
            let err = handle.join().unwrap().unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidData);
            assert!(err.to_string().contains("too many pre-READY resource transfers"), "{err}");
        }
    }

    #[test]
    fn send_initial_fragments_large_0x000e_announcement_into_32000_byte_chunks() {
        let dir = tempfile::tempdir().unwrap();
        let dmi = include_bytes!("../../tests/native/equipment.dmi");
        std::fs::write(dir.path().join("first.dmi"), dmi).unwrap();
        std::fs::write(dir.path().join("last.dmi"), dmi).unwrap();
        let base = Resources::load(
            dir.path(),
            vec!["first.dmi".into(), "last.dmi".into()],
            &dir.path().join("big.rsc"),
            false,
        )
        .unwrap();
        // 13,500 slots = 67,500 bytes (> u16::MAX), splitting into 32,000 + 32,000 + 3,500.
        let mut names = vec!["placeholder.txt"; 13_500];
        names[0] = "first.dmi";
        names[13_499] = "last.dmi";
        let resources = base.bind_vm_slots(names.into_iter());
        assert_eq!(resources.len(), 13_500);
        let expected_ann = resources.announcement();
        assert_eq!(expected_ann.len(), 13_500 * 5);

        let key = 0x8765_4321u32;
        let mut wire = Vec::new();
        send_initial(&mut wire, key, &resources, ClientCapabilities::default(), "").unwrap();

        // Inspect raw frame headers to confirm NO 0x00a0 extended frames were needed for 0x000e.
        let mut slice = wire.as_slice();
        let mut ann_chunks = Vec::new();
        let mut kinds = Vec::new();
        while !slice.is_empty() {
            let raw_kind = u16::from_be_bytes([slice[0], slice[1]]);
            assert_ne!(raw_kind, 0x00a0, "fragmented 0x000e must never require extended header");
            let frame = read_frame(&mut slice, false, Some(key)).unwrap();
            kinds.push(frame.kind);
            if frame.kind == 14 {
                assert!(frame.data.len() <= MAX_RESOURCE_ANNOUNCE_BYTES);
                assert_eq!(frame.data.len() % 5, 0);
                ann_chunks.push(frame.data);
            }
        }
        assert_eq!(kinds, vec![T_CLIENT_SETTINGS, 239, 14, 14, 14, 106, 205]);
        assert_eq!(
            ann_chunks.iter().map(Vec::len).collect::<Vec<_>>(),
            vec![32_000, 32_000, 3_500]
        );
        let reassembled: Vec<u8> = ann_chunks.into_iter().flatten().collect();
        assert_eq!(reassembled, expected_ann);
    }

    #[test]
    fn write_plain_encrypted_into_matches_write_frame_across_sizes_and_keys() {
        for key in [0u32, 0x1234_5678, 0x9234_5678, u32::MAX] {
            for size in [0usize, 1, 17, 65_534, 65_535, 70_000] {
                let data: Vec<u8> = (0..size).map(|i| ((i * 73 + 19) & 0xff) as u8).collect();
                let mut via_write_frame = Vec::new();
                write_frame(&mut via_write_frame, 38, &data, key).unwrap();

                let mut via_in_place = Vec::new();
                write_plain_encrypted_into(&mut via_in_place, 38, &data, key).unwrap();
                assert_eq!(via_in_place, via_write_frame, "mismatch for key={key:#x} size={size}");
            }
        }
    }

    #[test]
    fn mouse_up_null_control_stat_tab_and_cp1252_topic_decode_cleanly() {
        // sub == 5 (native_mouse_up) with null target, null loc, null control (released outside map).
        let mut up_outside = vec![5, 0, 255, 255, 0, 255, 255, 0, 0, 3];
        up_outside.extend_from_slice(&[0, 0, 255, 255, 0, 0]); // loc = null
        up_outside.extend_from_slice(&[0, 0, 255, 255, 0, 0]); // ctrl = null
        up_outside.extend_from_slice(&[2, 0]); // params = ""
        let parsed = map_mouse_event(&up_outside).expect("mouse_up with null control must not be dropped");
        assert_eq!(parsed["t"], "native_mouse_up");
        assert!(parsed["control"].is_null());

        // C->S kind=107 (STAT_TAB) forwards statpanel with mode byte.
        let mut tab_pkt = 2u16.to_le_bytes().to_vec();
        tab_pkt.push(7);
        tab_pkt.extend_from_slice(b"Inventory\0");
        let stat_msg = client_input(crate::byond_media::STAT_TAB, &tab_pkt).unwrap();
        assert_eq!(stat_msg, serde_json::json!({"t": "statpanel", "name": "Inventory", "mode": 7}));

        // C->S kind=129 (Topic) uses CP1252-aware text decoding.
        let topic = topic_input(&[b'?', b'm', b'=', 0x80, b' ', 0xe9, 0]);
        assert_eq!(topic, serde_json::json!({"t": "topic", "href": "?m=€ é"}));
    }

    #[test]
    fn outbound_loop_coalesces_mixed_payloads_and_closes_world_reboot_without_quit() {
        use crate::net::WsPayload;

        #[derive(Default)]
        struct CountingWriter {
            bytes: Vec<u8>,
            writes: usize,
            flushes: usize,
        }
        impl Write for CountingWriter {
            fn write(&mut self, data: &[u8]) -> io::Result<usize> {
                self.writes += 1;
                self.bytes.extend_from_slice(data);
                Ok(data.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                self.flushes += 1;
                Ok(())
            }
        }

        let key = 0x4242_8888u32;

        // 1. Mixed BrowserResource (14+254), Json, Native, NativeBatch all coalesce into ONE write + flush.
        {
            let (tx, rx) = channel();
            for item in [
                WsPayload::BrowserResource(browser_resource::Event::InterfaceReady),
                WsPayload::BrowserResource(browser_resource::Event::Announced(vec![
                    (14, vec![1, 2, 3, 4, 0]),
                    (254, b"\x00\x00\x00\x00a.js\0".to_vec()),
                ])),
                WsPayload::Json(r#"{"t":"msg","text":"hi"}"#.into()),
                WsPayload::Native(24, Vec::new()),
                WsPayload::NativeBatch(vec![(38, vec![1, 2, 3]), (97, vec![4, 5])]),
            ] {
                tx.send(item).unwrap();
            }
            drop(tx);
            let lists = Mutex::new(ListOffers::default());
            let mut br = browser_resource::Session::default();
            let mut writer = CountingWriter::default();
            run_outbound_loop(
                &mut writer,
                key,
                &lists,
                None,
                &mut br,
                || rx.recv().ok().map(|p| (p, ())),
                || rx.try_recv().ok().map(|p| (p, ())),
            )
            .unwrap();
            assert_eq!(writer.writes, 1, "expected all ready payloads coalesced into 1 write_all");
            assert_eq!(writer.flushes, 1);
            let mut slice = writer.bytes.as_slice();
            let mut kinds = Vec::new();
            while !slice.is_empty() {
                kinds.push(read_frame(&mut slice, false, Some(key)).unwrap().kind);
            }
            assert_eq!(kinds, vec![14, 254, crate::byond_ui::MSG, 24, 38, 97]);
        }

        // 2. WORLD_REBOOT emits 0x001e and stops cleanly WITHOUT QUIT(0), even if CLOSE is queued right after.
        {
            let (tx, rx) = channel();
            tx.send(WsPayload::Json(r#"{"t":"reboot","warm":true,"previous_boot":1}"#.into())).unwrap();
            tx.send(WsPayload::Json(CLOSE.to_owned())).unwrap();
            drop(tx);
            let lists = Mutex::new(ListOffers::default());
            let mut br = browser_resource::Session::default();
            let mut writer = CountingWriter::default();
            run_outbound_loop(
                &mut writer,
                key,
                &lists,
                None,
                &mut br,
                || rx.recv().ok().map(|p| (p, ())),
                || rx.try_recv().ok().map(|p| (p, ())),
            )
            .unwrap();
            let mut slice = writer.bytes.as_slice();
            let mut frames = Vec::new();
            while !slice.is_empty() {
                let f = read_frame(&mut slice, false, Some(key)).unwrap();
                frames.push((f.kind, f.data));
            }
            assert_eq!(frames, vec![(crate::byond_ui::WORLD_REBOOT, Vec::new())]);
        }

        // 3. Plain CLOSE (without WORLD_REBOOT) still emits QUIT(0).
        {
            let (tx, rx) = channel();
            tx.send(WsPayload::Json(CLOSE.to_owned())).unwrap();
            drop(tx);
            let lists = Mutex::new(ListOffers::default());
            let mut br = browser_resource::Session::default();
            let mut writer = CountingWriter::default();
            run_outbound_loop(
                &mut writer,
                key,
                &lists,
                None,
                &mut br,
                || rx.recv().ok().map(|p| (p, ())),
                || rx.try_recv().ok().map(|p| (p, ())),
            )
            .unwrap();
            let mut slice = writer.bytes.as_slice();
            let f = read_frame(&mut slice, false, Some(key)).unwrap();
            assert_eq!(f.kind, QUIT);
            assert_eq!(f.data, 0u16.to_le_bytes());
            assert!(slice.is_empty());
        }
    }

    #[test]
    fn client_is_byond_member_and_check_passport_reflect_hub_approval() {
        use crate::interp::Vm;
        use crate::value::Value;
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("member_test.dme");
        std::fs::write(
            &dme,
            r#"
/client
    var/last_member = -1
    var/last_pp_member_id = -1
    var/last_pp_member_name = -1
    var/last_pp_custom = -1
    var/last_pp_missing = -1
    New()
        ..()
        last_member = IsByondMember()
        last_pp_member_id = CheckPassport("14c888926d7a8549")
        last_pp_member_name = CheckPassport("BYOND.Members")
        last_pp_custom = CheckPassport("deadbeef01234567")
        last_pp_missing = CheckPassport("not_owned")
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        // 1. Hub-approved BYOND Member with extra passport.
        let (tx1, _rx1) = channel();
        let mut out1 = WsOut::from_native_channel(tx1);
        out1.set_byond_hub_info(crate::byond_auth::parse_hub_approval(
            "0101234567;gender=female&pp=14c888926d7a8549,deadbeef01234567",
        ));
        let login1 = crate::net::Login {
            key: "MemberPlayer".into(),
            locale: "en".into(),
            token: String::new(),
            cid: "1000000001".into(),
            address: "198.51.100.1".into(),
            view_delta: false,
        };
        let c1 = vm.connect(&login1, out1);
        vm.tick();
        assert_eq!(vm.get_var(&Value::Ref(c1), "last_member").unwrap().as_num(), Some(1.0));
        assert_eq!(vm.get_var(&Value::Ref(c1), "last_pp_member_id").unwrap().as_num(), Some(1.0));
        assert_eq!(vm.get_var(&Value::Ref(c1), "last_pp_member_name").unwrap().as_num(), Some(1.0));
        assert_eq!(vm.get_var(&Value::Ref(c1), "last_pp_custom").unwrap().as_num(), Some(1.0));
        assert_eq!(vm.get_var(&Value::Ref(c1), "last_pp_missing").unwrap().as_num(), Some(0.0));

        // 2. Non-member client (pp=0).
        let (tx2, _rx2) = channel();
        let mut out2 = WsOut::from_native_channel(tx2);
        out2.set_byond_hub_info(crate::byond_auth::parse_hub_approval(
            "0101234567;gender=neuter&pp=0",
        ));
        let login2 = crate::net::Login {
            key: "FreePlayer".into(),
            locale: "en".into(),
            token: String::new(),
            cid: "1000000002".into(),
            address: "198.51.100.2".into(),
            view_delta: false,
        };
        let c2 = vm.connect(&login2, out2);
        vm.tick();
        assert_eq!(vm.get_var(&Value::Ref(c2), "last_member").unwrap().as_num(), Some(0.0));
        assert_eq!(vm.get_var(&Value::Ref(c2), "last_pp_member_id").unwrap().as_num(), Some(0.0));
        assert_eq!(vm.get_var(&Value::Ref(c2), "last_pp_member_name").unwrap().as_num(), Some(0.0));
        assert_eq!(vm.get_var(&Value::Ref(c2), "last_pp_custom").unwrap().as_num(), Some(0.0));
        assert_eq!(vm.get_var(&Value::Ref(c2), "last_pp_missing").unwrap().as_num(), Some(0.0));
    }

    #[test]
    fn outbound_loop_defers_native_shared_winset_and_holds_guards_across_flush() {
        use crate::net::{NativeSender, WsPayload};
        use std::sync::atomic::{AtomicUsize, Ordering};

        // 1. NativeShared respects pre-InterfaceReady deferral for OUTPUT/BROWSE/WINSET while passing MSG immediately.
        {
            let key = 0x5151_7777u32;
            let (tx, rx) = channel();
            let output_body: Arc<[u8]> =
                crate::byond_ui::encode_output_body("hello crowd", "browseroutput:update").into();
            let msg_body: Arc<[u8]> = crate::byond_ui::encode_msg_body("early system notice").into();
            tx.send(WsPayload::NativeShared(crate::byond_ui::OUTPUT, output_body)).unwrap();
            tx.send(WsPayload::NativeShared(crate::byond_ui::MSG, msg_body)).unwrap();
            tx.send(WsPayload::BrowserResource(browser_resource::Event::InterfaceReady)).unwrap();
            drop(tx);
            let lists = Mutex::new(ListOffers::default());
            let mut br = browser_resource::Session::default();
            let mut wire = Vec::new();
            run_outbound_loop(
                &mut wire,
                key,
                &lists,
                None,
                &mut br,
                || rx.recv().ok().map(|p| (p, ())),
                || rx.try_recv().ok().map(|p| (p, ())),
            )
            .unwrap();
            let mut slice = wire.as_slice();
            let mut kinds = Vec::new();
            while !slice.is_empty() {
                kinds.push(read_frame(&mut slice, false, Some(key)).unwrap().kind);
            }
            assert_eq!(
                kinds,
                vec![crate::byond_ui::MSG, crate::byond_ui::OUTPUT],
                "pre-ready NativeShared OUTPUT must wait until InterfaceReady while MSG emits immediately"
            );
        }

        // 2. QueuedBytesGuard must remain alive DURING writer.write() and drop only AFTER flush completes.
        {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let client = TcpStream::connect(addr).unwrap();
            let (_server, _) = listener.accept().unwrap();
            let (sender, out_rx) = NativeSender::socket_channel(Arc::new(client));
            let out = WsOut::with_native_catalog(sender.clone(), Default::default());
            assert!(out.send_native_frames(vec![(7, vec![1, 2, 3, 4])]));
            out.close_with_reason("test");
            assert_eq!(out.queued_native_views(), 1);

            let observed_during_write = Arc::new(AtomicUsize::new(0));
            struct GuardProbeWriter {
                out: WsOut,
                observed: Arc<AtomicUsize>,
            }
            impl Write for GuardProbeWriter {
                fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                    self.observed.store(self.out.queued_native_views(), Ordering::Release);
                    Ok(buf.len())
                }
                fn flush(&mut self) -> io::Result<()> {
                    Ok(())
                }
            }
            let mut writer = GuardProbeWriter {
                out: out.clone(),
                observed: Arc::clone(&observed_during_write),
            };
            drop(sender);
            drop(out);
            let lists = Mutex::new(ListOffers::default());
            let mut br = browser_resource::Session::default();
            run_outbound_loop(
                &mut writer,
                0x9988_7766,
                &lists,
                None,
                &mut br,
                || out_rx.recv().ok().map(crate::net::NativeQueueItem::into_parts),
                || out_rx.try_recv().ok().map(crate::net::NativeQueueItem::into_parts),
            )
            .unwrap();
            assert_eq!(
                observed_during_write.load(Ordering::Acquire),
                1,
                "QueuedBytesGuard must stay held across flush_batch_buf write_all"
            );
            assert_eq!(
                writer.out.queued_native_views(),
                0,
                "QueuedBytesGuard must drop immediately after flush completes"
            );
        }
    }
}
