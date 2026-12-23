//! Canonical `DMRB` v1 compact binary view protocol codec.
//!
//! Byte-for-byte compatible with `crates/dmrun-protocol/src/binary_view.rs` and
//! `server/src/world/view/binary_wire.rs`:
//! - Fixed 38-byte uncompressed Little-Endian header (`magic`, `version`, `flags`,
//!   `seq`, `eye_x/y/z`, `view_w/h`, `icon_w/h`, `world_time`, `tick_lag`)
//! - Optional `u32 LE` uncompressed body length + raw DEFLATE body when
//!   `DMRB_FLAG_COMPRESSED_DEFLATE` (`0x10`) is set
//! - Body sections in canonical order:
//!   1. Frame-local deduplicated UTF-8 string pool (`0` = `""`, `k >= 1` = `pool[k - 1]`)
//!   2. Upfront layer table definitions (`slot: u16 LE`, `BinaryApp`)
//!   3. Upfront appearance table definitions (`slot: u16 LE`, `BinaryApp`)
//!   4. Bitmask-packed sparse atom rows (relative `i8` coords / wide `var_i32`)
//!   5. Compact pose deltas (iff `DMRB_FLAG_HAS_POSES`)
//!   6. Atom order (iff `DMRB_FLAG_DELTA`, bit-tagged RLE runs or explicit IDs)
//!   7. Screen HUD rows + delta screen order (iff `DMRB_FLAG_HAS_SCREEN`)
//!   8. Extras (`extras_mask: u16 LE`, eye/sight/fog/edge/moveTrace/cz/ac)

use crate::protocol::delta::{
    APPEARANCE_SLOT_CAPACITY, DecodedView, LAYER_SLOT_CAPACITY, ViewAppearances,
};
use crate::protocol::types::{
    AnimTrack, App, AppearanceFilter, AtomRow, OrderRun, PoseDelta, ScreenObjRow, WireColor,
    WireColorEntry,
};
use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::Arc;

/// 4-byte wire magic identifying a DMRun Compact Binary View (`DMRB`) frame.
pub const DMRB_MAGIC: [u8; 4] = *b"DMRB";
/// Current supported DMRB wire format version.
pub const DMRB_VERSION: u8 = 1;
/// Fixed uncompressed DMRB v1 header length in bytes.
pub const DMRB_HEADER_LEN: usize = 38;

/// Canonical frame flag: full snapshot frame (resets 1024 app & 2048 layer slot tables).
pub const DMRB_FLAG_FULL: u8 = 1 << 0;
/// Canonical frame flag: incremental delta frame referencing previous view state.
pub const DMRB_FLAG_DELTA: u8 = 1 << 1;
/// Canonical frame flag: compact pose-delta section is present.
pub const DMRB_FLAG_HAS_POSES: u8 = 1 << 2;
/// Canonical frame flag: delta atom/screen orders use bit-tagged RLE copy runs.
pub const DMRB_FLAG_HAS_ORDER_RUNS: u8 = 1 << 3;
/// Canonical frame flag: body after 38-byte header is `u32 LE` uncompressed length + raw DEFLATE.
pub const DMRB_FLAG_COMPRESSED_DEFLATE: u8 = 1 << 4;
/// Canonical frame flag: render pipeline (lighting/plane-master graph) is enabled.
pub const DMRB_FLAG_PIPELINE: u8 = 1 << 5;
/// Canonical frame flag: optional extras section (`eyeId`/`mobId`/`sightShade`/etc.) is present.
pub const DMRB_FLAG_HAS_EXTRAS: u8 = 1 << 6;
/// Canonical frame flag: screen HUD rows and/or screen order section is present.
pub const DMRB_FLAG_HAS_SCREEN: u8 = 1 << 7;

// Backwards-compatible aliases kept for callers referencing the earlier constant names.
pub const DMRB_FLAG_DEFLATE: u8 = DMRB_FLAG_COMPRESSED_DEFLATE;
pub const DMRB_FLAG_RESET_CACHE: u8 = DMRB_FLAG_FULL;
pub const DMRB_FLAG_HAS_SIGHT: u8 = DMRB_FLAG_HAS_EXTRAS;
pub const DMRB_FLAG_HAS_EYE: u8 = DMRB_FLAG_HAS_EXTRAS;
pub const DMRB_FLAG_HAS_CLOCK: u8 = 0;
pub const DMRB_FLAG_HAS_STRING_TABLE: u8 = 0;

/// Maximum permitted uncompressed DMRB body size (16 MiB, matching `dmrun-protocol`).
pub const MAX_DMRB_PAYLOAD_BYTES: usize = 16 << 20;
const MAX_STRINGS: usize = 131_072;
const MAX_DEFS: usize = 8192;
const MAX_ROWS: usize = 262_144;
const MAX_LAYERS_PER_APP: usize = 2048;
const MAX_APP_DEPTH: u8 = 16;

// Core 12-slot appearance presence bits (`u16`).
const APP_ICON: u16 = 1 << 0;
const APP_STATE: u16 = 1 << 1;
const APP_DIR: u16 = 1 << 2;
const APP_LAYER: u16 = 1 << 3;
const APP_PLANE: u16 = 1 << 4;
const APP_PIXEL_X_INT: u16 = 1 << 5;
const APP_PIXEL_Y_INT: u16 = 1 << 6;
const APP_ALPHA_U8: u16 = 1 << 7;
const APP_COLOR: u16 = 1 << 8;
const APP_FLAGS: u16 = 1 << 9;
const APP_BLEND: u16 = 1 << 10;
const APP_LAYERS: u16 = 1 << 11;
const APP_HAS_EXT: u16 = 1 << 12;

// Extended appearance presence bits (`u16`).
const EXT_STEP: u16 = 1 << 0;
const EXT_PIXEL_X_F32: u16 = 1 << 1;
const EXT_PIXEL_Y_F32: u16 = 1 << 2;
const EXT_PIXEL_W: u16 = 1 << 3;
const EXT_PIXEL_Z: u16 = 1 << 4;
const EXT_ALPHA_F32: u16 = 1 << 5;
const EXT_RENDER_SOURCE: u16 = 1 << 6;
const EXT_RENDER_TARGET: u16 = 1 << 7;
const EXT_TRANSFORM: u16 = 1 << 8;
const EXT_MOUSE_OPACITY: u16 = 1 << 9;
const EXT_MAPTEXT: u16 = 1 << 10;
const EXT_MAPTEXT_BOX: u16 = 1 << 11;
const EXT_SURFACE: u16 = 1 << 12;
const EXT_OID: u16 = 1 << 13;
const EXT_VI: u16 = 1 << 14;
const EXT_COMPLEX: u16 = 1 << 15;

// Sub-mask for complex JSON tail fields (`u8`).
const COMPLEX_FILTERS: u8 = 1 << 0;
const COMPLEX_ANIM_TRACKS: u8 = 1 << 1;
const COMPLEX_ANIM_SLICE: u8 = 1 << 2;
const COMPLEX_PARTICLES: u8 = 1 << 3;
const COMPLEX_EXTRA: u8 = 1 << 4;

// Atom row bitmask (`u8`).
const ATOM_RANK_MASK: u8 = 0x03;
const ATOM_HAS_NAME: u8 = 1 << 2;
const ATOM_APP_MODE_SHIFT: u8 = 3;
const ATOM_APP_MODE_MASK: u8 = 0x03 << ATOM_APP_MODE_SHIFT;
const ATOM_HAS_GLIDE: u8 = 1 << 5;
const ATOM_IS_IMAGE: u8 = 1 << 6;
const ATOM_COORD_WIDE: u8 = 1 << 7;

// Screen row bitmask (`u8`).
const SCREEN_HAS_LOC: u8 = 1 << 0;
const SCREEN_HAS_NAME: u8 = 1 << 1;
const SCREEN_APP_MODE_SHIFT: u8 = 2;
const SCREEN_APP_MODE_MASK: u8 = 0x03 << SCREEN_APP_MODE_SHIFT;

// Pose delta bitmask (`u8`).
const POSE_DIR_MASK: u8 = 0x0F;
const POSE_HAS_STEP: u8 = 1 << 4;
const POSE_HAS_GLIDE: u8 = 1 << 5;
const POSE_COORD_WIDE: u8 = 1 << 6;
const POSE_DIR_WIDE: u8 = 1 << 7;

// Extras bitmask (`u16`).
const EXTRA_MOB_ID: u16 = 1 << 0;
const EXTRA_EYE_ID: u16 = 1 << 1;
const EXTRA_EYE_MOUNT: u16 = 1 << 2;
const EXTRA_EYE_STEP: u16 = 1 << 3;
const EXTRA_EYE_GLIDE: u16 = 1 << 4;
const EXTRA_SIGHT_FLAGS: u16 = 1 << 5;
const EXTRA_SIGHT_SHADE: u16 = 1 << 6;
const EXTRA_SIGHT_OPAQUE: u16 = 1 << 7;
const EXTRA_EDGE_GUARD: u16 = 1 << 8;
const EXTRA_EDGE_FORGET: u16 = 1 << 9;
const EXTRA_MOVE_TRACE: u16 = 1 << 10;
const EXTRA_CZ_PRESENT: u16 = 1 << 11;
const EXTRA_AC_PRESENT: u16 = 1 << 12;
const EXTRA_EYE_PIXEL: u16 = 1 << 13;
const EXTRA_CLIENT_ANIM: u16 = 1 << 14;
const EXTRA_SIGHT_TURF_OPAQUE: u16 = 1 << 15;
const MAX_CLIENT_ANIM_BYTES: usize = 65_536;

/// Fixed 38-byte `DMRB` v1 header metadata.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DmrbHeader {
    pub seq: u32,
    pub is_delta: bool,
    pub pipeline: bool,
    pub eye_x: i32,
    pub eye_y: i32,
    pub eye_z: i32,
    pub view_w: u16,
    pub view_h: u16,
    pub icon_w: u16,
    pub icon_h: u16,
    pub world_time: Option<f32>,
    pub tick_lag: f32,
}

impl DmrbHeader {
    #[inline]
    pub fn rx(&self) -> i32 {
        i32::from(self.view_w.saturating_sub(1) / 2)
    }

    #[inline]
    pub fn ry(&self) -> i32 {
        i32::from(self.view_h.saturating_sub(1) / 2)
    }
}

/// Returns `true` when raw binary WebSocket bytes start with the `DMRB` magic header.
///
/// Unambiguous even on `compress=deflate` sockets because a 4-byte BE length header
/// starting with `b"DMRB"` (`0x444D5242` ≈ 1.14 GiB) exceeds the 64 MiB frame cap.
pub fn is_dmrb_frame(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && bytes[..4] == DMRB_MAGIC
}

/// Return the uncompressed byte length of a `DMRB` v1 packet for traffic telemetry.
pub fn dmrb_inflated_len(bytes: &[u8]) -> usize {
    if bytes.len() >= DMRB_HEADER_LEN + 4
        && bytes[..4] == DMRB_MAGIC
        && (bytes[5] & DMRB_FLAG_COMPRESSED_DEFLATE) != 0
    {
        let body_len = u32::from_le_bytes([
            bytes[DMRB_HEADER_LEN],
            bytes[DMRB_HEADER_LEN + 1],
            bytes[DMRB_HEADER_LEN + 2],
            bytes[DMRB_HEADER_LEN + 3],
        ]) as usize;
        DMRB_HEADER_LEN.saturating_add(body_len)
    } else {
        bytes.len()
    }
}

/// Inspect the uncompressed 38-byte `DMRB` v1 header without decoding or inflating the body.
pub fn peek_dmrb_header(bytes: &[u8]) -> Result<(DmrbHeader, u8), String> {
    if bytes.len() < DMRB_HEADER_LEN {
        return Err(format!(
            "DMRB packet too short ({} < {DMRB_HEADER_LEN})",
            bytes.len()
        ));
    }
    if bytes[0..4] != DMRB_MAGIC {
        return Err(format!("invalid DMRB magic {:?}", &bytes[0..4]));
    }
    let version = bytes[4];
    if version != DMRB_VERSION {
        return Err(format!(
            "unsupported DMRB version {version} (expected {DMRB_VERSION})"
        ));
    }
    let flags = bytes[5];
    let is_full = (flags & DMRB_FLAG_FULL) != 0;
    let is_delta = (flags & DMRB_FLAG_DELTA) != 0;
    if !(is_full ^ is_delta) {
        return Err(format!(
            "DMRB flags must set exactly one of FULL or DELTA (got {flags:#04x})"
        ));
    }
    let mut cur = Cursor::new(bytes);
    cur.pos = 6;
    let seq = cur.read_u32()?;
    let eye_x = cur.read_i32()?;
    let eye_y = cur.read_i32()?;
    let eye_z = cur.read_i32()?;
    let view_w = cur.read_u16()?;
    let view_h = cur.read_u16()?;
    let icon_w = cur.read_u16()?;
    let icon_h = cur.read_u16()?;
    let wt_raw = cur.read_f32()?;
    let tick_lag = cur.read_f32()?;
    if view_w == 0 || view_h == 0 || icon_w == 0 || icon_h == 0 {
        return Err("DMRB view/icon dimensions must be positive".to_string());
    }
    Ok((
        DmrbHeader {
            seq,
            is_delta,
            pipeline: (flags & DMRB_FLAG_PIPELINE) != 0,
            eye_x,
            eye_y,
            eye_z,
            view_w,
            view_h,
            icon_w,
            icon_h,
            world_time: wt_raw.is_finite().then_some(wt_raw),
            tick_lag,
        },
        flags,
    ))
}

// ── LEB128 Varint & ZigZag Primitives ────────────────────────────────────────

pub fn write_uleb128(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let mut byte = (value & 0x7f) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            break;
        }
    }
}

pub fn write_sleb128(out: &mut Vec<u8>, value: i64) {
    let zigzag = ((value << 1) ^ (value >> 63)) as u64;
    write_uleb128(out, zigzag);
}

