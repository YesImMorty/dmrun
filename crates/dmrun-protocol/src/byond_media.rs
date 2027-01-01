//! BYOND 516 native wire codecs for sound (`0x006d`), statpanels (`0x006a`),
//! `flick()` (`0x006c`), `missile()` (`0x0025`), `load_resource()` (`0x00ff`),
//! and `animate()` (`0x00f0`).

use std::collections::BTreeMap;

use serde_json::{json, Value};

pub const MISSILE: u16 = 37;
pub const STATPANELS: u16 = 106;
pub const STAT_TAB: u16 = 107;
pub const FLICK: u16 = 108;
pub const SOUND: u16 = 109;
pub const ANIMATE: u16 = 240;
pub const LOAD_RESOURCE: u16 = 255;
pub const NULL_SLOT: u32 = 0x0000_ffff;

/// DreamDaemon folds a higher channel into this range and sends the real number after SOUND_CHANNEL.
const MIXER_CHANNELS: u16 = 127;
const SOUND_CHANNEL: u8 = 0x10;

fn push_str(out: &mut Vec<u8>, s: &str) {
    out.extend(s.bytes().filter(|&b| b != 0));
    out.push(0);
}

fn read_u8(data: &mut &[u8]) -> Option<u8> {
    let (&b, rest) = data.split_first()?;
    *data = rest;
    Some(b)
}

fn read_u16(data: &mut &[u8]) -> Option<u16> {
    let (head, rest) = data.split_at_checked(2)?;
    *data = rest;
    Some(u16::from_le_bytes([head[0], head[1]]))
}

fn read_u32(data: &mut &[u8]) -> Option<u32> {
    let (head, rest) = data.split_at_checked(4)?;
    *data = rest;
    Some(u32::from_le_bytes(head.try_into().unwrap()))
}

fn read_i32(data: &mut &[u8]) -> Option<i32> {
    read_u32(data).map(|v| v as i32)
}

fn read_f32(data: &mut &[u8]) -> Option<f32> {
    let v = f32::from_le_bytes(read_u32(data)?.to_le_bytes());
    v.is_finite().then_some(v)
}

fn read_cstr(data: &mut &[u8], max_len: usize) -> Option<String> {
    let end = data.iter().take(max_len + 1).position(|&b| b == 0)?;
    let s = crate::byond_ui::decode_byond_text(&data[..end]).into_owned();
    *data = &data[end + 1..];
    Some(s)
}

// ---------------------------------------------------------------------------
// Sound (`109 / 0x006d`)

#[derive(Clone, Debug, PartialEq)]
pub struct SoundPacket {
    pub slot: u32,
    pub repeat: bool,
    pub wait: bool,
    pub channel: u16,
    pub volume: f32,
    pub pan: f32,
    pub frequency: f32,
    pub priority: u8,
    pub status: u8,
    pub environment: i8,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub falloff: f32,
    pub offset: f32,
}

impl Default for SoundPacket {
    fn default() -> Self {
        Self {
            slot: NULL_SLOT,
            repeat: false,
            wait: false,
            channel: 0,
            volume: 100.0,
            pan: 0.0,
            frequency: 0.0,
            priority: 0,
            status: 0,
            environment: -1,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            falloff: 1.0,
            offset: 0.0,
        }
    }
}

fn volume_to_u8(volume: f32) -> u8 {
    let clamped = volume.clamp(0.0, 100.0);
    (clamped * 2.55 + 0.4999).floor().clamp(0.0, 255.0) as u8
}

fn u8_to_volume(byte: u8) -> f32 {
    if byte == 255 {
        100.0
    } else {
        (f32::from(byte) / 2.55 * 100.0).round() / 100.0
    }
}

fn pan_to_u8(pan: f32) -> u8 {
    if pan == 0.0 {
        128
    } else {
        ((pan.clamp(-100.0, 100.0) + 100.0) * 255.0 / 200.0)
            .floor()
            .clamp(0.0, 255.0) as u8
    }
}

fn u8_to_pan(byte: u8) -> f32 {
    if byte == 128 {
        0.0
    } else {
        ((f32::from(byte) * 200.0 / 255.0) - 100.0).round()
    }
}

pub fn encode_sound(pkt: &SoundPacket) -> Vec<u8> {
    let mut out = Vec::with_capacity(39);
    out.extend_from_slice(&pkt.slot.to_le_bytes());
    out.push(u8::from(pkt.repeat));
    out.push(u8::from(pkt.wait));
    let far_channel = pkt.channel > MIXER_CHANNELS;
    out.push(if far_channel { (pkt.channel - 1) % MIXER_CHANNELS + 1 } else { pkt.channel } as u8);
    out.push(volume_to_u8(pkt.volume));
    out.push(0);

    let playback = pkt.pan != 0.0
        || pkt.frequency != 0.0
        || pkt.priority != 0
        || pkt.status != 0
        || pkt.environment != -1;
    let has_pos = pkt.x != 0.0 || pkt.y != 0.0 || pkt.z != 0.0;
    let has_offset = pkt.offset != 0.0;
    let flags = u8::from(playback)
        | u8::from(has_pos) << 1
        | if far_channel { SOUND_CHANNEL } else { 0 }
        | if has_offset { 0x40 } else { 0 };
    if flags == 0 { return out; }
    out.push(flags);
    if playback {
        out.push(pan_to_u8(pkt.pan));
        out.push(0);
        out.extend_from_slice(&pkt.frequency.to_le_bytes());
        out.extend([pkt.priority, pkt.status, pkt.environment as u8]);
    }
    if has_pos {
        for v in [pkt.x, pkt.y, pkt.z, pkt.falloff] { out.extend_from_slice(&v.to_le_bytes()); }
    }
    if far_channel { out.extend_from_slice(&pkt.channel.to_le_bytes()); }
    if has_offset { out.extend_from_slice(&pkt.offset.to_le_bytes()); }
    out
}

