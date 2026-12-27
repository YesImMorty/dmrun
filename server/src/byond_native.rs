//! Experimental native BYOND 516 guest sessions (DreamSeeker TCP).
//!
//! The transport is shared with original-BYOND client research. Text/UI bodies
//! are produced by the JSON adapter below; native map bodies are produced in the
//! VM (`world::native_view`) and arrive here as `WsPayload::Native`, which this
//! module frames and RUNSUB-encrypts.

use std::io::{self, IoSlice, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crate::byond_resources::Resources;
use crate::byond::{read_body, read_native_header, runsub_decrypt, runsub_encrypt};
use crate::net::{ByondVersion, NetEvent, WsOut, CLOSE};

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
/// Non-member DreamSeeker clients display an ad screen after resource transfer
/// before sending `READY`; 120s covers the ad wait without stalling forever.
const PRE_READY_READ_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_PRE_READY_UNKNOWN_FRAMES: usize = 32;
const MAX_RETAINED_BATCH_BUF: usize = 256 * 1024;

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

fn write_frame<W: Write>(writer: &mut W, kind: u16, data: &[u8], key: u32) -> io::Result<()> {
    let encrypted = runsub_encrypt(data, key);
    write_plain(writer, kind, &encrypted)
}

/// Coalesce an ordered batch of native frames into a reusable buffer and submit
/// them in one write/flush pass instead of per-frame syscalls on `TCP_NODELAY`.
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
        write_frame(buf, *kind, body, key)?;
    }
    let write_res = writer.write_all(buf).and_then(|()| writer.flush());
    buf.clear();
    if buf.capacity() > MAX_RETAINED_BATCH_BUF {
        *buf = Vec::new();
    }
    write_res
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
    policy.extend(1689u32.to_le_bytes());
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
    write_frame(writer, T_CLIENT_SETTINGS, &client_settings(resources.len(), 0, caps, package_url), key)?;
    let mut name = Vec::new();
    name.extend_from_slice(&u32::MAX.to_le_bytes());
    push_string(&mut name, "");
    name.extend_from_slice(&0u16.to_le_bytes());
    write_frame(writer, 239, &name, key)?;
    write_frame(writer, 14, &resources.announcement(), key)?;
    write_frame(writer, 106, &[4, 0, 0, 0, 0, 0, 0, 0], key)?; // empty default stat panel
    write_frame(writer, 205, &[], key)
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
            for name in choices.iter().filter(|choice| name_like(choice, asked).is_some()) {
                if count == u16::MAX || body.len() + name.len() >= MAX_LIST_OFFER_BYTES {
                    break;
                }
                push_string(&mut body, name);
                count += 1;
            }
            body[..2].copy_from_slice(&count.to_le_bytes());
            return Some((LIST_NAMES, body));
        }
        let value = asked.strip_suffix(' ').unwrap_or(asked);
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

fn read_cstr<'a>(data: &mut &'a [u8], max_len: usize) -> Option<&'a str> {
    let end = data.iter().position(|&b| b == 0)?;
    if end > max_len { return None; }
    let text = std::str::from_utf8(&data[..end]).ok()?;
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
            let control = ctrl_arg.get("v").and_then(|v| v.as_str())?;
            if control.is_empty() { return None; }
            let tail = params_arg.get("v").and_then(|v| v.as_str())?;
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
        _ => crate::byond_ui::decode_reply(kind, data),
    }
}

fn command_line(data: &[u8]) -> Option<serde_json::Value> {
    let text = std::str::from_utf8(data).ok()?;
    let trimmed = text.trim_end_matches(['\r', '\n', '\0']).trim();
    if trimmed.is_empty() { return None; }
    let line: String = trimmed.chars().take(512).collect();
    Some(serde_json::json!({"t": "command", "text": line}))
}

fn translate_output(writer: &mut TcpStream, raw: &str, key: u32, offers: &std::sync::Mutex<ListOffers>) -> io::Result<bool> {
    if raw == CLOSE {
        write_frame(writer, QUIT, &0u16.to_le_bytes(), key)?;
        return Ok(false);
    }
    let Ok(msg) = serde_json::from_str::<serde_json::Value>(raw) else { return Ok(true) };
    if let Some((kind, body)) = crate::byond_ui::encode_display(&msg) {
        if msg["t"] == "prompt" && msg["kind"] == "list" {
            let choices = msg["choices"].as_array().unwrap().iter().map(|value| value.as_str().unwrap_or("").to_owned()).collect();
            offers.lock().unwrap().0.insert(msg["id"].as_u64().unwrap() as u32, (choices, None));
        }
        write_frame(writer, kind, &body, key)?;
        if kind == crate::byond_ui::BROWSE && crate::settings::env_var_os("DMRUN_NATIVE_UI_STATS").is_some() {
            let window = msg["options"].as_str().unwrap_or("").split(';')
                .find_map(|part| part.trim().strip_prefix("window="))
                .filter(|id| id.len() <= 100 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)));
            if let Some(window) = window {
                eprintln!("[native-ui] browse window={window} html_bytes={}", msg["html"].as_str().unwrap_or("").len());
            }
        }
    }
    Ok(true)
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