pub fn read_uleb128(data: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut result = 0u64;
    let mut shift = 0u32;
    for _ in 0..10 {
        let &byte = data
            .get(*pos)
            .ok_or_else(|| "unexpected EOF while reading ULEB128".to_string())?;
        *pos += 1;
        let low = u64::from(byte & 0x7f);
        if shift == 63 && low > 1 {
            return Err("ULEB128 integer overflow".to_string());
        }
        result |= low << shift;
        if (byte & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
    }
    Err("ULEB128 exceeded 10 bytes".to_string())
}

pub fn read_sleb128(data: &[u8], pos: &mut usize) -> Result<i64, String> {
    let zigzag = read_uleb128(data, pos)?;
    Ok(((zigzag >> 1) as i64) ^ (-((zigzag & 1) as i64)))
}

#[inline]
fn write_var_u32(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push(((v as u8) & 0x7F) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

#[inline]
fn read_var_u32(buf: &[u8], pos: &mut usize) -> Result<u32, String> {
    let mut result = 0u32;
    let mut shift = 0u32;
    for _ in 0..5 {
        let b = *buf
            .get(*pos)
            .ok_or_else(|| "unexpected EOF reading varint u32".to_string())?;
        *pos += 1;
        if shift == 28 && (b & 0xF0) != 0 {
            return Err("varint u32 overflow".to_string());
        }
        result |= u32::from(b & 0x7F) << shift;
        if (b & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
    }
    Err("unterminated varint u32".to_string())
}

#[inline]
fn zigzag_encode_i32(v: i32) -> u32 {
    ((v << 1) ^ (v >> 31)) as u32
}

#[inline]
fn zigzag_decode_i32(v: u32) -> i32 {
    ((v >> 1) as i32) ^ (-((v & 1) as i32))
}

#[inline]
fn write_var_i32(out: &mut Vec<u8>, v: i32) {
    write_var_u32(out, zigzag_encode_i32(v));
}

#[inline]
fn read_var_i32(buf: &[u8], pos: &mut usize) -> Result<i32, String> {
    Ok(zigzag_decode_i32(read_var_u32(buf, pos)?))
}

// ── Public Encoding Specification Types ──────────────────────────────────────

/// Reference to an appearance inside a DMRB row: cached slot, inline define, or inline `App`.
#[derive(Debug, Clone)]
pub enum DmrbAppRef {
    Slot(usize),
    Define(usize, App),
    Inline(App),
}

/// Reference to an overlay/underlay layer inside a DMRB appearance definition.
#[derive(Debug, Clone)]
pub enum DmrbLayerRef {
    Slot(usize),
    Define(usize, App),
    Inline(App),
}

/// Appearance slot definition supporting both direct `App` and layer-slot references.
#[derive(Debug, Clone)]
pub struct DmrbAppSlotDef {
    pub slot: usize,
    pub app: App,
    pub overlay_refs: Option<Vec<DmrbLayerRef>>,
    pub underlay_refs: Option<Vec<DmrbLayerRef>>,
}

/// Atom row specification for DMRB encoding.
#[derive(Debug, Clone)]
pub struct DmrbAtomSpec {
    pub id: u64,
    pub x: i32,
    pub y: i32,
    pub rank: u8,
    pub name: String,
    pub app: DmrbAppRef,
    pub glide: Option<f32>,
    pub loc: Option<u64>,
    pub anchor_x: Option<f32>,
    pub anchor_y: Option<f32>,
    pub loc_mouse: Option<u8>,
    pub loc_plane: Option<i32>,
}

/// Screen object row specification for DMRB encoding.
#[derive(Debug, Clone)]
pub struct DmrbScreenSpec {
    pub id: u64,
    pub screen_loc: String,
    pub name: String,
    pub app: DmrbAppRef,
}

/// Delta order specification for `atom_runs` / `screen_runs`.
#[derive(Debug, Clone)]
pub enum DmrbOrderSpec {
    Unchanged,
    Runs(Vec<OrderRun>),
    ExplicitIds(Vec<u64>),
}

/// Complete DMRB v1 frame payload ready for canonical 38-byte binary serialization.
#[derive(Debug, Clone)]
pub struct DmrbFrameSpec {
    pub is_delta: bool,
    pub reset_cache: bool,
    pub pipeline: bool,
    pub use_string_table: bool,
    pub mob_id: Option<u64>,
    pub eye_id: Option<u64>,
    pub eye_step: Option<[f32; 2]>,
    pub eye_pixel: [f32; 2],
    pub client_anim: Option<Vec<AnimTrack>>,
    pub eye_glide: Option<f32>,
    pub eye_mount: Option<u64>,
    pub sight_shade: Option<String>,
    pub sight_opaque: Option<String>,
    pub sight_turf_opaque: Option<String>,
    pub sight_flags: u32,
    pub cx: i32,
    pub cy: i32,
    pub cz: Option<i32>,
    pub rx: i32,
    pub ry: i32,
    pub wt: Option<f64>,
    pub tl: f64,
    pub layer_defs: Vec<(usize, App)>,
    pub app_defs: Vec<DmrbAppSlotDef>,
    pub atom_order: DmrbOrderSpec,
    pub screen_order: DmrbOrderSpec,
    pub atoms: Vec<DmrbAtomSpec>,
    pub poses: Vec<PoseDelta>,
    pub screen: Vec<DmrbScreenSpec>,
}

impl Default for DmrbFrameSpec {
    fn default() -> Self {
        Self {
            is_delta: false,
            reset_cache: false,
            pipeline: true,
            use_string_table: true,
            mob_id: None,
            eye_id: None,
            eye_step: None,
            eye_pixel: [0.0, 0.0],
            client_anim: None,
            eye_glide: None,
            eye_mount: None,
            sight_shade: None,
            sight_opaque: None,
            sight_turf_opaque: None,
            sight_flags: 0,
            cx: 0,
            cy: 0,
            cz: None,
            rx: 7,
            ry: 7,
            wt: None,
            tl: 0.5,
            layer_defs: Vec::new(),
            app_defs: Vec::new(),
            atom_order: DmrbOrderSpec::Unchanged,
            screen_order: DmrbOrderSpec::Unchanged,
            atoms: Vec::new(),
            poses: Vec::new(),
            screen: Vec::new(),
        }
    }
}

// ── Frame String Pool & BitMask Helpers ──────────────────────────────────────

#[derive(Default)]
struct StringPool {
    strings: Vec<String>,
    index: HashMap<String, u32>,
}

impl StringPool {
    fn intern(&mut self, s: &str) -> u32 {
        if s.is_empty() {
            return 0;
        }
        if let Some(&id) = self.index.get(s) {
            return id;
        }
        let id = (self.strings.len() + 1) as u32;
        self.strings.push(s.to_owned());
        self.index.insert(s.to_owned(), id);
        id
    }

    fn write(&self, out: &mut Vec<u8>) {
        write_var_u32(out, self.strings.len() as u32);
        for s in &self.strings {
            write_var_u32(out, s.len() as u32);
            out.extend_from_slice(s.as_bytes());
        }
    }
}

fn hex_to_bitmask(hex: &str) -> Result<(u32, Vec<u8>), String> {
    let nibbles = u32::try_from(hex.len()).map_err(|_| "bitmask too large".to_string())?;
    let mut bytes = vec![0u8; hex.len().div_ceil(2)];
    for (i, b) in hex.bytes().enumerate() {
        let v = match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => return Err(format!("invalid hex digit in bitmask: {b:#x}")),
        };
        if i & 1 == 0 {
            bytes[i >> 1] |= v;
        } else {
            bytes[i >> 1] |= v << 4;
        }
    }
    Ok((nibbles, bytes))
}

fn bitmask_to_hex(nibbles: u32, bytes: &[u8]) -> String {
    let mut out = String::with_capacity(nibbles as usize);
    for i in 0..nibbles as usize {
        let byte = bytes.get(i >> 1).copied().unwrap_or(0);
        let nib = if i & 1 == 0 { byte & 0x0F } else { byte >> 4 };
        out.push(char::from_digit(u32::from(nib), 16).unwrap());
    }
    out
}

fn parse_rgb_hex(s: &str) -> Option<[u8; 3]> {
    let b = s.as_bytes();
    if b.len() != 7 || b[0] != b'#' {
        return None;
    }
    let hex_byte = |hi: u8, lo: u8| -> Option<u8> {
        let nib = |c: u8| match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            _ => None,
        };
        Some((nib(hi)? << 4) | nib(lo)?)
    };
    Some([
        hex_byte(b[1], b[2])?,
        hex_byte(b[3], b[4])?,
        hex_byte(b[5], b[6])?,
    ])
}

#[inline]
fn fits_var_i32_exact(v: f32) -> Option<i32> {
    if v.is_finite()
        && v.fract() == 0.0
        && (-1_048_576.0..=1_048_576.0).contains(&v)
        && !(v == 0.0 && v.is_sign_negative())
    {
        Some(v as i32)
    } else {
        None
    }
}

#[inline]
fn fits_u8_exact(v: f32) -> Option<u8> {
    if v.is_finite()
        && v.fract() == 0.0
        && (0.0..=255.0).contains(&v)
        && !(v == 0.0 && v.is_sign_negative())
    {
        Some(v as u8)
    } else {
        None
    }
}

// ── Canonical DMRB v1 Encoder ────────────────────────────────────────────────

fn collect_app_strings(
    app: &App,
    overlay_refs: Option<&[DmrbLayerRef]>,
    underlay_refs: Option<&[DmrbLayerRef]>,
    pool: &mut StringPool,
) -> Result<(), String> {
    if let Some(s) = app.i.as_deref() {
        pool.intern(s);
    }
    if let Some(s) = app.s.as_deref() {
        pool.intern(s);
    }
    if let Some(WireColor::Hex(s)) = app.c.as_ref() {
        if parse_rgb_hex(s).is_none() {
            pool.intern(s);
        }
    }
    if let Some(s) = app.rs.as_deref() {
        pool.intern(s);
    }
    if let Some(s) = app.rt.as_deref() {
        pool.intern(s);
    }
    if let Some(s) = app.mt.as_deref() {
        pool.intern(s);
    }
    if let Some(f) = &app.filters {
        let s = serde_json::to_string(f).map_err(|e| format!("encode filters: {e}"))?;
        pool.intern(&s);
    }
    if let Some(an) = &app.an {
        let s = serde_json::to_string(an).map_err(|e| format!("encode an: {e}"))?;
        pool.intern(&s);
    }
    if let Some(as_v) = &app.anim_slice {
        let s = serde_json::to_string(as_v).map_err(|e| format!("encode as: {e}"))?;
        pool.intern(&s);
    }
    if let Some(p) = &app.particles {
        let s = serde_json::to_string(p).map_err(|e| format!("encode particles: {e}"))?;
        pool.intern(&s);
    }
    if let Some(refs) = overlay_refs {
        for r in refs {
            match r {
                DmrbLayerRef::Slot(_) => {}
                DmrbLayerRef::Define(_, inner) | DmrbLayerRef::Inline(inner) => {
                    collect_app_strings(inner, None, None, pool)?;
                }
            }
        }
    } else if let Some(list) = app.o.as_deref() {
        for inner in list {
            collect_app_strings(inner, None, None, pool)?;
        }
    }
    if let Some(refs) = underlay_refs {
        for r in refs {
            match r {
                DmrbLayerRef::Slot(_) => {}
                DmrbLayerRef::Define(_, inner) | DmrbLayerRef::Inline(inner) => {
                    collect_app_strings(inner, None, None, pool)?;
                }
            }
        }
    } else if let Some(list) = app.u.as_deref() {
        for inner in list {
            collect_app_strings(inner, None, None, pool)?;
        }
    }
    Ok(())
}

fn write_app(
    out: &mut Vec<u8>,
    app: &App,
    overlay_refs: Option<&[DmrbLayerRef]>,
    underlay_refs: Option<&[DmrbLayerRef]>,
    pool: &mut StringPool,
) -> Result<(), String> {
    let mut core = 0u16;
    let mut ext = 0u16;

    if app.i.is_some() {
        core |= APP_ICON;
    }
    if app.s.is_some() {
        core |= APP_STATE;
    }
    if app.d.is_some() {
        core |= APP_DIR;
    }
    if app.l.is_some() {
        core |= APP_LAYER;
    }
    if app.p.is_some() {
        core |= APP_PLANE;
    }
    let px_int = app.x.and_then(fits_var_i32_exact);
    if px_int.is_some() {
        core |= APP_PIXEL_X_INT;
    } else if app.x.is_some() {
        ext |= EXT_PIXEL_X_F32;
    }
    let py_int = app.y.and_then(fits_var_i32_exact);
    if py_int.is_some() {
        core |= APP_PIXEL_Y_INT;
    } else if app.y.is_some() {
        ext |= EXT_PIXEL_Y_F32;
    }
    let alpha_u8 = app.a.and_then(fits_u8_exact);
    if alpha_u8.is_some() {
        core |= APP_ALPHA_U8;
    } else if app.a.is_some() {
        ext |= EXT_ALPHA_F32;
    }
    if app.c.is_some() {
        core |= APP_COLOR;
    }
    if app.f.is_some() {
        core |= APP_FLAGS;
    }
    if app.b.is_some() {
        core |= APP_BLEND;
    }
    let has_o = overlay_refs.is_some() || app.o.is_some();
    let has_u = underlay_refs.is_some() || app.u.is_some();
    if has_o || has_u {
        core |= APP_LAYERS;
    }

    if app.step.is_some() {
        ext |= EXT_STEP;
    }
    if app.w.is_some() {
        ext |= EXT_PIXEL_W;
    }
    if app.z.is_some() {
        ext |= EXT_PIXEL_Z;
    }
    if app.rs.is_some() {
        ext |= EXT_RENDER_SOURCE;
    }
    if app.rt.is_some() {
        ext |= EXT_RENDER_TARGET;
    }
    if app.tr.is_some() {
        ext |= EXT_TRANSFORM;
    }
    if app.m.is_some() {
        ext |= EXT_MOUSE_OPACITY;
    }
    if app.mt.is_some() {
        ext |= EXT_MAPTEXT;
    }
    if app.mw.is_some() || app.mh.is_some() || app.mx.is_some() || app.my.is_some() {
        ext |= EXT_MAPTEXT_BOX;
    }
    if app.surface == Some(true) {
        ext |= EXT_SURFACE;
    }
    if app.oid.is_some() {
        ext |= EXT_OID;
    }
    if app.vi.is_some() {
        ext |= EXT_VI;
    }
    let complex_mask = u8::from(app.filters.is_some()) * COMPLEX_FILTERS
        | u8::from(app.an.is_some()) * COMPLEX_ANIM_TRACKS
        | u8::from(app.anim_slice.is_some()) * COMPLEX_ANIM_SLICE
        | u8::from(app.particles.is_some()) * COMPLEX_PARTICLES
        | u8::from(app.gs.is_some()) * COMPLEX_EXTRA;
    if complex_mask != 0 {
        ext |= EXT_COMPLEX;
    }
    if ext != 0 {
        core |= APP_HAS_EXT;
    }

    out.extend_from_slice(&core.to_le_bytes());
    if let Some(s) = app.i.as_deref() {
        write_var_u32(out, pool.intern(s));
    }
    if let Some(s) = app.s.as_deref() {
        write_var_u32(out, pool.intern(s));
    }
    if let Some(d) = app.d {
        write_var_i32(out, i32::from(d));
    }
    if let Some(l) = app.l {
        out.extend_from_slice(&l.to_bits().to_le_bytes());
    }
    if let Some(p) = app.p {
        out.extend_from_slice(&(p as f32).to_bits().to_le_bytes());
    }
    if let Some(px) = px_int {
        write_var_i32(out, px);
    }
    if let Some(py) = py_int {
        write_var_i32(out, py);
    }
    if let Some(a) = alpha_u8 {
        out.push(a);
    }
    if let Some(c) = &app.c {
        match c {
            WireColor::Hex(hex) => {
                if let Some(rgb) = parse_rgb_hex(hex) {
                    out.push(0);
                    out.extend_from_slice(&rgb);
                } else {
                    out.push(1);
                    write_var_u32(out, pool.intern(hex));
                }
            }
            WireColor::Matrix(entries) => {
                out.push(2);
                write_var_u32(out, entries.len() as u32);
                for entry in entries {
                    let v = match entry {
                        WireColorEntry::Num(f) => *f,
                        WireColorEntry::Str(_) | WireColorEntry::Null => 0.0,
                    };
                    out.extend_from_slice(&v.to_bits().to_le_bytes());
                }
            }
        }
    }
    if let Some(f) = app.f {
        write_var_u32(out, f);
    }
    if let Some(b) = app.b {
        write_var_u32(out, u32::from(b));
    }
    if (core & APP_LAYERS) != 0 {
        let sub = u8::from(has_o) | (u8::from(has_u) << 1);
        out.push(sub);
        if has_o {
            write_layer_list(out, overlay_refs, app.o.as_deref(), pool)?;
        }
        if has_u {
            write_layer_list(out, underlay_refs, app.u.as_deref(), pool)?;
        }
    }

    if ext != 0 {
        out.extend_from_slice(&ext.to_le_bytes());
        if let Some([sx, sy]) = app.step {
            write_var_i32(out, sx.round() as i32);
            write_var_i32(out, sy.round() as i32);
        }
        if (ext & EXT_PIXEL_X_F32) != 0 {
            out.extend_from_slice(&app.x.unwrap().to_bits().to_le_bytes());
        }
        if (ext & EXT_PIXEL_Y_F32) != 0 {
            out.extend_from_slice(&app.y.unwrap().to_bits().to_le_bytes());
        }
        if let Some(w) = app.w {
            out.extend_from_slice(&w.to_bits().to_le_bytes());
        }
        if let Some(z) = app.z {
            out.extend_from_slice(&z.to_bits().to_le_bytes());
        }
        if (ext & EXT_ALPHA_F32) != 0 {
            out.extend_from_slice(&app.a.unwrap().to_bits().to_le_bytes());
        }
        if let Some(rs) = app.rs.as_deref() {
            write_var_u32(out, pool.intern(rs));
        }
        if let Some(rt) = app.rt.as_deref() {
            write_var_u32(out, pool.intern(rt));
        }
        if let Some(tr) = app.tr {
            for v in tr {
                out.extend_from_slice(&v.to_bits().to_le_bytes());
            }
        }
        if let Some(m) = app.m {
            out.extend_from_slice(&f32::from(m).to_bits().to_le_bytes());
        }
        if let Some(mt) = app.mt.as_deref() {
            write_var_u32(out, pool.intern(mt));
        }
        if (ext & EXT_MAPTEXT_BOX) != 0 {
            let bmask = u8::from(app.mw.is_some())
                | (u8::from(app.mh.is_some()) << 1)
                | (u8::from(app.mx.is_some()) << 2)
                | (u8::from(app.my.is_some()) << 3);
            out.push(bmask);
            if let Some(v) = app.mw {
                out.extend_from_slice(&v.to_bits().to_le_bytes());
            }
            if let Some(v) = app.mh {
                out.extend_from_slice(&v.to_bits().to_le_bytes());
            }
            if let Some(v) = app.mx {
                out.extend_from_slice(&v.to_bits().to_le_bytes());
            }
            if let Some(v) = app.my {
                out.extend_from_slice(&v.to_bits().to_le_bytes());
            }
        }
        if let Some(oid) = app.oid {
            write_var_u32(out, oid as u32);
        }
        if let Some(vi) = app.vi {
            write_var_u32(out, vi as u32);
        }
        if complex_mask != 0 {
            out.push(complex_mask);
            if let Some(f) = &app.filters {
                let s = serde_json::to_string(f).map_err(|e| format!("encode filters: {e}"))?;
                write_var_u32(out, pool.intern(&s));
            }
            if let Some(an) = &app.an {
                let s = serde_json::to_string(an).map_err(|e| format!("encode an: {e}"))?;
                write_var_u32(out, pool.intern(&s));
            }
            if let Some(as_v) = &app.anim_slice {
                let s = serde_json::to_string(as_v).map_err(|e| format!("encode as: {e}"))?;
                write_var_u32(out, pool.intern(&s));
            }
            if let Some(p) = &app.particles {
                let s = serde_json::to_string(p).map_err(|e| format!("encode particles: {e}"))?;
                write_var_u32(out, pool.intern(&s));
            }
            if let Some(gs) = app.gs {
                let s = serde_json::json!({ "gs": gs }).to_string();
                write_var_u32(out, pool.intern(&s));
            }
        }
    }
    Ok(())
}

fn write_layer_list(
    out: &mut Vec<u8>,
    refs: Option<&[DmrbLayerRef]>,
    inline: Option<&[App]>,
    pool: &mut StringPool,
) -> Result<(), String> {
    if let Some(list) = refs {
        write_var_u32(out, list.len() as u32);
        for item in list {
            match item {
                DmrbLayerRef::Slot(slot) => {
                    let s = u16::try_from(*slot)
                        .ok()
                        .filter(|&v| usize::from(v) < LAYER_SLOT_CAPACITY)
                        .ok_or_else(|| format!("layer slot {slot} out of range"))?;
                    out.push(0);
                    out.extend_from_slice(&s.to_le_bytes());
                }
                DmrbLayerRef::Define(slot, app) => {
                    let s = u16::try_from(*slot)
                        .ok()
                        .filter(|&v| usize::from(v) < LAYER_SLOT_CAPACITY)
                        .ok_or_else(|| format!("layer slot {slot} out of range"))?;
                    out.push(1);
                    out.extend_from_slice(&s.to_le_bytes());
                    write_app(out, app, None, None, pool)?;
                }
                DmrbLayerRef::Inline(app) => {
                    out.push(2);
                    write_app(out, app, None, None, pool)?;
                }
            }
        }
    } else if let Some(list) = inline {
        write_var_u32(out, list.len() as u32);
        for app in list {
            out.push(2);
            write_app(out, app, None, None, pool)?;
        }
    }
    Ok(())
}

fn write_order(out: &mut Vec<u8>, order: &DmrbOrderSpec, use_runs: bool) {
    if use_runs {
        match order {
            DmrbOrderSpec::Unchanged => out.push(0),
            DmrbOrderSpec::Runs(runs) => {
                out.push(1);
                write_var_u32(out, runs.len() as u32);
                for run in runs {
                    match *run {
                        OrderRun::Range { start, len } => {
                            write_var_u32(out, (start as u32) << 1);
                            write_var_u32(out, len as u32);
                        }
                        OrderRun::Id(id) => {
                            write_var_u32(out, ((id as u32) << 1) | 1);
                        }
                    }
                }
            }
            DmrbOrderSpec::ExplicitIds(ids) => {
                out.push(2);
                write_var_u32(out, ids.len() as u32);
                for &id in ids {
                    write_var_u32(out, id as u32);
                }
            }
        }
    } else {
        match order {
            DmrbOrderSpec::ExplicitIds(ids) => {
                write_var_u32(out, ids.len() as u32);
                for &id in ids {
                    write_var_u32(out, id as u32);
                }
            }
            DmrbOrderSpec::Unchanged | DmrbOrderSpec::Runs(_) => {
                write_var_u32(out, 0);
            }
        }
    }
}

fn write_header(out: &mut Vec<u8>, header: &DmrbHeader, flags: u8) {
    out.extend_from_slice(&DMRB_MAGIC);
    out.push(DMRB_VERSION);
    out.push(flags);
    out.extend_from_slice(&header.seq.to_le_bytes());
    out.extend_from_slice(&header.eye_x.to_le_bytes());
    out.extend_from_slice(&header.eye_y.to_le_bytes());
    out.extend_from_slice(&header.eye_z.to_le_bytes());
    out.extend_from_slice(&header.view_w.to_le_bytes());
    out.extend_from_slice(&header.view_h.to_le_bytes());
    out.extend_from_slice(&header.icon_w.to_le_bytes());
    out.extend_from_slice(&header.icon_h.to_le_bytes());
    let wt_bits = header.world_time.unwrap_or(f32::NAN).to_bits();
    out.extend_from_slice(&wt_bits.to_le_bytes());
    out.extend_from_slice(&header.tick_lag.to_bits().to_le_bytes());
    debug_assert_eq!(out.len(), DMRB_HEADER_LEN);
}

/// Encode a `DmrbFrameSpec` into the canonical 38-byte `DMRB` v1 wire format.
pub fn encode_dmrb_frame(spec: &DmrbFrameSpec, compress_deflate: bool) -> Result<Vec<u8>, String> {
    encode_dmrb_frame_with_meta(spec, 1, (32, 32), compress_deflate)
}

/// Encode a `DmrbFrameSpec` with explicit frame sequence number and icon tile dimensions.
pub fn encode_dmrb_frame_with_meta(
    spec: &DmrbFrameSpec,
    seq: u32,
    icon_size: (u16, u16),
    compress_deflate: bool,
) -> Result<Vec<u8>, String> {
    let header = DmrbHeader {
        seq,
        is_delta: spec.is_delta,
        pipeline: spec.pipeline,
        eye_x: spec.cx,
        eye_y: spec.cy,
        eye_z: spec.cz.unwrap_or(1),
        view_w: (2 * spec.rx.max(0) + 1).min(i32::from(u16::MAX)) as u16,
        view_h: (2 * spec.ry.max(0) + 1).min(i32::from(u16::MAX)) as u16,
        icon_w: icon_size.0.max(1),
        icon_h: icon_size.1.max(1),
        world_time: spec.wt.map(|v| v as f32),
        tick_lag: spec.tl as f32,
    };

    let mut flags = if spec.is_delta {
        DMRB_FLAG_DELTA
    } else {
        DMRB_FLAG_FULL
    };
    if spec.pipeline {
        flags |= DMRB_FLAG_PIPELINE;
    }
    if !spec.poses.is_empty() {
        flags |= DMRB_FLAG_HAS_POSES;
    }
    let use_order_runs = spec.is_delta
        && (!matches!(spec.atom_order, DmrbOrderSpec::ExplicitIds(_))
            || !matches!(spec.screen_order, DmrbOrderSpec::ExplicitIds(_)));
    if use_order_runs {
        flags |= DMRB_FLAG_HAS_ORDER_RUNS;
    }
    let has_screen = !spec.screen.is_empty()
        || (spec.is_delta && !matches!(spec.screen_order, DmrbOrderSpec::Unchanged));
    if has_screen {
        flags |= DMRB_FLAG_HAS_SCREEN;
    }

    let shade_mask = spec
        .sight_shade
        .as_deref()
        .map(hex_to_bitmask)
        .transpose()?;
    let opaque_mask = spec
        .sight_opaque
        .as_deref()
        .map(hex_to_bitmask)
        .transpose()?;
    let turf_opaque_mask = spec
        .sight_turf_opaque
        .as_deref()
        .map(hex_to_bitmask)
        .transpose()?;

    let mut extras_mask = 0u16;
    if spec.mob_id.is_some() {
        extras_mask |= EXTRA_MOB_ID;
    }
    if spec.eye_id.is_some() {
        extras_mask |= EXTRA_EYE_ID;
    }
    if spec.eye_mount.is_some() {
        extras_mask |= EXTRA_EYE_MOUNT;
    }
    if spec.eye_step.is_some() {
        extras_mask |= EXTRA_EYE_STEP;
    }
    if spec.eye_glide.is_some() {
        extras_mask |= EXTRA_EYE_GLIDE;
    }
    if spec.sight_flags != 0 {
        extras_mask |= EXTRA_SIGHT_FLAGS;
    }
    if shade_mask.is_some() {
        extras_mask |= EXTRA_SIGHT_SHADE;
    }
    if opaque_mask.is_some() {
        extras_mask |= EXTRA_SIGHT_OPAQUE;
    }
    if spec.cz.is_some() {
        extras_mask |= EXTRA_CZ_PRESENT;
    }
    if !spec.app_defs.is_empty()
        || spec
            .atoms
            .iter()
            .any(|a| matches!(a.app, DmrbAppRef::Slot(_) | DmrbAppRef::Define(..)))
    {
        extras_mask |= EXTRA_AC_PRESENT;
    }
    let client_anim_bytes: Option<Vec<u8>> = match spec.client_anim.as_deref() {
        Some(tracks) if !tracks.is_empty() => {
            let bytes =
                serde_json::to_vec(tracks).map_err(|e| format!("encode clientAnim: {e}"))?;
            if bytes.len() > MAX_CLIENT_ANIM_BYTES {
                return Err(format!(
                    "DMRB clientAnim byte length {} exceeds limit {MAX_CLIENT_ANIM_BYTES}",
                    bytes.len()
                ));
            }
            Some(bytes)
        }
        _ => None,
    };
    let has_eye_pixel = spec.eye_pixel[0] != 0.0 || spec.eye_pixel[1] != 0.0;
    if has_eye_pixel {
        extras_mask |= EXTRA_EYE_PIXEL;
    }
    if client_anim_bytes.is_some() {
        extras_mask |= EXTRA_CLIENT_ANIM;
    }
    if turf_opaque_mask.is_some() {
        extras_mask |= EXTRA_SIGHT_TURF_OPAQUE;
    }
    if extras_mask != 0 {
        flags |= DMRB_FLAG_HAS_EXTRAS;
    }

    // Pass 1: build frame-local deduplicated string pool.
    let mut pool = StringPool::default();
    for (_, app) in &spec.layer_defs {
        collect_app_strings(app, None, None, &mut pool)?;
    }
    for def in &spec.app_defs {
        collect_app_strings(
            &def.app,
            def.overlay_refs.as_deref(),
            def.underlay_refs.as_deref(),
            &mut pool,
        )?;
    }
    for row in &spec.atoms {
        pool.intern(&row.name);
        match &row.app {
            DmrbAppRef::Slot(_) => {}
            DmrbAppRef::Define(_, app) | DmrbAppRef::Inline(app) => {
                collect_app_strings(app, None, None, &mut pool)?;
            }
        }
    }
    if has_screen {
        for row in &spec.screen {
            pool.intern(&row.screen_loc);
            pool.intern(&row.name);
            match &row.app {
                DmrbAppRef::Slot(_) => {}
                DmrbAppRef::Define(_, app) | DmrbAppRef::Inline(app) => {
                    collect_app_strings(app, None, None, &mut pool)?;
                }
            }
        }
    }

    // Pass 2: serialize canonical body sections.
    let mut body = Vec::with_capacity(
        64 + spec.atoms.len() * 12 + spec.app_defs.len() * 24 + spec.poses.len() * 10,
    );
    pool.write(&mut body);

    // Section 2: Layer table defs
    write_var_u32(&mut body, spec.layer_defs.len() as u32);
    for (slot, app) in &spec.layer_defs {
        let s = u16::try_from(*slot)
            .ok()
            .filter(|&v| usize::from(v) < LAYER_SLOT_CAPACITY)
            .ok_or_else(|| format!("layer def slot {slot} out of range"))?;
        body.extend_from_slice(&s.to_le_bytes());
        write_app(&mut body, app, None, None, &mut pool)?;
    }

    // Section 3: Appearance table defs
    write_var_u32(&mut body, spec.app_defs.len() as u32);
    for def in &spec.app_defs {
        let s = u16::try_from(def.slot)
            .ok()
            .filter(|&v| usize::from(v) < APPEARANCE_SLOT_CAPACITY)
            .ok_or_else(|| format!("app def slot {} out of range", def.slot))?;
        body.extend_from_slice(&s.to_le_bytes());
        write_app(
            &mut body,
            &def.app,
            def.overlay_refs.as_deref(),
            def.underlay_refs.as_deref(),
            &mut pool,
        )?;
    }

    // Section 4: Sparse atom rows
    write_var_u32(&mut body, spec.atoms.len() as u32);
    for row in &spec.atoms {
        let dx = row.x.checked_sub(header.eye_x);
        let dy = row.y.checked_sub(header.eye_y);
        let narrow = dx
            .and_then(|v| i8::try_from(v).ok())
            .zip(dy.and_then(|v| i8::try_from(v).ok()));
        let app_mode: u8 = match &row.app {
            DmrbAppRef::Slot(_) => 0,
            DmrbAppRef::Define(_, _) => 1,
            DmrbAppRef::Inline(_) => 2,
        };
        let is_image = row.loc.is_some();
        let mut mask = (row.rank & ATOM_RANK_MASK) | (app_mode << ATOM_APP_MODE_SHIFT);
        if !row.name.is_empty() {
            mask |= ATOM_HAS_NAME;
        }
        if row.glide.is_some() {
            mask |= ATOM_HAS_GLIDE;
        }
        if is_image {
            mask |= ATOM_IS_IMAGE;
        }
        if narrow.is_none() {
            mask |= ATOM_COORD_WIDE;
        }
        body.push(mask);
        write_var_u32(&mut body, row.id as u32);
        if let Some((rx, ry)) = narrow {
            body.push(rx as u8);
            body.push(ry as u8);
        } else {
            write_var_i32(&mut body, row.x);
            write_var_i32(&mut body, row.y);
        }
        if !row.name.is_empty() {
            write_var_u32(&mut body, pool.intern(&row.name));
        }
        match &row.app {
            DmrbAppRef::Slot(slot) => {
                let s = u16::try_from(*slot)
                    .ok()
                    .filter(|&v| usize::from(v) < APPEARANCE_SLOT_CAPACITY)
                    .ok_or_else(|| format!("appearance slot {slot} out of range"))?;
                body.extend_from_slice(&s.to_le_bytes());
            }
            DmrbAppRef::Define(slot, app) => {
                let s = u16::try_from(*slot)
                    .ok()
                    .filter(|&v| usize::from(v) < APPEARANCE_SLOT_CAPACITY)
                    .ok_or_else(|| format!("appearance slot {slot} out of range"))?;
                body.extend_from_slice(&s.to_le_bytes());
                write_app(&mut body, app, None, None, &mut pool)?;
            }
            DmrbAppRef::Inline(app) => {
                write_app(&mut body, app, None, None, &mut pool)?;
            }
        }
        if let Some(glide) = row.glide {
            body.extend_from_slice(&glide.to_bits().to_le_bytes());
        }
        if let Some(loc) = row.loc {
            write_var_u32(&mut body, loc as u32);
            body.extend_from_slice(&row.anchor_x.unwrap_or(0.0).to_bits().to_le_bytes());
            body.extend_from_slice(&row.anchor_y.unwrap_or(0.0).to_bits().to_le_bytes());
            let loc_mouse = row.loc_mouse.unwrap_or(1) & 0x7F;
            let mouse_and_plane = loc_mouse | (u8::from(row.loc_plane.is_some()) << 7);
            body.push(mouse_and_plane);
            if let Some(lp) = row.loc_plane {
                body.extend_from_slice(&(lp as f32).to_bits().to_le_bytes());
            }
        }
    }

    // Section 5: Pose deltas
    if (flags & DMRB_FLAG_HAS_POSES) != 0 {
        write_var_u32(&mut body, spec.poses.len() as u32);
        for p in &spec.poses {
            let dx = p.x.checked_sub(header.eye_x);
            let dy = p.y.checked_sub(header.eye_y);
            let narrow = dx
                .and_then(|v| i8::try_from(v).ok())
                .zip(dy.and_then(|v| i8::try_from(v).ok()));
            let dir = i32::from(p.dir);
            let wide_dir = !(0..=15).contains(&dir);
            let sx = p.sx.round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
            let sy = p.sy.round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
            let mut pf = if wide_dir {
                POSE_DIR_WIDE
            } else {
                (dir as u8) & POSE_DIR_MASK
            };
            if sx != 0 || sy != 0 {
                pf |= POSE_HAS_STEP;
            }
            if p.glide != 0.0 {
                pf |= POSE_HAS_GLIDE;
            }
            if narrow.is_none() {
                pf |= POSE_COORD_WIDE;
            }
            body.push(pf);
            write_var_u32(&mut body, p.id as u32);
            if let Some((rx, ry)) = narrow {
                body.push(rx as u8);
                body.push(ry as u8);
            } else {
                write_var_i32(&mut body, p.x);
                write_var_i32(&mut body, p.y);
            }
            if (pf & POSE_HAS_STEP) != 0 {
                body.extend_from_slice(&sx.to_le_bytes());
                body.extend_from_slice(&sy.to_le_bytes());
            }
            if (pf & POSE_HAS_GLIDE) != 0 {
                body.extend_from_slice(&p.glide.to_bits().to_le_bytes());
            }
            if wide_dir {
                write_var_i32(&mut body, dir);
            }
        }
    }

    // Section 6: Atom order
    if spec.is_delta {
        write_order(&mut body, &spec.atom_order, use_order_runs);
    }

    // Section 7: Screen HUD rows & screen order
    if has_screen {
        write_var_u32(&mut body, spec.screen.len() as u32);
        for row in &spec.screen {
            let app_mode: u8 = match &row.app {
                DmrbAppRef::Slot(_) => 0,
                DmrbAppRef::Define(_, _) => 1,
                DmrbAppRef::Inline(_) => 2,
            };
            let mut sm = app_mode << SCREEN_APP_MODE_SHIFT;
            if !row.screen_loc.is_empty() {
                sm |= SCREEN_HAS_LOC;
            }
            if !row.name.is_empty() {
                sm |= SCREEN_HAS_NAME;
            }
            body.push(sm);
            write_var_u32(&mut body, row.id as u32);
            if !row.screen_loc.is_empty() {
                write_var_u32(&mut body, pool.intern(&row.screen_loc));
            }
            if !row.name.is_empty() {
                write_var_u32(&mut body, pool.intern(&row.name));
            }
            match &row.app {
                DmrbAppRef::Slot(slot) => {
                    let s = u16::try_from(*slot)
                        .ok()
                        .filter(|&v| usize::from(v) < APPEARANCE_SLOT_CAPACITY)
                        .ok_or_else(|| format!("screen app slot {slot} out of range"))?;
                    body.extend_from_slice(&s.to_le_bytes());
                }
                DmrbAppRef::Define(slot, app) => {
                    let s = u16::try_from(*slot)
                        .ok()
                        .filter(|&v| usize::from(v) < APPEARANCE_SLOT_CAPACITY)
                        .ok_or_else(|| format!("screen app slot {slot} out of range"))?;
                    body.extend_from_slice(&s.to_le_bytes());
                    write_app(&mut body, app, None, None, &mut pool)?;
                }
                DmrbAppRef::Inline(app) => {
                    write_app(&mut body, app, None, None, &mut pool)?;
                }
            }
        }
        if spec.is_delta {
            write_order(&mut body, &spec.screen_order, use_order_runs);
        }
    }

    // Section 8: Extras
    if extras_mask != 0 {
        body.extend_from_slice(&extras_mask.to_le_bytes());
        if let Some(id) = spec.mob_id {
            write_var_u32(&mut body, id as u32);
        }
        if let Some(id) = spec.eye_id {
            write_var_u32(&mut body, id as u32);
        }
        if let Some(id) = spec.eye_mount {
            write_var_u32(&mut body, id as u32);
        }
        if let Some([sx, sy]) = spec.eye_step {
            write_var_i32(&mut body, sx.round() as i32);
            write_var_i32(&mut body, sy.round() as i32);
        }
        if let Some(g) = spec.eye_glide {
            body.extend_from_slice(&g.to_bits().to_le_bytes());
        }
        if spec.sight_flags != 0 {
            write_var_i32(&mut body, spec.sight_flags as i32);
        }
        if let Some((nibbles, bytes)) = shade_mask {
            write_var_u32(&mut body, nibbles);
            write_var_u32(&mut body, bytes.len() as u32);
            body.extend_from_slice(&bytes);
        }
        if let Some((nibbles, bytes)) = opaque_mask {
            write_var_u32(&mut body, nibbles);
            write_var_u32(&mut body, bytes.len() as u32);
            body.extend_from_slice(&bytes);
        }
        if has_eye_pixel {
            body.extend_from_slice(&spec.eye_pixel[0].to_bits().to_le_bytes());
            body.extend_from_slice(&spec.eye_pixel[1].to_bits().to_le_bytes());
        }
        if let Some(bytes) = &client_anim_bytes {
            write_var_u32(&mut body, bytes.len() as u32);
            body.extend_from_slice(bytes);
        }
        if let Some((nibbles, bytes)) = turf_opaque_mask {
            write_var_u32(&mut body, nibbles);
            write_var_u32(&mut body, bytes.len() as u32);
            body.extend_from_slice(&bytes);
        }
    }

    // Optional raw DEFLATE body compression (with 4-byte LE uncompressed length prefix).
    if compress_deflate {
        let mut enc = DeflateEncoder::new(Vec::with_capacity(body.len() / 2), Compression::fast());
        enc.write_all(&body)
            .map_err(|e| format!("DMRB deflate write failed: {e}"))?;
        let compressed = enc
            .finish()
            .map_err(|e| format!("DMRB deflate finish failed: {e}"))?;
        if compressed.len() + 4 < body.len() {
            flags |= DMRB_FLAG_COMPRESSED_DEFLATE;
            let mut packet = Vec::with_capacity(DMRB_HEADER_LEN + 4 + compressed.len());
            write_header(&mut packet, &header, flags);
            packet.extend_from_slice(&(body.len() as u32).to_le_bytes());
            packet.extend_from_slice(&compressed);
            return Ok(packet);
        }
    }

    let mut packet = Vec::with_capacity(DMRB_HEADER_LEN + body.len());
    write_header(&mut packet, &header, flags);
    packet.extend_from_slice(&body);
    Ok(packet)
}

// ── Canonical DMRB v1 Decoder ────────────────────────────────────────────────

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    #[inline]
    fn read_u8(&mut self) -> Result<u8, String> {
        let &b = self
            .data
            .get(self.pos)
            .ok_or_else(|| "unexpected EOF reading u8".to_string())?;
        self.pos += 1;
        Ok(b)
    }

    #[inline]
    fn read_u16(&mut self) -> Result<u16, String> {
        let end = self
            .pos
            .checked_add(2)
            .filter(|&e| e <= self.data.len())
            .ok_or_else(|| "unexpected EOF reading u16".to_string())?;
        let v = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]);
        self.pos = end;
        Ok(v)
    }

    #[inline]
    fn read_i16(&mut self) -> Result<i16, String> {
        let end = self
            .pos
            .checked_add(2)
            .filter(|&e| e <= self.data.len())
            .ok_or_else(|| "unexpected EOF reading i16".to_string())?;
        let v = i16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]);
        self.pos = end;
        Ok(v)
    }

    #[inline]
    fn read_u32(&mut self) -> Result<u32, String> {
        let end = self
            .pos
            .checked_add(4)
            .filter(|&e| e <= self.data.len())
            .ok_or_else(|| "unexpected EOF reading u32".to_string())?;
        let v = u32::from_le_bytes([
            self.data[self.pos],
            self.data[self.pos + 1],
            self.data[self.pos + 2],
            self.data[self.pos + 3],
        ]);
        self.pos = end;
        Ok(v)
    }

    #[inline]
    fn read_i32(&mut self) -> Result<i32, String> {
        Ok(self.read_u32()? as i32)
    }

    #[inline]
    fn read_f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_bits(self.read_u32()?))
    }

    #[inline]
    fn read_var_u32(&mut self) -> Result<u32, String> {
        read_var_u32(self.data, &mut self.pos)
    }

    #[inline]
    fn read_var_i32(&mut self) -> Result<i32, String> {
        read_var_i32(self.data, &mut self.pos)
    }

    #[inline]
    fn read_slice(&mut self, len: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(len)
            .filter(|&e| e <= self.data.len())
            .ok_or_else(|| format!("unexpected EOF reading {len} bytes"))?;
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }
}

