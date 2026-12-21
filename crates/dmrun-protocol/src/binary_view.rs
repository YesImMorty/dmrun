//! Compact binary view snapshot & delta wire protocol (`DMRB` v1).
//!
//! Shared between the DMRun server (`server/src/world/view/binary_wire.rs`),
//! native desktop client (`native-client/`), and WebSocket/QUIC transports.
//!
//! ## Wire Format Overview (`DMRB` v1, Little-Endian)
//!
//! ### Fixed Uncompressed Header (`38` bytes)
//! | Offset | Size | Type      | Field |
//! |--------|------|-----------|-------|
//! | 0      | 4    | `[u8; 4]` | `magic = *b"DMRB"` |
//! | 4      | 1    | `u8`      | `version = 1` |
//! | 5      | 1    | `u8`      | `flags` (`FULL=1`, `DELTA=2`, `HAS_POSES=4`, `HAS_ORDER_RUNS=8`, `COMPRESSED_DEFLATE=16`, `PIPELINE=32`, `HAS_EXTRAS=64`, `HAS_SCREEN=128`) |
//! | 6      | 4    | `u32`     | `seq` (monotonic frame sequence number) |
//! | 10     | 4    | `i32`     | `eye_x` (viewport center `cx`) |
//! | 14     | 4    | `i32`     | `eye_y` (viewport center `cy`) |
//! | 18     | 4    | `i32`     | `eye_z` (viewport `cz`) |
//! | 22     | 2    | `u16`     | `view_w` (`2 * rx + 1`) |
//! | 24     | 2    | `u16`     | `view_h` (`2 * ry + 1`) |
//! | 26     | 2    | `u16`     | `icon_w` (`world.icon_size` X, typically 32) |
//! | 28     | 2    | `u16`     | `icon_h` (`world.icon_size` Y, typically 32) |
//! | 30     | 4    | `f32`     | `world_time` (`f32::NAN` when omitted / no active animations) |
//! | 34     | 4    | `f32`     | `tick_lag` (`world.tick_lag` in deciseconds) |
//!
//! If `FLAG_COMPRESSED_DEFLATE` (`0x10`) is set:
//! - Offset `38..42`: `uncompressed_body_len: u32 LE` (validated `<= MAX_BODY_BYTES`)
//! - Offset `42..`: raw DEFLATE stream (`flate2`)
//! Otherwise:
//! - Offset `38..`: raw body bytes
//!
//! ### Body Sections (Canonical Order)
//! 1. **Frame String Pool**: `count: varint`, followed by `count` UTF-8 strings (`len: varint` + bytes).
//!    String index `0` is implicit `""`; index `k >= 1` refers to `strings[k - 1]`.
//! 2. **Layer Table Definitions**: `count: varint`, each `(slot: u16 LE, BinaryApp)`.
//! 3. **Appearance Table Definitions**: `count: varint`, each `(slot: u16 LE, BinaryApp)`.
//!    Each `BinaryApp` starts with a 12-slot core presence bitmask (`u16 LE`: bits `0..12` for
//!    `i, s, d, l, p, x, y, a, c, f, b, o/u`; bit 12 = `HAS_EXT` -> `ext_mask: u16 LE` for
//!    `step, w, z, rs, rt, tr, m, mt, maptext_box, surface, oid, vi, x_f32, y_f32, a_f32, complex`).
//! 4. **Bitmask-Packed Sparse Atom Rows**: `count: varint`, each `(row_mask: u8, id: varint u32, coords, optional name/app/glide/image)`.
//! 5. **Pose Deltas** (iff `FLAG_HAS_POSES`): `count: varint`, each `(pose_flags: u8, id: varint u32, coords, optional step i16×2 / glide f32 / wide dir)`.
//! 6. **Atom Order** (iff `FLAG_DELTA`): RLE order runs (iff `FLAG_HAS_ORDER_RUNS`) or explicit varint ID array.
//! 7. **Screen HUD Rows & Order** (iff `FLAG_HAS_SCREEN`): screen rows + (if `FLAG_DELTA`) screen order.
//! 8. **Extras** (iff `FLAG_HAS_EXTRAS`): `extras_mask: u16 LE` + present eye/sight/fog/edge/moveTrace fields.

use std::io::{Read, Write};

use anyhow::{anyhow, bail, ensure, Context, Result};
use dmrun_core::fast::HashMap;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use serde_json::{Map, Number, Value as Json};

/// Four-byte wire magic identifying a DMRun Binary View packet.
pub const MAGIC: [u8; 4] = *b"DMRB";
/// Protocol major version.
pub const VERSION: u8 = 1;
/// Fixed uncompressed header length in bytes.
pub const HEADER_LEN: usize = 38;

/// Full snapshot frame; resets the client's appearance & layer slot tables and order arrays.
pub const FLAG_FULL: u8 = 1 << 0;
/// Incremental delta frame referencing the client's previous view state.
pub const FLAG_DELTA: u8 = 1 << 1;
/// Compact pose-delta section is present.
pub const FLAG_HAS_POSES: u8 = 1 << 2;
/// Delta atom/screen orders are encoded as bit-tagged RLE copy runs rather than literal arrays.
pub const FLAG_HAS_ORDER_RUNS: u8 = 1 << 3;
/// Body bytes after the 38-byte header are prefixed with `u32 LE` uncompressed length and raw DEFLATE compressed.
pub const FLAG_COMPRESSED_DEFLATE: u8 = 1 << 4;
/// Render pipeline (lighting/plane-master graph) is enabled.
pub const FLAG_PIPELINE: u8 = 1 << 5;
/// Optional extras section (eyeId/mobId/sightShade/sightOpaque/edgeGuard/etc.) is present.
pub const FLAG_HAS_EXTRAS: u8 = 1 << 6;
/// Screen HUD rows and/or screen order section is present.
pub const FLAG_HAS_SCREEN: u8 = 1 << 7;

/// Appearance dictionary slot count (matching browser `ViewAppearances`).
pub const APP_SLOTS: usize = 1024;
/// Layer dictionary slot count (matching browser `ViewAppearances`).
pub const LAYER_SLOTS: usize = 2048;

/// Hard decode safety limits (DoS / zip-bomb protection).
pub const MAX_BODY_BYTES: usize = 16 << 20;
pub const MAX_STRINGS: usize = 131_072;
pub const MAX_DEFS: usize = 8192;
pub const MAX_ROWS: usize = 262_144;
pub const MAX_LAYERS_PER_APP: usize = 2048;
pub const MAX_APP_DEPTH: u8 = 16;
pub const MAX_CLIENT_ANIM_BYTES: usize = 65_536;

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
const ATOM_APP_MODE_MASK: u8 = 0x03 << ATOM_APP_MODE_SHIFT; // 0=Slot, 1=Define, 2=Inline
const ATOM_HAS_GLIDE: u8 = 1 << 5;
const ATOM_IS_IMAGE: u8 = 1 << 6;
const ATOM_COORD_WIDE: u8 = 1 << 7;

// Screen row bitmask (`u8`).
const SCREEN_HAS_LOC: u8 = 1 << 0;
const SCREEN_HAS_NAME: u8 = 1 << 1;
const SCREEN_APP_MODE_SHIFT: u8 = 2;
const SCREEN_APP_MODE_MASK: u8 = 0x03 << SCREEN_APP_MODE_SHIFT; // 0=Slot, 1=Define, 2=Inline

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

/// Fixed 38-byte frame header metadata.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewHeader {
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

impl ViewHeader {
    #[inline]
    pub fn from_extents(
        seq: u32,
        is_delta: bool,
        pipeline: bool,
        cx: i32,
        cy: i32,
        cz: i32,
        rx: i32,
        ry: i32,
        icon_size: (u16, u16),
        world_time: Option<f32>,
        tick_lag: f32,
    ) -> Self {
        Self {
            seq,
            is_delta,
            pipeline,
            eye_x: cx,
            eye_y: cy,
            eye_z: cz,
            view_w: (2 * rx.max(0) + 1).min(u16::MAX as i32) as u16,
            view_h: (2 * ry.max(0) + 1).min(u16::MAX as i32) as u16,
            icon_w: icon_size.0.max(1),
            icon_h: icon_size.1.max(1),
            world_time,
            tick_lag,
        }
    }

    #[inline]
    pub fn rx(&self) -> i32 {
        i32::from(self.view_w.saturating_sub(1) / 2)
    }

    #[inline]
    pub fn ry(&self) -> i32 {
        i32::from(self.view_h.saturating_sub(1) / 2)
    }
}

/// Compact representation of an appearance `c` (color) field.
#[derive(Clone, Debug, PartialEq)]
pub enum ColorSpec {
    /// Canonical lowercase `#rrggbb` packed as 3 raw bytes.
    Rgb([u8; 3]),
    /// Non-canonical or named color string.
    Text(String),
    /// 16- or 20-element color matrix.
    Matrix(Vec<f32>),
}

/// Layer reference inside `o` (overlays) or `u` (underlays).
#[derive(Clone, Debug, PartialEq)]
pub enum LayerRef {
    Slot(u16),
    Define(u16, Box<BinaryApp>),
    Inline(Box<BinaryApp>),
}

/// Appearance reference on an atom or screen row.
#[derive(Clone, Debug, PartialEq)]
pub enum AppRef {
    Slot(u16),
    Define(u16, Box<BinaryApp>),
    Inline(Box<BinaryApp>),
}

/// Compact 12-slot core + extensible lossless appearance model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BinaryApp {
    // 12 core slots (presence packed in a 12-bit mask).
    pub icon: Option<String>,
    pub icon_state: Option<String>,
    pub dir: Option<i32>,
    pub layer: Option<f32>,
    pub plane: Option<f32>,
    pub pixel_x: Option<f32>,
    pub pixel_y: Option<f32>,
    pub alpha: Option<f32>,
    pub color: Option<ColorSpec>,
    pub appearance_flags: Option<u32>,
    pub blend_mode: Option<u32>,
    pub overlays: Option<Vec<LayerRef>>,
    pub underlays: Option<Vec<LayerRef>>,
    /// Preserves JSON key order when both `o` and `u` exist and share colliding layer slots.
    pub underlays_before_overlays: bool,

    // Lossless extended fields.
    pub step: Option<[i32; 2]>,
    pub pixel_w: Option<f32>,
    pub pixel_z: Option<f32>,
    pub render_source: Option<String>,
    pub render_target: Option<String>,
    pub transform: Option<[f32; 6]>,
    pub mouse_opacity: Option<f32>,
    pub maptext: Option<String>,
    pub maptext_w: Option<f32>,
    pub maptext_h: Option<f32>,
    pub maptext_x: Option<f32>,
    pub maptext_y: Option<f32>,
    pub surface: bool,
    pub oid: Option<u32>,
    pub vi: Option<u32>,
    pub filters_json: Option<String>,
    pub anim_tracks_json: Option<String>,
    pub anim_slice_json: Option<String>,
    pub particles_json: Option<String>,
    pub extra_json: Option<String>,
}

impl BinaryApp {
    /// Deterministic, zero-allocation structural hash across all appearance fields.
    ///
    /// Normalizes `-0.0` to `+0.0` so equal `BinaryApp` values always hash identically.
    pub fn hash_canonical<H: std::hash::Hasher>(&self, state: &mut H) {
        use std::hash::Hash;

        #[inline]
        fn hash_f32<H: std::hash::Hasher>(v: f32, state: &mut H) {
            let bits = if v == 0.0 { 0u32 } else { v.to_bits() };
            bits.hash(state);
        }

        #[inline]
        fn hash_opt_str<H: std::hash::Hasher>(tag: u8, s: &Option<String>, state: &mut H) {
            if let Some(s) = s {
                tag.hash(state);
                s.len().hash(state);
                state.write(s.as_bytes());
            }
        }

        #[inline]
        fn hash_opt_f32<H: std::hash::Hasher>(tag: u8, v: Option<f32>, state: &mut H) {
            if let Some(v) = v {
                tag.hash(state);
                hash_f32(v, state);
            }
        }

        #[inline]
        fn hash_layers<H: std::hash::Hasher>(tag: u8, list: &Option<Vec<LayerRef>>, state: &mut H) {
            if let Some(layers) = list {
                tag.hash(state);
                layers.len().hash(state);
                for layer in layers {
                    match layer {
                        LayerRef::Slot(s) => {
                            0u8.hash(state);
                            s.hash(state);
                        }
                        LayerRef::Define(s, inner) => {
                            1u8.hash(state);
                            s.hash(state);
                            inner.hash_canonical(state);
                        }
                        LayerRef::Inline(inner) => {
                            2u8.hash(state);
                            inner.hash_canonical(state);
                        }
                    }
                }
            }
        }

        let Self {
            icon,
            icon_state,
            dir,
            layer,
            plane,
            pixel_x,
            pixel_y,
            alpha,
            color,
            appearance_flags,
            blend_mode,
            overlays,
            underlays,
            underlays_before_overlays,
            step,
            pixel_w,
            pixel_z,
            render_source,
            render_target,
            transform,
            mouse_opacity,
            maptext,
            maptext_w,
            maptext_h,
            maptext_x,
            maptext_y,
            surface,
            oid,
            vi,
            filters_json,
            anim_tracks_json,
            anim_slice_json,
            particles_json,
            extra_json,
        } = self;

        hash_opt_str(1, icon, state);
        hash_opt_str(2, icon_state, state);
        if let Some(d) = dir {
            3u8.hash(state);
            d.hash(state);
        }
        hash_opt_f32(4, *layer, state);
        hash_opt_f32(5, *plane, state);
        hash_opt_f32(6, *pixel_x, state);
        hash_opt_f32(7, *pixel_y, state);
        hash_opt_f32(8, *alpha, state);
        if let Some(c) = color {
            9u8.hash(state);
            match c {
                ColorSpec::Rgb(rgb) => {
                    0u8.hash(state);
                    rgb.hash(state);
                }
                ColorSpec::Text(s) => {
                    1u8.hash(state);
                    s.len().hash(state);
                    state.write(s.as_bytes());
                }
                ColorSpec::Matrix(m) => {
                    2u8.hash(state);
                    m.len().hash(state);
                    for &v in m {
                        hash_f32(v, state);
                    }
                }
            }
        }
        if let Some(f) = appearance_flags {
            10u8.hash(state);
            f.hash(state);
        }
        if let Some(b) = blend_mode {
            11u8.hash(state);
            b.hash(state);
        }
        if *underlays_before_overlays {
            12u8.hash(state);
            hash_layers(13, underlays, state);
            hash_layers(14, overlays, state);
        } else {
            hash_layers(14, overlays, state);
            hash_layers(13, underlays, state);
        }
        if let Some(st) = step {
            15u8.hash(state);
            st.hash(state);
        }
        hash_opt_f32(16, *pixel_w, state);
        hash_opt_f32(17, *pixel_z, state);
        hash_opt_str(18, render_source, state);
        hash_opt_str(19, render_target, state);
        if let Some(tr) = transform {
            20u8.hash(state);
            for &v in tr {
                hash_f32(v, state);
            }
        }
        hash_opt_f32(21, *mouse_opacity, state);
        hash_opt_str(22, maptext, state);
        hash_opt_f32(23, *maptext_w, state);
        hash_opt_f32(24, *maptext_h, state);
        hash_opt_f32(25, *maptext_x, state);
        hash_opt_f32(26, *maptext_y, state);
        if *surface {
            27u8.hash(state);
        }
        if let Some(v) = oid {
            28u8.hash(state);
            v.hash(state);
        }
        if let Some(v) = vi {
            29u8.hash(state);
            v.hash(state);
        }
        hash_opt_str(30, filters_json, state);
        hash_opt_str(31, anim_tracks_json, state);
        hash_opt_str(32, anim_slice_json, state);
        hash_opt_str(33, particles_json, state);
        hash_opt_str(34, extra_json, state);
    }

    /// Zero-allocation approximate serialized JSON byte length for layer-table sizing thresholds.
    pub fn approx_json_len(&self) -> usize {
        #[inline]
        fn str_len(key_len: usize, s: &Option<String>) -> usize {
            s.as_ref().map_or(0, |s| key_len + 6 + s.len())
        }
        #[inline]
        fn num_len(key_len: usize, present: bool) -> usize {
            if present { key_len + 8 } else { 0 }
        }
        let mut len = 2usize; // "{}"
        len += str_len(1, &self.icon);
        len += str_len(1, &self.icon_state);
        len += num_len(1, self.dir.is_some());
        len += num_len(1, self.layer.is_some());
        len += num_len(1, self.plane.is_some());
        len += num_len(1, self.pixel_x.is_some());
        len += num_len(1, self.pixel_y.is_some());
        len += num_len(1, self.alpha.is_some());
        if let Some(c) = &self.color {
            len += match c {
                ColorSpec::Rgb(_) => 14,
                ColorSpec::Text(s) => 7 + s.len(),
                ColorSpec::Matrix(m) => 7 + m.len() * 6,
            };
        }
        len += num_len(1, self.appearance_flags.is_some());
        len += num_len(1, self.blend_mode.is_some());
        if let Some(list) = &self.overlays {
            len += 6;
            for l in list {
                len += match l {
                    LayerRef::Slot(_) => 5,
                    LayerRef::Define(_, inner) | LayerRef::Inline(inner) => inner.approx_json_len() + 1,
                };
            }
        }
        if let Some(list) = &self.underlays {
            len += 6;
            for l in list {
                len += match l {
                    LayerRef::Slot(_) => 5,
                    LayerRef::Define(_, inner) | LayerRef::Inline(inner) => inner.approx_json_len() + 1,
                };
            }
        }
        if self.step.is_some() {
            len += 15;
        }
        len += num_len(1, self.pixel_w.is_some());
        len += num_len(1, self.pixel_z.is_some());
        len += str_len(2, &self.render_source);
        len += str_len(2, &self.render_target);
        if self.transform.is_some() {
            len += 36;
        }
        len += num_len(1, self.mouse_opacity.is_some());
        len += str_len(2, &self.maptext);
        len += num_len(2, self.maptext_w.is_some());
        len += num_len(2, self.maptext_h.is_some());
        len += num_len(2, self.maptext_x.is_some());
        len += num_len(2, self.maptext_y.is_some());
        if self.surface {
            len += 15;
        }
        len += num_len(3, self.oid.is_some());
        len += num_len(2, self.vi.is_some());
        if let Some(s) = &self.filters_json {
            len += 11 + s.len();
        }
        if let Some(s) = &self.anim_tracks_json {
            len += 6 + s.len();
        }
        if let Some(s) = &self.anim_slice_json {
            len += 6 + s.len();
        }
        if let Some(s) = &self.particles_json {
            len += 13 + s.len();
        }
        if let Some(s) = &self.extra_json {
            len += s.len();
        }
        len
    }
}

/// Upfront table entry binding a `u16` slot ID to a `BinaryApp` definition.
#[derive(Clone, Debug, PartialEq)]
pub struct AppTableDef {
    pub slot: u16,
    pub app: BinaryApp,
}

/// Extra placement fields carried by `client.images` rows.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageAttachment {
    pub loc: u32,
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub loc_mouse: u8,
    pub loc_plane: Option<f32>,
}

/// World atom or private image row.
#[derive(Clone, Debug, PartialEq)]
pub struct BinaryAtomRow {
    pub id: u32,
    pub x: i32,
    pub y: i32,
    pub rank: u8,
    pub name: String,
    pub app: AppRef,
    pub glide: Option<f32>,
    pub image: Option<ImageAttachment>,
}

/// Screen HUD object row.
#[derive(Clone, Debug, PartialEq)]
pub struct BinaryScreenRow {
    pub id: u32,
    pub screen_loc: String,
    pub name: String,
    pub app: AppRef,
}

/// Compact pose-only update for an atom whose non-pose appearance is unchanged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BinaryPoseDelta {
    pub id: u32,
    pub x: i32,
    pub y: i32,
    pub sx: i16,
    pub sy: i16,
    pub dir: i32,
    pub glide: f32,
}

/// Single operation inside an RLE order-run stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderOp {
    /// Copy `len` consecutive IDs starting at index `start` in the previous frame's order.
    CopyRun { start: u32, len: u32 },
    /// Emit one literal object ID.
    Literal(u32),
}

/// Ordering update for a delta frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OrderUpdate {
    /// Order identical to the previous frame (`atom_runs: null`).
    #[default]
    Unchanged,
    /// Compressed RLE copy runs + literal IDs.
    Runs(Vec<OrderOp>),
    /// Explicit full ordered ID list.
    Full(Vec<u32>),
}

/// Packed visibility bitmask matching JSON hex strings (`sightShade`, `sightOpaque`) at half the wire size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BitMask {
    /// Number of 4-bit nibbles (preserves exact trailing nibble length for lossless hex parity).
    pub nibbles: u32,
    /// Packed bytes, low nibble = even index, high nibble = odd index.
    pub bytes: Vec<u8>,
}

impl BitMask {
    /// Pack a boolean visibility slice into raw bytes (`invert = true` for `sightShade`).
    pub fn from_bools(bits: &[bool], invert: bool) -> Self {
        let nibbles = bits.len().div_ceil(4) as u32;
        let mut bytes = vec![0u8; (nibbles as usize).div_ceil(2)];
        for (i, &val) in bits.iter().enumerate() {
            if val ^ invert {
                bytes[i >> 3] |= 1u8 << (i & 7);
            }
        }
        Self { nibbles, bytes }
    }

    /// Pack a lowercase hex nibble string produced by `push_mask_hex`.
    pub fn from_hex(hex: &str) -> Result<Self> {
        let nibbles = u32::try_from(hex.len()).context("bitmask too large")?;
        let mut bytes = vec![0u8; hex.len().div_ceil(2)];
        for (i, b) in hex.bytes().enumerate() {
            let v = match b {
                b'0'..=b'9' => b - b'0',
                b'a'..=b'f' => b - b'a' + 10,
                b'A'..=b'F' => b - b'A' + 10,
                _ => bail!("invalid hex digit in bitmask: {b:#x}"),
            };
            if i & 1 == 0 {
                bytes[i >> 1] |= v;
            } else {
                bytes[i >> 1] |= v << 4;
            }
        }
        Ok(Self { nibbles, bytes })
    }