struct NativeAdmission {
    guest: crate::world::AdmittedGuest,
    hub_verified: bool,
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
    let (reply, decision) = channel();
    events
        .send(NetEvent::CheckNativeLogin {
            conn,
            key: auth.key.clone(),
            cid: auth.computer_id.clone(),
            peer: crate::net::admission::address(Some(stream.peer_addr()?.ip()), None),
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
                        let peer = crate::net::admission::address(Some(stream.peer_addr()?.ip()), None);
                        let bypass_hub = crate::auth::get().is_some_and(|a| a.bypass_hub(peer));
                        let require_hub = crate::auth::get().is_some_and(|a| a.require_hub(peer));
                        if !bypass_hub && (policy.authenticate || require_hub) && !auth.is_guest {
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
                                write_frame(stream, QUIT, &QUIT_AUTH_FAILED.to_le_bytes(), *key)?;
                                return Ok(None);
                            }
                            *expected = next_sequence(*expected);
                            let cert_id = u32::from_le_bytes(cert.data[1..5].try_into().unwrap());
                            let verify = match hub_addr {
                                Some(addr) => crate::byond_auth::verify_certificate_at(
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
                                Ok(crate::byond_auth::HubVerifyResult::Approved(cert_key)) => {
                                    hub_verified = true;
                                    write_frame(stream, CERT_REPLY, &[], *key)?;
                                    // Stock BYOND 516 DreamDaemon & DreamSeeker both advance the
                                    // RUNSUB session key immediately after `S>C 0x0036` using the
                                    // Hub-returned certificate hex string.
                                    *key = crate::byond_auth::rekey_after_cert(*key, &cert_key);
                                }
                                Ok(crate::byond_auth::HubVerifyResult::HubBanned(reason)) => {
                                    eprintln!("[byond-native] hub ban conn={conn} ckey={}: {reason}", auth.ckey);
                                    write_hub_ban(stream, &reason, *key)?;
                                    return Ok(None);
                                }
                                Ok(crate::byond_auth::HubVerifyResult::Rejected(reason)) => {
                                    eprintln!("[byond-native] hub cert rejected conn={conn} ckey={}: {reason}", auth.ckey);
                                    write_frame(stream, QUIT, &QUIT_AUTH_FAILED.to_le_bytes(), *key)?;
                                    return Ok(None);
                                }
                                Err(err) => {
                                    eprintln!("[byond-native] hub cert verify error conn={conn} ckey={}: {err}", auth.ckey);
                                    write_frame(stream, QUIT, &QUIT_AUTH_FAILED.to_le_bytes(), *key)?;
                                    return Ok(None);
                                }
                            }
                        }
                        stream.set_read_timeout(Some(PRE_READY_READ_TIMEOUT))?;
                        send_initial(stream, *key, resources, caps, package_url)?;
                        return Ok(Some(NativeAdmission { guest, hub_verified }));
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
    let mut transfer_started = false;
    let mut requested_slots = 0;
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
            60 if !transfer_started => {
                let batch = resources.transfer(&packet.data)?;
                requested_slots = packet.data.len() / 4;
                write_frame(stream, 159, &batch.offer(), key).map_err(|e| phase_err("resources", e))?;
                transfer_started = true;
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

fn native_session(mut stream: TcpStream, handshake: crate::net::admission::Handshake, conn: u64, events: Sender<NetEvent>, world_name: String, initial_view: Arc<std::sync::RwLock<Arc<Vec<u8>>>>, resources: Arc<Resources>, skin: Arc<EntrySkin>, allow_topic: bool, tick_ms: u32, layout: MapLayout, caps: ClientCapabilities, initial_package: Arc<str>) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    stream.set_write_timeout(Some(Duration::from_secs(15)))?;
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
    let Some(NativeAdmission { guest, hub_verified }) = begin_native_entry(&mut stream, conn, &events, &parsed_auth, version, &mut key, &mut expected, &resources, caps, &initial_package, None)
        .map_err(|e| if e.to_string().starts_with("cert_reply:") { e } else { phase_err("admission", e) })? else {
        return Ok(());
    };
    let link_only = if let Some(auth) = crate::auth::get().filter(|_| !parsed_auth.is_guest) {
        !auth.native_world_access(&parsed_auth.ckey).map_err(|_| invalid("account storage unavailable"))?
    } else { false };
    // Complete BYOND web one-click verification immediately once Hub verification succeeds
    // so browser polling succeeds without waiting for DreamSeeker's resource transfer,
    // while still retaining the fallback-code message to display in-world after READY.
    let auto_verify_enabled =
        crate::settings::env_var("DMRUN_AUTH_AUTO_VERIFY").ok().as_deref() == Some("1");
    let early_auto_verify_attempted = !link_only && hub_verified && auto_verify_enabled;
    let early_auto_verify_msg = if early_auto_verify_attempted {
        crate::auth::get().and_then(|a| a.byond_web_complete_native(&parsed_auth, hub_verified, address))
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
    send_world_entry(&mut stream, key, &world_name, &skin).map_err(|e| phase_err("world_entry", e))?;
    if crate::settings::env_var_os("DMRUN_NATIVE_UI_STATS").is_some() {
        use sha2::{Digest, Sha256};
        eprintln!("[native-ui] skin bytes={} sha256={:x} custom={} map={}",
            skin.definition.len(), Sha256::digest(&skin.definition), skin.custom, skin.map_control.as_deref().unwrap_or(""));
    }
    eprintln!("[byond] native map: static DMI equipment layers, turf grids and movables");

    let (out_tx, out_rx) = crate::net::NativeSender::socket_channel(Arc::new(stream.try_clone()?));
    let catalog = Arc::new(std::sync::Mutex::new(browser_resource::Catalog::new(resources.len())));
    let mut browser_resources = browser_resource::Session::new(catalog.clone(), resources.clone());
    let reply_tx = out_tx.clone();
    let lists = Arc::new(std::sync::Mutex::new(ListOffers::default()));
    let reader_lists = lists.clone();
    let out = WsOut::with_native_catalog(out_tx, catalog);
    stream.set_read_timeout(None)?;
    let mut disconnect_reader = stream.try_clone()?;
    let input_events = events.clone();
    let input_socket = stream.try_clone()?;
    if link_only {
        let message = "A web account owns this game name. To link your own account, enter its .byondlink code here, then reconnect.";
        let _ = out.send(serde_json::json!({"t":"msg","text":message}).to_string());
        drop(out);
    } else {
        if let Some(message) = early_auto_verify_msg.or_else(|| {
            (!early_auto_verify_attempted && auto_verify_enabled)
                .then(|| crate::auth::get().and_then(|a| a.byond_web_complete_native(&parsed_auth, hub_verified, address)))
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
                }
                Ok(packet) if matches!(packet.kind, 60 | 159) => {
                    let event = match packet.kind {
                        60 if packet.data.len() <= 65_535 * 4 => browser_resource::Event::Request(packet.data),
                        159 if packet.data.len() == 13 => browser_resource::Event::Ack(packet.data),
                        _ => break,
                    };
                    if reply_tx.send(crate::net::WsPayload::BrowserResource(event)).is_err() { break; }
                }
                Ok(packet) if packet.kind == 129 => {
                    let bytes = packet.data.split(|&b| b == 0).next().unwrap_or(&[]);
                    let href = String::from_utf8_lossy(bytes);
                    let text = serde_json::json!({ "t": "topic", "href": href }).to_string();
                    if input_events.send(NetEvent::Input { conn, text }).is_err() { break; }
                }
                Ok(packet) => {
                    if let Some(reply) = reader_lists.lock().unwrap().handle(packet.kind, &packet.data) {
                        match reply {
                            crate::net::WsPayload::Native(..) | crate::net::WsPayload::NativeBatch(..) | crate::net::WsPayload::BrowserResource(..) => if reply_tx.send(reply).is_err() { break; },
                            crate::net::WsPayload::Json(text) => if input_events.send(NetEvent::Input { conn, text }).is_err() { break; },
                        }
                        continue;
                    }
                    if let Some(msg) = client_input(packet.kind, &packet.data) {
                        if msg["t"] == "command" {
                            if let Some(message) = crate::auth::get().and_then(|a| a.native_command(
                                msg["text"].as_str()?, &parsed_auth, hub_verified, address)) {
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
    let result = (|| {
        let mut batch_buf = Vec::new();
        while let Ok(item) = out_rx.recv() {
            match item.payload {
                crate::net::WsPayload::Json(raw) => {
                    if !translate_output(&mut stream, &raw, key, &lists)? { break; }
                }
                crate::net::WsPayload::BrowserResource(event) => {
                    for (kind, body) in browser_resources.handle(event)? {
                        write_frame(&mut stream, kind, &body, key)?;
                    }
                }
                // Body bytes were produced by the VM's native encoder; framing,
                // sequence-less s2c layout and RUNSUB live here.
                crate::net::WsPayload::Native(kind, body) => {
                    write_frame(&mut stream, kind, &body, key)?;
                }
                crate::net::WsPayload::NativeBatch(frames) => {
                    write_native_batch(&mut stream, &frames, key, &mut batch_buf)?;
                }
            }
        }
        Ok(())
    })();
    // The cloned reader owns the disconnect event. Wake it even when a
    // write fails or times out while the peer still holds its end open.
    let _ = stream.shutdown(Shutdown::Both);
    result
}

pub fn spawn(bind: std::net::SocketAddr, events: Sender<NetEvent>, next_conn: Arc<AtomicU64>, world_name: String, initial_view: Arc<std::sync::RwLock<Arc<Vec<u8>>>>, resources: Arc<Resources>, skin_source: Option<String>, world_hub: String, allow_topic: bool, tick_ms: u32, layout: MapLayout, caps: ClientCapabilities, initial_package: String) -> anyhow::Result<()> {
    let skin = Arc::new(EntrySkin::new(skin_source, world_hub)?);
    let initial_package: Arc<str> = initial_package.into();
    let listener = TcpListener::bind(bind)?;
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let Some(handshake) = crate::net::admission::handshake() else { continue };
            let conn = next_conn.fetch_add(1, Ordering::Relaxed);
            let events = events.clone();
            let world_name = world_name.clone();
            let resources = resources.clone();
            let initial_view = initial_view.clone();
            let skin = skin.clone();
            let initial_package = initial_package.clone();
            let _ = thread::Builder::new()
                .name("dmrun-byond-session".into())
                .spawn(move || {
                    if let Err(e) = native_session(stream, handshake, conn, events, world_name, initial_view, resources, skin, allow_topic, tick_ms, layout, caps, initial_package) {
                        eprintln!("[byond] native session ended: {e}");
                    }
                });
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let tail = "0402ea01000000436f6d6d616e647300ff9906000004020000";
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
            let NativeAdmission { guest, hub_verified } = guest.unwrap().unwrap();
            assert!(!hub_verified);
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
    fn pre_ready_read_timeout_is_120s_while_cert_reply_stays_60s() {
        use crate::interp::Vm;

        let hwid = [0x34u8; 16];
        let auth_bytes = crate::byond_auth::encode_named_auth("AdWatcher", 88, hwid, "").unwrap();
        let parsed = crate::byond_auth::parse_auth_packet(&auth_bytes, "").unwrap();

        // 1. Non-auth path sets PRE_READY_READ_TIMEOUT (120s).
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
                (res, socket.read_timeout().unwrap())
            });
            let NetEvent::CheckNativeLogin { conn, key, cid, peer: ip, version, reply } =
                requests.recv_timeout(Duration::from_secs(2)).unwrap()
            else {
                panic!()
            };
            vm.check_native_login(conn, key, cid, ip, version, reply);
            vm.tick();
            let (res, timeout) = worker.join().unwrap();
            assert!(res.unwrap().is_some());
            assert_eq!(timeout, Some(PRE_READY_READ_TIMEOUT));
            assert_eq!(timeout, Some(Duration::from_secs(120)));
            let first = read_frame(&mut peer, false, Some(99)).unwrap();
            assert_eq!(first.kind, T_CLIENT_SETTINGS);
        }

        // 2. Auth path uses 60s during CERT_REPLY and switches to PRE_READY_READ_TIMEOUT (120s) before READY.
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
                (res, socket.read_timeout().unwrap())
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
                let (res, timeout) = worker.join().unwrap();
                assert!(res.unwrap().is_none());
                assert_eq!(timeout, Some(CERT_REPLY_READ_TIMEOUT));
                assert_eq!(timeout, Some(Duration::from_secs(60)));
            } else {
                let mut cert_body = [0u8; 5];
                cert_body[1..5].copy_from_slice(&0x1234_5678u32.to_le_bytes());
                let cert_frame = crate::byond_client::encode_client_frame(10, CERT_REPLY, &cert_body, 99).unwrap();
                peer.write_all(&cert_frame).unwrap();
                peer.flush().unwrap();
                let (res, timeout) = worker.join().unwrap();
                hub_server.unwrap().join().unwrap();
                assert!(res.unwrap().is_some());
                assert_eq!(timeout, Some(PRE_READY_READ_TIMEOUT));
                assert_eq!(timeout, Some(Duration::from_secs(120)));
            }
        }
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
}