fn read_string_pool(cur: &mut Cursor<'_>) -> Result<Vec<Arc<str>>, String> {
    let count = cur.read_var_u32()? as usize;
    if count > MAX_STRINGS {
        return Err(format!(
            "DMRB string pool count {count} exceeds limit {MAX_STRINGS}"
        ));
    }
    let mut strings = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let len = cur.read_var_u32()? as usize;
        let bytes = cur.read_slice(len)?;
        let s: Arc<str> = Arc::from(
            std::str::from_utf8(bytes)
                .map_err(|e| format!("invalid UTF-8 in DMRB string pool: {e}"))?,
        );
        strings.push(s);
    }
    Ok(strings)
}

#[inline]
fn resolve_str(pool: &[Arc<str>], idx: u32) -> Result<String, String> {
    if idx == 0 {
        return Ok(String::new());
    }
    pool.get((idx - 1) as usize)
        .map(|s| s.as_ref().to_owned())
        .ok_or_else(|| {
            format!(
                "DMRB string pool index {idx} out of bounds (len {})",
                pool.len()
            )
        })
}

#[inline]
fn resolve_arc_str(
    pool: &[Arc<str>],
    idx: u32,
    empty: &Arc<str>,
) -> Result<Arc<str>, String> {
    if idx == 0 {
        return Ok(Arc::clone(empty));
    }
    pool.get((idx - 1) as usize).cloned().ok_or_else(|| {
        format!(
            "DMRB string pool index {idx} out of bounds (len {})",
            pool.len()
        )
    })
}