    /// Reconstruct the exact lowercase hex nibble string.
    pub fn to_hex(&self) -> String {
        let mut out = String::with_capacity(self.nibbles as usize);
        for i in 0..self.nibbles as usize {
            let byte = self.bytes.get(i >> 1).copied().unwrap_or(0);
            let nib = if i & 1 == 0 { byte & 0x0F } else { byte >> 4 };
            out.push(char::from_digit(u32::from(nib), 16).unwrap());
        }
        out
    }

    /// Unpack individual bits into a boolean vector of length `bit_len`.
    pub fn to_bools(&self, bit_len: usize, invert: bool) -> Vec<bool> {
        (0..bit_len)
            .map(|i| {
                let set = self.bytes.get(i >> 3).is_some_and(|&b| (b & (1u8 << (i & 7))) != 0);
                set ^ invert
            })
            .collect()
    }
}

/// Optional confirmed movement branch trace attached to a view packet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BinaryMoveTrace {
    pub seq: u32,
    pub path: String,
    pub dx: i32,
    pub dy: i32,
}

pub const EXT2_ACK_SEQ: u16 = 1;
pub const EXT2_SIGHT_SOLID_OPAQUE: u16 = 2;
pub const EXT2_VISIBLE_LIGHTS: u16 = 4;
pub const EXT2_EYE_STEP_FRAC: u16 = 8;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VisibleLight {
    pub x_px: f32,
    pub y_px: f32,
    pub radius_px: f32,
    pub bulb_r: f32,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub flags: u8,
    pub dir_deg: i16,
    pub cone_half_deg: u16,
}
impl VisibleLight {
    pub fn to_json(&self) -> Json {
        serde_json::json!([
            self.x_px,
            self.y_px,
            self.radius_px,
            self.bulb_r,
            self.r,
            self.g,
            self.b,
            self.dir_deg,
            self.cone_half_deg
        ])
    }
    fn parse(v: &Json) -> Result<Self> {
        ensure!(v.as_array().is_some_and(|a| a.len() == 9), "invalid light");
        let num = |i: usize| json_finite_f32(&v[i]).context("invalid light coordinate");
        let byte = |i: usize| {
            v[i].as_u64()
                .and_then(|x| u8::try_from(x).ok())
                .context("invalid light color")
        };
        Ok(Self {
            x_px: num(0)?,
            y_px: num(1)?,
            radius_px: num(2)?,
            bulb_r: num(3)?,
            r: byte(4)?,
            g: byte(5)?,
            b: byte(6)?,
            flags: 0,
            dir_deg: v[7].as_i64().context("direction")?.try_into()?,
            cone_half_deg: v[8].as_u64().context("cone")?.try_into()?,
        })
    }
}

/// Optional per-eye and fog-of-war fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewExtras {
    pub ack_seq: Option<u32>,
    pub sight_solid_opaque: Option<BitMask>,
    pub visible_lights: Vec<VisibleLight>,
    pub eye_step_frac: Option<[i32; 2]>,
    pub mob_id: Option<u32>,
    pub eye_id: Option<u32>,
    pub eye_mount: Option<u32>,
    pub eye_step: Option<[i32; 2]>,
    pub eye_glide: Option<f32>,
    pub sight_flags: i32,
    pub sight_shade: Option<BitMask>,
    pub sight_opaque: Option<BitMask>,
    pub sight_turf_opaque: Option<BitMask>,
    pub edge_guard: Vec<u32>,
    pub edge_forget: Vec<(i32, i32)>,
    pub move_trace: Option<BinaryMoveTrace>,
    pub cz_present: bool,
    pub ac_present: bool,
    pub eye_pixel: Option<[f32; 2]>,
    pub client_anim: Option<String>,
}

impl ViewExtras {
    fn encode_ext2(&self, out: &mut Vec<u8>) {
        let solid = self
            .sight_solid_opaque
            .as_ref()
            .filter(|m| m.bytes.len() <= 8192 && m.nibbles.div_ceil(2) as usize == m.bytes.len());
        let mask = u16::from(self.ack_seq.is_some())
            | u16::from(solid.is_some()) << 1
            | u16::from(!self.visible_lights.is_empty()) << 2
            | u16::from(self.eye_step_frac.is_some()) << 3;
        if mask == 0 {
            return;
        }
        out.push(0xe2);
        out.extend(mask.to_le_bytes());
        if let Some(seq) = self.ack_seq {
            write_var_u32(out, seq);
        }
        if let Some(m) = solid {
            write_var_u32(out, m.nibbles);
            write_var_u32(out, m.bytes.len() as u32);
            out.extend(&m.bytes);
        }
        if !self.visible_lights.is_empty() {
            write_var_u32(out, self.visible_lights.len().min(64) as u32);
            for l in self.visible_lights.iter().take(64) {
                for n in [l.x_px, l.y_px, l.radius_px, l.bulb_r] {
                    out.extend(n.to_le_bytes());
                }
                out.extend([l.r, l.g, l.b, l.flags]);
                out.extend(l.dir_deg.to_le_bytes());
                out.extend(l.cone_half_deg.to_le_bytes());
            }
        }
        if let Some([x, y]) = self.eye_step_frac {
            write_var_i32(out, x);
            write_var_i32(out, y);
        }
    }
    fn decode_ext2(&mut self, b: &[u8], p: &mut usize) -> Result<()> {
        ensure!(read_u8(b, p)? == 0xe2, "invalid DMRB tail");
        let mask = read_u16(b, p)?;
        ensure!((1..16).contains(&mask), "invalid EXT2 mask");
        if mask & EXT2_ACK_SEQ != 0 {
            self.ack_seq = Some(read_var_u32(b, p)?);
        }
        if mask & EXT2_SIGHT_SOLID_OPAQUE != 0 {
            let nibbles = read_var_u32(b, p)?;
            let size = read_var_u32(b, p)? as usize;
            ensure!(
                size <= 8192 && size == nibbles.div_ceil(2) as usize,
                "invalid solid opacity mask"
            );
            let bytes = b.get(*p..*p + size).context("truncated opacity mask")?.to_vec();
            *p += size;
            self.sight_solid_opaque = Some(BitMask { nibbles, bytes });
        }
        if mask & EXT2_VISIBLE_LIGHTS != 0 {
            let count = read_var_u32(b, p)?;
            ensure!(count <= 64, "too many lights");
            for _ in 0..count {
                let l = VisibleLight {
                    x_px: read_f32(b, p)?,
                    y_px: read_f32(b, p)?,
                    radius_px: read_f32(b, p)?,
                    bulb_r: read_f32(b, p)?,
                    r: read_u8(b, p)?,
                    g: read_u8(b, p)?,
                    b: read_u8(b, p)?,
                    flags: read_u8(b, p)?,
                    dir_deg: read_u16(b, p)? as i16,
                    cone_half_deg: read_u16(b, p)?,
                };
                ensure!(
                    [l.x_px, l.y_px, l.radius_px, l.bulb_r].iter().all(|v| v.is_finite()),
                    "nonfinite light"
                );
                self.visible_lights.push(l);
            }
        }
        if mask & EXT2_EYE_STEP_FRAC != 0 {
            self.eye_step_frac = Some([read_var_i32(b, p)?, read_var_i32(b, p)?]);
        }
        Ok(())
    }
    pub fn ext2_json(&self, map: &mut serde_json::Map<String, Json>) {
        if let Some(seq) = self.ack_seq {
            map.insert("ackSeq".into(), seq.into());
        }
        if let Some(m) = &self.sight_solid_opaque {
            map.insert("sightSolidOpaque".into(), m.to_hex().into());
        }
        if !self.visible_lights.is_empty() {
            map.insert(
                "lights".into(),
                Json::Array(self.visible_lights.iter().take(64).map(VisibleLight::to_json).collect()),
            );
        }
        if let Some(step) = self.eye_step_frac {
            map.insert("eyeStepFrac".into(), serde_json::json!(step));
        }
    }

    #[inline]
    fn normalized_eye_pixel(&self) -> Option<[f32; 2]> {
        self.eye_pixel
            .filter(|&[px, py]| px.is_finite() && py.is_finite() && (px != 0.0 || py != 0.0))
    }

    #[inline]
    fn normalized_client_anim(&self) -> Option<&str> {
        self.client_anim
            .as_deref()
            .filter(|s| !s.is_empty() && s.len() <= MAX_CLIENT_ANIM_BYTES)
    }

    fn mask(&self) -> u16 {
        let mut m = 0u16;
        if self.mob_id.is_some() {
            m |= EXTRA_MOB_ID;
        }
        if self.eye_id.is_some() {
            m |= EXTRA_EYE_ID;
        }
        if self.eye_mount.is_some() {
            m |= EXTRA_EYE_MOUNT;
        }
        if self.eye_step.is_some() {
            m |= EXTRA_EYE_STEP;
        }
        if self.eye_glide.is_some() {
            m |= EXTRA_EYE_GLIDE;
        }
        if self.sight_flags != 0 {
            m |= EXTRA_SIGHT_FLAGS;
        }
        if self.sight_shade.is_some() {
            m |= EXTRA_SIGHT_SHADE;
        }
        if self.sight_opaque.is_some() {
            m |= EXTRA_SIGHT_OPAQUE;
        }
        if !self.edge_guard.is_empty() {
            m |= EXTRA_EDGE_GUARD;
        }
        if !self.edge_forget.is_empty() {
            m |= EXTRA_EDGE_FORGET;
        }
        if self.move_trace.is_some() {
            m |= EXTRA_MOVE_TRACE;
        }
        if self.cz_present {
            m |= EXTRA_CZ_PRESENT;
        }
        if self.ac_present {
            m |= EXTRA_AC_PRESENT;
        }
        if self.normalized_eye_pixel().is_some() {
            m |= EXTRA_EYE_PIXEL;
        }
        if self.normalized_client_anim().is_some() {
            m |= EXTRA_CLIENT_ANIM;
        }
        if self.sight_turf_opaque.is_some() {
            m |= EXTRA_SIGHT_TURF_OPAQUE;
        }
        m
    }
}

/// Complete decoded/encodable `DMRB` v1 view packet.
#[derive(Clone, Debug, PartialEq)]
pub struct BinaryViewFrame {
    pub header: ViewHeader,
    pub layer_defs: Vec<AppTableDef>,
    pub app_defs: Vec<AppTableDef>,
    pub atoms: Vec<BinaryAtomRow>,
    pub poses: Vec<BinaryPoseDelta>,
    pub atom_order: OrderUpdate,
    pub screen: Vec<BinaryScreenRow>,
    pub screen_order: OrderUpdate,
    pub extras: ViewExtras,
}

/// Encoding options for `encode_view_frame`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EncodeOptions {
    /// Enable raw DEFLATE compression of the body when body length `>= deflate_min_bytes`
    /// and the compressed stream + 4-byte length prefix is strictly smaller than raw bytes.
    pub compress_deflate: bool,
    /// Minimum uncompressed body length to attempt DEFLATE.
    pub deflate_min_bytes: usize,
}

impl EncodeOptions {
    pub const fn raw() -> Self {
        Self { compress_deflate: false, deflate_min_bytes: 0 }
    }

    pub const fn deflated() -> Self {
        Self { compress_deflate: true, deflate_min_bytes: 0 }
    }

    pub const fn auto_deflate(min_bytes: usize) -> Self {
        Self { compress_deflate: true, deflate_min_bytes: min_bytes }
    }
}

// ---------------------------------------------------------------------------
// LEB128 varint & ZigZag helpers

#[inline]
pub fn write_var_u32(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push(((v as u8) & 0x7F) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

#[inline]
pub fn read_var_u32(buf: &[u8], pos: &mut usize) -> Result<u32> {
    let mut result = 0u32;
    let mut shift = 0u32;
    for _ in 0..5 {
        let b = *buf.get(*pos).ok_or_else(|| anyhow!("unexpected EOF reading varint u32"))?;
        *pos += 1;
        if shift == 28 && (b & 0xF0) != 0 {
            bail!("varint u32 overflow");
        }
        result |= u32::from(b & 0x7F) << shift;
        if (b & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
    }
    bail!("unterminated varint u32")
}

#[inline]
pub fn zigzag_encode_i32(v: i32) -> u32 {
    ((v << 1) ^ (v >> 31)) as u32
}

#[inline]
pub fn zigzag_decode_i32(v: u32) -> i32 {
    ((v >> 1) as i32) ^ (-((v & 1) as i32))
}

#[inline]
fn write_var_i32(out: &mut Vec<u8>, v: i32) {
    write_var_u32(out, zigzag_encode_i32(v));
}

#[inline]
fn read_var_i32(buf: &[u8], pos: &mut usize) -> Result<i32> {
    Ok(zigzag_decode_i32(read_var_u32(buf, pos)?))
}

#[inline]
fn read_u8(buf: &[u8], pos: &mut usize) -> Result<u8> {
    let b = *buf.get(*pos).ok_or_else(|| anyhow!("unexpected EOF reading u8"))?;
    *pos += 1;
    Ok(b)
}

#[inline]
fn read_u16(buf: &[u8], pos: &mut usize) -> Result<u16> {
    let end = pos.checked_add(2).filter(|&e| e <= buf.len()).ok_or_else(|| anyhow!("unexpected EOF reading u16"))?;
    let v = u16::from_le_bytes([buf[*pos], buf[*pos + 1]]);
    *pos = end;
    Ok(v)
}

#[inline]
fn read_i16(buf: &[u8], pos: &mut usize) -> Result<i16> {
    let end = pos.checked_add(2).filter(|&e| e <= buf.len()).ok_or_else(|| anyhow!("unexpected EOF reading i16"))?;
    let v = i16::from_le_bytes([buf[*pos], buf[*pos + 1]]);
    *pos = end;
    Ok(v)
}

#[inline]
fn read_u32(buf: &[u8], pos: &mut usize) -> Result<u32> {
    let end = pos.checked_add(4).filter(|&e| e <= buf.len()).ok_or_else(|| anyhow!("unexpected EOF reading u32"))?;
    let v = u32::from_le_bytes(buf[*pos..end].try_into().unwrap());
    *pos = end;
    Ok(v)
}

#[inline]
fn read_i32(buf: &[u8], pos: &mut usize) -> Result<i32> {
    let end = pos.checked_add(4).filter(|&e| e <= buf.len()).ok_or_else(|| anyhow!("unexpected EOF reading i32"))?;
    let v = i32::from_le_bytes(buf[*pos..end].try_into().unwrap());
    *pos = end;
    Ok(v)
}

#[inline]
fn read_f32(buf: &[u8], pos: &mut usize) -> Result<f32> {
    Ok(f32::from_bits(read_u32(buf, pos)?))
}

#[inline]
fn read_slice<'a>(buf: &'a [u8], pos: &mut usize, len: usize) -> Result<&'a [u8]> {
    let end = pos.checked_add(len).filter(|&e| e <= buf.len()).ok_or_else(|| anyhow!("unexpected EOF reading {len} bytes"))?;
    let slice = &buf[*pos..end];
    *pos = end;
    Ok(slice)
}

// ---------------------------------------------------------------------------
// Frame-local deduplicated string pool

// Offsets into the wire-format pool let workers retain the table and byte
// storage between frames without extending the lifetime of borrowed strings.
#[derive(Default)]
struct StringPool {
    bytes: Vec<u8>,
    index: HashMap<u64, (usize, usize, u32)>,
    resolved: Vec<u32>,
    cursor: usize,
}

impl StringPool {
    #[inline]
    fn intern(&mut self, s: &str) {
        use std::hash::BuildHasher;
        if s.is_empty() { return; }
        let mut key = self.index.hasher().hash_one(s);
        let id = loop {
            if let Some(&(start, len, id)) = self.index.get(&key) {
                if &self.bytes[start..start+len] == s.as_bytes() { break id; }
                key = key.wrapping_add(1);
                continue;
            }
            let id = self.index.len() as u32 + 1;
            write_var_u32(&mut self.bytes, s.len() as u32);
            self.index.insert(key, (self.bytes.len(), s.len(), id));
            self.bytes.extend_from_slice(s.as_bytes());
            break id;
        };
        self.resolved.push(id);
    }

    #[inline]
    fn next_id(&mut self, s: &str) -> u32 {
        if s.is_empty() { return 0; }
        let id = self.resolved[self.cursor];
        self.cursor += 1;
        id
    }

    fn write(&self, out: &mut Vec<u8>) {
        write_var_u32(out, self.index.len() as u32);
        out.extend_from_slice(&self.bytes);
    }

    fn clear(&mut self) {
        self.bytes.clear();
        self.index.clear();
        self.resolved.clear();
        self.cursor = 0;
    }
}

thread_local! {
    static POOL: std::cell::RefCell<StringPool> = Default::default();
    static RAW_BODY: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    static DEFLATER: std::cell::RefCell<DeflateEncoder<Vec<u8>>> =
        std::cell::RefCell::new(DeflateEncoder::new(Vec::new(), Compression::fast()));
}

fn read_string_pool(buf: &[u8], pos: &mut usize) -> Result<Vec<String>> {
    let count = read_var_u32(buf, pos)? as usize;
    ensure!(count <= MAX_STRINGS, "string pool count {count} exceeds limit {MAX_STRINGS}");
    let mut strings = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let len = read_var_u32(buf, pos)? as usize;
        let bytes = read_slice(buf, pos, len)?;
        let s = std::str::from_utf8(bytes).context("invalid UTF-8 in string pool")?.to_owned();
        strings.push(s);
    }
    Ok(strings)
}

#[inline]
fn resolve_str(pool: &[String], idx: u32) -> Result<String> {
    if idx == 0 {
        return Ok(String::new());
    }
    pool.get((idx - 1) as usize)
        .cloned()
        .ok_or_else(|| anyhow!("string pool index {idx} out of bounds (len {})", pool.len()))
}

// ---------------------------------------------------------------------------
// Core encoder & decoder

#[inline]
fn fits_var_i32_exact(v: f32) -> Option<i32> {
    if v.is_finite() && v.fract() == 0.0 && (-1_048_576.0..=1_048_576.0).contains(&v) && !(v == 0.0 && v.is_sign_negative()) {
        Some(v as i32)
    } else {
        None
    }
}

#[inline]
fn fits_u8_exact(v: f32) -> Option<u8> {
    if v.is_finite() && v.fract() == 0.0 && (0.0..=255.0).contains(&v) && !(v == 0.0 && v.is_sign_negative()) {
        Some(v as u8)
    } else {
        None
    }
}

fn collect_app_strings(app: &BinaryApp, pool: &mut StringPool) {
    if let Some(s) = app.icon.as_deref() { pool.intern(s); }
    if let Some(s) = app.icon_state.as_deref() { pool.intern(s); }
    if let Some(ColorSpec::Text(s)) = app.color.as_ref() { pool.intern(s); }
    let ext_start = pool.resolved.len();
    if let Some(s) = app.render_source.as_deref() { pool.intern(s); }
    if let Some(s) = app.render_target.as_deref() { pool.intern(s); }
    if let Some(s) = app.maptext.as_deref() { pool.intern(s); }
    if let Some(s) = app.filters_json.as_deref() { pool.intern(s); }
    if let Some(s) = app.anim_tracks_json.as_deref() { pool.intern(s); }
    if let Some(s) = app.anim_slice_json.as_deref() { pool.intern(s); }
    if let Some(s) = app.particles_json.as_deref() { pool.intern(s); }
    if let Some(s) = app.extra_json.as_deref() { pool.intern(s); }
    // Preserve canonical pool order (extensions, overlays, underlays),
    // while replaying IDs in wire order (layers first, then extensions).
    let layers_start = pool.resolved.len();
    let mut overlays_end = layers_start;
    for (i, layers) in [&app.overlays, &app.underlays].into_iter().enumerate() {
        for layer in layers.iter().flatten() {
            match layer {
                LayerRef::Slot(_) => {}
                LayerRef::Define(_, inner) | LayerRef::Inline(inner) => collect_app_strings(inner, pool),
            }
        }
        if i == 0 { overlays_end = pool.resolved.len(); }
    }
    if app.underlays_before_overlays {
        pool.resolved[layers_start..].rotate_left(overlays_end - layers_start);
    }
    if pool.resolved.len() > layers_start {
        pool.resolved[ext_start..].rotate_left(layers_start - ext_start);
    }
}