pub fn decode_sound(mut body: &[u8]) -> Option<SoundPacket> {
    let slot = read_u32(&mut body)?;
    let repeat = read_u8(&mut body)? != 0;
    let wait = read_u8(&mut body)? != 0;
    let channel = u16::from(read_u8(&mut body)?);
    let volume = u8_to_volume(read_u8(&mut body)?);
    read_u8(&mut body)?;
    let mut pkt = SoundPacket { slot, repeat, wait, channel, volume, ..SoundPacket::default() };
    if !body.is_empty() {
        let flags = read_u8(&mut body)?;
        if flags & 0x01 != 0 {
            pkt.pan = u8_to_pan(read_u8(&mut body)?);
            read_u8(&mut body)?;
            pkt.frequency = read_f32(&mut body)?;
            pkt.priority = read_u8(&mut body)?;
            pkt.status = read_u8(&mut body)?;
            pkt.environment = read_u8(&mut body)? as i8;
        }
        if flags & 0x02 != 0 {
            pkt.x = read_f32(&mut body)?;
            pkt.y = read_f32(&mut body)?;
            pkt.z = read_f32(&mut body)?;
            pkt.falloff = read_f32(&mut body)?;
        }
        if flags & SOUND_CHANNEL != 0 { pkt.channel = read_u16(&mut body)?; }
        if flags & 0x40 != 0 { pkt.offset = read_f32(&mut body)?; }
    }
    body.is_empty().then_some(pkt)
}

pub fn sound_to_json(pkt: &SoundPacket, file: Option<String>) -> Value {
    let mut cue = json!({
        "t": "sound",
        "file": file.unwrap_or_default(),
        "volume": pkt.volume,
        "environment": pkt.environment,
    });
    if pkt.channel != 0 {
        cue["channel"] = json!(pkt.channel);
    }
    if pkt.repeat {
        cue["repeat"] = json!(1);
    }
    if pkt.wait {
        cue["wait"] = json!(1);
    }
    if pkt.frequency != 0.0 {
        cue["frequency"] = json!(pkt.frequency);
    }
    if pkt.pan != 0.0 {
        cue["pan"] = json!(pkt.pan);
    }
    if pkt.priority != 0 {
        cue["priority"] = json!(pkt.priority);
    }
    if pkt.status != 0 {
        cue["status"] = json!(pkt.status);
    }
    if pkt.x != 0.0 {
        cue["x"] = json!(pkt.x);
    }
    if pkt.y != 0.0 {
        cue["y"] = json!(pkt.y);
    }
    if pkt.z != 0.0 {
        cue["z"] = json!(pkt.z);
    }
    if pkt.falloff != 1.0 {
        cue["falloff"] = json!(pkt.falloff);
    }
    if pkt.offset != 0.0 {
        cue["offset"] = json!(pkt.offset);
    }
    cue
}

// ---------------------------------------------------------------------------
// Statpanels (`106 / 0x006a`)