fn read_app(
    cur: &mut Cursor<'_>,
    pool: &[Arc<str>],
    apps: &mut ViewAppearances,
    depth: u8,
) -> Result<App, String> {
    if depth > MAX_APP_DEPTH {
        return Err(format!(
            "DMRB appearance nesting depth exceeded {MAX_APP_DEPTH}"
        ));
    }
    let core = cur.read_u16()?;
    let mut app = App::default();

    if (core & APP_ICON) != 0 {
        app.i = Some(resolve_str(pool, cur.read_var_u32()?)?);
    }
    if (core & APP_STATE) != 0 {
        app.s = Some(resolve_str(pool, cur.read_var_u32()?)?);
    }
    if (core & APP_DIR) != 0 {
        let d = cur.read_var_i32()?;
        app.d = Some(d.clamp(0, i32::from(u8::MAX)) as u8);
    }
    if (core & APP_LAYER) != 0 {
        app.l = Some(cur.read_f32()?);
    }
    if (core & APP_PLANE) != 0 {
        let p = cur.read_f32()?;
        app.p = if p.is_finite() {
            Some(p.round().clamp(i32::MIN as f32, i32::MAX as f32) as i32)
        } else {
            None
        };
    }
    if (core & APP_PIXEL_X_INT) != 0 {
        app.x = Some(cur.read_var_i32()? as f32);
    }
    if (core & APP_PIXEL_Y_INT) != 0 {
        app.y = Some(cur.read_var_i32()? as f32);
    }
    if (core & APP_ALPHA_U8) != 0 {
        app.a = Some(f32::from(cur.read_u8()?));
    }
    if (core & APP_COLOR) != 0 {
        let tag = cur.read_u8()?;
        app.c = Some(match tag {
            0 => {
                let rgb = cur.read_slice(3)?;
                WireColor::Hex(format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]))
            }
            1 => WireColor::Hex(resolve_str(pool, cur.read_var_u32()?)?),
            2 => {
                let len = cur.read_var_u32()? as usize;
                if len > 32 {
                    return Err(format!("DMRB color matrix length {len} exceeds maximum 32"));
                }
                let mut m = Vec::with_capacity(len);
                for _ in 0..len {
                    m.push(WireColorEntry::Num(cur.read_f32()?));
                }
                WireColor::Matrix(m)
            }
            _ => return Err(format!("unknown DMRB ColorSpec tag {tag}")),
        });
    }
    if (core & APP_FLAGS) != 0 {
        app.f = Some(cur.read_var_u32()?);
    }
    if (core & APP_BLEND) != 0 {
        let b = cur.read_var_u32()?;
        app.b = Some(b.min(u32::from(u8::MAX)) as u8);
    }
    if (core & APP_LAYERS) != 0 {
        let sub = cur.read_u8()?;
        let has_o = (sub & 1) != 0;
        let has_u = (sub & 2) != 0;
        let underlays_before_overlays = (sub & 4) != 0;
        if underlays_before_overlays {
            if has_u {
                app.u = Some(read_layer_list(cur, pool, apps, depth + 1)?);
            }
            if has_o {
                app.o = Some(read_layer_list(cur, pool, apps, depth + 1)?);
            }
        } else {
            if has_o {
                app.o = Some(read_layer_list(cur, pool, apps, depth + 1)?);
            }
            if has_u {
                app.u = Some(read_layer_list(cur, pool, apps, depth + 1)?);
            }
        }
    }

    if (core & APP_HAS_EXT) != 0 {
        let ext = cur.read_u16()?;
        if (ext & EXT_STEP) != 0 {
            app.step = Some([cur.read_var_i32()? as f32, cur.read_var_i32()? as f32]);
        }
        if (ext & EXT_PIXEL_X_F32) != 0 {
            app.x = Some(cur.read_f32()?);
        }
        if (ext & EXT_PIXEL_Y_F32) != 0 {
            app.y = Some(cur.read_f32()?);
        }
        if (ext & EXT_PIXEL_W) != 0 {
            app.w = Some(cur.read_f32()?);
        }
        if (ext & EXT_PIXEL_Z) != 0 {
            app.z = Some(cur.read_f32()?);
        }
        if (ext & EXT_ALPHA_F32) != 0 {
            app.a = Some(cur.read_f32()?);
        }
        if (ext & EXT_RENDER_SOURCE) != 0 {
            app.rs = Some(resolve_str(pool, cur.read_var_u32()?)?);
        }
        if (ext & EXT_RENDER_TARGET) != 0 {
            app.rt = Some(resolve_str(pool, cur.read_var_u32()?)?);
        }
        if (ext & EXT_TRANSFORM) != 0 {
            app.tr = Some([
                cur.read_f32()?,
                cur.read_f32()?,
                cur.read_f32()?,
                cur.read_f32()?,
                cur.read_f32()?,
                cur.read_f32()?,
            ]);
        }
        if (ext & EXT_MOUSE_OPACITY) != 0 {
            let m = cur.read_f32()?;
            app.m = if m.is_finite() {
                Some(m.round().clamp(0.0, 255.0) as u8)
            } else {
                None
            };
        }
        if (ext & EXT_MAPTEXT) != 0 {
            app.mt = Some(resolve_str(pool, cur.read_var_u32()?)?);
        }
        if (ext & EXT_MAPTEXT_BOX) != 0 {
            let bmask = cur.read_u8()?;
            if (bmask & 1) != 0 {
                app.mw = Some(cur.read_f32()?);
            }
            if (bmask & 2) != 0 {
                app.mh = Some(cur.read_f32()?);
            }
            if (bmask & 4) != 0 {
                app.mx = Some(cur.read_f32()?);
            }
            if (bmask & 8) != 0 {
                app.my = Some(cur.read_f32()?);
            }
        }
        if (ext & EXT_SURFACE) != 0 {
            app.surface = Some(true);
        }
        if (ext & EXT_OID) != 0 {
            app.oid = Some(u64::from(cur.read_var_u32()?));
        }
        if (ext & EXT_VI) != 0 {
            app.vi = Some(u64::from(cur.read_var_u32()?));
        }
        if (ext & EXT_COMPLEX) != 0 {
            let cm = cur.read_u8()?;
            if (cm & COMPLEX_FILTERS) != 0 {
                let raw = resolve_str(pool, cur.read_var_u32()?)?;
                match serde_json::from_str::<Vec<AppearanceFilter>>(&raw) {
                    Ok(filters) => app.filters = Some(filters),
                    Err(e) => {
                        // Try salvaging individual valid filter objects if the outer array has a bad item.
                        if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&raw) {
                            let salvaged: Vec<AppearanceFilter> = items
                                .into_iter()
                                .filter_map(|v| serde_json::from_value::<AppearanceFilter>(v).ok())
                                .collect();
                            tracing::warn!(
                                "Malformed DMRB filters JSON ({e}); salvaged {} valid filter(s)",
                                salvaged.len()
                            );
                            if !salvaged.is_empty() {
                                app.filters = Some(salvaged);
                            }
                        } else {
                            tracing::warn!("Skipping malformed DMRB filters JSON: {e}");
                        }
                    }
                }
            }
            if (cm & COMPLEX_ANIM_TRACKS) != 0 {
                let raw = resolve_str(pool, cur.read_var_u32()?)?;
                match serde_json::from_str::<Vec<AnimTrack>>(&raw) {
                    Ok(tracks) => app.an = Some(tracks),
                    Err(e) => {
                        tracing::warn!("Skipping malformed DMRB anim tracks JSON: {e}");
                    }
                }
            }
            if (cm & COMPLEX_ANIM_SLICE) != 0 {
                let raw = resolve_str(pool, cur.read_var_u32()?)?;
                match serde_json::from_str::<Value>(&raw) {
                    Ok(val) => app.anim_slice = Some(val),
                    Err(e) => {
                        tracing::warn!("Skipping malformed DMRB anim slice JSON: {e}");
                    }
                }
            }
            if (cm & COMPLEX_PARTICLES) != 0 {
                let raw = resolve_str(pool, cur.read_var_u32()?)?;
                match serde_json::from_str::<Value>(&raw) {
                    Ok(val) => app.particles = Some(val),
                    Err(e) => {
                        tracing::warn!("Skipping malformed DMRB particles JSON: {e}");
                    }
                }
            }
            if (cm & COMPLEX_EXTRA) != 0 {
                let raw = resolve_str(pool, cur.read_var_u32()?)?;
                if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) {
                    if let Some(gs) = map
                        .get("gs")
                        .and_then(Value::as_f64)
                        .filter(|f| f.is_finite())
                    {
                        app.gs = Some(gs as f32);
                    }
                }
            }
        }
    }
    Ok(app)
}