fn write_app(out: &mut Vec<u8>, app: &BinaryApp, pool: &mut StringPool) {
    let mut core = 0u16;
    let mut ext = 0u16;

    if app.icon.is_some() { core |= APP_ICON; }
    if app.icon_state.is_some() { core |= APP_STATE; }
    if app.dir.is_some() { core |= APP_DIR; }
    if app.layer.is_some() { core |= APP_LAYER; }
    if app.plane.is_some() { core |= APP_PLANE; }
    let px_int = app.pixel_x.and_then(fits_var_i32_exact);
    if px_int.is_some() {
        core |= APP_PIXEL_X_INT;
    } else if app.pixel_x.is_some() {
        ext |= EXT_PIXEL_X_F32;
    }
    let py_int = app.pixel_y.and_then(fits_var_i32_exact);
    if py_int.is_some() {
        core |= APP_PIXEL_Y_INT;
    } else if app.pixel_y.is_some() {
        ext |= EXT_PIXEL_Y_F32;
    }
    let alpha_u8 = app.alpha.and_then(fits_u8_exact);
    if alpha_u8.is_some() {
        core |= APP_ALPHA_U8;
    } else if app.alpha.is_some() {
        ext |= EXT_ALPHA_F32;
    }
    if app.color.is_some() { core |= APP_COLOR; }
    if app.appearance_flags.is_some() { core |= APP_FLAGS; }
    if app.blend_mode.is_some() { core |= APP_BLEND; }
    if app.overlays.is_some() || app.underlays.is_some() { core |= APP_LAYERS; }

    if app.step.is_some() { ext |= EXT_STEP; }
    if app.pixel_w.is_some() { ext |= EXT_PIXEL_W; }
    if app.pixel_z.is_some() { ext |= EXT_PIXEL_Z; }
    if app.render_source.is_some() { ext |= EXT_RENDER_SOURCE; }
    if app.render_target.is_some() { ext |= EXT_RENDER_TARGET; }
    if app.transform.is_some() { ext |= EXT_TRANSFORM; }
    if app.mouse_opacity.is_some() { ext |= EXT_MOUSE_OPACITY; }
    if app.maptext.is_some() { ext |= EXT_MAPTEXT; }
    if app.maptext_w.is_some() || app.maptext_h.is_some() || app.maptext_x.is_some() || app.maptext_y.is_some() {
        ext |= EXT_MAPTEXT_BOX;
    }
    if app.surface { ext |= EXT_SURFACE; }
    if app.oid.is_some() { ext |= EXT_OID; }
    if app.vi.is_some() { ext |= EXT_VI; }
    let complex_mask = u8::from(app.filters_json.is_some()) * COMPLEX_FILTERS
        | u8::from(app.anim_tracks_json.is_some()) * COMPLEX_ANIM_TRACKS
        | u8::from(app.anim_slice_json.is_some()) * COMPLEX_ANIM_SLICE
        | u8::from(app.particles_json.is_some()) * COMPLEX_PARTICLES
        | u8::from(app.extra_json.is_some()) * COMPLEX_EXTRA;
    if complex_mask != 0 { ext |= EXT_COMPLEX; }
    if ext != 0 { core |= APP_HAS_EXT; }

    out.extend_from_slice(&core.to_le_bytes());
    if let Some(s) = app.icon.as_deref() { write_var_u32(out, pool.next_id(s)); }
    if let Some(s) = app.icon_state.as_deref() { write_var_u32(out, pool.next_id(s)); }
    if let Some(d) = app.dir { write_var_i32(out, d); }
    if let Some(l) = app.layer { out.extend_from_slice(&l.to_bits().to_le_bytes()); }
    if let Some(p) = app.plane { out.extend_from_slice(&p.to_bits().to_le_bytes()); }
    if let Some(px) = px_int { write_var_i32(out, px); }
    if let Some(py) = py_int { write_var_i32(out, py); }
    if let Some(a) = alpha_u8 { out.push(a); }
    if let Some(c) = &app.color {
        match c {
            ColorSpec::Rgb(rgb) => {
                out.push(0);
                out.extend_from_slice(rgb);
            }
            ColorSpec::Text(t) => {
                out.push(1);
                write_var_u32(out, pool.next_id(t));
            }
            ColorSpec::Matrix(m) => {
                out.push(2);
                write_var_u32(out, m.len() as u32);
                for &v in m {
                    out.extend_from_slice(&v.to_bits().to_le_bytes());
                }
            }
        }
    }
    if let Some(f) = app.appearance_flags { write_var_u32(out, f); }
    if let Some(b) = app.blend_mode { write_var_u32(out, b); }
    if (core & APP_LAYERS) != 0 {
        let sub = u8::from(app.overlays.is_some())
            | (u8::from(app.underlays.is_some()) << 1)
            | (u8::from(app.underlays_before_overlays) << 2);
        out.push(sub);
        let mut write_list = |list: &[LayerRef]| {
            write_var_u32(out, list.len() as u32);
            for item in list {
                match item {
                    LayerRef::Slot(slot) => {
                        out.push(0);
                        out.extend_from_slice(&slot.to_le_bytes());
                    }
                    LayerRef::Define(slot, inner) => {
                        out.push(1);
                        out.extend_from_slice(&slot.to_le_bytes());
                        write_app(out, inner, pool);
                    }
                    LayerRef::Inline(inner) => {
                        out.push(2);
                        write_app(out, inner, pool);
                    }
                }
            }
        };
        if app.underlays_before_overlays {
            if let Some(u) = app.underlays.as_deref() { write_list(u); }
            if let Some(o) = app.overlays.as_deref() { write_list(o); }
        } else {
            if let Some(o) = app.overlays.as_deref() { write_list(o); }
            if let Some(u) = app.underlays.as_deref() { write_list(u); }
        }
    }

    if ext != 0 {
        out.extend_from_slice(&ext.to_le_bytes());
        if let Some([sx, sy]) = app.step {
            write_var_i32(out, sx);
            write_var_i32(out, sy);
        }
        if (ext & EXT_PIXEL_X_F32) != 0 {
            out.extend_from_slice(&app.pixel_x.unwrap().to_bits().to_le_bytes());
        }
        if (ext & EXT_PIXEL_Y_F32) != 0 {
            out.extend_from_slice(&app.pixel_y.unwrap().to_bits().to_le_bytes());
        }
        if let Some(w) = app.pixel_w { out.extend_from_slice(&w.to_bits().to_le_bytes()); }
        if let Some(z) = app.pixel_z { out.extend_from_slice(&z.to_bits().to_le_bytes()); }
        if (ext & EXT_ALPHA_F32) != 0 {
            out.extend_from_slice(&app.alpha.unwrap().to_bits().to_le_bytes());
        }
        if let Some(rs) = app.render_source.as_deref() { write_var_u32(out, pool.next_id(rs)); }
        if let Some(rt) = app.render_target.as_deref() { write_var_u32(out, pool.next_id(rt)); }
        if let Some(tr) = app.transform {
            for v in tr {
                out.extend_from_slice(&v.to_bits().to_le_bytes());
            }
        }
        if let Some(m) = app.mouse_opacity { out.extend_from_slice(&m.to_bits().to_le_bytes()); }
        if let Some(mt) = app.maptext.as_deref() { write_var_u32(out, pool.next_id(mt)); }
        if (ext & EXT_MAPTEXT_BOX) != 0 {
            let bmask = u8::from(app.maptext_w.is_some())
                | (u8::from(app.maptext_h.is_some()) << 1)
                | (u8::from(app.maptext_x.is_some()) << 2)
                | (u8::from(app.maptext_y.is_some()) << 3);
            out.push(bmask);
            if let Some(v) = app.maptext_w { out.extend_from_slice(&v.to_bits().to_le_bytes()); }
            if let Some(v) = app.maptext_h { out.extend_from_slice(&v.to_bits().to_le_bytes()); }
            if let Some(v) = app.maptext_x { out.extend_from_slice(&v.to_bits().to_le_bytes()); }
            if let Some(v) = app.maptext_y { out.extend_from_slice(&v.to_bits().to_le_bytes()); }
        }
        if let Some(oid) = app.oid { write_var_u32(out, oid); }
        if let Some(vi) = app.vi { write_var_u32(out, vi); }
        if complex_mask != 0 {
            out.push(complex_mask);
            if let Some(s) = app.filters_json.as_deref() { write_var_u32(out, pool.next_id(s)); }
            if let Some(s) = app.anim_tracks_json.as_deref() { write_var_u32(out, pool.next_id(s)); }
            if let Some(s) = app.anim_slice_json.as_deref() { write_var_u32(out, pool.next_id(s)); }
            if let Some(s) = app.particles_json.as_deref() { write_var_u32(out, pool.next_id(s)); }
            if let Some(s) = app.extra_json.as_deref() { write_var_u32(out, pool.next_id(s)); }
        }
    }
}

fn read_app(buf: &[u8], pos: &mut usize, pool: &[String], depth: u8) -> Result<BinaryApp> {
    ensure!(depth <= MAX_APP_DEPTH, "appearance nesting depth exceeded {MAX_APP_DEPTH}");
    let core = read_u16(buf, pos)?;
    let mut app = BinaryApp::default();

    if (core & APP_ICON) != 0 { app.icon = Some(resolve_str(pool, read_var_u32(buf, pos)?)?); }
    if (core & APP_STATE) != 0 { app.icon_state = Some(resolve_str(pool, read_var_u32(buf, pos)?)?); }
    if (core & APP_DIR) != 0 { app.dir = Some(read_var_i32(buf, pos)?); }
    if (core & APP_LAYER) != 0 { app.layer = Some(read_f32(buf, pos)?); }
    if (core & APP_PLANE) != 0 { app.plane = Some(read_f32(buf, pos)?); }
    if (core & APP_PIXEL_X_INT) != 0 { app.pixel_x = Some(read_var_i32(buf, pos)? as f32); }
    if (core & APP_PIXEL_Y_INT) != 0 { app.pixel_y = Some(read_var_i32(buf, pos)? as f32); }
    if (core & APP_ALPHA_U8) != 0 { app.alpha = Some(f32::from(read_u8(buf, pos)?)); }
    if (core & APP_COLOR) != 0 {
        let tag = read_u8(buf, pos)?;
        app.color = Some(match tag {
            0 => {
                let rgb = read_slice(buf, pos, 3)?;
                ColorSpec::Rgb([rgb[0], rgb[1], rgb[2]])
            }
            1 => ColorSpec::Text(resolve_str(pool, read_var_u32(buf, pos)?)?),
            2 => {
                let len = read_var_u32(buf, pos)? as usize;
                ensure!(len <= 32, "color matrix length {len} exceeds maximum 32");
                let mut m = Vec::with_capacity(len);
                for _ in 0..len {
                    m.push(read_f32(buf, pos)?);
                }
                ColorSpec::Matrix(m)
            }
            _ => bail!("unknown ColorSpec tag {tag}"),
        });
    }
    if (core & APP_FLAGS) != 0 { app.appearance_flags = Some(read_var_u32(buf, pos)?); }
    if (core & APP_BLEND) != 0 { app.blend_mode = Some(read_var_u32(buf, pos)?); }
    if (core & APP_LAYERS) != 0 {
        let sub = read_u8(buf, pos)?;
        let has_o = (sub & 1) != 0;
        let has_u = (sub & 2) != 0;
        app.underlays_before_overlays = (sub & 4) != 0;
        let read_list = |buf: &[u8], pos: &mut usize| -> Result<Vec<LayerRef>> {
            let len = read_var_u32(buf, pos)? as usize;
            ensure!(len <= MAX_LAYERS_PER_APP, "layer list length {len} exceeds limit {MAX_LAYERS_PER_APP}");
            let mut items = Vec::with_capacity(len.min(64));
            for _ in 0..len {
                let tag = read_u8(buf, pos)?;
                match tag {
                    0 => {
                        let slot = read_u16(buf, pos)?;
                        ensure!(usize::from(slot) < LAYER_SLOTS, "layer slot {slot} out of range");
                        items.push(LayerRef::Slot(slot));
                    }
                    1 => {
                        let slot = read_u16(buf, pos)?;
                        ensure!(usize::from(slot) < LAYER_SLOTS, "layer slot {slot} out of range");
                        let inner = read_app(buf, pos, pool, depth + 1)?;
                        items.push(LayerRef::Define(slot, Box::new(inner)));
                    }
                    2 => {
                        let inner = read_app(buf, pos, pool, depth + 1)?;
                        items.push(LayerRef::Inline(Box::new(inner)));
                    }
                    _ => bail!("unknown layer ref tag {tag}"),
                }
            }
            Ok(items)
        };
        if app.underlays_before_overlays {
            if has_u { app.underlays = Some(read_list(buf, pos)?); }
            if has_o { app.overlays = Some(read_list(buf, pos)?); }
        } else {
            if has_o { app.overlays = Some(read_list(buf, pos)?); }
            if has_u { app.underlays = Some(read_list(buf, pos)?); }
        }
    }

    if (core & APP_HAS_EXT) != 0 {
        let ext = read_u16(buf, pos)?;
        if (ext & EXT_STEP) != 0 {
            app.step = Some([read_var_i32(buf, pos)?, read_var_i32(buf, pos)?]);
        }
        if (ext & EXT_PIXEL_X_F32) != 0 { app.pixel_x = Some(read_f32(buf, pos)?); }
        if (ext & EXT_PIXEL_Y_F32) != 0 { app.pixel_y = Some(read_f32(buf, pos)?); }
        if (ext & EXT_PIXEL_W) != 0 { app.pixel_w = Some(read_f32(buf, pos)?); }
        if (ext & EXT_PIXEL_Z) != 0 { app.pixel_z = Some(read_f32(buf, pos)?); }
        if (ext & EXT_ALPHA_F32) != 0 { app.alpha = Some(read_f32(buf, pos)?); }
        if (ext & EXT_RENDER_SOURCE) != 0 { app.render_source = Some(resolve_str(pool, read_var_u32(buf, pos)?)?); }
        if (ext & EXT_RENDER_TARGET) != 0 { app.render_target = Some(resolve_str(pool, read_var_u32(buf, pos)?)?); }
        if (ext & EXT_TRANSFORM) != 0 {
            app.transform = Some([
                read_f32(buf, pos)?,
                read_f32(buf, pos)?,
                read_f32(buf, pos)?,
                read_f32(buf, pos)?,
                read_f32(buf, pos)?,
                read_f32(buf, pos)?,
            ]);
        }
        if (ext & EXT_MOUSE_OPACITY) != 0 { app.mouse_opacity = Some(read_f32(buf, pos)?); }
        if (ext & EXT_MAPTEXT) != 0 { app.maptext = Some(resolve_str(pool, read_var_u32(buf, pos)?)?); }
        if (ext & EXT_MAPTEXT_BOX) != 0 {
            let bmask = read_u8(buf, pos)?;
            if (bmask & 1) != 0 { app.maptext_w = Some(read_f32(buf, pos)?); }
            if (bmask & 2) != 0 { app.maptext_h = Some(read_f32(buf, pos)?); }
            if (bmask & 4) != 0 { app.maptext_x = Some(read_f32(buf, pos)?); }
            if (bmask & 8) != 0 { app.maptext_y = Some(read_f32(buf, pos)?); }
        }
        if (ext & EXT_SURFACE) != 0 { app.surface = true; }
        if (ext & EXT_OID) != 0 { app.oid = Some(read_var_u32(buf, pos)?); }
        if (ext & EXT_VI) != 0 { app.vi = Some(read_var_u32(buf, pos)?); }
        if (ext & EXT_COMPLEX) != 0 {
            let cm = read_u8(buf, pos)?;
            if (cm & COMPLEX_FILTERS) != 0 { app.filters_json = Some(resolve_str(pool, read_var_u32(buf, pos)?)?); }
            if (cm & COMPLEX_ANIM_TRACKS) != 0 { app.anim_tracks_json = Some(resolve_str(pool, read_var_u32(buf, pos)?)?); }
            if (cm & COMPLEX_ANIM_SLICE) != 0 { app.anim_slice_json = Some(resolve_str(pool, read_var_u32(buf, pos)?)?); }
            if (cm & COMPLEX_PARTICLES) != 0 { app.particles_json = Some(resolve_str(pool, read_var_u32(buf, pos)?)?); }
            if (cm & COMPLEX_EXTRA) != 0 { app.extra_json = Some(resolve_str(pool, read_var_u32(buf, pos)?)?); }
        }
    }
    Ok(app)
}

fn write_order(out: &mut Vec<u8>, order: &OrderUpdate, use_runs: bool) {
    if use_runs {
        match order {
            OrderUpdate::Unchanged => out.push(0),
            OrderUpdate::Runs(ops) => {
                out.push(1);
                write_var_u32(out, ops.len() as u32);
                for &op in ops {
                    match op {
                        OrderOp::CopyRun { start, len } => {
                            write_var_u32(out, start << 1);
                            write_var_u32(out, len);
                        }
                        OrderOp::Literal(id) => {
                            write_var_u32(out, (id << 1) | 1);
                        }
                    }
                }
            }
            OrderUpdate::Full(ids) => {
                out.push(2);
                write_var_u32(out, ids.len() as u32);
                for &id in ids {
                    write_var_u32(out, id);
                }
            }
        }
    } else {
        match order {
            OrderUpdate::Unchanged => write_var_u32(out, 0),
            OrderUpdate::Full(ids) => {
                write_var_u32(out, ids.len() as u32);
                for &id in ids {
                    write_var_u32(out, id);
                }
            }
            OrderUpdate::Runs(_) => {
                // Unreachable when caller sets FLAG_HAS_ORDER_RUNS properly.
                write_var_u32(out, 0);
            }
        }
    }
}

fn read_order(buf: &[u8], pos: &mut usize, use_runs: bool) -> Result<OrderUpdate> {
    if use_runs {
        let mode = read_u8(buf, pos)?;
        match mode {
            0 => Ok(OrderUpdate::Unchanged),
            1 => {
                let count = read_var_u32(buf, pos)? as usize;
                ensure!(count <= MAX_ROWS, "order run op count {count} exceeds limit {MAX_ROWS}");
                let mut ops = Vec::with_capacity(count.min(1024));
                for _ in 0..count {
                    let raw = read_var_u32(buf, pos)?;
                    if (raw & 1) == 0 {
                        let start = raw >> 1;
                        let len = read_var_u32(buf, pos)?;
                        ops.push(OrderOp::CopyRun { start, len });
                    } else {
                        ops.push(OrderOp::Literal(raw >> 1));
                    }
                }
                Ok(OrderUpdate::Runs(ops))
            }
            2 => {
                let count = read_var_u32(buf, pos)? as usize;
                ensure!(count <= MAX_ROWS, "order id count {count} exceeds limit {MAX_ROWS}");
                let mut ids = Vec::with_capacity(count.min(1024));
                for _ in 0..count {
                    ids.push(read_var_u32(buf, pos)?);
                }
                Ok(OrderUpdate::Full(ids))
            }
            _ => bail!("unknown order_mode {mode}"),
        }
    } else {
        let count = read_var_u32(buf, pos)? as usize;
        ensure!(count <= MAX_ROWS, "order id count {count} exceeds limit {MAX_ROWS}");
        let mut ids = Vec::with_capacity(count.min(1024));
        for _ in 0..count {
            ids.push(read_var_u32(buf, pos)?);
        }
        Ok(OrderUpdate::Full(ids))
    }
}

fn write_atom_row(out: &mut Vec<u8>, row: &BinaryAtomRow, eye_x: i32, eye_y: i32, pool: &mut StringPool) {
    let dx = row.x.checked_sub(eye_x);
    let dy = row.y.checked_sub(eye_y);
    let narrow_coord = dx.and_then(|v| i8::try_from(v).ok()).zip(dy.and_then(|v| i8::try_from(v).ok()));
    let app_mode: u8 = match &row.app {
        AppRef::Slot(_) => 0,
        AppRef::Define(_, _) => 1,
        AppRef::Inline(_) => 2,
    };
    let mut mask = (row.rank & ATOM_RANK_MASK) | (app_mode << ATOM_APP_MODE_SHIFT);
    if !row.name.is_empty() { mask |= ATOM_HAS_NAME; }
    if row.glide.is_some() { mask |= ATOM_HAS_GLIDE; }
    if row.image.is_some() { mask |= ATOM_IS_IMAGE; }
    if narrow_coord.is_none() { mask |= ATOM_COORD_WIDE; }

    out.push(mask);
    write_var_u32(out, row.id);
    if let Some((rx, ry)) = narrow_coord {
        out.push(rx as u8);
        out.push(ry as u8);
    } else {
        write_var_i32(out, row.x);
        write_var_i32(out, row.y);
    }
    if !row.name.is_empty() {
        write_var_u32(out, pool.next_id(&row.name));
    }
    match &row.app {
        AppRef::Slot(slot) => out.extend_from_slice(&slot.to_le_bytes()),
        AppRef::Define(slot, app) => {
            out.extend_from_slice(&slot.to_le_bytes());
            write_app(out, app, pool);
        }
        AppRef::Inline(app) => write_app(out, app, pool),
    }
    if let Some(glide) = row.glide {
        out.extend_from_slice(&glide.to_bits().to_le_bytes());
    }
    if let Some(img) = &row.image {
        write_var_u32(out, img.loc);
        out.extend_from_slice(&img.anchor_x.to_bits().to_le_bytes());
        out.extend_from_slice(&img.anchor_y.to_bits().to_le_bytes());
        let mouse_and_plane = (img.loc_mouse & 0x7F) | (u8::from(img.loc_plane.is_some()) << 7);
        out.push(mouse_and_plane);
        if let Some(lp) = img.loc_plane {
            out.extend_from_slice(&lp.to_bits().to_le_bytes());
        }
    }
}

fn read_atom_row(buf: &[u8], pos: &mut usize, eye_x: i32, eye_y: i32, pool: &[String]) -> Result<BinaryAtomRow> {
    let mask = read_u8(buf, pos)?;
    let rank = mask & ATOM_RANK_MASK;
    let id = read_var_u32(buf, pos)?;
    let (x, y) = if (mask & ATOM_COORD_WIDE) == 0 {
        let rx = read_u8(buf, pos)? as i8;
        let ry = read_u8(buf, pos)? as i8;
        (eye_x.wrapping_add(i32::from(rx)), eye_y.wrapping_add(i32::from(ry)))
    } else {
        (read_var_i32(buf, pos)?, read_var_i32(buf, pos)?)
    };
    let name = if (mask & ATOM_HAS_NAME) != 0 {
        resolve_str(pool, read_var_u32(buf, pos)?)?
    } else {
        String::new()
    };
    let app = match (mask & ATOM_APP_MODE_MASK) >> ATOM_APP_MODE_SHIFT {
        0 => {
            let slot = read_u16(buf, pos)?;
            ensure!(usize::from(slot) < APP_SLOTS, "appearance slot {slot} out of range");
            AppRef::Slot(slot)
        }
        1 => {
            let slot = read_u16(buf, pos)?;
            ensure!(usize::from(slot) < APP_SLOTS, "appearance slot {slot} out of range");
            AppRef::Define(slot, Box::new(read_app(buf, pos, pool, 0)?))
        }
        2 => AppRef::Inline(Box::new(read_app(buf, pos, pool, 0)?)),
        m => bail!("invalid atom app mode {m}"),
    };
    let glide = if (mask & ATOM_HAS_GLIDE) != 0 {
        Some(read_f32(buf, pos)?)
    } else {
        None
    };
    let image = if (mask & ATOM_IS_IMAGE) != 0 {
        let loc = read_var_u32(buf, pos)?;
        let anchor_x = read_f32(buf, pos)?;
        let anchor_y = read_f32(buf, pos)?;
        let mp = read_u8(buf, pos)?;
        let loc_mouse = mp & 0x7F;
        let loc_plane = if (mp & 0x80) != 0 { Some(read_f32(buf, pos)?) } else { None };
        Some(ImageAttachment { loc, anchor_x, anchor_y, loc_mouse, loc_plane })
    } else {
        None
    };
    Ok(BinaryAtomRow { id, x, y, rank, name, app, glide, image })
}