#[derive(Clone, Debug, PartialEq)]
pub enum StatValue {
    Null,
    Number(f32),
    Text(String),
    Atom {
        kind: u8,
        id: u32,
        serial: u16,
        app_id: u32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct StatRow {
    pub label: String,
    pub value: StatValue,
    pub index: u16,
}

pub fn encode_statpanels(tabs: &[String], active_tab: u16, rows: &[StatRow]) -> Vec<u8> {
    encode_statpanels_with_mode(tabs, active_tab, rows, 0x01)
}

pub fn encode_statpanels_with_mode(
    tabs: &[String],
    active_tab: u16,
    rows: &[StatRow],
    mode: u8,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.push(0x06); // tabs + active_tab full sync
    out.push(mode);
    out.extend_from_slice(&(tabs.len().min(u16::MAX as usize) as u16).to_le_bytes());
    for tab in tabs.iter().take(u16::MAX as usize) {
        push_str(&mut out, tab);
    }
    out.extend_from_slice(&active_tab.to_le_bytes());
    out.extend_from_slice(&(rows.len().min(u16::MAX as usize) as u16).to_le_bytes());
    for row in rows.iter().take(u16::MAX as usize) {
        push_str(&mut out, &row.label);
        match &row.value {
            StatValue::Null => out.push(0x00),
            StatValue::Number(n) => {
                out.push(0x2a);
                out.extend_from_slice(&n.to_le_bytes());
            }
            StatValue::Text(s) => {
                out.push(0x06);
                push_str(&mut out, s);
            }
            StatValue::Atom {
                kind,
                id,
                serial,
                app_id,
            } => {
                out.push(*kind);
                out.extend_from_slice(&id.to_le_bytes());
                if matches!(*kind, 2 | 3) {
                    out.extend_from_slice(&serial.to_le_bytes());
                }
                out.extend_from_slice(&app_id.to_le_bytes());
            }
        }
        out.extend_from_slice(&row.index.to_le_bytes());
    }
    out.extend_from_slice(&0u16.to_le_bytes()); // removed_count
    out
}

/// Decode a `C->S kind=107` (`STAT_TAB`) tab selection packet:
/// `[tab_idx: u16 LE][mode: u8][tab_name\0]`.
pub fn decode_stat_tab(mut body: &[u8]) -> Option<(u16, u8, String)> {
    let tab_idx = read_u16(&mut body)?;
    let mode = read_u8(&mut body)?;
    let tab_name = read_cstr(&mut body, 512)?;
    body.is_empty().then_some((tab_idx, mode, tab_name))
}

#[derive(Default, Debug)]
pub struct StatPanelState {
    pub tabs: Vec<String>,
    pub active_tab: u16,
    pub rows: BTreeMap<u16, (String, StatValue)>,
    requested_mode: Option<u8>,
    received_mode: u8,
}

fn format_dm_number(n: f32) -> String {
    if n.fract() == 0.0 && n.abs() < 1e7 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn read_stat_value(body: &mut &[u8]) -> Option<StatValue> {
    Some(match read_u8(body)? {
        0x00 => StatValue::Null,
        0x2a => StatValue::Number(read_f32(body)?),
        0x06 => StatValue::Text(read_cstr(body, 4096)?),
        kind @ 1..=4 => StatValue::Atom {
            kind,
            id: read_u32(body)?,
            serial: if matches!(kind, 2 | 3) { read_u16(body)? } else { 0 },
            app_id: read_u32(body)?,
        },
        _ => return None,
    })
}

impl StatPanelState {
    /// A selection sends the panel index, a nonzero generation byte, and
    /// its name. The response echoes the generation on subsequent row edits.
    pub fn select_tab(&mut self, name: &str) -> Option<Vec<u8>> {
        let index = self.tabs.iter().position(|tab| tab == name)? as u16;
        let mode = self.requested_mode.unwrap_or(self.received_mode);
        let mode = mode.wrapping_add(1).max(1);
        self.requested_mode = Some(mode);
        let mut body = index.to_le_bytes().to_vec();
        body.push(mode);
        push_str(&mut body, name);
        Some(body)
    }

    pub fn click_target(&self, browser_id: u64) -> Option<(u8, u32, &str)> {
        if self.requested_mode.is_some_and(|mode| mode != self.received_mode) {
            return None;
        }
        let index = u16::try_from(browser_id.checked_sub(1)?).ok()?;
        let (_, StatValue::Atom { kind, id, .. }) = self.rows.get(&index)? else {
            return None;
        };
        Some((*kind, *id, self.tabs.get(self.active_tab as usize)?))
    }

    pub fn apply(
        &mut self,
        mut body: &[u8],
        resolve_atom_name: impl Fn(u32) -> Option<String>,
    ) -> Option<Value> {
        let flags = read_u8(&mut body)?;
        let mode = read_u8(&mut body)?;
        if flags & !0x0f != 0 || self.requested_mode.is_some_and(|wanted| mode != wanted) {
            return None;
        }
        if flags & 0x08 != 0 && flags & 0x06 == 0 {
            return None; // Inventory-only edits use a separate row list.
        }
        if flags & 0x01 != 0 {
            read_stat_value(&mut body)?; // Inventory location.
        }
        let tabs = if flags & 0x02 != 0 {
            let count = usize::from(read_u16(&mut body)?);
            Some((0..count).map(|_| read_cstr(&mut body, 512)).collect::<Option<Vec<_>>>()?)
        } else {
            None
        };
        let active_tab = if flags & 0x04 != 0 {
            Some(read_u16(&mut body)?)
        } else {
            None
        };
        if flags & 0x08 != 0 {
            read_stat_value(&mut body)?; // Inventory panel object.
        }
        let line_count = usize::from(read_u16(&mut body)?);
        let mut edits = Vec::with_capacity(line_count.min(64));
        for _ in 0..line_count {
            let label = read_cstr(&mut body, 4096)?;
            let value = read_stat_value(&mut body)?;
            edits.push((read_u16(&mut body)?, (label, value)));
        }
        let removed_count = usize::from(read_u16(&mut body)?);
        if body.len() != removed_count * 2 {
            return None;
        }
        self.received_mode = mode;
        if let Some(tabs) = tabs {
            self.tabs = tabs;
        }
        if let Some(active_tab) = active_tab {
            self.active_tab = active_tab;
            self.rows.clear();
        }
        self.rows.extend(edits);
        for index in body.chunks_exact(2) {
            self.rows.remove(&u16::from_le_bytes(index.try_into().unwrap()));
        }

        let active_name = self.tabs.get(self.active_tab as usize);
        let active_lines: Vec<Value> = self.rows.iter().map(|(&idx, (label, val))| {
            match val {
                StatValue::Null => json!([label, ""]),
                StatValue::Number(n) => json!([label, format_dm_number(*n)]),
                StatValue::Text(s) => json!([label, s]),
                StatValue::Atom { id, app_id, .. } => {
                    let text = resolve_atom_name(*app_id).unwrap_or_else(|| format!("atom#{id}"));
                    let row_id = u64::from(idx) + 1;
                    if self.click_target(row_id).is_some() {
                        json!([label, text, row_id])
                    } else {
                        json!([label, text])
                    }
                }
            }
        }).collect();
        let panels: Vec<Value> = self.tabs.iter().enumerate().map(|(i, name)| {
            if i == self.active_tab as usize {
                json!({ "name": name, "lines": active_lines })
            } else {
                json!({ "name": name, "lines": [] })
            }
        }).collect();

        Some(json!({"t": "statpanels", "active": active_name, "panels": panels}))
    }
}

// ---------------------------------------------------------------------------
// Flick (`108 / 0x006c`)

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlickTarget {
    State {
        state: String,
        atom_kind: u8,
        atom_id: u32,
        icon_slot: u32,
        serial: u16,
    },
    Icon {
        icon_slot: u32,
        atom_kind: u8,
        atom_id: u32,
        serial: u16,
    },
}

pub fn encode_flick(flick: &FlickTarget) -> Vec<u8> {
    let mut out = Vec::with_capacity(20);
    match flick {
        FlickTarget::State {
            state,
            atom_kind,
            atom_id,
            icon_slot,
            serial,
        } => {
            out.push(0x00);
            push_str(&mut out, state);
            out.push(*atom_kind);
            out.extend_from_slice(&atom_id.to_le_bytes());
            out.extend_from_slice(&icon_slot.to_le_bytes());
            out.extend_from_slice(&serial.to_le_bytes());
        }
        FlickTarget::Icon {
            icon_slot,
            atom_kind,
            atom_id,
            serial,
        } => {
            out.push(0x01);
            out.extend_from_slice(&icon_slot.to_le_bytes());
            out.push(*atom_kind);
            out.extend_from_slice(&atom_id.to_le_bytes());
            out.extend_from_slice(&serial.to_le_bytes());
        }
    }
    out
}

pub fn decode_flick(mut body: &[u8]) -> Option<FlickTarget> {
    let kind = read_u8(&mut body)?;
    let flick = match kind {
        0 => {
            let state = read_cstr(&mut body, 512)?;
            let atom_kind = read_u8(&mut body)?;
            let atom_id = read_u32(&mut body)?;
            let icon_slot = read_u32(&mut body)?;
            let serial = read_u16(&mut body)?;
            FlickTarget::State {
                state,
                atom_kind,
                atom_id,
                icon_slot,
                serial,
            }
        }
        1 => {
            let icon_slot = read_u32(&mut body)?;
            let atom_kind = read_u8(&mut body)?;
            let atom_id = read_u32(&mut body)?;
            let serial = read_u16(&mut body)?;
            FlickTarget::Icon {
                icon_slot,
                atom_kind,
                atom_id,
                serial,
            }
        }
        _ => return None,
    };
    if !body.is_empty() {
        return None;
    }
    Some(flick)
}

// ---------------------------------------------------------------------------
// Missile (`37 / 0x0025`)

/// Stock BYOND 516 `missile(Type, Start, End)` packet (`kind = 37`).
///
/// Layout verified against DreamDaemon 516.1689 captures:
/// - `[app_id: u32 LE]` (interned appearance ID from `kind = 38`)
/// - `[start_x: u16 LE][start_y: u16 LE]` (0-based turf coordinates)
/// - `[end_kind: u8]` (`0` = turf/none, `1` = mob, `2` = obj; if nonzero, followed by `[atom_id: u32 LE]`)
/// - `[end_x: u16 LE][end_y: u16 LE]` (0-based turf coordinates)
/// - `[0u32 LE]` (4 zero trailer bytes)
/// - `[start_turf_ref: u32 LE]` (`(1 << 24) | ((sy - 1) * maxx + (sx - 1))`)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissilePacket {
    pub app_id: u32,
    pub start_x: u16,
    pub start_y: u16,
    pub end_atom: Option<(u8, u32)>,
    pub end_x: u16,
    pub end_y: u16,
    pub start_turf_ref: u32,
}

pub fn encode_missile(pkt: &MissilePacket) -> Vec<u8> {
    let mut out = Vec::with_capacity(if pkt.end_atom.is_some() { 25 } else { 21 });
    out.extend_from_slice(&pkt.app_id.to_le_bytes());
    out.extend_from_slice(&pkt.start_x.to_le_bytes());
    out.extend_from_slice(&pkt.start_y.to_le_bytes());
    match pkt.end_atom {
        Some((kind, id)) if kind != 0 => {
            out.push(kind);
            out.extend_from_slice(&id.to_le_bytes());
        }
        _ => out.push(0),
    }
    out.extend_from_slice(&pkt.end_x.to_le_bytes());
    out.extend_from_slice(&pkt.end_y.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&pkt.start_turf_ref.to_le_bytes());
    out
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn decode_missile(mut body: &[u8]) -> Option<MissilePacket> {
    let app_id = read_u32(&mut body)?;
    let start_x = read_u16(&mut body)?;
    let start_y = read_u16(&mut body)?;
    let end_atom = match read_u8(&mut body)? {
        0 => None,
        kind @ (1 | 2) => Some((kind, read_u32(&mut body)?)),
        _ => return None,
    };
    let end_x = read_u16(&mut body)?;
    let end_y = read_u16(&mut body)?;
    let reserved = read_u32(&mut body)?;
    if reserved != 0 {
        return None;
    }
    let start_turf_ref = read_u32(&mut body)?;
    if !body.is_empty() {
        return None;
    }
    Some(MissilePacket {
        app_id,
        start_x,
        start_y,
        end_atom,
        end_x,
        end_y,
        start_turf_ref,
    })
}

// ---------------------------------------------------------------------------
// Load Resource (`255 / 0x00ff`)

/// One entry in a stock BYOND 516 `load_resource()` preload hint (`kind = 255`).
///
/// Layout verified against DreamDaemon 516.1689 captures: repeated 8-byte
/// `[slot: u32 LE][keep_time: i32 LE]` pairs (`0` = default, `-1` = forever).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadResourceEntry {
    pub slot: u32,
    pub keep_time: i32,
}

pub fn encode_load_resource(entries: &[LoadResourceEntry]) -> Vec<u8> {
    let mut out = Vec::with_capacity(entries.len() * 8);
    for entry in entries {
        out.extend_from_slice(&entry.slot.to_le_bytes());
        out.extend_from_slice(&entry.keep_time.to_le_bytes());
    }
    out
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn decode_load_resource(mut body: &[u8]) -> Option<Vec<LoadResourceEntry>> {
    if body.is_empty() || body.len() % 8 != 0 {
        return None;
    }
    let mut entries = Vec::with_capacity(body.len() / 8);
    while !body.is_empty() {
        let slot = read_u32(&mut body)?;
        let keep_time = read_i32(&mut body)?;
        entries.push(LoadResourceEntry { slot, keep_time });
    }
    Some(entries)
}

// ---------------------------------------------------------------------------
// Animate (`240 / 0x00f0`)

#[derive(Clone, Debug, PartialEq)]
pub struct AnimateStep {
    pub from_app: u32,
    pub to_app: u32,
    pub duration_ds: f32,
    pub loops: i32,
    pub easing: u8,
    pub flags: u8,
    /// Present when `flags & 0x80 != 0`.
    pub step_ext: Option<(u16, f32)>,
    /// Relative start in deciseconds for a parallel or sliced sequence.
    pub start_offset_ds: Option<f32>,
    pub chain_tag: u16,
    pub chain_target: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnimateSlice {
    pub duration_ds: f32,
    pub loops: i32,
    pub offset_ds: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnimatePacket {
    pub atom_kind: u8,
    pub atom_id: u32,
    pub serial: u16,
    pub elapsed_ds: f32,
    pub active: u8,
    pub steps: Vec<AnimateStep>,
    pub slice: Option<AnimateSlice>,
}

pub fn encode_animate(pkt: &AnimatePacket) -> Vec<u8> {
    let mut out = Vec::with_capacity(14 + pkt.steps.len() * 28);
    out.push(pkt.atom_kind);
    out.extend_from_slice(&pkt.atom_id.to_le_bytes());
    out.extend_from_slice(&pkt.serial.to_le_bytes());
    out.extend_from_slice(&pkt.elapsed_ds.to_le_bytes());
    out.push(pkt.active);
    let count = pkt.steps.len() as u16 + u16::from(pkt.slice.is_some());
    out.extend_from_slice(&count.to_le_bytes());
    if let Some(slice) = &pkt.slice {
        out.extend_from_slice(&0xffffu32.to_le_bytes());
        out.extend_from_slice(&0xffffu32.to_le_bytes());
        out.extend_from_slice(&slice.duration_ds.to_le_bytes());
        out.extend_from_slice(&slice.loops.to_le_bytes());
        out.extend([0, 8, 0, 0, 0, 0, 0, 0]);
        out.extend_from_slice(&slice.offset_ds.to_le_bytes());
    }
    for s in &pkt.steps {
        out.extend_from_slice(&s.from_app.to_le_bytes());
        out.extend_from_slice(&s.to_app.to_le_bytes());
        out.extend_from_slice(&s.duration_ds.to_le_bytes());
        out.extend_from_slice(&s.loops.to_le_bytes());
        out.push(s.easing);
        out.push(s.flags);
        if s.flags & 0x80 != 0 {
            let (ext_flags, step_elapsed) = s.step_ext.unwrap_or((0x4000, 0.0));
            out.extend_from_slice(&ext_flags.to_le_bytes());
            out.extend_from_slice(&step_elapsed.to_le_bytes());
        }
        if let Some(offset) = s.start_offset_ds {
            out.extend_from_slice(&offset.to_le_bytes());
        }
        out.extend_from_slice(&s.chain_tag.to_le_bytes());
        if let Some(link) = s.chain_target {
            out.extend_from_slice(&link.to_le_bytes());
        }
    }
    out
}

pub fn decode_animate(body: &[u8]) -> Option<AnimatePacket> {
    [LinkLayout::Sequence, LinkLayout::Explicit, LinkLayout::Zero]
        .into_iter().find_map(|layout| decode_animate_layout(body, layout))
}

enum LinkLayout {
    Sequence,
    Explicit,
    Zero,
}

fn decode_animate_layout(mut body: &[u8], layout: LinkLayout) -> Option<AnimatePacket> {
    let atom_kind = read_u8(&mut body)?;
    let atom_id = read_u32(&mut body)?;
    let serial = read_u16(&mut body)?;
    let elapsed_ds = read_f32(&mut body)?;
    let active = read_u8(&mut body)?;
    let count = read_u16(&mut body)? as usize;
    if count > 256 {
        return None;
    }
    let mut steps = Vec::with_capacity(count);
    let mut slice = None;
    for index in 0..count {
        let from_app = read_u32(&mut body)?;
        let to_app = read_u32(&mut body)?;
        let duration_ds = read_f32(&mut body)?;
        let loops = read_i32(&mut body)?;
        let easing = read_u8(&mut body)?;
        let flags = read_u8(&mut body)?;
        if index == 0 && (easing, flags, from_app, to_app) == (0, 8, 0xffff, 0xffff) {
            if read_u16(&mut body)? != 0 || read_u32(&mut body)? != 0 {
                return None;
            }
            slice = Some(AnimateSlice { duration_ds, loops, offset_ds: read_f32(&mut body)? });
            continue;
        }
        let step_ext = if flags & 0x80 != 0 {
            Some((read_u16(&mut body)?, read_f32(&mut body)?))
        } else {
            None
        };
        let slice_root = index == 1 && slice.is_some();
        let start_offset_ds = if flags & 0x04 != 0 || slice_root {
            Some(read_f32(&mut body)?)
        } else {
            None
        };
        let chain_tag = read_u16(&mut body)?;
        // Sequence heads carry their tag link. Continuations can carry a
        // nonzero trailing word even when there is no link to read.
        let has_link = match layout {
            LinkLayout::Sequence => (index == 0 || flags & 0x84 != 0) && !slice_root,
            LinkLayout::Explicit => index + 1 < count || !body.is_empty(),
            LinkLayout::Zero => body.starts_with(&[0; 4]),
        };
        let chain_target = if chain_tag != 0 && has_link {
            Some(read_u32(&mut body)?)
        } else {
            None
        };
        steps.push(AnimateStep {
            from_app,
            to_app,
            duration_ds,
            loops,
            easing,
            flags,
            step_ext,
            start_offset_ds,
            chain_tag,
            chain_target,
        });
    }
    if !body.is_empty() {
        return None;
    }
    Some(AnimatePacket {
        atom_kind,
        atom_id,
        serial,
        elapsed_ds,
        active,
        steps,
        slice,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn sound_matches_stock_516_capture_d_vectors() {
        // #27: src << sound('beep.wav')
        let w27 = hex("01000000000000ff00");
        let p27 = decode_sound(&w27).unwrap();
        assert_eq!(p27, SoundPacket { slot: 1, ..SoundPacket::default() });
        assert_eq!(encode_sound(&p27), w27);

        // #30: rich params (repeat=1, wait=1, ch=5, vol=50, freq=1.5, pan=30, x=2,y=-1,z=3, falloff=2, off=0.1, env=1)
        let w30 = hex("010000000101057f0043a5000000c03f00000100000040000080bf0000404000000040cdcccc3d");
        let p30 = SoundPacket {
            slot: 1,
            repeat: true,
            wait: true,
            channel: 5,
            volume: 50.0,
            pan: 30.0,
            frequency: 1.5,
            priority: 0,
            status: 0,
            environment: 1,
            x: 2.0,
            y: -1.0,
            z: 3.0,
            falloff: 2.0,
            offset: 0.1,
        };
        assert_eq!(encode_sound(&p30), w30);
        let d30 = decode_sound(&w30).unwrap();
        assert_eq!(d30.slot, 1);
        assert_eq!(d30.channel, 5);
        assert!((d30.frequency - 1.5).abs() < 1e-6);
        assert!((d30.offset - 0.1).abs() < 1e-6);
        assert_eq!(d30.environment, 1);

        // #32: SOUND_UPDATE (ch=5, vol=25, status=16)
        let w32 = hex("ffff00000000054000018000000000000010ff");
        let p32 = SoundPacket {
            slot: NULL_SLOT,
            channel: 5,
            volume: 25.0,
            status: 16,
            ..SoundPacket::default()
        };
        assert_eq!(encode_sound(&p32), w32);
        assert_eq!(decode_sound(&w32).unwrap().status, 16);

        // #34: stop ch 5
        let w34 = hex("ffff0000000005ff00");
        assert_eq!(
            encode_sound(&SoundPacket { channel: 5, ..SoundPacket::default() }),
            w34
        );

        // #36: stop all
        let w36 = hex("ffff0000000000ff00");
        assert_eq!(encode_sound(&SoundPacket::default()), w36);

        // #38: SOUND_STREAM (slot=1, ch=7, vol=80, status=4)
        let w38 = hex("01000000000007cc00018000000000000004ff");
        let p38 = SoundPacket {
            slot: 1,
            channel: 7,
            volume: 80.0,
            status: 4,
            ..SoundPacket::default()
        };
        assert_eq!(encode_sound(&p38), w38);
        let j38 = sound_to_json(&decode_sound(&w38).unwrap(), Some("beep.wav".into()));
        assert_eq!(j38["channel"], 7);
        assert_eq!(j38["status"], 4);
    }

    // DreamDaemon 516.1689. A fold to 1..=127 keeps the last byte in the client's mixer range.
    #[test]
    fn sounds_on_high_channels_carry_the_real_number_after_the_other_fields() {
        let on = |channel| SoundPacket { slot: 0, channel, ..SoundPacket::default() };
        let near = |channel| SoundPacket { volume: 60.0, ..on(channel) };
        for (packet, stock) in [
            (on(127), "0000000000007fff00"),
            (on(128), "00000000000001ff00108000"),
            (on(254), "0000000000007fff0010fe00"),
            (on(255), "00000000000001ff0010ff00"),
            (on(300), "0000000000002eff00102c01"),
            (on(1017), "00000000000001ff0010f903"),
            (on(1024), "00000000000008ff00100004"),
            (SoundPacket { slot: NULL_SLOT, ..on(1017) }, "ffff0000000001ff0010f903"),
            (SoundPacket { frequency: 32000.0, ..near(1017) }, "0000000000000199001180000000fa460000fff903"),
            (SoundPacket { x: 1.0, ..near(1017) }, "000000000000019900120000803f00000000000000000000803ff903"),
            (SoundPacket { priority: 200, ..near(5) }, "00000000000005990001800000000000c800ff"),
            (SoundPacket { offset: 2.5, ..near(1017) }, "00000000000001990050f90300002040"),
            (SoundPacket { x: 3.0, y: 1.0, z: -2.0, falloff: 4.0, environment: 2, frequency: 0.9, ..near(1017) },
             "0000000000000199001380006666663f000002000040400000803f000000c000008040f903"),
        ] {
            assert_eq!(encode_sound(&packet), hex(stock), "{packet:?}");
            assert_eq!(decode_sound(&hex(stock)).unwrap(), packet);
        }
        // Falloff means nothing without a position.
        assert_eq!(encode_sound(&SoundPacket { falloff: 4.0, ..near(5) }), hex("000000000000059900"));
    }

    #[test]
    fn browser_sound_preserves_environment_and_spatial_parameters() {
        let pkt = SoundPacket { environment: 0, priority: 200, x: 2.0, z: -4.5, falloff: 2.0, ..SoundPacket::default() };
        let decoded = decode_sound(&encode_sound(&pkt)).unwrap();
        let msg = sound_to_json(&decoded, Some("session/sounds/probe.wav".into()));
        assert_eq!(msg["environment"], 0);
        assert_eq!(msg["priority"], 200);
        assert_eq!(msg["x"], 2.0);
        assert_eq!(msg["z"], -4.5);
        assert_eq!(msg["falloff"], 2.0);
        let def = sound_to_json(&SoundPacket::default(), None);
        assert_eq!(def["environment"], -1);
        assert!(def.get("priority").is_none());
    }

    #[test]
    fn stock_combined_stat_sync_and_tab_change() {
        // Stock 516.1689 combines inventory metadata with the first tab sync.
        let initial = hex("0f0103000000000100040000000200537461747573004765617200000001300000000000000005004850002a0000c842000000020000000002000500000001004d6f62000300000000010004000000020054757266000131000000000000000300417265610004000000000100000004000000");
        let mut state = StatPanelState::default();
        let message = state.apply(&initial, |_| Some("target".into())).unwrap();
        assert_eq!(message["active"], "Status");
        assert_eq!(message["panels"][0]["lines"], json!([
            ["HP", "100"], ["", "target", 2], ["Mob", "target", 3],
            ["Turf", "target", 4], ["Area", "target", 5]
        ]));
        assert_eq!(state.click_target(2), Some((2, 0, "Status")));
        assert_eq!(state.click_target(3), Some((3, 0, "Status")));
        assert_eq!(state.click_target(4), Some((1, 49, "Status")));
        assert_eq!(state.click_target(5), Some((4, 0, "Status")));
        assert_eq!(state.click_target(1), None);
        assert_eq!(state.select_tab("missing"), None);
        assert_eq!(state.select_tab("Gear").as_deref(), Some(b"\x01\0\x02Gear\0".as_slice()));
        assert_eq!(state.click_target(2), None);
        assert!(state.apply(&initial, |_| None).is_none());

        let response = hex("0402010001005461620006476561720000000000");
        assert!(state.apply(&response[..response.len() - 1], |_| None).is_none());
        assert_eq!(state.active_tab, 0);
        let gear = state.apply(&response, |_| None).unwrap();
        assert_eq!(gear["active"], "Gear");
        assert_eq!(gear["panels"][1]["lines"], json!([["Tab", "Gear"]]));
        assert_eq!(state.select_tab("Status").as_deref(), Some(b"\0\0\x03Status\0".as_slice()));
    }

    #[test]
    fn statpanels_match_stock_516_capture_d_vectors() {
        let mut st = StatPanelState::default();
        // #28 inventory panel ignored cleanly
        let w28 = hex("0901030000000001000400000001700000000000000000000000");
        assert!(st.apply(&w28, |_| None).is_none());

        // #40 full replace with Status tab + 3 rows
        let w40 = hex("06010100537461747573000000030048503a002a0000c84200004e616d653a00064865726f00010000020000000002000600000002000000");
        let j40 = st.apply(&w40, |id| (id == 6).then(|| "ProbeObj".into())).unwrap();
        assert_eq!(j40["active"], "Status");
        assert_eq!(j40["panels"][0]["lines"][0], json!(["HP:", "100"]));
        assert_eq!(j40["panels"][0]["lines"][1], json!(["Name:", "Hero"]));
        assert_eq!(j40["panels"][0]["lines"][2], json!(["", "ProbeObj", 3]));
        assert_eq!(
            encode_statpanels(
                &["Status".into()],
                0,
                &[
                    StatRow { label: "HP:".into(), value: StatValue::Number(100.0), index: 0 },
                    StatRow { label: "Name:".into(), value: StatValue::Text("Hero".into()), index: 1 },
                    StatRow {
                        label: String::new(),
                        value: StatValue::Atom { kind: 2, id: 0, serial: 2, app_id: 6 },
                        index: 2,
                    },
                ],
            ),
            w40
        );

        // #42 add Gear tab & update HP row in place
        let w42 = hex("02010200537461747573004765617200010048503a002a0000be4200000000");
        let j42 = st.apply(&w42, |id| (id == 6).then(|| "ProbeObj".into())).unwrap();
        assert_eq!(j42["active"], "Status");
        assert_eq!(j42["panels"].as_array().unwrap().len(), 2);
        assert_eq!(j42["panels"][0]["lines"][0], json!(["HP:", "95"]));
        assert_eq!(j42["panels"][0]["lines"][1], json!(["Name:", "Hero"]));

        // #44 switch active tab to Gear
        let w44 = hex("040101000200536c6f743a000648656c6d000000436f756e743a002a0000404001000000");
        let j44 = st.apply(&w44, |_| None).unwrap();
        assert_eq!(j44["active"], "Gear");
        assert_eq!(j44["panels"][1]["lines"][0], json!(["Slot:", "Helm"]));
        assert_eq!(j44["panels"][1]["lines"][1], json!(["Count:", "3"]));

        // #48 empty clear
        let w48 = hex("06010000000000000000");
        assert_eq!(encode_statpanels(&[], 0, &[]), w48);
    }

    #[test]
    fn flick_matches_stock_516_capture_d_vectors() {
        let w47 = hex("00626f6479000200000000000000000200");
        let f47 = decode_flick(&w47).unwrap();
        assert_eq!(
            f47,
            FlickTarget::State {
                state: "body".into(),
                atom_kind: 2,
                atom_id: 0,
                icon_slot: 0,
                serial: 2,
            }
        );
        assert_eq!(encode_flick(&f47), w47);

        let w53 = hex("010000000002000000000200");
        let f53 = decode_flick(&w53).unwrap();
        assert_eq!(
            f53,
            FlickTarget::Icon {
                icon_slot: 0,
                atom_kind: 2,
                atom_id: 0,
                serial: 2,
            }
        );
        assert_eq!(encode_flick(&f53), w53);
    }

    #[test]
    fn stock_animation_has_relative_sequence_starts_and_a_slice() {
        let delayed = hex("020000000002000000a04001020006000000080000000000a0410200000000000100000000000800000006000000000020410100000000002c22");
        let packet = decode_animate(&delayed).unwrap();
        assert_eq!(packet.elapsed_ds, 5.0);
        assert_eq!(packet.steps[0].loops, 2);
        assert_eq!(encode_animate(&packet), delayed);

        let parallel = hex(concat!(
            "020000000002000000000001040006000000080000000000a041020000000000010000000000",
            "0800000006000000000020410100000000002c22",
            "06000000090000000000204101000000000400004040020000000000",
            "0900000006000000000020410100000000006178"
        ));
        let packet = decode_animate(&parallel).unwrap();
        assert_eq!(packet.steps[1].chain_target, None);
        assert_eq!(packet.steps[2].start_offset_ds, Some(3.0));
        assert_eq!(packet.steps[2].to_app, 9);
        assert_eq!(encode_animate(&packet), parallel);

        let sliced = hex(concat!(
            "0201000000030000000000010300ffff0000ffff00000000004102000000000800000000000000008040",
            "070000000c00000000002041030000000000000040c005000c00000007000000000020410100000000000000"
        ));
        let packet = decode_animate(&sliced).unwrap();
        assert_eq!(packet.slice, Some(AnimateSlice { duration_ds: 8.0, loops: 2, offset_ds: 4.0 }));
        assert_eq!(packet.steps[0].start_offset_ds, Some(-3.0));
        assert_eq!(encode_animate(&packet), sliced);
    }

    #[test]
    fn wide_server_animation_can_omit_a_nonzero_chain_link() {
        let bytes = hex(concat!(
            "02687805007bb4000000bf01030020ae02004aad0200000080400100000000004a5000000000",
            "4aad0200c09702000000d0400100000042004950",
            "c0970200c09702000000803f010000000080004000000000565000000000"
        ));
        let packet = decode_animate(&bytes).unwrap();
        assert_eq!(packet.atom_kind, 2);
        assert_eq!(packet.steps.len(), 3);
        assert_eq!(packet.steps[1].chain_tag, 0x5049);
        assert_eq!(packet.steps[1].to_app, packet.steps[2].from_app);
        assert!(decode_animate(&bytes[..bytes.len() - 2]).is_none());
    }

    #[test]
    fn animate_matches_stock_516_capture_d_vectors() {
        for raw in [
            "0200000000020000000000010100060000000700000000002041010000000000010000000000",
            "02000000000200000040c001030006000000070000000000204101000000000001000000000007000000090000000000a04002000000418000400000000002000000000009000000070000000000a0400100000000000000",
            "020000000002000000c0c001040006000000070000000000204101000000000001000000000007000000090000000000a0400200000041800040000040c002000000000009000000070000000000a0400100000000000000070000000b0000000000c04001000000000400000000030000000000",
        ] {
            let wire = hex(raw);
            let pkt = decode_animate(&wire).unwrap();
            assert_eq!(encode_animate(&pkt), wire);
        }
    }

    // DreamDaemon 516.1689: ids 0 to 4 on their fourth use, facing north, west, east and south.
    #[test]
    fn stock_animations_flicks_and_stat_rows_name_a_target_by_serial() {
        for (raw, target) in [
            ("0301000000220000000000010200380000003f0000000000a040ffffffff00001000000000003f000000380000000000a0400100000000000000", (3, 1, 34)),
            ("0302000000200000000000010200360000003d0000000000a040ffffffff00000e00000000003d000000360000000000a0400100000000002323", (3, 2, 32)),
            ("02020000001d0000000000010200330000003a0000000000a040ffffffff00000b00000000003a000000330000000000a040010000000000a086", (2, 2, 29)),
            ("03040000001c000000000001020031000000390000000000a040ffffffff00000a000000000039000000310000000000a0400100000000006522", (3, 4, 28)),
            ("0304000000090000000000010000", (3, 4, 9)),
        ] {
            let p = decode_animate(&hex(raw)).unwrap();
            assert_eq!((p.atom_kind, p.atom_id, p.serial), target);
        }

        let state = |atom_kind, atom_id, serial| FlickTarget::State { state: "badge".into(), atom_kind, atom_id, icon_slot: 0, serial };
        for (raw, flick) in [
            ("006261646765000001000000000000002200", state(0, 1, 34)),
            ("006261646765000201000000000000001f00", state(2, 1, 31)),
            ("010000000000040000000900", FlickTarget::Icon { icon_slot: 0, atom_kind: 0, atom_id: 4, serial: 9 }),
        ] {
            assert_eq!(encode_flick(&flick), hex(raw));
            assert_eq!(decode_flick(&hex(raw)), Some(flick));
        }

        let rows = [(2, 3, 27, 42), (3, 4, 28, 49), (2, 2, 29, 51), (3, 3, 30, 52), (2, 1, 31, 53), (3, 2, 32, 54), (2, 0, 33, 55), (3, 1, 34, 56)];
        let rows: Vec<_> = rows.into_iter().zip(0..).map(|((kind, id, serial, app_id), index)| StatRow {
            label: "row".into(), value: StatValue::Atom { kind, id, serial, app_id }, index,
        }).collect();
        assert_eq!(encode_statpanels(&[String::new()], 0, &rows), hex(concat!(
            "060101000000000800726f770002030000001b002a0000000000726f770003040000001c00310000000100",
            "726f770002020000001d00330000000200726f770003030000001e00340000000300726f770002010000001f00350000000400",
            "726f770003020000002000360000000500726f770002000000002100370000000600726f7700030100000022003800000007000000"
        )));
    }

    #[test]
    fn missile_matches_stock_516_1689_captures() {
        // Turf-to-turf (2,3,1) -> (6,5,1) on 8x8 map (turf #17 => 0x01000011).
        let turf_wire = hex("050000000100020000050004000000000011000001");
        let turf_pkt = decode_missile(&turf_wire).unwrap();
        assert_eq!(
            turf_pkt,
            MissilePacket {
                app_id: 5,
                start_x: 1,
                start_y: 2,
                end_atom: None,
                end_x: 5,
                end_y: 4,
                start_turf_ref: 0x0100_0011,
            }
        );
        assert_eq!(encode_missile(&turf_pkt), turf_wire);

        // Obj-to-obj A(2,2,1) -> B(5,6,1) id=1 on 8x8 map (turf #9 => 0x01000009).
        let obj_wire = hex("05000000010001000201000000040005000000000009000001");
        let obj_pkt = decode_missile(&obj_wire).unwrap();
        assert_eq!(
            obj_pkt,
            MissilePacket {
                app_id: 5,
                start_x: 1,
                start_y: 1,
                end_atom: Some((2, 1)),
                end_x: 4,
                end_y: 5,
                start_turf_ref: 0x0100_0009,
            }
        );
        assert_eq!(encode_missile(&obj_pkt), obj_wire);

        // Obj (18,23,1) -> mob 3 at (19,19,1), then mob (18,19,1) -> obj 2 at (19,23,1).
        for (raw, target) in [
            ("400000001100160001030000001200120000000000f1060001", (1, 3)),
            ("400000001100120002020000001200160000000000b1050001", (2, 2)),
        ] {
            assert_eq!(decode_missile(&hex(raw)).unwrap().end_atom, Some(target));
        }
        assert!(decode_missile(&turf_wire[..turf_wire.len() - 1]).is_none());
    }

    #[test]
    fn load_resource_matches_stock_516_1689_captures() {
        // Single resource with keep_time = 600s and -1 (forever).
        let w600 = hex("0000000058020000");
        assert_eq!(
            decode_load_resource(&w600),
            Some(vec![LoadResourceEntry { slot: 0, keep_time: 600 }])
        );
        assert_eq!(encode_load_resource(&[LoadResourceEntry { slot: 0, keep_time: 600 }]), w600);

        let wneg = hex("00000000ffffffff");
        assert_eq!(
            decode_load_resource(&wneg),
            Some(vec![LoadResourceEntry { slot: 0, keep_time: -1 }])
        );
        assert_eq!(encode_load_resource(&[LoadResourceEntry { slot: 0, keep_time: -1 }]), wneg);

        // Multi-resource preload frame from DreamDaemon 516.1689.
        let wmulti = hex("000000000000000000000000780000000000000078000000");
        let decoded = decode_load_resource(&wmulti).unwrap();
        assert_eq!(
            decoded,
            vec![
                LoadResourceEntry { slot: 0, keep_time: 0 },
                LoadResourceEntry { slot: 0, keep_time: 120 },
                LoadResourceEntry { slot: 0, keep_time: 120 },
            ]
        );
        assert_eq!(encode_load_resource(&decoded), wmulti);
        assert!(decode_load_resource(&[]).is_none());
        assert!(decode_load_resource(&[0; 7]).is_none());
    }

    #[test]
    fn stat_tab_decode_and_mode_echo_round_trip() {
        let mut st = StatPanelState::default();
        let initial = encode_statpanels_with_mode(
            &["Status".into(), "Gear".into()],
            0,
            &[StatRow { label: "HP".into(), value: StatValue::Number(100.0), index: 0 }],
            1,
        );
        assert_eq!(st.apply(&initial, |_| None).unwrap()["active"], "Status");

        let req = st.select_tab("Gear").unwrap();
        let (tab_idx, mode, tab_name) = decode_stat_tab(&req).unwrap();
        assert_eq!((tab_idx, mode, tab_name.as_str()), (1, 2, "Gear"));

        // Stale mode=1 is rejected by StatPanelState once mode=2 was requested.
        let stale = encode_statpanels(&["Status".into(), "Gear".into()], 1, &[]);
        assert!(st.apply(&stale, |_| None).is_none());

        // Echoing mode=2 is accepted and switches active tab.
        let reply = encode_statpanels_with_mode(
            &["Status".into(), "Gear".into()],
            1,
            &[StatRow { label: "Item".into(), value: StatValue::Text("Wrench".into()), index: 0 }],
            mode,
        );
        let applied = st.apply(&reply, |_| None).unwrap();
        assert_eq!(applied["active"], "Gear");
        assert_eq!(applied["panels"][1]["lines"], json!([["Item", "Wrench"]]));

        // CP1252 tab name decodes cleanly; truncated/trailing bytes are rejected.
        assert_eq!(
            decode_stat_tab(&[0, 0, 5, b'c', b'a', b'f', 0xe9, 0]),
            Some((0, 5, "café".into()))
        );
        assert_eq!(decode_stat_tab(&[0, 0, 5, b'a']), None);
        assert_eq!(decode_stat_tab(&[0, 0, 5, b'a', 0, 0xff]), None);
    }
}