fn read_layer_list(
    cur: &mut Cursor<'_>,
    pool: &[Arc<str>],
    apps: &mut ViewAppearances,
    depth: u8,
) -> Result<Vec<App>, String> {
    let len = cur.read_var_u32()? as usize;
    if len > MAX_LAYERS_PER_APP {
        return Err(format!(
            "DMRB layer list length {len} exceeds limit {MAX_LAYERS_PER_APP}"
        ));
    }
    let mut items = Vec::with_capacity(len.min(64));
    for _ in 0..len {
        match cur.read_u8()? {
            0 => {
                let slot = usize::from(cur.read_u16()?);
                if slot >= LAYER_SLOT_CAPACITY {
                    return Err(format!("DMRB layer slot {slot} out of range"));
                }
                let layer = apps.get_layer_slot_ref(slot).map_err(|e| e.to_string())?;
                items.push(layer.clone());
            }
            1 => {
                let slot = usize::from(cur.read_u16()?);
                if slot >= LAYER_SLOT_CAPACITY {
                    return Err(format!("DMRB layer slot {slot} out of range"));
                }
                let inner = read_app(cur, pool, apps, depth)?;
                apps.set_layer_slot(slot, Arc::new(inner.clone()))
                    .map_err(|e| e.to_string())?;
                items.push(inner);
            }
            2 => {
                items.push(read_app(cur, pool, apps, depth)?);
            }
            tag => return Err(format!("unknown DMRB layer ref tag {tag}")),
        }
    }
    Ok(items)
}

fn read_order(
    cur: &mut Cursor<'_>,
    use_runs: bool,
) -> Result<(Option<Option<Vec<OrderRun>>>, Vec<u64>), String> {
    if use_runs {
        match cur.read_u8()? {
            0 => Ok((Some(None), Vec::new())),
            1 => {
                let count = cur.read_var_u32()? as usize;
                if count > MAX_ROWS {
                    return Err(format!(
                        "DMRB order run op count {count} exceeds limit {MAX_ROWS}"
                    ));
                }
                let mut ops = Vec::with_capacity(count.min(1024));
                for _ in 0..count {
                    let raw = cur.read_var_u32()?;
                    if (raw & 1) == 0 {
                        let start = (raw >> 1) as usize;
                        let len = cur.read_var_u32()? as usize;
                        ops.push(OrderRun::Range { start, len });
                    } else {
                        ops.push(OrderRun::Id(u64::from(raw >> 1)));
                    }
                }
                Ok((Some(Some(ops)), Vec::new()))
            }
            2 => {
                let count = cur.read_var_u32()? as usize;
                if count > MAX_ROWS {
                    return Err(format!(
                        "DMRB order id count {count} exceeds limit {MAX_ROWS}"
                    ));
                }
                let mut ids = Vec::with_capacity(count.min(1024));
                for _ in 0..count {
                    ids.push(u64::from(cur.read_var_u32()?));
                }
                Ok((None, ids))
            }
            mode => Err(format!("unknown DMRB order_mode {mode}")),
        }
    } else {
        let count = cur.read_var_u32()? as usize;
        if count > MAX_ROWS {
            return Err(format!(
                "DMRB order id count {count} exceeds limit {MAX_ROWS}"
            ));
        }
        let mut ids = Vec::with_capacity(count.min(1024));
        for _ in 0..count {
            ids.push(u64::from(cur.read_var_u32()?));
        }
        Ok((None, ids))
    }
}

/// Decode a canonical 38-byte `DMRB` v1 binary view packet into a `DecodedView`,
/// updating `apps`'s appearance/layer dictionaries and ordered row snapshots in place.
pub fn decode_dmrb_frame(bytes: &[u8], apps: &mut ViewAppearances) -> Result<DecodedView, String> {
    decode_dmrb_frame_inner(bytes, apps, false).map(|v| match v {
        DmrbDecodedOut::Owned(view) => view,
        DmrbDecodedOut::Shared(_) => unreachable!(),
    })
}

/// Decode a canonical 38-byte `DMRB` v1 binary view packet directly into a shared
/// `Arc<DecodedView>` without duplicating all ~1,500-2,000 `AtomRow`s and `ScreenObjRow`s
/// between `ViewAppearances` and the returned view.
pub fn decode_dmrb_frame_shared(
    bytes: &[u8],
    apps: &mut ViewAppearances,
) -> Result<Arc<DecodedView>, String> {
    decode_dmrb_frame_inner(bytes, apps, true).map(|v| match v {
        DmrbDecodedOut::Shared(view) => view,
        DmrbDecodedOut::Owned(_) => unreachable!(),
    })
}

enum DmrbDecodedOut {
    Owned(DecodedView),
    Shared(Arc<DecodedView>),
}