fn write_header(out: &mut Vec<u8>, header: &ViewHeader, flags: u8) {
    out.extend_from_slice(&MAGIC);
    out.push(VERSION);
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
    debug_assert_eq!(out.len(), HEADER_LEN);
}

/// Inspect the uncompressed 38-byte `DMRB` v1 header without decoding or decompressing the body.
pub fn peek_header(bytes: &[u8]) -> Result<(ViewHeader, u8)> {
    ensure!(bytes.len() >= HEADER_LEN, "DMRB packet too short ({} < {HEADER_LEN})", bytes.len());
    ensure!(bytes[0..4] == MAGIC, "invalid DMRB magic {:?}", &bytes[0..4]);
    let version = bytes[4];
    ensure!(version == VERSION, "unsupported DMRB version {version} (expected {VERSION})");
    let flags = bytes[5];
    let is_full = (flags & FLAG_FULL) != 0;
    let is_delta = (flags & FLAG_DELTA) != 0;
    ensure!(is_full ^ is_delta, "DMRB flags must set exactly one of FULL or DELTA (got {flags:#04x})");
    let mut pos = 6;
    let seq = read_u32(bytes, &mut pos)?;
    let eye_x = read_i32(bytes, &mut pos)?;
    let eye_y = read_i32(bytes, &mut pos)?;
    let eye_z = read_i32(bytes, &mut pos)?;
    let view_w = read_u16(bytes, &mut pos)?;
    let view_h = read_u16(bytes, &mut pos)?;
    let icon_w = read_u16(bytes, &mut pos)?;
    let icon_h = read_u16(bytes, &mut pos)?;
    let wt_raw = read_f32(bytes, &mut pos)?;
    let tick_lag = read_f32(bytes, &mut pos)?;
    ensure!(view_w > 0 && view_h > 0 && icon_w > 0 && icon_h > 0, "DMRB view/icon dimensions must be positive");
    let header = ViewHeader {
        seq,
        is_delta,
        pipeline: (flags & FLAG_PIPELINE) != 0,
        eye_x,
        eye_y,
        eye_z,
        view_w,
        view_h,
        icon_w,
        icon_h,
        world_time: wt_raw.is_finite().then_some(wt_raw),
        tick_lag,
    };
    Ok((header, flags))
}

/// Borrowed appearance reference for zero-allocation server-side `DMRB` v1 encoding.
#[derive(Clone, Copy, Debug)]
pub enum BorrowedAppRef<'a> {
    Slot(u16),
    Define(u16, &'a BinaryApp),
    Inline(&'a BinaryApp),
}

/// Borrowed upfront appearance table definition for zero-allocation encoding.
#[derive(Clone, Copy, Debug)]
pub struct BorrowedAppTableDef<'a> {
    pub slot: u16,
    pub app: &'a BinaryApp,
}

/// Borrowed world atom or private image row for zero-allocation encoding.
#[derive(Clone, Copy, Debug)]
pub struct BorrowedAtomRow<'a> {
    pub id: u32,
    pub x: i32,
    pub y: i32,
    pub rank: u8,
    pub name: &'a str,
    pub app: BorrowedAppRef<'a>,
    pub glide: Option<f32>,
    pub image: Option<&'a ImageAttachment>,
}

/// Borrowed screen HUD row for zero-allocation encoding.
#[derive(Clone, Copy, Debug)]
pub struct BorrowedScreenRow<'a> {
    pub id: u32,
    pub screen_loc: &'a str,
    pub name: &'a str,
    pub app: BorrowedAppRef<'a>,
}

/// Zero-copy borrowed view frame for high-throughput server fan-out.
/// Encodes byte-for-byte identically to `encode_view_frame`.
pub struct BorrowedViewFrame<'a> {
    pub header: ViewHeader,
    pub layer_defs: &'a [BorrowedAppTableDef<'a>],
    pub app_defs: &'a [BorrowedAppTableDef<'a>],
    pub atoms: &'a [BorrowedAtomRow<'a>],
    pub poses: &'a [BinaryPoseDelta],
    pub atom_order: &'a OrderUpdate,
    pub screen: &'a [BorrowedScreenRow<'a>],
    pub screen_order: &'a OrderUpdate,
    pub extras: &'a ViewExtras,
}

/// Encode a zero-copy `BorrowedViewFrame` into a `DMRB` v1 byte packet
/// (byte-for-byte identical to `encode_view_frame` without intermediate `String`/`BinaryApp` clones).
pub fn encode_view_frame_borrowed(frame: &BorrowedViewFrame<'_>, opts: EncodeOptions) -> Vec<u8> {
    encode_parts(&frame.header, frame.layer_defs.iter().copied(), frame.app_defs.iter().copied(),
        frame.atoms.iter().copied(), frame.poses, frame.atom_order, frame.screen.iter().copied(),
        frame.screen_order, frame.extras, opts)
}

/// Encode owned rows through the same iterator-based writer without copying the tables.
pub fn encode_view_frame(frame: &BinaryViewFrame, opts: EncodeOptions) -> Vec<u8> {
    fn reference(app: &AppRef) -> BorrowedAppRef<'_> {
        match app {
            AppRef::Slot(s) => BorrowedAppRef::Slot(*s),
            AppRef::Define(s, a) => BorrowedAppRef::Define(*s, a),
            AppRef::Inline(a) => BorrowedAppRef::Inline(a),
        }
    }
    fn def(d: &AppTableDef) -> BorrowedAppTableDef<'_> { BorrowedAppTableDef { slot: d.slot, app: &d.app } }
    encode_parts(&frame.header, frame.layer_defs.iter().map(def), frame.app_defs.iter().map(def),
        frame.atoms.iter().map(|r| BorrowedAtomRow {
            id:r.id, x:r.x, y:r.y, rank:r.rank, name:&r.name,
            app:reference(&r.app), glide:r.glide, image:r.image.as_ref(),
        }), &frame.poses, &frame.atom_order, frame.screen.iter().map(|r| BorrowedScreenRow {
            id:r.id, screen_loc:&r.screen_loc, name:&r.name, app:reference(&r.app),
        }), &frame.screen_order, &frame.extras, opts)
}

#[allow(clippy::too_many_arguments)]
fn encode_parts<'a>(
    header: &ViewHeader,
    layer_defs: impl ExactSizeIterator<Item=BorrowedAppTableDef<'a>> + Clone,
    app_defs: impl ExactSizeIterator<Item=BorrowedAppTableDef<'a>> + Clone,
    atoms: impl ExactSizeIterator<Item=BorrowedAtomRow<'a>> + Clone,
    poses: &[BinaryPoseDelta], atom_order: &OrderUpdate,
    screen: impl ExactSizeIterator<Item=BorrowedScreenRow<'a>> + Clone,
    screen_order: &OrderUpdate, extras: &ViewExtras, opts: EncodeOptions,
) -> Vec<u8> {
    let mut flags = if header.is_delta { FLAG_DELTA } else { FLAG_FULL };
    if header.pipeline { flags |= FLAG_PIPELINE; }
    if !poses.is_empty() { flags |= FLAG_HAS_POSES; }
    let use_order_runs = header.is_delta
        && (!matches!(atom_order, OrderUpdate::Full(_)) || !matches!(screen_order, OrderUpdate::Full(_)));
    if use_order_runs { flags |= FLAG_HAS_ORDER_RUNS; }
    let has_screen = screen.len() != 0
        || (header.is_delta && !matches!(screen_order, OrderUpdate::Unchanged));
    if has_screen { flags |= FLAG_HAS_SCREEN; }
    let extras_mask = extras.mask();
    if extras_mask != 0 { flags |= FLAG_HAS_EXTRAS; }

    let mut pool = POOL.with(std::cell::RefCell::take);
    for def in layer_defs.clone() { collect_app_strings(def.app, &mut pool); }
    for def in app_defs.clone() { collect_app_strings(def.app, &mut pool); }
    for row in atoms.clone() {
        pool.intern(row.name);
        match row.app {
            BorrowedAppRef::Slot(_) => {}
            BorrowedAppRef::Define(_, app) | BorrowedAppRef::Inline(app) => collect_app_strings(app, &mut pool),
        }
    }
    if has_screen {
        for row in screen.clone() {
            pool.intern(row.screen_loc);
            pool.intern(row.name);
            match row.app {
                BorrowedAppRef::Slot(_) => {}
                BorrowedAppRef::Define(_, app) | BorrowedAppRef::Inline(app) => collect_app_strings(app, &mut pool),
            }
        }
    }

    let est = 64 + atoms.len() * 12 + screen.len() * 8
        + (app_defs.len() + layer_defs.len()) * 24 + poses.len() * 10;
    let mut body = if opts.compress_deflate {
        RAW_BODY.with(std::cell::RefCell::take)
    } else {
        Vec::new()
    };
    body.reserve(HEADER_LEN + est + pool.bytes.len());
    write_header(&mut body, header, flags);
    pool.write(&mut body);

    write_var_u32(&mut body, layer_defs.len() as u32);
    for def in layer_defs {
        body.extend_from_slice(&def.slot.to_le_bytes());
        write_app(&mut body, def.app, &mut pool);
    }
    write_var_u32(&mut body, app_defs.len() as u32);
    for def in app_defs {
        body.extend_from_slice(&def.slot.to_le_bytes());
        write_app(&mut body, def.app, &mut pool);
    }

    write_var_u32(&mut body, atoms.len() as u32);
    for row in atoms {
        let dx = row.x.checked_sub(header.eye_x);
        let dy = row.y.checked_sub(header.eye_y);
        let narrow_coord = dx.and_then(|v| i8::try_from(v).ok()).zip(dy.and_then(|v| i8::try_from(v).ok()));
        let app_mode: u8 = match row.app {
            BorrowedAppRef::Slot(_) => 0,
            BorrowedAppRef::Define(_, _) => 1,
            BorrowedAppRef::Inline(_) => 2,
        };
        let mut mask = (row.rank & ATOM_RANK_MASK) | (app_mode << ATOM_APP_MODE_SHIFT);
        if !row.name.is_empty() { mask |= ATOM_HAS_NAME; }
        if row.glide.is_some() { mask |= ATOM_HAS_GLIDE; }
        if row.image.is_some() { mask |= ATOM_IS_IMAGE; }
        if narrow_coord.is_none() { mask |= ATOM_COORD_WIDE; }

        body.push(mask);
        write_var_u32(&mut body, row.id);
        if let Some((rx, ry)) = narrow_coord {
            body.push(rx as u8);
            body.push(ry as u8);
        } else {
            write_var_i32(&mut body, row.x);
            write_var_i32(&mut body, row.y);
        }
        if !row.name.is_empty() {
            write_var_u32(&mut body, pool.next_id(row.name));
        }
        match row.app {
            BorrowedAppRef::Slot(slot) => body.extend_from_slice(&slot.to_le_bytes()),
            BorrowedAppRef::Define(slot, app) => {
                body.extend_from_slice(&slot.to_le_bytes());
                write_app(&mut body, app, &mut pool);
            }
            BorrowedAppRef::Inline(app) => write_app(&mut body, app, &mut pool),
        }
        if let Some(glide) = row.glide {
            body.extend_from_slice(&glide.to_bits().to_le_bytes());
        }
        if let Some(img) = row.image {
            write_var_u32(&mut body, img.loc);
            body.extend_from_slice(&img.anchor_x.to_bits().to_le_bytes());
            body.extend_from_slice(&img.anchor_y.to_bits().to_le_bytes());
            let mouse_and_plane = (img.loc_mouse & 0x7F) | (u8::from(img.loc_plane.is_some()) << 7);
            body.push(mouse_and_plane);
            if let Some(lp) = img.loc_plane {
                body.extend_from_slice(&lp.to_bits().to_le_bytes());
            }
        }
    }

    if (flags & FLAG_HAS_POSES) != 0 {
        write_var_u32(&mut body, poses.len() as u32);
        for p in poses {
            let dx = p.x.checked_sub(header.eye_x);
            let dy = p.y.checked_sub(header.eye_y);
            let narrow = dx.and_then(|v| i8::try_from(v).ok()).zip(dy.and_then(|v| i8::try_from(v).ok()));
            let wide_dir = !(0..=15).contains(&p.dir);
            let mut pf = if wide_dir { POSE_DIR_WIDE } else { (p.dir as u8) & POSE_DIR_MASK };
            if p.sx != 0 || p.sy != 0 { pf |= POSE_HAS_STEP; }
            if p.glide != 0.0 { pf |= POSE_HAS_GLIDE; }
            if narrow.is_none() { pf |= POSE_COORD_WIDE; }
            body.push(pf);
            write_var_u32(&mut body, p.id);
            if let Some((rx, ry)) = narrow {
                body.push(rx as u8);
                body.push(ry as u8);
            } else {
                write_var_i32(&mut body, p.x);
                write_var_i32(&mut body, p.y);
            }
            if (pf & POSE_HAS_STEP) != 0 {
                body.extend_from_slice(&p.sx.to_le_bytes());
                body.extend_from_slice(&p.sy.to_le_bytes());
            }
            if (pf & POSE_HAS_GLIDE) != 0 {
                body.extend_from_slice(&p.glide.to_bits().to_le_bytes());
            }
            if wide_dir {
                write_var_i32(&mut body, p.dir);
            }
        }
    }

    if header.is_delta {
        write_order(&mut body, atom_order, use_order_runs);
    }

    if has_screen {
        write_var_u32(&mut body, screen.len() as u32);
        for row in screen {
            let app_mode: u8 = match row.app {
                BorrowedAppRef::Slot(_) => 0,
                BorrowedAppRef::Define(_, _) => 1,
                BorrowedAppRef::Inline(_) => 2,
            };
            let mut sm = app_mode << SCREEN_APP_MODE_SHIFT;
            if !row.screen_loc.is_empty() { sm |= SCREEN_HAS_LOC; }
            if !row.name.is_empty() { sm |= SCREEN_HAS_NAME; }
            body.push(sm);
            write_var_u32(&mut body, row.id);
            if !row.screen_loc.is_empty() { write_var_u32(&mut body, pool.next_id(row.screen_loc)); }
            if !row.name.is_empty() { write_var_u32(&mut body, pool.next_id(row.name)); }
            match row.app {
                BorrowedAppRef::Slot(slot) => body.extend_from_slice(&slot.to_le_bytes()),
                BorrowedAppRef::Define(slot, app) => {
                    body.extend_from_slice(&slot.to_le_bytes());
                    write_app(&mut body, app, &mut pool);
                }
                BorrowedAppRef::Inline(app) => write_app(&mut body, app, &mut pool),
            }
        }
        if header.is_delta {
            write_order(&mut body, screen_order, use_order_runs);
        }
    }

    if extras_mask != 0 {
        body.extend_from_slice(&extras_mask.to_le_bytes());
        if let Some(id) = extras.mob_id { write_var_u32(&mut body, id); }
        if let Some(id) = extras.eye_id { write_var_u32(&mut body, id); }
        if let Some(id) = extras.eye_mount { write_var_u32(&mut body, id); }
        if let Some([sx, sy]) = extras.eye_step {
            write_var_i32(&mut body, sx);
            write_var_i32(&mut body, sy);
        }
        if let Some(g) = extras.eye_glide { body.extend_from_slice(&g.to_bits().to_le_bytes()); }
        if extras.sight_flags != 0 { write_var_i32(&mut body, extras.sight_flags); }
        if let Some(mask) = &extras.sight_shade {
            write_var_u32(&mut body, mask.nibbles);
            write_var_u32(&mut body, mask.bytes.len() as u32);
            body.extend_from_slice(&mask.bytes);
        }
        if let Some(mask) = &extras.sight_opaque {
            write_var_u32(&mut body, mask.nibbles);
            write_var_u32(&mut body, mask.bytes.len() as u32);
            body.extend_from_slice(&mask.bytes);
        }
        if !extras.edge_guard.is_empty() {
            write_var_u32(&mut body, extras.edge_guard.len() as u32);
            for &id in &extras.edge_guard {
                write_var_u32(&mut body, id);
            }
        }
        if !extras.edge_forget.is_empty() {
            write_var_u32(&mut body, extras.edge_forget.len() as u32);
            for &(x, y) in &extras.edge_forget {
                write_var_i32(&mut body, x);
                write_var_i32(&mut body, y);
            }
        }
        if let Some(mt) = &extras.move_trace {
            write_var_u32(&mut body, mt.seq);
            let path_tag = match mt.path.as_str() {
                "pixel-in-cell" => 0u8,
                "pixel-cross" => 1,
                "grid" => 2,
                "other" => 3,
                _ => 4,
            };
            body.push(path_tag);
            if path_tag == 4 {
                write_var_u32(&mut body, mt.path.len() as u32);
                body.extend_from_slice(mt.path.as_bytes());
            }
            write_var_i32(&mut body, mt.dx);
            write_var_i32(&mut body, mt.dy);
        }
        if let Some([px, py]) = extras.normalized_eye_pixel() {
            body.extend_from_slice(&px.to_le_bytes());
            body.extend_from_slice(&py.to_le_bytes());
        }
        if let Some(anim) = extras.normalized_client_anim() {
            write_var_u32(&mut body, anim.len() as u32);
            body.extend_from_slice(anim.as_bytes());
        }
        if let Some(mask) = &extras.sight_turf_opaque {
            write_var_u32(&mut body, mask.nibbles);
            write_var_u32(&mut body, mask.bytes.len() as u32);
            body.extend_from_slice(&mask.bytes);
        }
    }

    extras.encode_ext2(&mut body);
    debug_assert_eq!(pool.cursor, pool.resolved.len());
    if pool.bytes.capacity() <= 4 << 20 && pool.resolved.capacity() <= 1 << 20 {
        pool.clear();
        POOL.with(|cell| cell.replace(pool));
    }

    let size = body.len() - HEADER_LEN;
    if opts.compress_deflate && size >= opts.deflate_min_bytes {
        let compressed = DEFLATER.with_borrow_mut(|encoder| {
            let out = encoder.get_mut();
            out.reserve(HEADER_LEN + 4 + size / 2);
            write_header(out, header, flags | FLAG_COMPRESSED_DEFLATE);
            out.extend_from_slice(&(size as u32).to_le_bytes());
            encoder.write_all(&body[HEADER_LEN..]).ok()?;
            encoder.reset(Vec::new()).ok()
        });
        if let Some(packet) = compressed.filter(|p| p.len() < body.len()) {
            if body.capacity() <= 4 << 20 {
                body.clear();
                RAW_BODY.with(|slot| slot.replace(body));
            }
            return packet;
        }
    }
    body
}

/// Decode a `DMRB` v1 binary packet with full bounds, depth, and zip-bomb validation.
pub fn decode_view_frame(bytes: &[u8]) -> Result<BinaryViewFrame> {
    let (header, flags) = peek_header(bytes)?;
    let inflated_storage;
    let body: &[u8] = if (flags & FLAG_COMPRESSED_DEFLATE) != 0 {
        ensure!(bytes.len() >= HEADER_LEN + 4, "truncated compressed DMRB header");
        let expected_len = u32::from_le_bytes(bytes[HEADER_LEN..HEADER_LEN + 4].try_into().unwrap()) as usize;
        ensure!(
            expected_len <= MAX_BODY_BYTES,
            "DMRB inflated body length {expected_len} exceeds safety limit {MAX_BODY_BYTES}"
        );
        let decoder = DeflateDecoder::new(&bytes[HEADER_LEN + 4..]);
        let mut limited = decoder.take((expected_len as u64) + 1);
        let mut out = Vec::with_capacity(expected_len.min(65_536));
        limited.read_to_end(&mut out).context("DMRB DEFLATE decompression failed")?;
        ensure!(
            out.len() == expected_len,
            "DMRB inflated length mismatch: expected {expected_len}, got {}",
            out.len()
        );
        inflated_storage = out;
        &inflated_storage
    } else {
        let raw = &bytes[HEADER_LEN..];
        ensure!(raw.len() <= MAX_BODY_BYTES, "DMRB body length {} exceeds limit {MAX_BODY_BYTES}", raw.len());
        raw
    };

    let mut pos = 0usize;
    let pool = read_string_pool(body, &mut pos)?;

    let layer_def_count = read_var_u32(body, &mut pos)? as usize;
    ensure!(layer_def_count <= MAX_DEFS, "layer_def_count {layer_def_count} exceeds limit {MAX_DEFS}");
    let mut layer_defs = Vec::with_capacity(layer_def_count.min(256));
    for _ in 0..layer_def_count {
        let slot = read_u16(body, &mut pos)?;
        ensure!(usize::from(slot) < LAYER_SLOTS, "layer def slot {slot} out of range");
        let app = read_app(body, &mut pos, &pool, 0)?;
        layer_defs.push(AppTableDef { slot, app });
    }

    let app_def_count = read_var_u32(body, &mut pos)? as usize;
    ensure!(app_def_count <= MAX_DEFS, "app_def_count {app_def_count} exceeds limit {MAX_DEFS}");
    let mut app_defs = Vec::with_capacity(app_def_count.min(256));
    for _ in 0..app_def_count {
        let slot = read_u16(body, &mut pos)?;
        ensure!(usize::from(slot) < APP_SLOTS, "app def slot {slot} out of range");
        let app = read_app(body, &mut pos, &pool, 0)?;
        app_defs.push(AppTableDef { slot, app });
    }

    let atom_count = read_var_u32(body, &mut pos)? as usize;
    ensure!(atom_count <= MAX_ROWS, "atom_count {atom_count} exceeds limit {MAX_ROWS}");
    let mut atoms = Vec::with_capacity(atom_count.min(1024));
    for _ in 0..atom_count {
        atoms.push(read_atom_row(body, &mut pos, header.eye_x, header.eye_y, &pool)?);
    }

    let poses = if (flags & FLAG_HAS_POSES) != 0 {
        let count = read_var_u32(body, &mut pos)? as usize;
        ensure!(count <= MAX_ROWS, "pose_count {count} exceeds limit {MAX_ROWS}");
        let mut out = Vec::with_capacity(count.min(256));
        for _ in 0..count {
            let pf = read_u8(body, &mut pos)?;
            let id = read_var_u32(body, &mut pos)?;
            let (x, y) = if (pf & POSE_COORD_WIDE) == 0 {
                let rx = read_u8(body, &mut pos)? as i8;
                let ry = read_u8(body, &mut pos)? as i8;
                (header.eye_x.wrapping_add(i32::from(rx)), header.eye_y.wrapping_add(i32::from(ry)))
            } else {
                (read_var_i32(body, &mut pos)?, read_var_i32(body, &mut pos)?)
            };
            let (sx, sy) = if (pf & POSE_HAS_STEP) != 0 {
                (read_i16(body, &mut pos)?, read_i16(body, &mut pos)?)
            } else {
                (0, 0)
            };
            let glide = if (pf & POSE_HAS_GLIDE) != 0 { read_f32(body, &mut pos)? } else { 0.0 };
            let dir = if (pf & POSE_DIR_WIDE) != 0 {
                read_var_i32(body, &mut pos)?
            } else {
                i32::from(pf & POSE_DIR_MASK)
            };
            out.push(BinaryPoseDelta { id, x, y, sx, sy, dir, glide });
        }
        out
    } else {
        Vec::new()
    };

    let use_order_runs = (flags & FLAG_HAS_ORDER_RUNS) != 0;
    let atom_order = if header.is_delta {
        read_order(body, &mut pos, use_order_runs)?
    } else {
        OrderUpdate::Unchanged
    };

    let (screen, screen_order) = if (flags & FLAG_HAS_SCREEN) != 0 {
        let count = read_var_u32(body, &mut pos)? as usize;
        ensure!(count <= MAX_ROWS, "screen_count {count} exceeds limit {MAX_ROWS}");
        let mut rows = Vec::with_capacity(count.min(256));
        for _ in 0..count {
            let sm = read_u8(body, &mut pos)?;
            let id = read_var_u32(body, &mut pos)?;
            let screen_loc = if (sm & SCREEN_HAS_LOC) != 0 {
                resolve_str(&pool, read_var_u32(body, &mut pos)?)?
            } else {
                String::new()
            };
            let name = if (sm & SCREEN_HAS_NAME) != 0 {
                resolve_str(&pool, read_var_u32(body, &mut pos)?)?
            } else {
                String::new()
            };
            let app = match (sm & SCREEN_APP_MODE_MASK) >> SCREEN_APP_MODE_SHIFT {
                0 => {
                    let slot = read_u16(body, &mut pos)?;
                    ensure!(usize::from(slot) < APP_SLOTS, "screen app slot {slot} out of range");
                    AppRef::Slot(slot)
                }
                1 => {
                    let slot = read_u16(body, &mut pos)?;
                    ensure!(usize::from(slot) < APP_SLOTS, "screen app slot {slot} out of range");
                    AppRef::Define(slot, Box::new(read_app(body, &mut pos, &pool, 0)?))
                }
                2 => AppRef::Inline(Box::new(read_app(body, &mut pos, &pool, 0)?)),
                m => bail!("invalid screen app mode {m}"),
            };
            rows.push(BinaryScreenRow { id, screen_loc, name, app });
        }
        let s_order = if header.is_delta {
            read_order(body, &mut pos, use_order_runs)?
        } else {
            OrderUpdate::Unchanged
        };
        (rows, s_order)
    } else {
        (Vec::new(), OrderUpdate::Unchanged)
    };

    let mut extras = ViewExtras::default();
    if (flags & FLAG_HAS_EXTRAS) != 0 {
        let em = read_u16(body, &mut pos)?;
        if (em & EXTRA_MOB_ID) != 0 { extras.mob_id = Some(read_var_u32(body, &mut pos)?); }
        if (em & EXTRA_EYE_ID) != 0 { extras.eye_id = Some(read_var_u32(body, &mut pos)?); }
        if (em & EXTRA_EYE_MOUNT) != 0 { extras.eye_mount = Some(read_var_u32(body, &mut pos)?); }
        if (em & EXTRA_EYE_STEP) != 0 {
            extras.eye_step = Some([read_var_i32(body, &mut pos)?, read_var_i32(body, &mut pos)?]);
        }
        if (em & EXTRA_EYE_GLIDE) != 0 { extras.eye_glide = Some(read_f32(body, &mut pos)?); }
        if (em & EXTRA_SIGHT_FLAGS) != 0 { extras.sight_flags = read_var_i32(body, &mut pos)?; }
        if (em & EXTRA_SIGHT_SHADE) != 0 {
            let nibbles = read_var_u32(body, &mut pos)?;
            let blen = read_var_u32(body, &mut pos)? as usize;
            ensure!(blen <= 8192, "sightShade byte length {blen} exceeds limit");
            let data = read_slice(body, &mut pos, blen)?.to_vec();
            extras.sight_shade = Some(BitMask { nibbles, bytes: data });
        }
        if (em & EXTRA_SIGHT_OPAQUE) != 0 {
            let nibbles = read_var_u32(body, &mut pos)?;
            let blen = read_var_u32(body, &mut pos)? as usize;
            ensure!(blen <= 8192, "sightOpaque byte length {blen} exceeds limit");
            let data = read_slice(body, &mut pos, blen)?.to_vec();
            extras.sight_opaque = Some(BitMask { nibbles, bytes: data });
        }
        if (em & EXTRA_EDGE_GUARD) != 0 {
            let count = read_var_u32(body, &mut pos)? as usize;
            ensure!(count <= MAX_ROWS, "edgeGuard count {count} exceeds limit");
            let mut ids = Vec::with_capacity(count.min(256));
            for _ in 0..count {
                ids.push(read_var_u32(body, &mut pos)?);
            }
            extras.edge_guard = ids;
        }
        if (em & EXTRA_EDGE_FORGET) != 0 {
            let count = read_var_u32(body, &mut pos)? as usize;
            ensure!(count <= MAX_ROWS, "edgeForget count {count} exceeds limit");
            let mut coords = Vec::with_capacity(count.min(256));
            for _ in 0..count {
                coords.push((read_var_i32(body, &mut pos)?, read_var_i32(body, &mut pos)?));
            }
            extras.edge_forget = coords;
        }
        if (em & EXTRA_MOVE_TRACE) != 0 {
            let seq = read_var_u32(body, &mut pos)?;
            let path = match read_u8(body, &mut pos)? {
                0 => "pixel-in-cell".to_owned(),
                1 => "pixel-cross".to_owned(),
                2 => "grid".to_owned(),
                3 => "other".to_owned(),
                4 => {
                    let len = read_var_u32(body, &mut pos)? as usize;
                    ensure!(len <= 256, "moveTrace path too long");
                    std::str::from_utf8(read_slice(body, &mut pos, len)?)
                        .context("invalid moveTrace UTF-8")?
                        .to_owned()
                }
                t => bail!("unknown moveTrace path tag {t}"),
            };
            let dx = read_var_i32(body, &mut pos)?;
            let dy = read_var_i32(body, &mut pos)?;
            extras.move_trace = Some(BinaryMoveTrace { seq, path, dx, dy });
        }
        extras.cz_present = (em & EXTRA_CZ_PRESENT) != 0;
        extras.ac_present = (em & EXTRA_AC_PRESENT) != 0;
        if (em & EXTRA_EYE_PIXEL) != 0 {
            let px = read_f32(body, &mut pos)?;
            let py = read_f32(body, &mut pos)?;
            ensure!(px.is_finite() && py.is_finite(), "non-finite eyePixel in DMRB extras");
            if px != 0.0 || py != 0.0 {
                extras.eye_pixel = Some([px, py]);
            }
        }
        if (em & EXTRA_CLIENT_ANIM) != 0 {
            let len = read_var_u32(body, &mut pos)? as usize;
            ensure!(
                len <= MAX_CLIENT_ANIM_BYTES,
                "clientAnim byte length {len} exceeds limit {MAX_CLIENT_ANIM_BYTES}"
            );
            let raw = read_slice(body, &mut pos, len)?;
            let anim = std::str::from_utf8(raw).context("invalid clientAnim UTF-8")?.to_owned();
            if !anim.is_empty() {
                extras.client_anim = Some(anim);
            }
        }
        if (em & EXTRA_SIGHT_TURF_OPAQUE) != 0 {
            let nibbles = read_var_u32(body, &mut pos)?;
            let blen = read_var_u32(body, &mut pos)? as usize;
            ensure!(blen <= 8192, "sightTurfOpaque byte length {blen} exceeds limit");
            let data = read_slice(body, &mut pos, blen)?.to_vec();
            extras.sight_turf_opaque = Some(BitMask { nibbles, bytes: data });
        }
    }

    if pos<body.len(){extras.decode_ext2(body,&mut pos)?;}
    ensure!(pos == body.len(), "trailing {} unread bytes in DMRB packet", body.len() - pos);

    Ok(BinaryViewFrame {
        header,
        layer_defs,
        app_defs,
        atoms,
        poses,
        atom_order,
        screen,
        screen_order,
        extras,
    })
}

// ---------------------------------------------------------------------------
// Pre-encoded 16×16 spatial chunk binary row bundle helper

/// Encode a chunk's pre-validated `BinaryAtomRow` bundle into compact standalone bytes
/// relative to chunk origin `(origin_x, origin_y)` for zero-copy caching in `ChunkFanoutCache`.
pub fn encode_chunk_rows(origin_x: i32, origin_y: i32, rows: &[BinaryAtomRow]) -> Vec<u8> {
    let mut pool = StringPool::default();
    for row in rows {
        pool.intern(&row.name);
        match &row.app {
            AppRef::Slot(_) => {}
            AppRef::Define(_, app) | AppRef::Inline(app) => collect_app_strings(app, &mut pool),
        }
    }
    let mut out = Vec::with_capacity(32 + rows.len() * 10);
    pool.write(&mut out);
    write_var_u32(&mut out, rows.len() as u32);
    for row in rows {
        write_atom_row(&mut out, row, origin_x, origin_y, &mut pool);
    }
    out
}

/// Decode a standalone chunk binary row bundle produced by `encode_chunk_rows`.
pub fn decode_chunk_rows(origin_x: i32, origin_y: i32, bytes: &[u8]) -> Result<Vec<BinaryAtomRow>> {
    let mut pos = 0usize;
    let pool = read_string_pool(bytes, &mut pos)?;
    let count = read_var_u32(bytes, &mut pos)? as usize;
    ensure!(count <= MAX_ROWS, "chunk row count {count} exceeds limit");
    let mut rows = Vec::with_capacity(count.min(512));
    for _ in 0..count {
        rows.push(read_atom_row(bytes, &mut pos, origin_x, origin_y, &pool)?);
    }
    ensure!(pos == bytes.len(), "trailing bytes in chunk row payload");
    Ok(rows)
}

// ---------------------------------------------------------------------------
// Lossless JSON <-> BinaryViewFrame conversion (for wire parity verification & adapters)

fn parse_rgb_hex(s: &str) -> Option<[u8; 3]> {
    let b = s.as_bytes();
    if b.len() != 7 || b[0] != b'#' {
        return None;
    }
    let hex_byte = |hi: u8, lo: u8| -> Option<u8> {
        let nib = |c: u8| match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            _ => None, // Keep uppercase hex verbatim in ColorSpec::Text for strict string fidelity.
        };
        Some((nib(hi)? << 4) | nib(lo)?)
    };
    Some([hex_byte(b[1], b[2])?, hex_byte(b[3], b[4])?, hex_byte(b[5], b[6])?])
}

/// Parse a BYOND hex color (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, case-insensitive,
/// optional leading `#`) into normalized `[0.0, 1.0]` channels matching `native-client/src/scene/color.rs`.
fn parse_hex_color_channels(value: &str) -> Option<([f32; 4], usize)> {
    let raw = value.strip_prefix('#').unwrap_or(value).as_bytes();
    if !matches!(raw.len(), 3 | 4 | 6 | 8) || !raw.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let nib = |c: u8| -> u8 {
        match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            _ => 0,
        }
    };
    let mut out = [0.0f32; 4];
    if raw.len() <= 4 {
        for (i, &c) in raw.iter().enumerate() {
            let v = nib(c);
            out[i] = f32::from((v << 4) | v) / 255.0;
        }
        Some((out, raw.len()))
    } else {
        let count = raw.len() / 2;
        for i in 0..count {
            let byte = (nib(raw[i * 2]) << 4) | nib(raw[i * 2 + 1]);
            out[i] = f32::from(byte) / 255.0;
        }
        Some((out, count))
    }
}

/// Parse a BYOND JSON color array into a numeric `ColorSpec::Matrix`.
/// Supports:
/// - Numeric matrices (treating `null` cells as `0.0`).
/// - 3–5 entry hex string / `null` color lists (e.g. `list("#A7A19E", ...)`), converted into
///   the standard 20-float BYOND 4×5 matrix so existing clients decode it accurately.
fn parse_color_array(arr: &[Json]) -> Option<Vec<f32>> {
    if arr.is_empty() {
        return Some(Vec::new());
    }
    if arr.iter().any(Json::is_number) && arr.iter().all(|item| item.is_number() || item.is_null()) {
        let mut m = Vec::with_capacity(arr.len());
        for item in arr {
            let v = item.as_f64().map_or(0.0, |n| if n.is_finite() { n as f32 } else { 0.0 });
            m.push(v);
        }
        return Some(m);
    }
    if (3..=5).contains(&arr.len()) && arr.iter().all(|item| item.is_null() || item.is_string()) {
        let mut m: [f32; 20] = [
            1.0, 0.0, 0.0, 0.0,
            0.0, 1.0, 0.0, 0.0,
            0.0, 0.0, 1.0, 0.0,
            0.0, 0.0, 0.0, 1.0,
            0.0, 0.0, 0.0, 0.0,
        ];
        for (row, entry) in arr.iter().enumerate() {
            let Some(s) = entry.as_str() else {
                continue;
            };
            let (rgba, count) = parse_hex_color_channels(s)?;
            for col in 0..4 {
                m[row * 4 + col] = if col < count { rgba[col] } else { 0.0 };
            }
        }
        return Some(m.to_vec());
    }
    None
}

#[inline]
fn f32_to_json(v: f32) -> Json {
    if !v.is_finite() {
        return Json::Null;
    }
    if v.fract() == 0.0 && (-16_777_216.0..=16_777_216.0).contains(&v) && !(v == 0.0 && v.is_sign_negative()) {
        Json::Number(Number::from(v as i64))
    } else {
        Number::from_f64(f64::from(v)).map_or(Json::Null, Json::Number)
    }
}

#[inline]
fn json_finite_f32(v: &Json) -> Option<f32> {
    let f = v.as_f64()? as f32;
    f.is_finite().then_some(f)
}

#[inline]
fn json_i32(v: &Json) -> Option<i32> {
    v.as_i64()
        .or_else(|| v.as_f64().filter(|f| f.is_finite()).map(|f| f as i64))
        .map(|n| n as i32)
}

#[inline]
fn json_u32(v: &Json) -> Option<u32> {
    v.as_u64()
        .or_else(|| v.as_f64().filter(|f| f.is_finite() && *f >= 0.0).map(|f| f as u64))
        .and_then(|n| u32::try_from(n).ok())
}

pub fn app_from_json(val: &Json) -> Result<BinaryApp> {
    let obj = val.as_object().ok_or_else(|| anyhow!("expected JSON object for appearance"))?;
    let mut builder = AppBuilder::default();
    for (key, value) in obj {
        builder.field(key, value);
    }
    Ok(builder.finish())
}

/// Shared conversion for object-based callers and streaming row decoders.
/// Only unrecognized or unrepresentable fields need an auxiliary JSON map.
#[derive(Default)]
pub struct AppBuilder {
    pub app: BinaryApp,
    extra: Map<String, Json>,
}