fn decode_dmrb_frame_inner(
    bytes: &[u8],
    apps: &mut ViewAppearances,
    shared: bool,
) -> Result<DmrbDecodedOut, String> {
    let (header, flags) = peek_dmrb_header(bytes)?;

    let inflated_storage: Vec<u8>;
    let body: &[u8] = if (flags & DMRB_FLAG_COMPRESSED_DEFLATE) != 0 {
        if bytes.len() < DMRB_HEADER_LEN + 4 {
            return Err("truncated compressed DMRB header".to_string());
        }
        let expected_len = u32::from_le_bytes([
            bytes[DMRB_HEADER_LEN],
            bytes[DMRB_HEADER_LEN + 1],
            bytes[DMRB_HEADER_LEN + 2],
            bytes[DMRB_HEADER_LEN + 3],
        ]) as usize;
        if expected_len > MAX_DMRB_PAYLOAD_BYTES {
            return Err(format!(
                "DMRB inflated body length {expected_len} exceeds safety limit {MAX_DMRB_PAYLOAD_BYTES}"
            ));
        }
        let decoder = DeflateDecoder::new(&bytes[DMRB_HEADER_LEN + 4..]);
        let mut limited = decoder.take((expected_len as u64) + 1);
        let mut out = Vec::with_capacity(expected_len.min(65_536));
        limited
            .read_to_end(&mut out)
            .map_err(|e| format!("DMRB DEFLATE decompression failed: {e}"))?;
        if out.len() != expected_len {
            return Err(format!(
                "DMRB inflated length mismatch: expected {expected_len}, got {}",
                out.len()
            ));
        }
        inflated_storage = out;
        &inflated_storage
    } else {
        let raw = &bytes[DMRB_HEADER_LEN..];
        if raw.len() > MAX_DMRB_PAYLOAD_BYTES {
            return Err(format!(
                "DMRB body length {} exceeds limit {MAX_DMRB_PAYLOAD_BYTES}",
                raw.len()
            ));
        }
        raw
    };

    if !header.is_delta {
        apps.reset_dictionaries();
    }

    let mut cur = Cursor::new(body);

    // Section 1: Frame-local deduplicated string pool
    let pool = read_string_pool(&mut cur)?;

    // Section 2: Layer table definitions
    let layer_def_count = cur.read_var_u32()? as usize;
    if layer_def_count > MAX_DEFS {
        return Err(format!(
            "DMRB layer_def_count {layer_def_count} exceeds limit {MAX_DEFS}"
        ));
    }
    for _ in 0..layer_def_count {
        let slot = usize::from(cur.read_u16()?);
        if slot >= LAYER_SLOT_CAPACITY {
            return Err(format!("DMRB layer def slot {slot} out of range"));
        }
        let app = read_app(&mut cur, &pool, apps, 0)?;
        apps.set_layer_slot(slot, Arc::new(app))
            .map_err(|e| e.to_string())?;
    }

    // Section 3: Appearance table definitions
    let app_def_count = cur.read_var_u32()? as usize;
    if app_def_count > MAX_DEFS {
        return Err(format!(
            "DMRB app_def_count {app_def_count} exceeds limit {MAX_DEFS}"
        ));
    }
    for _ in 0..app_def_count {
        let slot = usize::from(cur.read_u16()?);
        if slot >= APPEARANCE_SLOT_CAPACITY {
            return Err(format!("DMRB app def slot {slot} out of range"));
        }
        let app = read_app(&mut cur, &pool, apps, 0)?;
        apps.set_appearance_slot(slot, Arc::new(app))
            .map_err(|e| e.to_string())?;
    }

    // Section 4: Bitmask-packed sparse atom rows
    let empty_str = apps.empty_arc_str();
    let atom_count = cur.read_var_u32()? as usize;
    if atom_count > MAX_ROWS {
        return Err(format!(
            "DMRB atom_count {atom_count} exceeds limit {MAX_ROWS}"
        ));
    }
    let mut atoms = Vec::with_capacity(atom_count.min(1024));
    for _ in 0..atom_count {
        let mask = cur.read_u8()?;
        let rank = mask & ATOM_RANK_MASK;
        let id = u64::from(cur.read_var_u32()?);
        let (x, y) = if (mask & ATOM_COORD_WIDE) == 0 {
            let rx = cur.read_u8()? as i8;
            let ry = cur.read_u8()? as i8;
            (
                header.eye_x.wrapping_add(i32::from(rx)),
                header.eye_y.wrapping_add(i32::from(ry)),
            )
        } else {
            (cur.read_var_i32()?, cur.read_var_i32()?)
        };
        let name = if (mask & ATOM_HAS_NAME) != 0 {
            resolve_arc_str(&pool, cur.read_var_u32()?, &empty_str)?
        } else {
            Arc::clone(&empty_str)
        };
        let app = match (mask & ATOM_APP_MODE_MASK) >> ATOM_APP_MODE_SHIFT {
            0 => {
                let slot = usize::from(cur.read_u16()?);
                if slot >= APPEARANCE_SLOT_CAPACITY {
                    return Err(format!("DMRB appearance slot {slot} out of range"));
                }
                apps.get_appearance_slot(slot).map_err(|e| e.to_string())?
            }
            1 => {
                let slot = usize::from(cur.read_u16()?);
                if slot >= APPEARANCE_SLOT_CAPACITY {
                    return Err(format!("DMRB appearance slot {slot} out of range"));
                }
                let parsed = Arc::new(read_app(&mut cur, &pool, apps, 0)?);
                apps.set_appearance_slot(slot, Arc::clone(&parsed))
                    .map_err(|e| e.to_string())?;
                parsed
            }
            2 => Arc::new(read_app(&mut cur, &pool, apps, 0)?),
            m => return Err(format!("invalid DMRB atom app mode {m}")),
        };
        let glide = if (mask & ATOM_HAS_GLIDE) != 0 {
            Some(cur.read_f32()?)
        } else {
            None
        };
        let (loc, anchor_x, anchor_y, loc_mouse, loc_plane) = if (mask & ATOM_IS_IMAGE) != 0 {
            let loc = u64::from(cur.read_var_u32()?);
            let ax = cur.read_f32()?;
            let ay = cur.read_f32()?;
            let mp = cur.read_u8()?;
            let lm = mp & 0x7F;
            let lp = if (mp & 0x80) != 0 {
                let v = cur.read_f32()?;
                v.is_finite()
                    .then(|| v.round().clamp(i32::MIN as f32, i32::MAX as f32) as i32)
            } else {
                None
            };
            (Some(loc), Some(ax), Some(ay), Some(lm), lp)
        } else {
            (None, None, None, None, None)
        };
        atoms.push(AtomRow {
            id,
            x,
            y,
            rank,
            name,
            app,
            glide,
            loc,
            anchor_x,
            anchor_y,
            loc_mouse,
            loc_plane,
        });
    }

    // Section 5: Compact pose deltas
    let poses = if (flags & DMRB_FLAG_HAS_POSES) != 0 {
        let count = cur.read_var_u32()? as usize;
        if count > MAX_ROWS {
            return Err(format!("DMRB pose_count {count} exceeds limit {MAX_ROWS}"));
        }
        let mut out = Vec::with_capacity(count.min(256));
        for _ in 0..count {
            let pf = cur.read_u8()?;
            let id = u64::from(cur.read_var_u32()?);
            let (x, y) = if (pf & POSE_COORD_WIDE) == 0 {
                let rx = cur.read_u8()? as i8;
                let ry = cur.read_u8()? as i8;
                (
                    header.eye_x.wrapping_add(i32::from(rx)),
                    header.eye_y.wrapping_add(i32::from(ry)),
                )
            } else {
                (cur.read_var_i32()?, cur.read_var_i32()?)
            };
            let (sx, sy) = if (pf & POSE_HAS_STEP) != 0 {
                (f32::from(cur.read_i16()?), f32::from(cur.read_i16()?))
            } else {
                (0.0, 0.0)
            };
            let glide = if (pf & POSE_HAS_GLIDE) != 0 {
                cur.read_f32()?
            } else {
                0.0
            };
            let dir = if (pf & POSE_DIR_WIDE) != 0 {
                cur.read_var_i32()?.clamp(0, i32::from(u8::MAX)) as u8
            } else {
                pf & POSE_DIR_MASK
            };
            out.push(PoseDelta {
                id,
                x,
                y,
                sx,
                sy,
                dir,
                glide,
            });
        }
        out
    } else {
        Vec::new()
    };

    // Section 6: Atom order (iff DELTA)
    let use_order_runs = (flags & DMRB_FLAG_HAS_ORDER_RUNS) != 0;
    let (atom_runs, atom_legacy) = if header.is_delta {
        read_order(&mut cur, use_order_runs)?
    } else {
        (None, Vec::new())
    };

    // Section 7: Screen HUD rows & screen order (iff FLAG_HAS_SCREEN)
    let (screen, screen_runs, screen_legacy) = if (flags & DMRB_FLAG_HAS_SCREEN) != 0 {
        let count = cur.read_var_u32()? as usize;
        if count > MAX_ROWS {
            return Err(format!(
                "DMRB screen_count {count} exceeds limit {MAX_ROWS}"
            ));
        }
        let mut rows = Vec::with_capacity(count.min(256));
        for _ in 0..count {
            let sm = cur.read_u8()?;
            let id = u64::from(cur.read_var_u32()?);
            let screen_loc = if (sm & SCREEN_HAS_LOC) != 0 {
                resolve_arc_str(&pool, cur.read_var_u32()?, &empty_str)?
            } else {
                Arc::clone(&empty_str)
            };
            let name = if (sm & SCREEN_HAS_NAME) != 0 {
                resolve_arc_str(&pool, cur.read_var_u32()?, &empty_str)?
            } else {
                Arc::clone(&empty_str)
            };
            let app = match (sm & SCREEN_APP_MODE_MASK) >> SCREEN_APP_MODE_SHIFT {
                0 => {
                    let slot = usize::from(cur.read_u16()?);
                    if slot >= APPEARANCE_SLOT_CAPACITY {
                        return Err(format!("DMRB screen app slot {slot} out of range"));
                    }
                    apps.get_appearance_slot(slot).map_err(|e| e.to_string())?
                }
                1 => {
                    let slot = usize::from(cur.read_u16()?);
                    if slot >= APPEARANCE_SLOT_CAPACITY {
                        return Err(format!("DMRB screen app slot {slot} out of range"));
                    }
                    let parsed = Arc::new(read_app(&mut cur, &pool, apps, 0)?);
                    apps.set_appearance_slot(slot, Arc::clone(&parsed))
                        .map_err(|e| e.to_string())?;
                    parsed
                }
                2 => Arc::new(read_app(&mut cur, &pool, apps, 0)?),
                m => return Err(format!("invalid DMRB screen app mode {m}")),
            };
            rows.push(ScreenObjRow {
                id,
                screen_loc,
                name,
                app,
            });
        }
        let (sr, sl) = if header.is_delta {
            read_order(&mut cur, use_order_runs)?
        } else {
            (None, Vec::new())
        };
        (rows, sr, sl)
    } else if header.is_delta {
        // Screen section omitted on a delta frame means screen order & rows are unchanged.
        (Vec::new(), Some(None), Vec::new())
    } else {
        (Vec::new(), None, Vec::new())
    };

    // Section 8: Extras
    let mut mob_id = None;
    let mut eye_id = None;
    let mut eye_mount = None;
    let mut eye_step = None;
    let mut eye_pixel = [0.0f32; 2];
    let mut client_anim = None;
    let mut eye_glide = None;
    let mut sight_flags = 0u32;
    let mut sight_shade = None;
    let mut sight_opaque = None;
    let mut sight_turf_opaque = None;
    let mut edge_guard = Vec::new();
    let mut edge_forget = Vec::new();
    let mut cz_present = false;

    if (flags & DMRB_FLAG_HAS_EXTRAS) != 0 {
        let em = cur.read_u16()?;
        if (em & EXTRA_MOB_ID) != 0 {
            mob_id = Some(u64::from(cur.read_var_u32()?));
        }
        if (em & EXTRA_EYE_ID) != 0 {
            eye_id = Some(u64::from(cur.read_var_u32()?));
        }
        if (em & EXTRA_EYE_MOUNT) != 0 {
            eye_mount = Some(u64::from(cur.read_var_u32()?));
        }
        if (em & EXTRA_EYE_STEP) != 0 {
            eye_step = Some([cur.read_var_i32()? as f32, cur.read_var_i32()? as f32]);
        }
        if (em & EXTRA_EYE_GLIDE) != 0 {
            eye_glide = Some(cur.read_f32()?);
        }
        if (em & EXTRA_SIGHT_FLAGS) != 0 {
            sight_flags = cur.read_var_i32()? as u32;
        }
        if (em & EXTRA_SIGHT_SHADE) != 0 {
            let nibbles = cur.read_var_u32()?;
            let blen = cur.read_var_u32()? as usize;
            if blen > 8192 {
                return Err(format!("DMRB sightShade byte length {blen} exceeds limit"));
            }
            let data = cur.read_slice(blen)?;
            sight_shade = Some(bitmask_to_hex(nibbles, data));
        }
        if (em & EXTRA_SIGHT_OPAQUE) != 0 {
            let nibbles = cur.read_var_u32()?;
            let blen = cur.read_var_u32()? as usize;
            if blen > 8192 {
                return Err(format!("DMRB sightOpaque byte length {blen} exceeds limit"));
            }
            let data = cur.read_slice(blen)?;
            sight_opaque = Some(bitmask_to_hex(nibbles, data));
        }
        if (em & EXTRA_EDGE_GUARD) != 0 {
            let count = cur.read_var_u32()? as usize;
            if count > MAX_ROWS {
                return Err(format!("DMRB edgeGuard count {count} exceeds limit"));
            }
            edge_guard.reserve(count);
            for _ in 0..count {
                edge_guard.push(u64::from(cur.read_var_u32()?));
            }
        }
        if (em & EXTRA_EDGE_FORGET) != 0 {
            let count = cur.read_var_u32()? as usize;
            if count > MAX_ROWS {
                return Err(format!("DMRB edgeForget count {count} exceeds limit"));
            }
            edge_forget.reserve(count);
            for _ in 0..count {
                let x = cur.read_var_i32()?;
                let y = cur.read_var_i32()?;
                edge_forget.push([x, y]);
            }
        }
        if (em & EXTRA_MOVE_TRACE) != 0 {
            let _seq = cur.read_var_u32()?;
            match cur.read_u8()? {
                0..=3 => {}
                4 => {
                    let len = cur.read_var_u32()? as usize;
                    if len > 256 {
                        return Err("DMRB moveTrace path too long".to_string());
                    }
                    let slice = cur.read_slice(len)?;
                    std::str::from_utf8(slice)
                        .map_err(|e| format!("invalid DMRB moveTrace UTF-8: {e}"))?;
                }
                t => return Err(format!("unknown DMRB moveTrace path tag {t}")),
            }
            let _dx = cur.read_var_i32()?;
            let _dy = cur.read_var_i32()?;
        }
        if (em & EXTRA_EYE_PIXEL) != 0 {
            let px = cur.read_f32()?;
            let py = cur.read_f32()?;
            eye_pixel = [
                if px.is_finite() { px } else { 0.0 },
                if py.is_finite() { py } else { 0.0 },
            ];
        }
        if (em & EXTRA_CLIENT_ANIM) != 0 {
            let len = cur.read_var_u32()? as usize;
            if len > MAX_CLIENT_ANIM_BYTES {
                return Err(format!(
                    "DMRB clientAnim byte length {len} exceeds limit {MAX_CLIENT_ANIM_BYTES}"
                ));
            }
            let slice = cur.read_slice(len)?;
            std::str::from_utf8(slice)
                .map_err(|e| format!("invalid DMRB clientAnim UTF-8: {e}"))?;
            match serde_json::from_slice::<Vec<AnimTrack>>(slice) {
                Ok(tracks) if !tracks.is_empty() => client_anim = Some(tracks),
                Ok(_) => {}
                Err(e) => {
                    tracing::warn!("Skipping malformed DMRB clientAnim JSON: {e}");
                }
            }
        }
        if (em & EXTRA_SIGHT_TURF_OPAQUE) != 0 {
            let nibbles = cur.read_var_u32()?;
            let blen = cur.read_var_u32()? as usize;
            if blen > 8192 {
                return Err(format!(
                    "DMRB sightTurfOpaque byte length {blen} exceeds limit"
                ));
            }
            let data = cur.read_slice(blen)?;
            sight_turf_opaque = Some(bitmask_to_hex(nibbles, data));
        }
        cz_present = (em & EXTRA_CZ_PRESENT) != 0;
        let _ac_present = (em & EXTRA_AC_PRESENT) != 0;
    }

    let (mut ack_seq, mut sight_solid_opaque, mut visible_lights, mut eye_step_frac) =
        (None, None, None, None);
    if body.get(cur.pos) == Some(&0xe2) {
        cur.pos += 1;
        let mask = cur.read_u16()?;
        if mask == 0 || mask & !15 != 0 {
            return Err("unknown EXT2 mask".into());
        }
        if mask & 1 != 0 {
            ack_seq = Some(cur.read_var_u32()?);
        }
        if mask & 2 != 0 {
            let n = cur.read_var_u32()?;
            let len = cur.read_var_u32()? as usize;
            if len > 8192 || len != n.div_ceil(2) as usize {
                return Err("invalid EXT2 solid mask length".into());
            }
            sight_solid_opaque = Some(bitmask_to_hex(n, cur.read_slice(len)?));
        }
        if mask & 4 != 0 {
            let count = cur.read_var_u32()?;
            if count > 64 {
                return Err("too many EXT2 lights".into());
            }
            let mut lights = Vec::with_capacity(count as usize);
            for _ in 0..count {
                let l = super::VisibleLight {
                    x_px: cur.read_f32()?,
                    y_px: cur.read_f32()?,
                    radius_px: cur.read_f32()?,
                    bulb_r: cur.read_f32()?,
                    rgb: cur.read_slice(4)?[..3].try_into().unwrap(),
                    dir_deg: cur.read_i16()?,
                    cone_half_deg: cur.read_u16()?,
                };
                if !l.valid() {
                    return Err("invalid EXT2 light".into());
                }
                lights.push(l);
            }
            visible_lights = Some(lights);
        }
        if mask & 8 != 0 {
            eye_step_frac = Some([
                cur.read_var_i32()? as f32 / 16.,
                cur.read_var_i32()? as f32 / 16.,
            ]);
            eye_step = eye_step_frac;
        }
    }
    if cur.pos != body.len() {
        return Err(format!(
            "trailing {} unread bytes in DMRB packet",
            body.len() - cur.pos
        ));
    }

    let (out_atoms, out_screen) = if shared {
        if !header.is_delta {
            (atoms, screen)
        } else {
            apps.build_delta_rows_direct(
                atom_runs.as_ref(),
                &atom_legacy,
                atoms,
                &poses,
                screen_runs.as_ref(),
                &screen_legacy,
                screen,
            )
            .map_err(|e| e.to_string())?
        }
    } else {
        if !header.is_delta {
            apps.apply_decoded_full(atoms, screen);
        } else {
            apps.apply_decoded_delta(
                atom_runs.as_ref(),
                &atom_legacy,
                atoms,
                &poses,
                screen_runs.as_ref(),
                &screen_legacy,
                screen,
            )
            .map_err(|e| e.to_string())?;
        }
        (apps.current_atoms().to_vec(), apps.current_screen().to_vec())
    };

    apps.set_edge_updates(edge_guard, edge_forget);

    let view = DecodedView {
        is_delta: header.is_delta,
        ack_seq,
        sight_solid_opaque,
        visible_lights,
        eye_step_frac,
        mob_id,
        eye_id,
        eye_step,
        eye_pixel,
        client_anim,
        eye_glide,
        eye_mount,
        sight_shade,
        sight_opaque,
        sight_turf_opaque,
        sight_flags,
        cx: header.eye_x,
        cy: header.eye_y,
        cz: cz_present.then_some(header.eye_z),
        rx: header.rx(),
        ry: header.ry(),
        wt: header.world_time.map(f64::from),
        tl: if header.tick_lag.is_finite() && header.tick_lag > 0.0 {
            f64::from(header.tick_lag)
        } else {
            0.5
        },
        pipeline: header.pipeline,
        atoms: out_atoms,
        screen: out_screen,
    };

    if shared {
        Ok(DmrbDecodedOut::Shared(apps.commit_shared_view(view)))
    } else {
        Ok(DmrbDecodedOut::Owned(view.with_fractional_eye()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::AppearanceFilter;

    #[test]
    fn dmrb_decode_preserves_edge_guard_and_edge_forget() {
        // Build a minimal uncompressed DMRB full frame carrying EXTRA_EDGE_GUARD + EXTRA_EDGE_FORGET.
        let mut body = Vec::new();
        // Sections 1..4: empty string pool, layer defs, app defs, atom rows.
        write_uleb128(&mut body, 0);
        write_uleb128(&mut body, 0);
        write_uleb128(&mut body, 0);
        write_uleb128(&mut body, 0);
        // Section 8: extras bitmask + edgeGuard + edgeForget
        let em: u16 = EXTRA_EDGE_GUARD | EXTRA_EDGE_FORGET;
        body.extend_from_slice(&em.to_le_bytes());
        // edgeGuard: [101, 202, 303]
        write_uleb128(&mut body, 3);
        write_uleb128(&mut body, 101);
        write_uleb128(&mut body, 202);
        write_uleb128(&mut body, 303);
        // edgeForget: [[10, -5], [11, 20]]
        write_uleb128(&mut body, 2);
        write_sleb128(&mut body, 10);
        write_sleb128(&mut body, -5);
        write_sleb128(&mut body, 11);
        write_sleb128(&mut body, 20);

        let mut frame = Vec::with_capacity(DMRB_HEADER_LEN + body.len());
        frame.extend_from_slice(&DMRB_MAGIC);
        frame.push(DMRB_VERSION);
        frame.push(DMRB_FLAG_FULL | DMRB_FLAG_HAS_EXTRAS | DMRB_FLAG_PIPELINE);
        frame.extend_from_slice(&1u32.to_le_bytes()); // seq
        frame.extend_from_slice(&50i32.to_le_bytes()); // eye_x
        frame.extend_from_slice(&60i32.to_le_bytes()); // eye_y
        frame.extend_from_slice(&1i32.to_le_bytes()); // eye_z
        frame.extend_from_slice(&15u16.to_le_bytes()); // view_w (rx = 7)
        frame.extend_from_slice(&15u16.to_le_bytes()); // view_h (ry = 7)
        frame.extend_from_slice(&32u16.to_le_bytes()); // icon_w
        frame.extend_from_slice(&32u16.to_le_bytes()); // icon_h
        frame.extend_from_slice(&100.0f32.to_le_bytes()); // world_time
        frame.extend_from_slice(&0.5f32.to_le_bytes()); // tick_lag
        assert_eq!(frame.len(), DMRB_HEADER_LEN);
        frame.extend_from_slice(&body);

        let mut apps = ViewAppearances::new();
        let view = decode_dmrb_frame(&frame, &mut apps).expect("DMRB with edges should decode");
        assert_eq!(view.cx, 50);
        assert_eq!(view.cy, 60);
        assert_eq!(apps.last_edge_guard(), &[101, 202, 303]);
        assert_eq!(apps.last_edge_forget(), &[[10, -5], [11, 20]]);
    }

    #[test]
    fn dmrb_full_delta_roundtrip_preserves_images_poses_fog_complex_and_sanitizes_tl() {
        let hero_app = App {
            i: Some("icons/mob/human.dmi".into()),
            s: Some("human_s".into()),
            d: Some(2),
            l: Some(4.0),
            p: Some(0),
            a: Some(255.0),
            c: Some(WireColor::Hex("#ccffee".into())),
            f: Some(32),
            mt: Some("<span class='maptext'>Hi</span>".into()),
            mw: Some(64.0),
            mh: Some(32.0),
            filters: Some(vec![AppearanceFilter {
                filter_type: Some("outline".into()),
                size: Some(1.0),
                ..Default::default()
            }]),
            particles: Some(serde_json::json!({ "count": 12, "lifespan": 10 })),
            o: Some(vec![App {
                i: Some("icons/mob/clothing/hat.dmi".into()),
                s: Some("cap".into()),
                ..Default::default()
            }]),
            ..Default::default()
        };
        let img_app = App {
            i: Some("icons/effects/chat.dmi".into()),
            s: Some("typing".into()),
            p: Some(-32767), // FLOAT_PLANE
            ..Default::default()
        };
        let hud_app = App {
            i: Some("icons/hud.dmi".into()),
            s: Some("intent_help".into()),
            p: Some(22),
            ..Default::default()
        };

        let full_spec = DmrbFrameSpec {
            is_delta: false,
            pipeline: true,
            cx: 100,
            cy: 120,
            cz: Some(1),
            rx: 2,
            ry: 2,
            wt: Some(42.5),
            tl: f64::NAN, // invalid tick_lag must sanitize to 0.5 on decode
            mob_id: Some(7),
            eye_id: Some(7),
            eye_step: Some([4.0, -2.0]),
            eye_glide: Some(8.0),
            sight_flags: 4,
            sight_shade: Some("0f00001".into()),
            sight_opaque: Some("f000000".into()),
            atoms: vec![
                DmrbAtomSpec {
                    id: 7,
                    x: 100,
                    y: 120,
                    rank: 2,
                    name: "Captain".into(),
                    app: DmrbAppRef::Define(0, hero_app),
                    glide: Some(8.0),
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                },
                DmrbAtomSpec {
                    id: 8,
                    x: 100,
                    y: 120,
                    rank: 2,
                    name: String::new(),
                    app: DmrbAppRef::Inline(img_app),
                    glide: None,
                    loc: Some(7),
                    anchor_x: Some(2.0),
                    anchor_y: Some(16.0),
                    loc_mouse: Some(1),
                    loc_plane: Some(4),
                },
            ],
            screen: vec![DmrbScreenSpec {
                id: 90,
                screen_loc: "SOUTH,WEST".into(),
                name: "intent".into(),
                app: DmrbAppRef::Inline(hud_app),
            }],
            ..Default::default()
        };

        let full_pkt =
            encode_dmrb_frame(&full_spec, true).expect("encode compressed full DMRB frame");
        assert!(is_dmrb_frame(&full_pkt));

        let mut apps = ViewAppearances::new();
        let v1 = decode_dmrb_frame(&full_pkt, &mut apps).expect("decode full DMRB frame");
        assert!(!v1.is_delta);
        assert_eq!(v1.mob_id, Some(7));
        assert_eq!(v1.eye_step, Some([4.0, -2.0]));
        assert_eq!(v1.eye_glide, Some(8.0));
        assert_eq!(v1.sight_flags, 4);
        assert_eq!(v1.sight_shade.as_deref(), Some("0f00001"));
        assert_eq!(v1.sight_opaque.as_deref(), Some("f000000"));
        assert_eq!(v1.tl, 0.5);
        assert_eq!(v1.atoms.len(), 2);
        assert_eq!(
            v1.atoms[0].app.mt.as_deref(),
            Some("<span class='maptext'>Hi</span>")
        );
        assert_eq!(v1.atoms[0].app.filters.as_ref().map(Vec::len), Some(1));
        assert!(v1.atoms[0].app.particles.is_some());
        assert_eq!(v1.atoms[0].app.o.as_ref().map(Vec::len), Some(1));
        assert_eq!(v1.atoms[1].loc, Some(7));
        assert_eq!(v1.atoms[1].loc_plane, Some(4));
        assert_eq!(v1.screen.len(), 1);

        // Delta frame moving atom 7 via pose delta while preserving unchanged screen HUD.
        let delta_spec = DmrbFrameSpec {
            is_delta: true,
            pipeline: true,
            cx: 101,
            cy: 120,
            cz: Some(1),
            rx: 2,
            ry: 2,
            wt: Some(43.0),
            tl: 0.5,
            mob_id: Some(7),
            eye_id: Some(7),
            eye_glide: Some(8.0),
            sight_flags: 4,
            sight_shade: Some("0f00001".into()),
            sight_opaque: Some("f000000".into()),
            poses: vec![PoseDelta {
                id: 7,
                x: 101,
                y: 120,
                sx: 0.0,
                sy: 0.0,
                dir: 4,
                glide: 8.0,
            }],
            atom_order: DmrbOrderSpec::Unchanged,
            screen_order: DmrbOrderSpec::Unchanged,
            ..Default::default()
        };
        let delta_pkt = encode_dmrb_frame(&delta_spec, false).expect("encode delta DMRB frame");
        let v2 = decode_dmrb_frame(&delta_pkt, &mut apps).expect("decode delta DMRB frame");
        assert!(v2.is_delta);
        assert_eq!(v2.atoms.len(), 2);
        assert_eq!(v2.atoms[0].x, 101);
        assert_eq!(v2.atoms[0].app.d, Some(4));
        assert_eq!(v2.atoms[0].glide, Some(8.0));
        assert_eq!(v2.screen.len(), 1);
    }

    #[test]
    fn decode_dmrb_frame_skips_malformed_complex_json_fields_without_disconnecting() {
        // Hand-craft a minimal valid DMRB v1 uncompressed full frame containing 2 atoms:
        // - Atom 77 has corrupt JSON in all 4 complex fields (`filters`, `an`, `anim_slice`, `particles`)
        // - Atom 78 has a `filters` JSON array with 1 valid filter (with malformed transform) + 1 non-object item
        let strings = [
            "icons/mob/human.dmi",
            "idle",
            "Player",
            "{not_valid_filters",
            "{not_valid_anim_tracks",
            "{not_valid_anim_slice",
            "{not_valid_particles",
            r#"[{"type":"blur","size":2,"transform":[1,2,3]}, "bad_entry"]"#,
            "Salvaged",
        ];
        let mut body = Vec::new();
        // Section 1: String pool
        write_var_u32(&mut body, strings.len() as u32);
        for s in strings {
            write_var_u32(&mut body, s.len() as u32);
            body.extend_from_slice(s.as_bytes());
        }
        // Section 2: Layer table definitions (0)
        write_var_u32(&mut body, 0);
        // Section 3: Appearance table definitions (0)
        write_var_u32(&mut body, 0);
        // Section 4: 2 world atoms with inline appearances
        write_var_u32(&mut body, 2); // atom count

        // Atom 1 (id=77): all 4 complex JSON fields corrupt
        let mask1: u8 = 2 | ATOM_HAS_NAME | (2 << ATOM_APP_MODE_SHIFT); // rank=2 (mob), inline app, relative coords
        body.push(mask1);
        write_var_u32(&mut body, 77); // atom id
        body.push(0); // rx = 0
        body.push(0); // ry = 0
        write_var_u32(&mut body, 3); // name = pool[2] = "Player"

        let core: u16 = APP_ICON | APP_STATE | APP_HAS_EXT;
        body.extend_from_slice(&core.to_le_bytes());
        write_var_u32(&mut body, 1); // icon = pool[0]
        write_var_u32(&mut body, 2); // state = pool[1]
        let ext: u16 = EXT_COMPLEX;
        body.extend_from_slice(&ext.to_le_bytes());
        let cm: u8 = COMPLEX_FILTERS | COMPLEX_ANIM_TRACKS | COMPLEX_ANIM_SLICE | COMPLEX_PARTICLES;
        body.push(cm);
        write_var_u32(&mut body, 4); // malformed filters
        write_var_u32(&mut body, 5); // malformed anim tracks
        write_var_u32(&mut body, 6); // malformed anim slice
        write_var_u32(&mut body, 7); // malformed particles

        // Atom 2 (id=78): filters JSON array with 1 valid object + 1 invalid string entry
        let mask2: u8 = 1 | ATOM_HAS_NAME | (2 << ATOM_APP_MODE_SHIFT); // rank=1 (obj), inline app
        body.push(mask2);
        write_var_u32(&mut body, 78);
        body.push(1); // rx = +1
        body.push(0); // ry = 0
        write_var_u32(&mut body, 9); // name = pool[8] = "Salvaged"
        body.extend_from_slice(&core.to_le_bytes());
        write_var_u32(&mut body, 1);
        write_var_u32(&mut body, 2);
        body.extend_from_slice(&ext.to_le_bytes());
        body.push(COMPLEX_FILTERS);
        write_var_u32(&mut body, 8); // partially valid filters array

        // 38-byte canonical DMRB v1 header (uncompressed full frame)
        let mut frame = Vec::with_capacity(DMRB_HEADER_LEN + body.len());
        frame.extend_from_slice(&DMRB_MAGIC);
        frame.push(DMRB_VERSION);
        frame.push(DMRB_FLAG_FULL);
        frame.extend_from_slice(&1u32.to_le_bytes()); // seq
        frame.extend_from_slice(&10i32.to_le_bytes()); // eye_x
        frame.extend_from_slice(&20i32.to_le_bytes()); // eye_y
        frame.extend_from_slice(&1i32.to_le_bytes()); // eye_z
        frame.extend_from_slice(&15u16.to_le_bytes()); // view_w
        frame.extend_from_slice(&15u16.to_le_bytes()); // view_h
        frame.extend_from_slice(&32u16.to_le_bytes()); // icon_w
        frame.extend_from_slice(&32u16.to_le_bytes()); // icon_h
        frame.extend_from_slice(&0.0f32.to_le_bytes()); // world_time
        frame.extend_from_slice(&0.5f32.to_le_bytes()); // tick_lag
        assert_eq!(frame.len(), DMRB_HEADER_LEN);
        frame.extend_from_slice(&body);

        let mut apps = ViewAppearances::new();
        let view = decode_dmrb_frame(&frame, &mut apps)
            .expect("malformed complex JSON fields must be skipped instead of erroring");
        assert_eq!(view.atoms.len(), 2);
        assert_eq!(view.atoms[0].id, 77);
        assert_eq!(view.atoms[0].name.as_ref(), "Player");
        assert_eq!(view.atoms[0].app.i.as_deref(), Some("icons/mob/human.dmi"));
        assert_eq!(view.atoms[0].app.s.as_deref(), Some("idle"));
        assert!(view.atoms[0].app.filters.is_none());
        assert!(view.atoms[0].app.an.is_none());
        assert!(view.atoms[0].app.anim_slice.is_none());
        assert!(view.atoms[0].app.particles.is_none());

        assert_eq!(view.atoms[1].id, 78);
        let salvaged = view.atoms[1]
            .app
            .filters
            .as_ref()
            .expect("valid filter entry should be salvaged from mixed array");
        assert_eq!(salvaged.len(), 1);
        assert_eq!(salvaged[0].filter_type.as_deref(), Some("blur"));
        assert_eq!(salvaged[0].size, Some(2.0));
        assert_eq!(salvaged[0].transform, None);
    }

    #[test]
    fn dmrb_roundtrip_preserves_eye_pixel_client_anim_and_zero_mouse_opacity() {
        use crate::protocol::AnimStep;

        let tracks = vec![AnimTrack {
            s: 420.5,
            st: vec![
                AnimStep {
                    t: 5.0,
                    e: 2, // SINE_EASING
                    f: None,
                    v: vec![
                        serde_json::json!(["x", 0.0, 128.0]),
                        serde_json::json!(["y", 0.0, -64.0]),
                    ],
                },
                AnimStep {
                    t: 3.0,
                    e: 2,
                    f: None,
                    v: vec![serde_json::json!(["x", 128.0, 0.0])],
                },
            ],
            l: Some(1),
            parallel: None,
            mode: None,
        }];

        let spec = DmrbFrameSpec {
            is_delta: false,
            pipeline: true,
            cx: 50,
            cy: 60,
            cz: Some(1),
            rx: 7,
            ry: 7,
            wt: Some(420.5),
            tl: 0.5,
            eye_id: Some(10),
            mob_id: Some(10),
            eye_pixel: [128.0, -64.0],
            client_anim: Some(tracks.clone()),
            atoms: vec![DmrbAtomSpec {
                id: 10,
                x: 50,
                y: 60,
                rank: 2,
                name: "ClickThroughOwner".into(),
                app: DmrbAppRef::Inline(App {
                    i: Some("icons/effects/light.dmi".into()),
                    s: Some("glow".into()),
                    m: Some(0), // top-level mouse_opacity = 0
                    o: Some(vec![App {
                        i: Some("icons/effects/light.dmi".into()),
                        s: Some("halo".into()),
                        m: Some(0), // child overlay mouse_opacity = 0
                        ..Default::default()
                    }]),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            }],
            ..Default::default()
        };

        for compress in [false, true] {
            let encoded = encode_dmrb_frame(&spec, compress).expect("encode DMRB");
            let mut apps = ViewAppearances::new();
            let decoded = decode_dmrb_frame(&encoded, &mut apps).expect("decode DMRB");
            assert_eq!(decoded.eye_pixel, [128.0, -64.0]);
            assert_eq!(decoded.client_anim, Some(tracks.clone()));
            assert_eq!(decoded.atoms.len(), 1);
            assert_eq!(decoded.atoms[0].app.m, Some(0));
            let child = &decoded.atoms[0]
                .app
                .o
                .as_ref()
                .expect("child overlay preserved")[0];
            assert_eq!(child.m, Some(0));
        }

        // Also verify EXTRA_EYE_PIXEL + EXTRA_CLIENT_ANIM decoding immediately after EXTRA_MOVE_TRACE.
        let mut body = Vec::new();
        write_var_u32(&mut body, 0); // string pool
        write_var_u32(&mut body, 0); // layer defs
        write_var_u32(&mut body, 0); // app defs
        write_var_u32(&mut body, 0); // atom rows
        let em: u16 = EXTRA_MOVE_TRACE | EXTRA_EYE_PIXEL | EXTRA_CLIENT_ANIM;
        body.extend_from_slice(&em.to_le_bytes());
        // moveTrace: seq=7, path_tag=0, dx=1, dy=0
        write_var_u32(&mut body, 7);
        body.push(0);
        write_var_i32(&mut body, 1);
        write_var_i32(&mut body, 0);
        // eyePixel: [-96.0, 32.0]
        body.extend_from_slice(&(-96.0f32).to_bits().to_le_bytes());
        body.extend_from_slice(&(32.0f32).to_bits().to_le_bytes());
        // clientAnim JSON
        let anim_json = serde_json::to_vec(&tracks).unwrap();
        write_var_u32(&mut body, anim_json.len() as u32);
        body.extend_from_slice(&anim_json);

        let mut frame = Vec::with_capacity(DMRB_HEADER_LEN + body.len());
        frame.extend_from_slice(&DMRB_MAGIC);
        frame.push(DMRB_VERSION);
        frame.push(DMRB_FLAG_FULL | DMRB_FLAG_HAS_EXTRAS | DMRB_FLAG_PIPELINE);
        frame.extend_from_slice(&2u32.to_le_bytes()); // seq
        frame.extend_from_slice(&10i32.to_le_bytes());
        frame.extend_from_slice(&20i32.to_le_bytes());
        frame.extend_from_slice(&1i32.to_le_bytes());
        frame.extend_from_slice(&15u16.to_le_bytes());
        frame.extend_from_slice(&15u16.to_le_bytes());
        frame.extend_from_slice(&32u16.to_le_bytes());
        frame.extend_from_slice(&32u16.to_le_bytes());
        frame.extend_from_slice(&420.5f32.to_le_bytes());
        frame.extend_from_slice(&0.5f32.to_le_bytes());
        frame.extend_from_slice(&body);

        let mut apps = ViewAppearances::new();
        let decoded = decode_dmrb_frame(&frame, &mut apps)
            .expect("EXTRA_MOVE_TRACE followed by EXTRA_EYE_PIXEL + EXTRA_CLIENT_ANIM must decode");
        assert_eq!(decoded.eye_pixel, [-96.0, 32.0]);
        assert_eq!(decoded.client_anim, Some(tracks));
        assert_eq!(
            decoded.sight_turf_opaque, None,
            "legacy frame without bit 15 must decode with sight_turf_opaque = None"
        );
    }

    #[test]
    fn dmrb_sight_turf_opaque_bit15_round_trip_and_legacy_compat() {
        use crate::protocol::AnimStep;

        let tracks = vec![AnimTrack {
            s: 420.5,
            st: vec![AnimStep {
                t: 2.0,
                e: 1,
                f: None,
                v: vec![serde_json::json!(["x", 0.0, 16.0])],
            }],
            l: Some(1),
            parallel: None,
            mode: None,
        }];
        // Round-trip BOTH with and without client_anim, uncompressed and DEFLATE-compressed.
        for with_anim in [false, true] {
            let spec = DmrbFrameSpec {
                is_delta: false,
                reset_cache: true,
                pipeline: true,
                cx: 10,
                cy: 10,
                cz: Some(1),
                rx: 2,
                ry: 2,
                sight_shade: Some("0f00001".into()),
                sight_opaque: Some("f300001".into()),
                sight_turf_opaque: Some("f000000".into()),
                eye_pixel: [12.0, -4.0],
                client_anim: with_anim.then(|| tracks.clone()),
                ..Default::default()
            };
            for compress in [false, true] {
                let encoded = encode_dmrb_frame(&spec, compress).expect("encode DMRB bit 15");
                let mut apps = ViewAppearances::new();
                let decoded = decode_dmrb_frame(&encoded, &mut apps).expect("decode DMRB bit 15");
                assert_eq!(decoded.sight_shade.as_deref(), Some("0f00001"));
                assert_eq!(decoded.sight_opaque.as_deref(), Some("f300001"));
                assert_eq!(decoded.sight_turf_opaque.as_deref(), Some("f000000"));
                assert_eq!(decoded.eye_pixel, [12.0, -4.0]);
                assert_eq!(decoded.client_anim, with_anim.then(|| tracks.clone()));
            }
        }

        // Legacy frame WITHOUT EXTRA_SIGHT_TURF_OPAQUE (bit 15 cleared) decodes cleanly.
        let legacy_spec = DmrbFrameSpec {
            is_delta: false,
            reset_cache: true,
            pipeline: true,
            cx: 10,
            cy: 10,
            rx: 2,
            ry: 2,
            sight_shade: Some("0f00001".into()),
            sight_opaque: Some("f300001".into()),
            sight_turf_opaque: None,
            ..Default::default()
        };
        let encoded_legacy = encode_dmrb_frame(&legacy_spec, false).expect("encode legacy DMRB");
        let mut apps = ViewAppearances::new();
        let decoded_legacy =
            decode_dmrb_frame(&encoded_legacy, &mut apps).expect("decode legacy DMRB");
        assert_eq!(decoded_legacy.sight_opaque.as_deref(), Some("f300001"));
        assert_eq!(decoded_legacy.sight_turf_opaque, None);
    }

    #[test]
    fn ext2_binary_json_parity_and_limits() {
        let mut packet = encode_dmrb_frame(&DmrbFrameSpec::default(), false).unwrap();
        let n = packet.len();
        packet.extend([0xe2, 15, 0, 73, 2, 1, 0x12, 1]);
        for f in [10f32, 12., 200., 4.] {
            packet.extend(f.to_le_bytes());
        }
        packet.extend([3, 4, 5, 0, 90, 0, 45, 0]);
        write_var_i32(&mut packet, -7);
        write_var_i32(&mut packet, 19);
        let v = decode_dmrb_frame(&packet, &mut ViewAppearances::new()).unwrap();
        let j=ViewAppearances::new().decode_view_json(&serde_json::json!({
            "t":"view","atoms":[],"screen":[],"ackSeq":73,"sightSolidOpaque":bitmask_to_hex(2,&[0x12]),
            "lights":[[10,12,200,4,3,4,5,90,45]],"eyeStepFrac":[-7,19]
        })).unwrap();
        assert_eq!(v.visible_lights.as_ref().unwrap().len(), 1);
        assert_eq!(v.visible_lights, j.visible_lights);
        assert_eq!(v.ack_seq, j.ack_seq);
        assert_eq!(v.eye_step, j.eye_step);
        assert_eq!(v.eye_step, Some([-7. / 16., 19. / 16.]));
        assert_eq!(v.sight_solid_opaque, j.sight_solid_opaque);
        packet.pop();
        assert!(decode_dmrb_frame(&packet, &mut ViewAppearances::new()).is_err());
        packet.truncate(n);
        packet.extend([0xe2, 4, 0, 65]);
        assert!(decode_dmrb_frame(&packet, &mut ViewAppearances::new()).is_err());
    }
}