impl AppBuilder {
    pub fn field(&mut self, k: &str, v: &Json) {
        if v.is_null() { return; }
        let app = &mut self.app;
        let extra = &mut self.extra;
        match k {
            "i" => {
                if let Some(s) = v.as_str() { app.icon = Some(s.to_owned()); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "s" => {
                if let Some(s) = v.as_str() { app.icon_state = Some(s.to_owned()); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "d" => {
                if let Some(n) = json_i32(v) { app.dir = Some(n); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "l" => {
                if let Some(n) = json_finite_f32(v) { app.layer = Some(n); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "p" => {
                if let Some(n) = json_finite_f32(v) { app.plane = Some(n); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "x" => {
                if let Some(n) = json_finite_f32(v) { app.pixel_x = Some(n); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "y" => {
                if let Some(n) = json_finite_f32(v) { app.pixel_y = Some(n); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "w" => {
                if let Some(n) = json_finite_f32(v) { app.pixel_w = Some(n); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "z" => {
                if let Some(n) = json_finite_f32(v) { app.pixel_z = Some(n); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "a" => {
                if let Some(n) = json_finite_f32(v) { app.alpha = Some(n); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "c" => {
                if let Some(s) = v.as_str() {
                    app.color = Some(match parse_rgb_hex(s) {
                        Some(rgb) => ColorSpec::Rgb(rgb),
                        None => ColorSpec::Text(s.to_owned()),
                    });
                } else if let Some(arr) = v.as_array() {
                    if let Some(m) = parse_color_array(arr) {
                        app.color = Some(ColorSpec::Matrix(m));
                    } else {
                        extra.insert(k.to_owned(), v.clone());
                    }
                } else {
                    extra.insert(k.to_owned(), v.clone());
                }
            }
            "f" => {
                if let Some(n) = json_u32(v) { app.appearance_flags = Some(n); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "b" => {
                if let Some(n) = json_u32(v) { app.blend_mode = Some(n); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "step" => {
                if let Some(arr) = v.as_array().filter(|a| a.len() == 2) {
                    app.step = Some([
                        json_i32(&arr[0]).unwrap_or(0),
                        json_i32(&arr[1]).unwrap_or(0),
                    ]);
                } else {
                    extra.insert(k.to_owned(), v.clone());
                }
            }
            "rs" => {
                if let Some(s) = v.as_str() { app.render_source = Some(s.to_owned()); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "rt" => {
                if let Some(s) = v.as_str() { app.render_target = Some(s.to_owned()); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "tr" => {
                if let Some(arr) = v.as_array().filter(|a| a.len() == 6) {
                    let mut tr = [0.0f32; 6];
                    let mut ok = true;
                    for (i, elem) in arr.iter().enumerate() {
                        if elem.is_null() {
                            tr[i] = 0.0;
                        } else if let Some(f) = json_finite_f32(elem) {
                            tr[i] = f;
                        } else {
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        app.transform = Some(tr);
                    } else {
                        extra.insert(k.to_owned(), v.clone());
                    }
                } else {
                    extra.insert(k.to_owned(), v.clone());
                }
            }
            "m" => {
                if let Some(n) = json_finite_f32(v) { app.mouse_opacity = Some(n); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "mt" => {
                if let Some(s) = v.as_str() { app.maptext = Some(s.to_owned()); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "mw" => {
                if let Some(n) = json_finite_f32(v) { app.maptext_w = Some(n); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "mh" => {
                if let Some(n) = json_finite_f32(v) { app.maptext_h = Some(n); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "mx" => {
                if let Some(n) = json_finite_f32(v) { app.maptext_x = Some(n); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "my" => {
                if let Some(n) = json_finite_f32(v) { app.maptext_y = Some(n); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "surface" => app.surface = v.as_bool().unwrap_or(false),
            "oid" => {
                if let Some(n) = json_u32(v) { app.oid = Some(n); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "vi" => {
                if let Some(n) = json_u32(v) { app.vi = Some(n); }
                else { extra.insert(k.to_owned(), v.clone()); }
            }
            "filters" => app.filters_json = Some(v.to_string()),
            "an" => app.anim_tracks_json = Some(v.to_string()),
            "as" => app.anim_slice_json = Some(v.to_string()),
            "particles" => app.particles_json = Some(v.to_string()),
            "o" => {
                if let Ok(layers) = layer_list_from_json(v) {
                    app.underlays_before_overlays = app.underlays.is_some();
                    app.overlays = Some(layers);
                } else {
                    extra.insert(k.to_owned(), v.clone());
                }
            }
            "u" => {
                if let Ok(layers) = layer_list_from_json(v) {
                    app.underlays = Some(layers);
                } else {
                    extra.insert(k.to_owned(), v.clone());
                }
            }
            _ => {
                extra.insert(k.to_owned(), v.clone());
            }
        }
    }

    pub fn finish(mut self) -> BinaryApp {
        if !self.extra.is_empty() {
            self.app.extra_json = Some(Json::Object(self.extra).to_string());
        }
        self.app
    }
}

fn layer_list_from_json(v: &Json) -> Result<Vec<LayerRef>> {
    let arr = v.as_array().ok_or_else(|| anyhow!("expected layer array"))?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        if item.is_null() {
            continue;
        }
        if let Some(slot) = item.as_u64() {
            if let Ok(s) = u16::try_from(slot) {
                out.push(LayerRef::Slot(s));
            }
        } else if let Some(pair) = item.as_array() {
            if pair.len() == 2 {
                if let Some(slot) = pair[0].as_u64().and_then(|s| u16::try_from(s).ok()) {
                    if let Ok(inner) = app_from_json(&pair[1]) {
                        out.push(LayerRef::Define(slot, Box::new(inner)));
                    }
                }
            }
        } else if let Ok(inner) = app_from_json(item) {
            out.push(LayerRef::Inline(Box::new(inner)));
        }
    }
    Ok(out)
}

pub fn app_to_json(app: &BinaryApp) -> Json {
    let mut map = Map::new();
    if let Some(s) = &app.icon { map.insert("i".into(), Json::String(s.clone())); }
    if let Some(s) = &app.icon_state { map.insert("s".into(), Json::String(s.clone())); }
    if let Some(d) = app.dir { map.insert("d".into(), Json::Number(Number::from(d))); }
    if let Some(l) = app.layer { map.insert("l".into(), f32_to_json(l)); }
    if let Some(p) = app.plane { map.insert("p".into(), f32_to_json(p)); }
    if let Some(x) = app.pixel_x { map.insert("x".into(), f32_to_json(x)); }
    if let Some(y) = app.pixel_y { map.insert("y".into(), f32_to_json(y)); }
    if let Some([sx, sy]) = app.step {
        map.insert("step".into(), Json::Array(vec![Json::Number(sx.into()), Json::Number(sy.into())]));
    }
    if let Some(w) = app.pixel_w { map.insert("w".into(), f32_to_json(w)); }
    if let Some(z) = app.pixel_z { map.insert("z".into(), f32_to_json(z)); }
    if let Some(a) = app.alpha { map.insert("a".into(), f32_to_json(a)); }
    if let Some(c) = &app.color {
        let cv = match c {
            ColorSpec::Rgb([r, g, b]) => Json::String(format!("#{r:02x}{g:02x}{b:02x}")),
            ColorSpec::Text(t) => Json::String(t.clone()),
            ColorSpec::Matrix(m) => Json::Array(m.iter().copied().map(f32_to_json).collect()),
        };
        map.insert("c".into(), cv);
    }
    if let Some(f) = app.appearance_flags { map.insert("f".into(), Json::Number(f.into())); }
    if let Some(b) = app.blend_mode { map.insert("b".into(), Json::Number(b.into())); }
    if let Some(rs) = &app.render_source { map.insert("rs".into(), Json::String(rs.clone())); }
    if let Some(rt) = &app.render_target { map.insert("rt".into(), Json::String(rt.clone())); }
    if let Some(tr) = app.transform {
        map.insert("tr".into(), Json::Array(tr.into_iter().map(f32_to_json).collect()));
    }
    if let Some(s) = &app.filters_json {
        if let Ok(v) = serde_json::from_str(s) { map.insert("filters".into(), v); }
    }
    if let Some(m) = app.mouse_opacity { map.insert("m".into(), f32_to_json(m)); }
    if let Some(mt) = &app.maptext { map.insert("mt".into(), Json::String(mt.clone())); }
    if let Some(s) = &app.anim_tracks_json {
        if let Ok(v) = serde_json::from_str(s) { map.insert("an".into(), v); }
    }
    if let Some(s) = &app.anim_slice_json {
        if let Ok(v) = serde_json::from_str(s) { map.insert("as".into(), v); }
    }
    if let Some(s) = &app.particles_json {
        if let Ok(v) = serde_json::from_str(s) { map.insert("particles".into(), v); }
    }
    if app.surface { map.insert("surface".into(), Json::Bool(true)); }
    if let Some(oid) = app.oid { map.insert("oid".into(), Json::Number(oid.into())); }
    if let Some(vi) = app.vi { map.insert("vi".into(), Json::Number(vi.into())); }
    if let Some(v) = app.maptext_w { map.insert("mw".into(), f32_to_json(v)); }
    if let Some(v) = app.maptext_h { map.insert("mh".into(), f32_to_json(v)); }
    if let Some(v) = app.maptext_x { map.insert("mx".into(), f32_to_json(v)); }
    if let Some(v) = app.maptext_y { map.insert("my".into(), f32_to_json(v)); }

    let encode_layers = |list: &[LayerRef]| -> Json {
        Json::Array(
            list.iter()
                .map(|lr| match lr {
                    LayerRef::Slot(s) => Json::Number((*s).into()),
                    LayerRef::Define(s, inner) => Json::Array(vec![Json::Number((*s).into()), app_to_json(inner)]),
                    LayerRef::Inline(inner) => app_to_json(inner),
                })
                .collect(),
        )
    };
    if app.underlays_before_overlays {
        if let Some(u) = &app.underlays { map.insert("u".into(), encode_layers(u)); }
        if let Some(o) = &app.overlays { map.insert("o".into(), encode_layers(o)); }
    } else {
        if let Some(o) = &app.overlays { map.insert("o".into(), encode_layers(o)); }
        if let Some(u) = &app.underlays { map.insert("u".into(), encode_layers(u)); }
    }
    if let Some(extra_s) = &app.extra_json {
        if let Ok(Json::Object(extra_map)) = serde_json::from_str(extra_s) {
            for (k, v) in extra_map {
                map.insert(k, v);
            }
        }
    }
    Json::Object(map)
}

fn app_ref_from_json(v: &Json) -> Result<AppRef> {
    if let Some(slot) = v.as_u64() {
        Ok(AppRef::Slot(u16::try_from(slot).context("app slot overflow")?))
    } else if let Some(arr) = v.as_array() {
        ensure!(arr.len() == 2 || arr.len() == 3, "invalid appearance definition tuple");
        let slot = u16::try_from(arr[0].as_u64().ok_or_else(|| anyhow!("invalid app slot"))?)?;
        Ok(AppRef::Define(slot, Box::new(app_from_json(&arr[1])?)))
    } else {
        Ok(AppRef::Inline(Box::new(app_from_json(v)?)))
    }
}

fn app_ref_has_layered_defs(app: &BinaryApp) -> bool {
    let has = |list: &Option<Vec<LayerRef>>| {
        list.as_deref()
            .is_some_and(|ls| ls.iter().any(|l| matches!(l, LayerRef::Slot(_) | LayerRef::Define(..))))
    };
    has(&app.overlays) || has(&app.underlays)
}

fn app_ref_to_json(r: &AppRef) -> Json {
    match r {
        AppRef::Slot(s) => Json::Number((*s).into()),
        AppRef::Define(s, app) => {
            if app_ref_has_layered_defs(app) {
                Json::Array(vec![Json::Number((*s).into()), app_to_json(app), Json::Number(1.into())])
            } else {
                Json::Array(vec![Json::Number((*s).into()), app_to_json(app)])
            }
        }
        AppRef::Inline(app) => app_to_json(app),
    }
}

fn order_from_json(runs: Option<&Json>, order: Option<&Json>) -> Result<OrderUpdate> {
    if let Some(r) = runs {
        if r.is_null() {
            return Ok(OrderUpdate::Unchanged);
        }
        let arr = r.as_array().ok_or_else(|| anyhow!("expected array for *_runs"))?;
        let mut ops = Vec::with_capacity(arr.len());
        for elem in arr {
            if let Some(id) = elem.as_u64() {
                ops.push(OrderOp::Literal(id as u32));
            } else if let Some(pair) = elem.as_array().filter(|p| p.len() == 2) {
                ops.push(OrderOp::CopyRun {
                    start: pair[0].as_u64().ok_or_else(|| anyhow!("bad run start"))? as u32,
                    len: pair[1].as_u64().ok_or_else(|| anyhow!("bad run len"))? as u32,
                });
            } else {
                bail!("invalid order run element");
            }
        }
        return Ok(OrderUpdate::Runs(ops));
    }
    if let Some(o) = order {
        let arr = o.as_array().ok_or_else(|| anyhow!("expected array for *_order"))?;
        let mut ids = Vec::with_capacity(arr.len());
        for elem in arr {
            ids.push(elem.as_u64().ok_or_else(|| anyhow!("non-integer order id"))? as u32);
        }
        return Ok(OrderUpdate::Full(ids));
    }
    Ok(OrderUpdate::Unchanged)
}

/// Convert a standard DMRun JSON `view` or `view_delta` message into a lossless `BinaryViewFrame`.
pub fn frame_from_json(msg: &Json, seq: u32, icon_size: (u16, u16)) -> Result<BinaryViewFrame> {
    let obj = msg.as_object().ok_or_else(|| anyhow!("expected JSON object for view message"))?;
    let tag = obj.get("t").and_then(Json::as_str).ok_or_else(|| anyhow!("missing view tag t"))?;
    let is_delta = match tag {
        "view" => false,
        "view_delta" => true,
        other => bail!("unsupported view tag {other:?}"),
    };
    let cx = obj.get("cx").and_then(Json::as_i64).ok_or_else(|| anyhow!("missing cx"))? as i32;
    let cy = obj.get("cy").and_then(Json::as_i64).ok_or_else(|| anyhow!("missing cy"))? as i32;
    let cz_opt = obj.get("cz").and_then(Json::as_i64).map(|v| v as i32);
    let rx = obj.get("rx").and_then(Json::as_i64).ok_or_else(|| anyhow!("missing rx"))? as i32;
    let ry = obj.get("ry").and_then(Json::as_i64).ok_or_else(|| anyhow!("missing ry"))? as i32;
    let tl = obj.get("tl").and_then(Json::as_f64).unwrap_or(1.0) as f32;
    let wt = obj.get("wt").and_then(Json::as_f64).map(|v| v as f32);
    let pipeline = obj.get("pipeline").and_then(Json::as_bool).unwrap_or(true);

    let header = ViewHeader::from_extents(seq, is_delta, pipeline, cx, cy, cz_opt.unwrap_or(1), rx, ry, icon_size, wt, tl);

    let mut atoms = Vec::new();
    if let Some(arr) = obj.get("atoms").and_then(Json::as_array) {
        atoms.reserve(arr.len());
        for row_val in arr {
            let r = row_val.as_array().ok_or_else(|| anyhow!("atom row must be array"))?;
            ensure!(r.len() >= 6, "atom row too short");
            let id = r[0].as_u64().ok_or_else(|| anyhow!("atom id"))? as u32;
            let x = r[1].as_i64().ok_or_else(|| anyhow!("atom x"))? as i32;
            let y = r[2].as_i64().ok_or_else(|| anyhow!("atom y"))? as i32;
            let rank = r[3].as_u64().ok_or_else(|| anyhow!("atom rank"))? as u8;
            let name = r[4].as_str().ok_or_else(|| anyhow!("atom name"))?.to_owned();
            let app = app_ref_from_json(&r[5])?;
            let glide = r.get(6).and_then(Json::as_f64).map(|v| v as f32);
            let image = if r.len() >= 11 {
                Some(ImageAttachment {
                    loc: r[7].as_u64().ok_or_else(|| anyhow!("image loc"))? as u32,
                    anchor_x: r[8].as_f64().ok_or_else(|| anyhow!("image anchorX"))? as f32,
                    anchor_y: r[9].as_f64().ok_or_else(|| anyhow!("image anchorY"))? as f32,
                    loc_mouse: r[10].as_u64().ok_or_else(|| anyhow!("image locMouse"))? as u8,
                    loc_plane: r.get(11).and_then(Json::as_f64).map(|v| v as f32),
                })
            } else {
                None
            };
            atoms.push(BinaryAtomRow { id, x, y, rank, name, app, glide, image });
        }
    }

    let mut poses = Vec::new();
    if let Some(arr) = obj.get("poses").and_then(Json::as_array) {
        poses.reserve(arr.len());
        for p_val in arr {
            let p = p_val.as_array().filter(|a| a.len() == 7).ok_or_else(|| anyhow!("pose must have 7 fields"))?;
            poses.push(BinaryPoseDelta {
                id: p[0].as_u64().ok_or_else(|| anyhow!("pose id"))? as u32,
                x: p[1].as_i64().ok_or_else(|| anyhow!("pose x"))? as i32,
                y: p[2].as_i64().ok_or_else(|| anyhow!("pose y"))? as i32,
                sx: p[3].as_i64().ok_or_else(|| anyhow!("pose sx"))? as i16,
                sy: p[4].as_i64().ok_or_else(|| anyhow!("pose sy"))? as i16,
                dir: p[5].as_i64().ok_or_else(|| anyhow!("pose dir"))? as i32,
                glide: p[6].as_f64().ok_or_else(|| anyhow!("pose glide"))? as f32,
            });
        }
    }

    let mut screen = Vec::new();
    if let Some(arr) = obj.get("screen").and_then(Json::as_array) {
        screen.reserve(arr.len());
        for row_val in arr {
            let r = row_val.as_array().filter(|a| a.len() == 4).ok_or_else(|| anyhow!("screen row must have 4 fields"))?;
            screen.push(BinaryScreenRow {
                id: r[0].as_u64().ok_or_else(|| anyhow!("screen id"))? as u32,
                screen_loc: r[1].as_str().ok_or_else(|| anyhow!("screen loc"))?.to_owned(),
                name: r[2].as_str().ok_or_else(|| anyhow!("screen name"))?.to_owned(),
                app: app_ref_from_json(&r[3])?,
            });
        }
    }

    let atom_order = if is_delta {
        order_from_json(obj.get("atom_runs"), obj.get("atom_order"))?
    } else {
        OrderUpdate::Unchanged
    };
    let screen_order = if is_delta {
        order_from_json(obj.get("screen_runs"), obj.get("screen_order"))?
    } else {
        OrderUpdate::Unchanged
    };

    let mut extras = ViewExtras {
        ack_seq:obj.get("ackSeq").map(|v|serde_json::from_value(v.clone())).transpose()?,
        eye_step_frac:obj.get("eyeStepFrac").map(|v|serde_json::from_value(v.clone())).transpose()?,
        sight_solid_opaque:obj.get("sightSolidOpaque").map(|v|{let s=v.as_str().context("expected hex mask")?;ensure!(s.len()<=16384,"oversize mask");BitMask::from_hex(s)}).transpose()?,
        visible_lights:if let Some(v)=obj.get("lights"){let a=v.as_array().context("expected lights array")?;ensure!(a.len()<=64,"too many lights");a.iter().map(VisibleLight::parse).collect::<Result<Vec<_>>>()?}else{vec![]},
        mob_id: obj.get("mobId").and_then(Json::as_u64).map(|v| v as u32),
        eye_id: obj.get("eyeId").and_then(Json::as_u64).map(|v| v as u32),
        eye_mount: obj.get("eyeMount").and_then(Json::as_u64).map(|v| v as u32),
        eye_step: obj.get("eyeStep").and_then(Json::as_array).filter(|a| a.len() == 2).map(|a| {
            [a[0].as_i64().unwrap_or(0) as i32, a[1].as_i64().unwrap_or(0) as i32]
        }),
        eye_glide: obj.get("eyeGlide").and_then(Json::as_f64).map(|v| v as f32),
        sight_flags: obj.get("sightFlags").and_then(Json::as_i64).unwrap_or(0) as i32,
        sight_shade: obj.get("sightShade").and_then(Json::as_str).map(BitMask::from_hex).transpose()?,
        sight_opaque: obj.get("sightOpaque").and_then(Json::as_str).map(BitMask::from_hex).transpose()?,
        sight_turf_opaque: obj.get("sightTurfOpaque").and_then(Json::as_str).map(BitMask::from_hex).transpose()?,
        edge_guard: obj
            .get("edgeGuard")
            .and_then(Json::as_array)
            .map(|a| a.iter().filter_map(Json::as_u64).map(|v| v as u32).collect())
            .unwrap_or_default(),
        edge_forget: obj
            .get("edgeForget")
            .and_then(Json::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Json::as_array)
                    .filter(|p| p.len() == 2)
                    .map(|p| (p[0].as_i64().unwrap_or(0) as i32, p[1].as_i64().unwrap_or(0) as i32))
                    .collect()
            })
            .unwrap_or_default(),
        move_trace: obj.get("moveTrace").and_then(Json::as_object).map(|m| BinaryMoveTrace {
            seq: m.get("seq").and_then(Json::as_u64).unwrap_or(0) as u32,
            path: m.get("path").and_then(Json::as_str).unwrap_or("other").to_owned(),
            dx: m.get("dx").and_then(Json::as_i64).unwrap_or(0) as i32,
            dy: m.get("dy").and_then(Json::as_i64).unwrap_or(0) as i32,
        }),
        cz_present: cz_opt.is_some(),
        ac_present: obj.get("ac").and_then(Json::as_u64) == Some(1),
        eye_pixel: obj.get("eyePixel").and_then(Json::as_array).filter(|a| a.len() == 2).and_then(|a| {
            let px = json_finite_f32(&a[0])?;
            let py = json_finite_f32(&a[1])?;
            (px != 0.0 || py != 0.0).then_some([px, py])
        }),
        client_anim: obj
            .get("clientAnim")
            .filter(|v| v.as_array().is_some_and(|arr| !arr.is_empty()))
            .map(Json::to_string)
            .filter(|s| s.len() <= MAX_CLIENT_ANIM_BYTES),
    };
    if !extras.ac_present && obj.get("ac").is_some() {
        extras.ac_present = true;
    }

    Ok(BinaryViewFrame {
        header,
        layer_defs: Vec::new(),
        app_defs: Vec::new(),
        atoms,
        poses,
        atom_order,
        screen,
        screen_order,
        extras,
    })
}

/// Convert a `BinaryViewFrame` back into the canonical DMRun JSON `view` or `view_delta` object.
pub fn frame_to_json(frame: &BinaryViewFrame) -> Json {
    let mut map = Map::new();
    map.insert("t".into(), Json::String(if frame.header.is_delta { "view_delta" } else { "view" }.into()));
    map.insert("cx".into(), Json::Number(frame.header.eye_x.into()));
    map.insert("cy".into(), Json::Number(frame.header.eye_y.into()));
    map.insert("rx".into(), Json::Number(frame.header.rx().into()));
    map.insert("ry".into(), Json::Number(frame.header.ry().into()));
    map.insert("tl".into(), f32_to_json(frame.header.tick_lag));
    if frame.extras.ac_present {
        map.insert("ac".into(), Json::Number(1.into()));
    }
    map.insert("pipeline".into(), Json::Bool(frame.header.pipeline));

    // If the frame carries upfront table definitions, attach them inline on the first referencing row
    // so JSON consumers (which use inline `[slot, app]` tuples) receive 100% self-contained definitions.
    let mut pending_apps: HashMap<u16, &BinaryApp> = frame.app_defs.iter().map(|d| (d.slot, &d.app)).collect();

    let encode_app_ref = |r: &AppRef, pending: &mut HashMap<u16, &BinaryApp>| -> Json {
        match r {
            AppRef::Slot(slot) => {
                if let Some(def) = pending.remove(slot) {
                    app_ref_to_json(&AppRef::Define(*slot, Box::new(def.clone())))
                } else {
                    Json::Number((*slot).into())
                }
            }
            other => app_ref_to_json(other),
        }
    };

    let atoms_json: Vec<Json> = frame
        .atoms
        .iter()
        .map(|row| {
            let mut v = Vec::with_capacity(if row.image.is_some() { 12 } else if row.glide.is_some() { 7 } else { 6 });
            v.push(Json::Number(row.id.into()));
            v.push(Json::Number(row.x.into()));
            v.push(Json::Number(row.y.into()));
            v.push(Json::Number(row.rank.into()));
            v.push(Json::String(row.name.clone()));
            v.push(encode_app_ref(&row.app, &mut pending_apps));
            if let Some(g) = row.glide {
                v.push(f32_to_json(g));
            }
            if let Some(img) = &row.image {
                if row.glide.is_none() {
                    v.push(f32_to_json(0.0));
                }
                v.push(Json::Number(img.loc.into()));
                v.push(f32_to_json(img.anchor_x));
                v.push(f32_to_json(img.anchor_y));
                v.push(Json::Number(img.loc_mouse.into()));
                if let Some(lp) = img.loc_plane {
                    v.push(f32_to_json(lp));
                }
            }
            Json::Array(v)
        })
        .collect();
    map.insert("atoms".into(), Json::Array(atoms_json));

    if !frame.poses.is_empty() {
        let poses_json: Vec<Json> = frame
            .poses
            .iter()
            .map(|p| {
                Json::Array(vec![
                    Json::Number(p.id.into()),
                    Json::Number(p.x.into()),
                    Json::Number(p.y.into()),
                    Json::Number(p.sx.into()),
                    Json::Number(p.sy.into()),
                    Json::Number(p.dir.into()),
                    f32_to_json(p.glide),
                ])
            })
            .collect();
        map.insert("poses".into(), Json::Array(poses_json));
    }

    let screen_json: Vec<Json> = frame
        .screen
        .iter()
        .map(|row| {
            Json::Array(vec![
                Json::Number(row.id.into()),
                Json::String(row.screen_loc.clone()),
                Json::String(row.name.clone()),
                encode_app_ref(&row.app, &mut pending_apps),
            ])
        })
        .collect();
    map.insert("screen".into(), Json::Array(screen_json));

    if frame.header.is_delta {
        let insert_order = |map: &mut Map<String, Json>, runs_key: &str, order_key: &str, ord: &OrderUpdate| match ord {
            OrderUpdate::Unchanged => {
                map.insert(runs_key.into(), Json::Null);
            }
            OrderUpdate::Runs(ops) => {
                let arr = ops
                    .iter()
                    .map(|&op| match op {
                        OrderOp::Literal(id) => Json::Number(id.into()),
                        OrderOp::CopyRun { start, len } => {
                            Json::Array(vec![Json::Number(start.into()), Json::Number(len.into())])
                        }
                    })
                    .collect();
                map.insert(runs_key.into(), Json::Array(arr));
            }
            OrderUpdate::Full(ids) => {
                map.insert(order_key.into(), Json::Array(ids.iter().map(|&id| Json::Number(id.into())).collect()));
            }
        };
        insert_order(&mut map, "atom_runs", "atom_order", &frame.atom_order);
        insert_order(&mut map, "screen_runs", "screen_order", &frame.screen_order);
    }

    if let Some(wt) = frame.header.world_time { map.insert("wt".into(), f32_to_json(wt)); }
    if let Some(m) = frame.extras.eye_mount { map.insert("eyeMount".into(), Json::Number(m.into())); }
    if let Some([sx, sy]) = frame.extras.eye_step {
        map.insert("eyeStep".into(), Json::Array(vec![Json::Number(sx.into()), Json::Number(sy.into())]));
    }
    if let Some(g) = frame.extras.eye_glide { map.insert("eyeGlide".into(), f32_to_json(g)); }
    if !frame.extras.edge_guard.is_empty() {
        map.insert("edgeGuard".into(), Json::Array(frame.extras.edge_guard.iter().map(|&id| Json::Number(id.into())).collect()));
    }
    if !frame.extras.edge_forget.is_empty() {
        map.insert(
            "edgeForget".into(),
            Json::Array(
                frame
                    .extras
                    .edge_forget
                    .iter()
                    .map(|&(x, y)| Json::Array(vec![Json::Number(x.into()), Json::Number(y.into())]))
                    .collect(),
            ),
        );
    }
    frame.extras.ext2_json(&mut map);
    if let Some(mask) = &frame.extras.sight_shade { map.insert("sightShade".into(), Json::String(mask.to_hex())); }
    if let Some(mask) = &frame.extras.sight_opaque { map.insert("sightOpaque".into(), Json::String(mask.to_hex())); }
    if let Some(mask) = &frame.extras.sight_turf_opaque { map.insert("sightTurfOpaque".into(), Json::String(mask.to_hex())); }
    if frame.extras.sight_flags != 0 { map.insert("sightFlags".into(), Json::Number(frame.extras.sight_flags.into())); }
    if let Some(mt) = &frame.extras.move_trace {
        let mut m = Map::new();
        m.insert("seq".into(), Json::Number(mt.seq.into()));
        m.insert("path".into(), Json::String(mt.path.clone()));
        m.insert("dx".into(), Json::Number(mt.dx.into()));
        m.insert("dy".into(), Json::Number(mt.dy.into()));
        map.insert("moveTrace".into(), Json::Object(m));
    }
    if let Some(id) = frame.extras.eye_id { map.insert("eyeId".into(), Json::Number(id.into())); }
    if let Some(id) = frame.extras.mob_id { map.insert("mobId".into(), Json::Number(id.into())); }
    if frame.extras.cz_present { map.insert("cz".into(), Json::Number(frame.header.eye_z.into())); }
    if let Some([px, py]) = frame.extras.normalized_eye_pixel() {
        map.insert("eyePixel".into(), Json::Array(vec![f32_to_json(px), f32_to_json(py)]));
    }
    if let Some(anim) = frame.extras.normalized_client_anim() {
        if let Ok(v) = serde_json::from_str::<Json>(anim) {
            map.insert("clientAnim".into(), v);
        }
    }
    Json::Object(map)
}

// ---------------------------------------------------------------------------
// Stateful Stream Decoder (mirrors client/src/view-delta.ts)

/// Resolved full atom row after expanding dictionary slots and pose deltas.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedAtomRow {
    pub id: u32,
    pub x: i32,
    pub y: i32,
    pub rank: u8,
    pub name: String,
    pub app: BinaryApp,
    pub glide: Option<f32>,
    pub image: Option<ImageAttachment>,
}

/// Resolved full screen HUD row after expanding dictionary slots.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedScreenRow {
    pub id: u32,
    pub screen_loc: String,
    pub name: String,
    pub app: BinaryApp,
}

/// Resolved full scene snapshot produced by applying a `DMRB` full or delta frame.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedView {
    pub header: ViewHeader,
    pub atoms: Vec<ResolvedAtomRow>,
    pub screen: Vec<ResolvedScreenRow>,
    pub extras: ViewExtras,
}

/// Stateful client-side `DMRB` v1 stream decoder maintaining appearance/layer dictionaries
/// and ordered row snapshots across delta frames.
pub struct BinaryViewStreamDecoder {
    app_slots: Vec<Option<BinaryApp>>,
    layer_slots: Vec<Option<BinaryApp>>,
    atoms: Vec<ResolvedAtomRow>,
    screen: Vec<ResolvedScreenRow>,
}

impl Default for BinaryViewStreamDecoder {
    fn default() -> Self {
        Self {
            app_slots: vec![None; APP_SLOTS],
            layer_slots: vec![None; LAYER_SLOTS],
            atoms: Vec::new(),
            screen: Vec::new(),
        }
    }
}

impl BinaryViewStreamDecoder {
    fn resolve_layers(&mut self, list: &[LayerRef]) -> Result<Vec<LayerRef>> {
        let mut out = Vec::with_capacity(list.len());
        for item in list {
            match item {
                LayerRef::Slot(slot) => {
                    let app = self
                        .layer_slots
                        .get(usize::from(*slot))
                        .and_then(Option::as_ref)
                        .ok_or_else(|| anyhow!("unknown layer slot {slot}"))?
                        .clone();
                    out.push(LayerRef::Inline(Box::new(app)));
                }
                LayerRef::Define(slot, app) => {
                    let resolved = self.resolve_app_tree(app)?;
                    let idx = usize::from(*slot);
                    ensure!(idx < LAYER_SLOTS, "layer slot {slot} out of range");
                    self.layer_slots[idx] = Some(resolved.clone());
                    out.push(LayerRef::Inline(Box::new(resolved)));
                }
                LayerRef::Inline(app) => {
                    out.push(LayerRef::Inline(Box::new(self.resolve_app_tree(app)?)));
                }
            }
        }
        Ok(out)
    }

    fn resolve_app_tree(&mut self, app: &BinaryApp) -> Result<BinaryApp> {
        let mut resolved = app.clone();
        if app.underlays_before_overlays {
            if let Some(u) = &app.underlays { resolved.underlays = Some(self.resolve_layers(u)?); }
            if let Some(o) = &app.overlays { resolved.overlays = Some(self.resolve_layers(o)?); }
        } else {
            if let Some(o) = &app.overlays { resolved.overlays = Some(self.resolve_layers(o)?); }
            if let Some(u) = &app.underlays { resolved.underlays = Some(self.resolve_layers(u)?); }
        }
        Ok(resolved)
    }

    fn resolve_app_ref(&mut self, r: &AppRef) -> Result<BinaryApp> {
        match r {
            AppRef::Slot(slot) => self
                .app_slots
                .get(usize::from(*slot))
                .and_then(Option::as_ref)
                .cloned()
                .ok_or_else(|| anyhow!("unknown appearance slot {slot}")),
            AppRef::Define(slot, app) => {
                let resolved = self.resolve_app_tree(app)?;
                let idx = usize::from(*slot);
                ensure!(idx < APP_SLOTS, "appearance slot {slot} out of range");
                self.app_slots[idx] = Some(resolved.clone());
                Ok(resolved)
            }
            AppRef::Inline(app) => self.resolve_app_tree(app),
        }
    }

    fn expand_order(prev_ids: &[u32], update: &OrderUpdate) -> Result<Vec<u32>> {
        match update {
            OrderUpdate::Unchanged => Ok(prev_ids.to_vec()),
            OrderUpdate::Full(ids) => Ok(ids.clone()),
            OrderUpdate::Runs(ops) => {
                let mut next = Vec::with_capacity(prev_ids.len());
                for &op in ops {
                    match op {
                        OrderOp::Literal(id) => next.push(id),
                        OrderOp::CopyRun { start, len } => {
                            let s = start as usize;
                            let e = s.checked_add(len as usize).ok_or_else(|| anyhow!("order run overflow"))?;
                            ensure!(len > 0 && e <= prev_ids.len(), "order run {s}..{e} out of bounds (prev len {})", prev_ids.len());
                            next.extend_from_slice(&prev_ids[s..e]);
                        }
                    }
                }
                Ok(next)
            }
        }
    }

    /// Decode a raw `DMRB` packet and apply it to the stream state.
    pub fn decode_and_apply(&mut self, bytes: &[u8]) -> Result<ResolvedView> {
        let frame = decode_view_frame(bytes)?;
        self.apply(&frame)
    }

    /// Apply a decoded `BinaryViewFrame` to the stream state and return the resolved full view.
    pub fn apply(&mut self, frame: &BinaryViewFrame) -> Result<ResolvedView> {
        if !frame.header.is_delta {
            self.app_slots.fill(None);
            self.layer_slots.fill(None);
            self.atoms.clear();
            self.screen.clear();
        }
        for def in &frame.layer_defs {
            let resolved = self.resolve_app_tree(&def.app)?;
            self.layer_slots[usize::from(def.slot)] = Some(resolved);
        }
        for def in &frame.app_defs {
            let resolved = self.resolve_app_tree(&def.app)?;
            self.app_slots[usize::from(def.slot)] = Some(resolved);
        }

        let mut incoming_atoms = Vec::with_capacity(frame.atoms.len());
        for row in &frame.atoms {
            incoming_atoms.push(ResolvedAtomRow {
                id: row.id,
                x: row.x,
                y: row.y,
                rank: row.rank,
                name: row.name.clone(),
                app: self.resolve_app_ref(&row.app)?,
                glide: row.glide,
                image: row.image.clone(),
            });
        }
        let mut incoming_screen = Vec::with_capacity(frame.screen.len());
        for row in &frame.screen {
            incoming_screen.push(ResolvedScreenRow {
                id: row.id,
                screen_loc: row.screen_loc.clone(),
                name: row.name.clone(),
                app: self.resolve_app_ref(&row.app)?,
            });
        }

        if !frame.header.is_delta {
            self.atoms = incoming_atoms;
            self.screen = incoming_screen;
        } else {
            let prev_atom_ids: Vec<u32> = self.atoms.iter().map(|r| r.id).collect();
            let atom_order = Self::expand_order(&prev_atom_ids, &frame.atom_order)?;
            let mut atom_map: HashMap<u32, ResolvedAtomRow> = self.atoms.drain(..).map(|r| (r.id, r)).collect();
            for row in incoming_atoms {
                atom_map.insert(row.id, row);
            }
            let mut next_atoms = Vec::with_capacity(atom_order.len());
            for id in atom_order {
                let row = atom_map
                    .get(&id)
                    .ok_or_else(|| anyhow!("delta references unknown atom id {id}"))?
                    .clone();
                next_atoms.push(row);
            }
            if !frame.poses.is_empty() {
                let pose_map: HashMap<u32, BinaryPoseDelta> = frame.poses.iter().map(|&p| (p.id, p)).collect();
                for row in &mut next_atoms {
                    if let Some(&p) = pose_map.get(&row.id) {
                        let [old_sx, old_sy] = row.app.step.unwrap_or([0, 0]);
                        let base_px = row.app.pixel_x.unwrap_or(0.0) - old_sx as f32;
                        let base_py = row.app.pixel_y.unwrap_or(0.0) - old_sy as f32;
                        row.app.dir = Some(p.dir);
                        row.app.step = (p.sx != 0 || p.sy != 0).then_some([i32::from(p.sx), i32::from(p.sy)]);
                        let nx = base_px + f32::from(p.sx);
                        row.app.pixel_x = (nx != 0.0).then_some(nx);
                        let ny = base_py + f32::from(p.sy);
                        row.app.pixel_y = (ny != 0.0).then_some(ny);
                        row.x = p.x;
                        row.y = p.y;
                        row.glide = (p.glide != 0.0).then_some(p.glide);
                    }
                }
            }
            self.atoms = next_atoms;

            let prev_screen_ids: Vec<u32> = self.screen.iter().map(|r| r.id).collect();
            let screen_order = Self::expand_order(&prev_screen_ids, &frame.screen_order)?;
            let mut screen_map: HashMap<u32, ResolvedScreenRow> = self.screen.drain(..).map(|r| (r.id, r)).collect();
            for row in incoming_screen {
                screen_map.insert(row.id, row);
            }
            let mut next_screen = Vec::with_capacity(screen_order.len());
            for id in screen_order {
                let row = screen_map
                    .get(&id)
                    .ok_or_else(|| anyhow!("delta references unknown screen id {id}"))?
                    .clone();
                next_screen.push(row);
            }
            self.screen = next_screen;
        }

        Ok(ResolvedView {
            header: frame.header,
            atoms: self.atoms.clone(),
            screen: self.screen.clone(),
            extras: frame.extras.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn json_numerically_eq(a: &Json, b: &Json) -> bool {
        match (a, b) {
            (Json::Number(x), Json::Number(y)) => {
                if x == y {
                    true
                } else {
                    match (x.as_f64(), y.as_f64()) {
                        (Some(fx), Some(fy)) => (fx - fy).abs() <= 1e-6,
                        _ => false,
                    }
                }
            }
            (Json::Array(xs), Json::Array(ys)) => xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| json_numerically_eq(x, y)),
            (Json::Object(xs), Json::Object(ys)) => {
                xs.len() == ys.len()
                    && xs.iter().all(|(k, xv)| ys.get(k).is_some_and(|yv| json_numerically_eq(xv, yv)))
            }
            _ => a == b,
        }
    }

    #[test]
    fn full_and_delta_frames_round_trip_losslessly_matching_json_field_for_field() {
        let full_json: Json = serde_json::from_str(
            r##"{
                "t": "view",
                "cx": 42,
                "cy": 58,
                "rx": 9,
                "ry": 7,
                "tl": 0.5,
                "ac": 1,
                "pipeline": true,
                "wt": 1234.5,
                "eyeMount": 777,
                "eyeStep": [8, -4],
                "eyeGlide": 8.0,
                "edgeGuard": [101, 102, 103],
                "edgeForget": [[32, 50], [32, 51]],
                "sightShade": "f0a5c3",
                "sightOpaque": "0f5a3c",
                "sightFlags": 28,
                "moveTrace": {"seq": 99, "path": "pixel-in-cell", "dx": 4, "dy": -2},
                "eyeId": 500,
                "mobId": 500,
                "cz": 2,
                "atoms": [
                    [1001, 41, 58, 0, "floor", [12, {"i": "icons/turf/floors.dmi", "s": "plating", "l": 2, "p": -2, "c": "#88aacc"}]],
                    [1002, 42, 58, 0, "floor", 12],
                    [500, 42, 58, 2, "Assistant", [33, {
                        "i": "icons/mob/human.dmi",
                        "s": "body",
                        "d": 4,
                        "l": 4.0,
                        "p": 0,
                        "x": 8,
                        "y": -4,
                        "step": [8, -4],
                        "a": 220,
                        "f": 16,
                        "b": 1,
                        "surface": true,
                        "tr": [1, 0, 0, 0, 1, 0],
                        "filters": [{"type": "outline", "size": 1, "color": "#ff0000"}],
                        "o": [[5, {"i": "icons/mob/clothes.dmi", "s": "jumpsuit"}], 5],
                        "u": [{"i": "icons/effects/shadow.dmi", "s": "under", "a": 128}]
                    }, 1], 8.0],
                    [9001, 42, 58, 2, "", [44, {"i": "icons/effects/hud.dmi", "s": "mark", "p": -32767}], 8.0, 500, 12.0, -4.0, 0, -2.0]
                ],
                "screen": [
                    [2001, "1,1", "btn", [55, {"i": "icons/hud.dmi", "s": "idle", "mt": "<b>HP</b>", "mw": 64, "mh": 16, "mx": 2, "my": -2}]],
                    [2002, "", "", [56, {"f": 128, "p": 15, "rt": "*lighting", "rs": "*src", "m": 0}]]
                ]
            }"##,
        )
        .unwrap();

        let frame = frame_from_json(&full_json, 1, (32, 32)).expect("parse full json");
        for opts in [EncodeOptions::raw(), EncodeOptions::deflated()] {
            let bytes = encode_view_frame(&frame, opts);
            let (hdr, flags) = peek_header(&bytes).expect("peek header");
            assert_eq!(hdr, frame.header);
            assert_eq!(flags & FLAG_FULL, FLAG_FULL);
            let decoded = decode_view_frame(&bytes).expect("decode full frame");
            assert_eq!(decoded, frame);
            let back = frame_to_json(&decoded);
            assert!(json_numerically_eq(&back, &full_json), "mismatch:\nback={back}\norig={full_json}");
        }

        // Now stream full + delta (with poses, RLE order runs, and layer reuse) through BinaryViewStreamDecoder.
        let delta_json = json!({
            "t": "view_delta",
            "cx": 43,
            "cy": 58,
            "rx": 9,
            "ry": 7,
            "tl": 0.5,
            "ac": 1,
            "pipeline": true,
            "eyeId": 500,
            "mobId": 500,
            "cz": 2,
            "atoms": [
                [1003, 43, 58, 0, "floor", 12]
            ],
            "poses": [
                [500, 43, 58, 0, 0, 8, 8.0]
            ],
            "screen": [],
            "atom_runs": [[0, 3], 1003, 9001],
            "screen_runs": null
        });
        let delta_frame = frame_from_json(&delta_json, 2, (32, 32)).expect("parse delta json");
        let delta_bytes = encode_view_frame(&delta_frame, EncodeOptions::raw());
        let decoded_delta = decode_view_frame(&delta_bytes).expect("decode delta");
        assert_eq!(decoded_delta, delta_frame);
        let delta_back = frame_to_json(&decoded_delta);
        assert!(json_numerically_eq(&delta_back, &delta_json), "delta mismatch:\n{delta_back}\n{delta_json}");

        let mut stream = BinaryViewStreamDecoder::default();
        let full_bytes = encode_view_frame(&frame, EncodeOptions::auto_deflate(64));
        let v0 = stream.decode_and_apply(&full_bytes).expect("apply full");
        assert_eq!(v0.atoms.len(), 4);
        assert_eq!(v0.screen.len(), 2);

        let v1 = stream.decode_and_apply(&delta_bytes).expect("apply delta");
        assert_eq!(v1.atoms.iter().map(|a| a.id).collect::<Vec<_>>(), vec![1001, 1002, 500, 1003, 9001]);
        let mob = v1.atoms.iter().find(|a| a.id == 500).unwrap();
        assert_eq!((mob.x, mob.y), (43, 58));
        assert_eq!(mob.app.dir, Some(8));
        assert_eq!(mob.app.step, None);
        assert_eq!(mob.app.pixel_x, None);
        assert_eq!(mob.app.pixel_y, None);
        assert_eq!(mob.glide, Some(8.0));
        assert_eq!(v1.screen.len(), 2);
    }

    #[test]
    fn chunk_rows_encode_and_decode_round_trip() {
        let rows = vec![
            BinaryAtomRow {
                id: 10,
                x: 17,
                y: 17,
                rank: 0,
                name: "floor".into(),
                app: AppRef::Slot(42),
                glide: None,
                image: None,
            },
            BinaryAtomRow {
                id: 99,
                x: 20,
                y: 25,
                rank: 2,
                name: "crew".into(),
                app: AppRef::Slot(7),
                glide: Some(8.0),
                image: None,
            },
        ];
        let encoded = encode_chunk_rows(17, 17, &rows);
        assert!(encoded.len() < 40, "chunk binary rows should be ultra-compact, got {} bytes", encoded.len());
        let decoded = decode_chunk_rows(17, 17, &encoded).expect("decode chunk rows");
        assert_eq!(decoded, rows);
    }

    #[test]
    fn decoder_rejects_malformed_truncated_corrupt_and_oversized_packets() {
        assert!(decode_view_frame(&[]).is_err());
        assert!(decode_view_frame(b"NOPE").is_err());

        let valid = encode_view_frame(
            &BinaryViewFrame {
                header: ViewHeader::from_extents(1, false, true, 5, 5, 1, 7, 7, (32, 32), None, 0.5),
                layer_defs: Vec::new(),
                app_defs: vec![AppTableDef {
                    slot: 3,
                    app: BinaryApp { icon: Some("floor.dmi".into()), icon_state: Some("tile".into()), ..Default::default() },
                }],
                atoms: vec![BinaryAtomRow {
                    id: 1,
                    x: 5,
                    y: 5,
                    rank: 0,
                    name: "floor".into(),
                    app: AppRef::Slot(3),
                    glide: None,
                    image: None,
                }],
                poses: Vec::new(),
                atom_order: OrderUpdate::Unchanged,
                screen: Vec::new(),
                screen_order: OrderUpdate::Unchanged,
                extras: ViewExtras::default(),
            },
            EncodeOptions::raw(),
        );
        // Every prefix truncation must error cleanly without panicking.
        for cut in 0..valid.len() {
            assert!(decode_view_frame(&valid[..cut]).is_err(), "truncation at {cut} must fail");
        }
        // Trailing garbage must fail.
        let mut with_tail = valid.clone();
        with_tail.push(0xAA);
        assert!(decode_view_frame(&with_tail).is_err());

        // Bad version.
        let mut bad_ver = valid.clone();
        bad_ver[4] = 99;
        assert!(decode_view_frame(&bad_ver).is_err());

        // Both FULL and DELTA set simultaneously.
        let mut bad_flags = valid.clone();
        bad_flags[5] |= FLAG_FULL | FLAG_DELTA;
        assert!(decode_view_frame(&bad_flags).is_err());

        // Zip-bomb inflated length prefix > MAX_BODY_BYTES must be rejected before allocating.
        let mut bomb = valid[..HEADER_LEN].to_vec();
        bomb[5] |= FLAG_COMPRESSED_DEFLATE;
        bomb.extend_from_slice(&((MAX_BODY_BYTES as u32) + 1).to_le_bytes());
        bomb.extend_from_slice(&[0x03, 0x00]); // empty deflate block
        assert!(decode_view_frame(&bomb).is_err());
    }

    #[test]
    fn upfront_tables_wide_coords_fractional_fields_matrices_and_collisions_round_trip() {
        let mut app_a = BinaryApp {
            icon: Some("icons/mob/human.dmi".into()),
            icon_state: Some("body".into()),
            dir: Some(256), // wide dir > 15
            layer: Some(4.25),
            plane: Some(-32767.0),
            pixel_x: Some(3.5),  // fractional -> ext_f32
            pixel_y: Some(-2.25),
            pixel_w: Some(1.5),
            pixel_z: Some(-0.5),
            alpha: Some(127.5), // fractional -> ext_f32
            color: Some(ColorSpec::Matrix(vec![
                1.0, 0.0, 0.0, 0.0,
                0.0, 0.8, 0.0, 0.0,
                0.0, 0.0, 0.6, 0.0,
                0.0, 0.0, 0.0, 1.0,
                0.1, 0.0, 0.0, 0.0,
            ])),
            appearance_flags: Some(128 | 16),
            blend_mode: Some(2),
            underlays_before_overlays: true,
            underlays: Some(vec![
                LayerRef::Slot(9),
                LayerRef::Define(9, Box::new(BinaryApp { icon_state: Some("override_layer".into()), ..Default::default() })),
            ]),
            overlays: Some(vec![
                LayerRef::Slot(9),
                LayerRef::Inline(Box::new(BinaryApp {
                    icon_state: Some("nested".into()),
                    maptext: Some("nested text".repeat(100)),
                    overlays: Some(vec![LayerRef::Inline(Box::new(BinaryApp {
                        icon: Some("icons/layers.dmi".into()),
                        icon_state: Some("child".into()),
                        ..Default::default()
                    }))]),
                    ..Default::default()
                })),
            ]),
            oid: Some(4242),
            vi: Some(77),
            particles_json: Some(r#"{"count":10,"lifespan":5}"#.into()),
            extra_json: Some(r#"{"futureFlag":true}"#.into()),
            ..Default::default()
        };
        let frame = BinaryViewFrame {
            header: ViewHeader::from_extents(7, false, true, 10, 10, 3, 9, 7, (32, 64), Some(99.25), 0.5),
            layer_defs: vec![AppTableDef {
                slot: 9,
                app: BinaryApp { icon: Some("icons/layers.dmi".into()), icon_state: Some("base_layer".into()), ..Default::default() },
            }],
            app_defs: vec![AppTableDef { slot: 17, app: app_a.clone() }],
            atoms: vec![
                BinaryAtomRow {
                    id: 500_000,
                    x: 50_000, // wide coords outside i8 delta from eye_x=10
                    y: -12_000,
                    rank: 2,
                    name: "FarMob".into(),
                    app: AppRef::Slot(17),
                    glide: Some(-1.0),
                    image: None,
                },
                BinaryAtomRow {
                    id: 500_001,
                    x: 11,
                    y: 12,
                    rank: 1,
                    name: "Collider".into(),
                    // Intra-frame slot collision on slot 17!
                    app: AppRef::Define(17, Box::new(BinaryApp { icon_state: Some("collided".into()), ..Default::default() })),
                    glide: None,
                    image: None,
                },
            ],
            poses: vec![BinaryPoseDelta { id: 500_000, x: 50_001, y: -12_000, sx: -12, sy: 16, dir: 512, glide: 6.5 }],
            atom_order: OrderUpdate::Unchanged,
            screen: Vec::new(),
            screen_order: OrderUpdate::Unchanged,
            extras: ViewExtras {
                sight_shade: Some(BitMask::from_bools(&[true, false, true, true, false, false, true], true)),
                sight_opaque: Some(BitMask::from_bools(&[false, true, false, false, true, true, false], false)),
                ..Default::default()
            },
        };

        let raw = encode_view_frame(&frame, EncodeOptions::raw());
        let dec = decode_view_frame(&raw).expect("decode complex frame");
        assert_eq!(dec, frame);
        let def = encode_view_frame(&frame, EncodeOptions::deflated());
        assert_eq!(decode_view_frame(&def).expect("decode deflated complex frame"), frame);

        // Verify zero-copy BorrowedViewFrame produces bit-for-bit identical bytes to encode_view_frame!
        let b_layer_defs: Vec<BorrowedAppTableDef<'_>> =
            frame.layer_defs.iter().map(|d| BorrowedAppTableDef { slot: d.slot, app: &d.app }).collect();
        let b_app_defs: Vec<BorrowedAppTableDef<'_>> =
            frame.app_defs.iter().map(|d| BorrowedAppTableDef { slot: d.slot, app: &d.app }).collect();
        let b_atoms: Vec<BorrowedAtomRow<'_>> = frame
            .atoms
            .iter()
            .map(|a| BorrowedAtomRow {
                id: a.id,
                x: a.x,
                y: a.y,
                rank: a.rank,
                name: &a.name,
                app: match &a.app {
                    AppRef::Slot(s) => BorrowedAppRef::Slot(*s),
                    AppRef::Define(s, app) => BorrowedAppRef::Define(*s, app),
                    AppRef::Inline(app) => BorrowedAppRef::Inline(app),
                },
                glide: a.glide,
                image: a.image.as_ref(),
            })
            .collect();
        let b_frame = BorrowedViewFrame {
            header: frame.header,
            layer_defs: &b_layer_defs,
            app_defs: &b_app_defs,
            atoms: &b_atoms,
            poses: &frame.poses,
            atom_order: &frame.atom_order,
            screen: &[],
            screen_order: &frame.screen_order,
            extras: &frame.extras,
        };
        assert_eq!(encode_view_frame_borrowed(&b_frame, EncodeOptions::raw()), raw);
        assert_eq!(encode_view_frame_borrowed(&b_frame, EncodeOptions::deflated()), def);

        // Stream decoder must honor underlays_before_overlays & intra-frame slot override order!
        let mut stream = BinaryViewStreamDecoder::default();
        let resolved = stream.apply(&dec).expect("apply stream");
        assert_eq!(resolved.atoms.len(), 2);
        // Atom 0's underlay[0] saw base_layer (slot 9), underlay[1] overrode slot 9, and overlay[0] saw override_layer!
        let a0 = &resolved.atoms[0].app;
        assert_eq!(a0.underlays.as_ref().unwrap().len(), 2);
        let LayerRef::Inline(u0) = &a0.underlays.as_ref().unwrap()[0] else { panic!("expected resolved inline") };
        let LayerRef::Inline(o0) = &a0.overlays.as_ref().unwrap()[0] else { panic!("expected resolved inline") };
        assert_eq!(u0.icon_state.as_deref(), Some("base_layer"));
        assert_eq!(o0.icon_state.as_deref(), Some("override_layer"));
        // Atom 1 overrode slot 17 with "collided".
        assert_eq!(resolved.atoms[1].app.icon_state.as_deref(), Some("collided"));
        // BitMask round-trip preserves exact booleans.
        assert_eq!(
            dec.extras.sight_shade.as_ref().unwrap().to_bools(7, true),
            vec![true, false, true, true, false, false, true]
        );
        let _ = &mut app_a;
    }

    #[test]
    fn app_from_json_handles_hex_color_lists_nulls_and_unexpected_types() {
        // 1. BYOND hex-string color list (e.g. `color = list("#A7A19E", "#756F6D", "#4F4948", null, "#10203040")`)
        //    must convert to the exact 20-float BYOND 4x5 matrix without failing.
        let app = app_from_json(&json!({
            "i": "mob.dmi",
            "s": "human",
            "c": ["#A7A19E", "#f08", null, "#10203080", "#000"]
        }))
        .expect("hex string color list must parse");
        let Some(ColorSpec::Matrix(m)) = &app.color else {
            panic!("expected ColorSpec::Matrix, got {:?}", app.color);
        };
        assert_eq!(m.len(), 20);
        // Row 0: #A7A19E -> (0xa7/255, 0xa1/255, 0x9e/255, 0.0)
        assert!((m[0] - 0xa7 as f32 / 255.0).abs() < 1e-6);
        assert!((m[1] - 0xa1 as f32 / 255.0).abs() < 1e-6);
        assert!((m[2] - 0x9e as f32 / 255.0).abs() < 1e-6);
        assert_eq!(m[3], 0.0);
        // Row 1: #f08 -> #ff0088 -> (1.0, 0.0, 0x88/255, 0.0)
        assert!((m[4] - 1.0).abs() < 1e-6);
        assert_eq!(m[5], 0.0);
        assert!((m[6] - 0x88 as f32 / 255.0).abs() < 1e-6);
        assert_eq!(m[7], 0.0);
        // Row 2: null -> stays identity (0, 0, 1, 0)
        assert_eq!(&m[8..12], &[0.0, 0.0, 1.0, 0.0]);
        // Row 3: #10203080 -> (0x10/255, 0x20/255, 0x30/255, 0x80/255)
        assert!((m[12] - 0x10 as f32 / 255.0).abs() < 1e-6);
        assert!((m[13] - 0x20 as f32 / 255.0).abs() < 1e-6);
        assert!((m[14] - 0x30 as f32 / 255.0).abs() < 1e-6);
        assert!((m[15] - 0x80 as f32 / 255.0).abs() < 1e-6);
        // Row 4: #000 -> (0, 0, 0, 0)
        assert_eq!(&m[16..20], &[0.0, 0.0, 0.0, 0.0]);

        // 2. Numeric matrix containing null cells maps null -> 0.0.
        let num_mat = app_from_json(&json!({
            "c": [1, 0, null, 0, 1, 0, 0, 0, 1]
        }))
        .expect("numeric color matrix with null must parse");
        assert_eq!(
            num_mat.color,
            Some(ColorSpec::Matrix(vec![1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]))
        );

        // 3. Unparseable color and unexpected/null fields degrade safely into extra / skipped rather than Err.
        let resilient = app_from_json(&json!({
            "i": "test.dmi",
            "x": null,
            "y": null,
            "a": null,
            "l": null,
            "p": null,
            "d": null,
            "f": null,
            "b": null,
            "m": null,
            "c": ["not-a-color", 42],
            "tr": [1, 0, 0],
            "step": "bad",
            "o": [null, {"i": "ov.dmi", "c": ["#ff0000", "#00ff00", "#0000ff"]}]
        }))
        .expect("resilient appearance parse must succeed");
        assert_eq!(resilient.icon.as_deref(), Some("test.dmi"));
        assert!(resilient.pixel_x.is_none());
        assert!(resilient.color.is_none());
        assert!(resilient.transform.is_none());
        assert!(resilient.step.is_none());
        assert_eq!(resilient.overlays.as_ref().map(Vec::len), Some(1));
        let extra: Json = serde_json::from_str(resilient.extra_json.as_deref().unwrap()).unwrap();
        assert_eq!(extra["c"], json!(["not-a-color", 42]));
        assert_eq!(extra["tr"], json!([1, 0, 0]));
        assert_eq!(extra["step"], json!("bad"));
    }

    #[test]
    fn eye_pixel_and_client_anim_extras_round_trip_and_omit_zeros() {
        // Zero eye_pixel / absent client_anim set neither flag bit and stay omitted in JSON.
        let zero_extras = ViewExtras {
            eye_pixel: Some([0.0, 0.0]),
            client_anim: None,
            ..Default::default()
        };
        assert_eq!(zero_extras.mask(), 0);
        let zero_frame = BinaryViewFrame {
            header: ViewHeader::from_extents(1, false, true, 10, 10, 1, 7, 7, (32, 32), None, 0.5),
            layer_defs: Vec::new(),
            app_defs: Vec::new(),
            atoms: Vec::new(),
            poses: Vec::new(),
            atom_order: OrderUpdate::Unchanged,
            screen: Vec::new(),
            screen_order: OrderUpdate::Unchanged,
            extras: zero_extras,
        };
        let zero_bytes = encode_view_frame(&zero_frame, EncodeOptions::raw());
        let (_, zero_flags) = peek_header(&zero_bytes).unwrap();
        assert_eq!(zero_flags & FLAG_HAS_EXTRAS, 0, "zero eye_pixel must not set FLAG_HAS_EXTRAS");
        let zero_dec = decode_view_frame(&zero_bytes).unwrap();
        assert_eq!(zero_dec.extras.eye_pixel, None);
        assert_eq!(zero_dec.extras.client_anim, None);
        let zero_json = frame_to_json(&zero_dec);
        assert!(zero_json.get("eyePixel").is_none());
        assert!(zero_json.get("clientAnim").is_none());

        // Non-zero eyePixel and live clientAnim round-trip losslessly across owned, borrowed, deflated, and JSON.
        let anim_json = json!([{
            "s": 100.0,
            "l": 1,
            "parallel": false,
            "st": [{"t": 11.0, "e": 3, "v": [["x", 0.0, 256.0], ["y", 0.0, -64.0]]}]
        }]);
        let src_json = json!({
            "t": "view",
            "cx": 20,
            "cy": 20,
            "rx": 7,
            "ry": 7,
            "tl": 0.5,
            "pipeline": true,
            "wt": 100.5,
            "eyeId": 42,
            "mobId": 42,
            "cz": 1,
            "eyePixel": [256, -64],
            "clientAnim": anim_json,
            "atoms": [],
            "screen": []
        });
        let frame = frame_from_json(&src_json, 5, (32, 32)).expect("parse eyePixel/clientAnim json");
        assert_eq!(frame.extras.eye_pixel, Some([256.0, -64.0]));
        assert!(frame.extras.client_anim.is_some());
        assert_ne!(frame.extras.mask() & EXTRA_EYE_PIXEL, 0);
        assert_ne!(frame.extras.mask() & EXTRA_CLIENT_ANIM, 0);

        let b_frame = BorrowedViewFrame {
            header: frame.header,
            layer_defs: &[],
            app_defs: &[],
            atoms: &[],
            poses: &[],
            atom_order: &frame.atom_order,
            screen: &[],
            screen_order: &frame.screen_order,
            extras: &frame.extras,
        };
        for opts in [EncodeOptions::raw(), EncodeOptions::deflated()] {
            let owned_bytes = encode_view_frame(&frame, opts);
            let borrowed_bytes = encode_view_frame_borrowed(&b_frame, opts);
            assert_eq!(owned_bytes, borrowed_bytes);
            let decoded = decode_view_frame(&owned_bytes).expect("decode eyePixel/clientAnim");
            assert_eq!(decoded, frame);
            let back = frame_to_json(&decoded);
            assert!(json_numerically_eq(&back, &src_json), "mismatch:\nback={back}\norig={src_json}");
        }

        // Oversized clientAnim length (> MAX_CLIENT_ANIM_BYTES) must be rejected on decode.
        let mut bad_body = Vec::new();
        write_var_u32(&mut bad_body, 0); // string pool
        write_var_u32(&mut bad_body, 0); // layer defs
        write_var_u32(&mut bad_body, 0); // app defs
        write_var_u32(&mut bad_body, 0); // atoms
        bad_body.extend_from_slice(&EXTRA_CLIENT_ANIM.to_le_bytes());
        write_var_u32(&mut bad_body, (MAX_CLIENT_ANIM_BYTES + 1) as u32);
        let mut bad_pkt = Vec::with_capacity(HEADER_LEN + bad_body.len());
        write_header(&mut bad_pkt, &frame.header, FLAG_FULL | FLAG_HAS_EXTRAS);
        bad_pkt.extend_from_slice(&bad_body);
        assert!(decode_view_frame(&bad_pkt).is_err());
    }

    #[test]
    fn sight_turf_opaque_extra_round_trips_and_validates_bounds() {
        let combined = [false, true, true, false, true, false, false, true, false];
        let turf_only = [false, true, false, false, true, false, false, false, false];
        let src_json = json!({
            "t": "view",
            "cx": 12,
            "cy": 14,
            "rx": 1,
            "ry": 1,
            "tl": 0.5,
            "pipeline": true,
            "eyeId": 77,
            "mobId": 77,
            "cz": 1,
            "sightShade": BitMask::from_bools(&combined, true).to_hex(),
            "sightOpaque": BitMask::from_bools(&combined, false).to_hex(),
            "sightTurfOpaque": BitMask::from_bools(&turf_only, false).to_hex(),
            "eyePixel": [32, -16],
            "clientAnim": [{"s": 10.0, "l": 1, "parallel": false, "st": [{"t": 2.0, "e": 0, "v": [["x", 0.0, 32.0]]}]}],
            "atoms": [],
            "screen": []
        });
        let frame = frame_from_json(&src_json, 3, (32, 32)).expect("parse sightTurfOpaque json");
        assert_ne!(frame.extras.mask() & EXTRA_SIGHT_TURF_OPAQUE, 0);
        assert_eq!(
            frame.extras.sight_opaque.as_ref().unwrap().to_bools(combined.len(), false),
            combined
        );
        assert_eq!(
            frame.extras.sight_turf_opaque.as_ref().unwrap().to_bools(turf_only.len(), false),
            turf_only
        );

        let b_frame = BorrowedViewFrame {
            header: frame.header,
            layer_defs: &[],
            app_defs: &[],
            atoms: &[],
            poses: &[],
            atom_order: &frame.atom_order,
            screen: &[],
            screen_order: &frame.screen_order,
            extras: &frame.extras,
        };
        for opts in [EncodeOptions::raw(), EncodeOptions::deflated()] {
            let owned_bytes = encode_view_frame(&frame, opts);
            let borrowed_bytes = encode_view_frame_borrowed(&b_frame, opts);
            assert_eq!(owned_bytes, borrowed_bytes);
            let decoded = decode_view_frame(&owned_bytes).expect("decode sightTurfOpaque");
            assert_eq!(decoded, frame);
            let back = frame_to_json(&decoded);
            assert!(json_numerically_eq(&back, &src_json), "mismatch:\nback={back}\norig={src_json}");
        }

        // Omitting sight_turf_opaque must leave bit 15 clear (v0.1.13 compatibility).
        let mut legacy = frame.clone();
        legacy.extras.sight_turf_opaque = None;
        assert_eq!(legacy.extras.mask() & EXTRA_SIGHT_TURF_OPAQUE, 0);
        let legacy_bytes = encode_view_frame(&legacy, EncodeOptions::raw());
        let legacy_dec = decode_view_frame(&legacy_bytes).expect("decode legacy frame");
        assert_eq!(legacy_dec.extras.sight_turf_opaque, None);
        assert!(frame_to_json(&legacy_dec).get("sightTurfOpaque").is_none());

        // Oversized sightTurfOpaque byte length (> 8192) must be rejected on decode.
        let mut bad_body = Vec::new();
        write_var_u32(&mut bad_body, 0); // string pool
        write_var_u32(&mut bad_body, 0); // layer defs
        write_var_u32(&mut bad_body, 0); // app defs
        write_var_u32(&mut bad_body, 0); // atoms
        bad_body.extend_from_slice(&EXTRA_SIGHT_TURF_OPAQUE.to_le_bytes());
        write_var_u32(&mut bad_body, 16_386); // nibbles
        write_var_u32(&mut bad_body, 8193);   // byte length > 8192
        let mut bad_pkt = Vec::with_capacity(HEADER_LEN + bad_body.len());
        write_header(&mut bad_pkt, &frame.header, FLAG_FULL | FLAG_HAS_EXTRAS);
        bad_pkt.extend_from_slice(&bad_body);
        assert!(decode_view_frame(&bad_pkt).is_err());
    }
}

#[test]
fn ext2_is_a_strict_optional_tail() {
    let j = serde_json::json!({"t":"view","cx":1,"cy":2,"rx":3,"ry":4,"atoms":[],"screen":[]});
    let mut frame = frame_from_json(&j, 123, (32, 32)).unwrap();
    let old = encode_view_frame(&frame, EncodeOptions::raw());
    frame.extras.ack_seq = Some(u32::MAX);
    frame.extras.sight_solid_opaque = Some(BitMask::from_hex("abcd1").unwrap());
    frame.extras.eye_step_frac = Some([-101, 17]);
    frame.extras.visible_lights = vec![VisibleLight {
        x_px: 20.,
        y_px: 30.,
        radius_px: 96.,
        bulb_r: 1.5,
        r: 255,
        g: 128,
        b: 5,
        flags: 9,
        dir_deg: -30,
        cone_half_deg: 55,
    }];
    let bytes = encode_view_frame(&frame, EncodeOptions::raw());
    assert_eq!(bytes[..old.len()], old);
    assert_eq!(&bytes[old.len()..old.len() + 3], &[0xe2, 15, 0]);
    for opts in [EncodeOptions::raw(), EncodeOptions::auto_deflate(1)] {
        let decoded = decode_view_frame(&encode_view_frame(&frame, opts)).unwrap();
        assert_eq!(decoded.extras, frame.extras);
        let json = frame_to_json(&decoded);
        assert_eq!(json["lights"][0][7], -30);
        assert_eq!(json["ackSeq"], u32::MAX);
    }
    assert!(decode_view_frame(&bytes[..bytes.len() - 1]).is_err());
    let mut invalid = old.clone();
    invalid.extend([0xe2, 4, 0, 65]);
    assert!(decode_view_frame(&invalid).is_err());
    assert_eq!(
        encode_view_frame(&decode_view_frame(&old).unwrap(), EncodeOptions::raw()),
        old
    );
}

#[test]
fn binary_app_hash_canonical_normalizes_zero_and_distinguishes_fields() {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::Hasher;

    let hash_of = |app: &BinaryApp| {
        let mut h = DefaultHasher::new();
        app.hash_canonical(&mut h);
        h.finish()
    };

    let a = BinaryApp {
        icon: Some("icons/mob/human.dmi".into()),
        icon_state: Some("armor".into()),
        layer: Some(-0.0),
        plane: Some(0.0),
        color: Some(ColorSpec::Rgb([255, 128, 0])),
        ..Default::default()
    };
    let mut b = a.clone();
    b.layer = Some(0.0);
    assert_eq!(a, b);
    assert_eq!(hash_of(&a), hash_of(&b), "-0.0 and +0.0 must hash identically");
    assert!((24..=2048).contains(&a.approx_json_len()));

    let mut c = a.clone();
    c.icon_state = Some("armor_alt".into());
    assert_ne!(hash_of(&a), hash_of(&c));

    let mut d = a.clone();
    d.surface = true;
    assert_ne!(hash_of(&a), hash_of(&d));
}
