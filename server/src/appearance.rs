//! What the client draws for an atom: its icon plus overlays and underlays,
//! flattened from BYOND's appearance model into a small JSON tree.
//!
//! tg builds most of what you see from overlays (a human is body parts,
//! clothing and hair stacked on an otherwise empty mob), so without this the
//! map shows floors and walls and little else.

use std::rc::Rc;

use serde_json::{json, Map, Value as Json};

use crate::interp::{err, sym, tflags, Kind, RtResult, Sym, Vm};
use crate::value::{Key, ListRef, ObjId, Value};

pub(crate) const FILTER_FIELDS: &[&str] = &["type", "name", "x", "y", "flags", "size", "offset", "render_source", "color", "space", "threshold", "alpha", "density", "factor", "repeat", "radius", "falloff", "blend_mode"];

/// Filter wire keys in canonical alphabetical order (matching `serde_json::Map`
/// key order so direct-streamed JSON matches `BTreeMap` output byte-for-byte).
const FILTER_WIRE_FIELDS: &[&str] = &[
    "alpha", "an", "blend_mode", "color", "density", "factor", "falloff", "flags",
    "icon", "name", "offset", "radius", "render_source", "repeat", "size", "space",
    "threshold", "transform", "type", "x", "y",
];

/// High-water mark at which dead unreferenced `Kind::Appearance` entries in
/// `vm.appearance_cache` are swept at a top-level tick boundary.
pub(crate) const APPEARANCE_CACHE_HIGH_WATER: usize = 65_536;

/// Near-zero floating-point epsilon snapped to `0.0` in wire transforms,
/// filter parameters, and animation steps (e.g. `sin(180)` = `1.2246468e-16`).
const WIRE_ZERO_EPSILON: f32 = 1e-6;

/// BYOND's FLOAT_LAYER / FLOAT_PLANE: "same as whatever I'm drawn on".
const FLOAT_LAYER: f32 = -1.0;
const FLOAT_PLANE: f32 = -32767.0;
/// BYOND `appearance_flags` bit preventing alpha inheritance from the parent atom.
pub(crate) const RESET_ALPHA: i32 = 4;

/// True when an atom's BYOND `mouse_drag_pointer` indicates it can be dragged.
#[inline]
fn is_active_drag_pointer(val: Option<&Value>) -> bool {
    match val {
        Some(Value::Num(n)) => n.is_finite() && *n != 0.0,
        Some(Value::Resource(_) | Value::Icon(_)) => true,
        Some(Value::Text(t)) => !t.is_empty(),
        _ => false,
    }
}

/// Planes that only exist for tg's render pipeline (lighting masks,
/// emissives, blockers): drawn as plain sprites they cover everything.
fn hidden_plane(plane: f32) -> bool {
    plane != FLOAT_PLANE && ((10.0..=24.0).contains(&plane) || plane == 31.0 || plane <= -40.0)
}

/// Send the complete plane graph (render targets, relays, plane filters), which
/// the client composites with lighting. `DMRUN_RENDER_PIPELINE=0` falls back to
/// the simplified view that hides render-only planes and draws no lighting.
pub fn render_pipeline() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| crate::settings::env_var_os("DMRUN_RENDER_PIPELINE").is_none_or(|v| v != "0"))
}

/// The vars an appearance is made of, in a fixed order (the interning key).
pub const APPEARANCE_VARS: &[&str] = &[
    "icon", "icon_state", "layer", "plane", "dir", "color", "alpha", "pixel_x", "pixel_y", "pixel_w", "pixel_z", "name", "desc",
    "appearance_flags", "blend_mode", "invisibility", "transform", "maptext", "maptext_width", "maptext_height", "maptext_x",
    "maptext_y", "render_source", "render_target", "mouse_opacity", "screen_loc", "vis_flags", "gender", "suffix", "overlays",
    "underlays", "filters",
];

pub const APPEARANCE_VAR_SYMS: &[Sym] = &[
    sym::ICON, sym::ICON_STATE, sym::LAYER, sym::PLANE, sym::DIR, sym::COLOR, sym::ALPHA,
    sym::PIXEL_X, sym::PIXEL_Y, sym::PIXEL_W, sym::PIXEL_Z, sym::NAME, sym::DESC,
    sym::APPEARANCE_FLAGS, sym::BLEND_MODE, sym::INVISIBILITY, sym::TRANSFORM, sym::MAPTEXT,
    sym::MAPTEXT_WIDTH, sym::MAPTEXT_HEIGHT, sym::MAPTEXT_X, sym::MAPTEXT_Y,
    sym::RENDER_SOURCE, sym::RENDER_TARGET, sym::MOUSE_OPACITY, sym::SCREEN_LOC,
    sym::VIS_FLAGS, sym::GENDER, sym::SUFFIX, sym::OVERLAYS, sym::UNDERLAYS, sym::FILTERS,
];

const IDX_ICON: usize = 0;
const IDX_ICON_STATE: usize = 1;
const IDX_DIR: usize = 4;
const IDX_COLOR: usize = 5;
const IDX_NAME: usize = 11;
const IDX_TRANSFORM: usize = 16;
const IDX_OVERLAYS: usize = 29;
const IDX_UNDERLAYS: usize = 30;
const IDX_FILTERS: usize = 31;

const _: () = {
    assert!(APPEARANCE_VAR_SYMS[IDX_ICON].0 == sym::ICON.0);
    assert!(APPEARANCE_VAR_SYMS[IDX_ICON_STATE].0 == sym::ICON_STATE.0);
    assert!(APPEARANCE_VAR_SYMS[IDX_DIR].0 == sym::DIR.0);
    assert!(APPEARANCE_VAR_SYMS[IDX_COLOR].0 == sym::COLOR.0);
    assert!(APPEARANCE_VAR_SYMS[IDX_NAME].0 == sym::NAME.0);
    assert!(APPEARANCE_VAR_SYMS[IDX_TRANSFORM].0 == sym::TRANSFORM.0);
    assert!(APPEARANCE_VAR_SYMS[IDX_OVERLAYS].0 == sym::OVERLAYS.0);
    assert!(APPEARANCE_VAR_SYMS[IDX_UNDERLAYS].0 == sym::UNDERLAYS.0);
    assert!(APPEARANCE_VAR_SYMS[IDX_FILTERS].0 == sym::FILTERS.0);
};

/// Atom and image color strings are canonical RGB; an explicit alpha channel
/// sets the separate alpha var. Color matrices are handled separately.
fn parse_matrix_color_str(s: &str) -> Option<([u8; 3], Option<u8>)> {
    let s = s.trim();
    let rgba = crate::icons::parse_color(s)?;
    let explicit_alpha = if let Some(h) = s.strip_prefix('#') {
        matches!(h.len(), 4 | 8)
    } else {
        matches!(s.to_ascii_lowercase().as_str(), "none" | "transparent")
    };
    Some(([rgba.r, rgba.g, rgba.b], explicit_alpha.then_some(rgba.a)))
}

pub fn normalize_color(value: &Value) -> (Value, Option<f32>) {
    let rgb_or_null = |r: u8, g: u8, b: u8| -> Value {
        if [r, g, b] == [255; 3] {
            Value::Null
        } else {
            Value::str(&format!("#{r:02x}{g:02x}{b:02x}"))
        }
    };
    if let Value::List(list) = value {
        let list = list.borrow();
        match list.items.len() {
            3 => {
                if let [Value::Num(r), Value::Num(g), Value::Num(b)] = list.items.as_slice() {
                    let [r, g, b] = [*r, *g, *b].map(|v| v.clamp(0.0, 255.0).round() as u8);
                    return (rgb_or_null(r, g, b), None);
                }
                if list.items.iter().all(|v| matches!(v, Value::Text(_) | Value::Null)) {
                    let mut rows = [[0u8; 3]; 3];
                    let mut ok = true;
                    for (i, cell) in list.items.iter().enumerate() {
                        let Value::Text(t) = cell else {
                            rows[i][i] = 255;
                            continue;
                        };
                        let Some((rgb, None)) = parse_matrix_color_str(t.as_str()) else {
                            ok = false;
                            break;
                        };
                        rows[i] = rgb;
                    }
                    if ok {
                        let diagonal = rows[0][1] == 0 && rows[0][2] == 0
                            && rows[1][0] == 0 && rows[1][2] == 0
                            && rows[2][0] == 0 && rows[2][1] == 0;
                        if diagonal {
                            return (rgb_or_null(rows[0][0], rows[1][1], rows[2][2]), None);
                        }
                        let mut expanded = Vec::with_capacity(9);
                        for row in rows {
                            for c in row {
                                expanded.push(Value::Num(f32::from(c) / 255.0));
                            }
                        }
                        return (Value::list(expanded), None);
                    }
                }
            }
            4 => {
                if let [Value::Num(r), Value::Num(g), Value::Num(b), Value::Num(a)] = list.items.as_slice() {
                    let [r, g, b, a] = [*r, *g, *b, *a].map(|v| v.clamp(0.0, 255.0).round() as u8);
                    return (rgb_or_null(r, g, b), Some(f32::from(a)));
                }
                if list.items.iter().all(|v| matches!(v, Value::Text(_) | Value::Null)) {
                    let mut parsed: [Option<([u8; 3], Option<u8>)>; 4] = [None; 4];
                    let mut any_alpha = false;
                    let mut ok = true;
                    for (i, cell) in list.items.iter().enumerate() {
                        let Value::Text(t) = cell else { continue };
                        let Some((rgb, a)) = parse_matrix_color_str(t.as_str()) else {
                            ok = false;
                            break;
                        };
                        any_alpha |= a.is_some();
                        parsed[i] = Some((rgb, a));
                    }
                    if ok {
                        if !any_alpha {
                            // 4 RGB strings: 3x3 RGB matrix + constant RGB offset row.
                            // Null keeps identity for rows 0..3 and zero for the constant row.
                            let mut rows = [[0u8; 3]; 4];
                            for (i, entry) in parsed.into_iter().enumerate() {
                                if let Some((rgb, _)) = entry {
                                    rows[i] = rgb;
                                } else if i < 3 {
                                    rows[i][i] = 255;
                                }
                            }
                            if rows[3] == [0; 3]
                                && rows[0][1] == 0 && rows[0][2] == 0
                                && rows[1][0] == 0 && rows[1][2] == 0
                                && rows[2][0] == 0 && rows[2][1] == 0
                            {
                                return (rgb_or_null(rows[0][0], rows[1][1], rows[2][2]), None);
                            }
                            let mut expanded = Vec::with_capacity(12);
                            for row in rows {
                                for c in row {
                                    expanded.push(Value::Num(f32::from(c) / 255.0));
                                }
                            }
                            return (Value::list(expanded), None);
                        } else {
                            // 4 RGBA hex strings: 16-element RGBA matrix.
                            // Null keeps the corresponding identity row (including alpha row 3).
                            let mut rows = [[0u8; 4]; 4];
                            for (i, entry) in parsed.into_iter().enumerate() {
                                if let Some(([r, g, b], a)) = entry {
                                    rows[i] = [r, g, b, a.unwrap_or(0)];
                                } else {
                                    rows[i][i] = 255;
                                }
                            }
                            let diagonal = rows[0][1] == 0 && rows[0][2] == 0 && rows[0][3] == 0
                                && rows[1][0] == 0 && rows[1][2] == 0 && rows[1][3] == 0
                                && rows[2][0] == 0 && rows[2][1] == 0 && rows[2][3] == 0
                                && rows[3][0] == 0 && rows[3][1] == 0 && rows[3][2] == 0;
                            if diagonal {
                                return (rgb_or_null(rows[0][0], rows[1][1], rows[2][2]), Some(f32::from(rows[3][3])));
                            }
                            let mut expanded = Vec::with_capacity(20);
                            for row in rows {
                                for c in row {
                                    expanded.push(Value::Num(f32::from(c) / 255.0));
                                }
                            }
                            for _ in 0..4 {
                                expanded.push(Value::Num(0.0));
                            }
                            let alpha = (rows[3][0] == 0 && rows[3][1] == 0 && rows[3][2] == 0)
                                .then(|| f32::from(rows[3][3]));
                            return (Value::list(expanded), alpha);
                        }
                    }
                }
            }
            5 => {
                if list.items.iter().all(|v| matches!(v, Value::Text(_) | Value::Null)) {
                    let mut rows = [[0u8; 4]; 5];
                    let mut ok = true;
                    for (i, cell) in list.items.iter().enumerate() {
                        // Null keeps the corresponding identity row. The offset row is zero.
                        let Value::Text(t) = cell else {
                            if i < 4 {
                                rows[i][i] = 255;
                            }
                            continue;
                        };
                        let Some(([r, g, b], a)) = parse_matrix_color_str(t.as_str()) else {
                            ok = false;
                            break;
                        };
                        rows[i] = [r, g, b, a.unwrap_or(0)];
                    }
                    if ok {
                        let diagonal = rows[0][1] == 0 && rows[0][2] == 0 && rows[0][3] == 0
                            && rows[1][0] == 0 && rows[1][2] == 0 && rows[1][3] == 0
                            && rows[2][0] == 0 && rows[2][1] == 0 && rows[2][3] == 0
                            && rows[3][0] == 0 && rows[3][1] == 0 && rows[3][2] == 0
                            && rows[4] == [0; 4];
                        if diagonal {
                            return (rgb_or_null(rows[0][0], rows[1][1], rows[2][2]), Some(f32::from(rows[3][3])));
                        }
                        let mut expanded = Vec::with_capacity(20);
                        for row in rows {
                            for c in row {
                                expanded.push(Value::Num(f32::from(c) / 255.0));
                            }
                        }
                        let alpha = (rows[3][0] == 0 && rows[3][1] == 0 && rows[3][2] == 0 && rows[4][3] == 0)
                            .then(|| f32::from(rows[3][3]));
                        return (Value::list(expanded), alpha);
                    }
                }
            }
            9 | 12 => {
                // BYOND collapses an in-range diagonal RGB matrix (including identity) to RGB / null.
                let mut rgb = [0u8; 3];
                let mut collapsible = true;
                for (i, cell) in list.items.iter().enumerate() {
                    let Some(n) = cell.as_num() else { collapsible = false; break };
                    if i < 9 && i % 4 == 0 && (0.0..=1.0).contains(&n) {
                        rgb[i / 4] = (n * 255.0).round() as u8;
                    } else if n != 0.0 {
                        collapsible = false;
                        break;
                    }
                }
                if collapsible {
                    return (rgb_or_null(rgb[0], rgb[1], rgb[2]), None);
                }
            }
            16 | 20 => {
                // BYOND collapses an in-range diagonal RGBA matrix to byte channels.
                // A cross-channel coefficient or offset preserves the matrix itself.
                let mut rgba = [0u8; 4];
                for (i, cell) in list.items.iter().enumerate() {
                    let Some(n) = cell.as_num() else { return (value.clone(), None) };
                    if i < 16 && i % 5 == 0 && (0.0..=1.0).contains(&n) {
                        rgba[i / 5] = (n * 255.0).round() as u8;
                    } else if n != 0.0 {
                        return (value.clone(), None);
                    }
                }
                let [r, g, b, a] = rgba;
                return (rgb_or_null(r, g, b), Some(f32::from(a)));
            }
            _ => {}
        }
    }
    let Value::Text(text) = value else {
        return (if matches!(value, Value::List(_) | Value::Null) { value.clone() } else { Value::Null }, None);
    };
    let text = text.flat();
    let name = text.trim().to_ascii_lowercase();
    let named = match name.as_str() {
        "black" => Some("#000000"), "silver" => Some("#c0c0c0"), "gray" | "grey" => Some("#808080"),
        "white" => Some("#ffffff"), "maroon" => Some("#800000"), "red" => Some("#ff0000"),
        "purple" => Some("#800080"), "fuchsia" | "magenta" => Some("#ff00ff"),
        "green" => Some("#00c000"), "lime" => Some("#00ff00"), "olive" | "gold" => Some("#808000"),
        "yellow" => Some("#ffff00"), "navy" => Some("#000080"), "blue" => Some("#0000ff"),
        "teal" => Some("#008080"), "aqua" | "cyan" => Some("#00ffff"), _ => None,
    };
    let input = named.unwrap_or(name.as_str());
    let Some(color) = crate::icons::parse_color(input) else { return (Value::Null, None) };
    let explicit_alpha = input.starts_with('#') && matches!(input.len(), 5 | 9);
    let rgb = if color.r == 255 && color.g == 255 && color.b == 255 {
        Value::Null
    } else {
        Value::str(&format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b))
    };
    (rgb, explicit_alpha.then_some(color.a as f32))
}

/// One field of an appearance's interning key.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum AKey {
    V(Key),
    L(Vec<Key>),
}

/// A type default, an ordinary runtime write, and a direction pinned by
/// image(..., dir=...) can all read SOUTH but describe different appearances.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct AppearanceDir(u8);

impl AppearanceDir {
    const EXPLICIT: u8 = 1 << 0;
    const OVERRIDDEN: u8 = 1 << 1;

    #[inline]
    pub(crate) const fn new(explicit: bool, overridden: bool) -> Self {
        Self((explicit as u8) | ((overridden as u8) << 1))
    }

    #[inline]
    pub(crate) const fn explicit(self) -> bool {
        (self.0 & Self::EXPLICIT) != 0
    }

    #[inline]
    pub(crate) const fn overridden(self) -> bool {
        (self.0 & Self::OVERRIDDEN) != 0
    }

    #[inline]
    pub(crate) fn set_overridden(&mut self, v: bool) {
        if v {
            self.0 |= Self::OVERRIDDEN;
        } else {
            self.0 &= !Self::OVERRIDDEN;
        }
    }
}

/// Sparse key for the fixed appearance fields. Null and positive numeric zero
/// are common; their bitmasks preserve their distinct values without storing
/// a full key for each field.
#[derive(PartialEq, Eq, Hash, Debug)]
pub struct AppearanceKey {
    dir_mode: AppearanceDir,
    present: u64,
    zeros: u64,
    values: Vec<AKey>,
}

const _: () = assert!(APPEARANCE_VARS.len() <= u64::BITS as usize);

impl Vm {
    pub(crate) fn appearance_has_explicit_dir(&self, id: ObjId) -> bool {
        self.obj(id).is_some_and(|o| o.dir_mode.explicit())
    }

    #[inline]
    pub(crate) fn world_icon_size(&self) -> (u16, u16) {
        self.icon_size
    }

    pub(crate) fn world_map_format(&self) -> i32 {
        match self.obj(self.world).and_then(|w| w.vars.get_sym(sym::MAP_FORMAT)) {
            Some(Value::Num(n)) if n.is_finite() => (*n).round() as i32,
            _ => 0,
        }
    }

    pub(crate) fn read_world_icon_size(&self) -> (u16, u16) {
        let val = self.obj(self.world).and_then(|w| w.vars.get_sym(sym::ICON_SIZE));
        match val {
            Some(Value::Num(n)) if n.is_finite() && *n > 0.0 => {
                let px = (*n).round().clamp(1.0, u16::MAX as f32) as u16;
                (px, px)
            }
            Some(Value::Text(s)) => {
                let s = s.flat();
                if let Some((w, h)) = s.split_once(['x', 'X']) {
                    if let (Ok(w), Ok(h)) = (w.trim().parse::<f32>(), h.trim().parse::<f32>()) {
                        if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 {
                            return (
                                w.round().clamp(1.0, u16::MAX as f32) as u16,
                                h.round().clamp(1.0, u16::MAX as f32) as u16,
                            );
                        }
                    }
                }
                (32, 32)
            }
            _ => (32, 32),
        }
    }

    #[inline]
    pub(crate) fn is_mutable_appearance_obj(&self, kind: Kind, ty: dm::objtree::NodeIndex) -> bool {
        kind != Kind::Appearance && self.has_type_flag(ty, tflags::MUTABLE_APPEARANCE)
    }

    #[inline]
    pub(crate) fn is_live_overlay_owner(&self, kind: Kind, ty: dm::objtree::NodeIndex) -> bool {
        kind.is_atom()
            || (kind != Kind::Appearance
                && self.has_type_flag(ty, tflags::IMAGE)
                && !self.has_type_flag(ty, tflags::MUTABLE_APPEARANCE))
    }

    /// Resolve the effective rendering layer of a `client.images` entry's `loc`,
    /// accounting for `VIS_INHERIT_LAYER` and `FLOAT_LAYER` so images with
    /// `layer = FLOAT_LAYER` inherit their anchor's layer (e.g. `CLOSED_DOOR_LAYER`
    /// on closed airlocks) instead of defaulting to `OBJ_LAYER`.
    pub(crate) fn effective_image_loc_layer(&self, loc: ObjId, vis_parent: Option<ObjId>) -> f32 {
        let default_layer = |id: ObjId| match self.obj(id).map(|o| o.kind) {
            Some(Kind::Area) => 1.0,
            Some(Kind::Turf) => 2.0,
            Some(Kind::Mob) => 4.0,
            _ => 3.0,
        };
        let raw_layer = |id: ObjId| {
            self.obj(id)
                .and_then(|o| o.vars.get_sym(sym::LAYER))
                .and_then(Value::as_num)
        };
        let abs_layer = |id: ObjId| raw_layer(id).filter(|&l| l >= 0.0);
        if let Some(parent) = vis_parent {
            let inherit = self.obj(loc)
                .and_then(|o| o.vars.get_sym(sym::VIS_FLAGS))
                .and_then(Value::as_num)
                .is_some_and(|f| (f as i32) & VIS_INHERIT_LAYER != 0);
            if inherit {
                return abs_layer(parent).unwrap_or_else(|| {
                    if raw_layer(parent).is_some_and(|l| l < 0.0)
                        && self.obj(parent).is_some_and(|o| o.kind.is_movable())
                    {
                        0.0
                    } else {
                        default_layer(parent)
                    }
                });
            }
            return abs_layer(loc)
                .or_else(|| abs_layer(parent))
                .unwrap_or_else(|| default_layer(parent));
        }
        match raw_layer(loc) {
            Some(l) if l >= 0.0 => l,
            Some(_) if self.obj(loc).is_some_and(|o| o.kind.is_movable()) => 0.0,
            _ => default_layer(loc),
        }
    }

    /// Resolve the effective rendering layer along a `client.screen` anchor chain
    /// `[host, ..., loc]`, respecting `VIS_INHERIT_LAYER` and `FLOAT_LAYER`.
    pub(crate) fn effective_screen_chain_layer(&self, chain: &[ObjId]) -> f32 {
        let Some(&host) = chain.first() else {
            return 3.0;
        };
        let default_layer = |id: ObjId| match self.obj(id).map(|o| o.kind) {
            Some(Kind::Area) => 1.0,
            Some(Kind::Turf) => 2.0,
            Some(Kind::Mob) => 4.0,
            _ => 3.0,
        };
        let raw_layer = |id: ObjId| {
            self.obj(id)
                .and_then(|o| o.vars.get_sym(sym::LAYER))
                .and_then(Value::as_num)
        };
        let abs_layer = |id: ObjId| raw_layer(id).filter(|&l| l >= 0.0);
        let mut layer = match raw_layer(host) {
            Some(l) if l >= 0.0 => l,
            Some(_) if self.obj(host).is_some_and(|o| o.kind.is_movable()) => 0.0,
            _ => default_layer(host),
        };
        for &node in &chain[1..] {
            let inherit = self.obj(node)
                .and_then(|o| o.vars.get_sym(sym::VIS_FLAGS))
                .and_then(Value::as_num)
                .is_some_and(|f| (f as i32) & VIS_INHERIT_LAYER != 0);
            if !inherit {
                if let Some(l) = abs_layer(node) {
                    layer = l;
                }
            }
        }
        layer
    }

    /// Resolve the effective rendering plane of a `client.images` entry's `loc`,
    /// accounting for `VIS_INHERIT_PLANE` and `FLOAT_PLANE` so images with
    /// `plane = FLOAT_PLANE` inherit their anchor's plane on the browser client.
    pub(crate) fn effective_image_loc_plane(&self, loc: ObjId, vis_parent: Option<ObjId>) -> f32 {
        let plane_of = |id: ObjId| {
            self.obj(id)
                .and_then(|o| o.vars.get_sym(sym::PLANE))
                .and_then(Value::as_num)
                .filter(|&p| p > FLOAT_PLANE)
        };
        if let Some(parent) = vis_parent {
            let inherit = self.obj(loc)
                .and_then(|o| o.vars.get_sym(sym::VIS_FLAGS))
                .and_then(Value::as_num)
                .is_some_and(|f| (f as i32) & VIS_INHERIT_PLANE != 0);
            if inherit {
                return plane_of(parent).unwrap_or(0.0);
            }
            return plane_of(loc).or_else(|| plane_of(parent)).unwrap_or(0.0);
        }
        plane_of(loc).unwrap_or(0.0)
    }

    /// Resolve the effective rendering plane along a `client.screen` anchor chain
    /// `[host, ..., loc]`, respecting `VIS_INHERIT_PLANE` and `FLOAT_PLANE` and
    /// defaulting an unset/`FLOAT_PLANE` screen root to `40.0` (HUD plane).
    pub(crate) fn effective_screen_chain_plane(&self, chain: &[ObjId]) -> f32 {
        let Some(&host) = chain.first() else {
            return 40.0;
        };
        let plane_of = |id: ObjId| {
            self.obj(id)
                .and_then(|o| o.vars.get_sym(sym::PLANE))
                .and_then(Value::as_num)
                .filter(|&p| p > FLOAT_PLANE)
        };
        let mut plane = plane_of(host).unwrap_or(40.0);
        for &node in &chain[1..] {
            let inherit = self.obj(node)
                .and_then(|o| o.vars.get_sym(sym::VIS_FLAGS))
                .and_then(Value::as_num)
                .is_some_and(|f| (f as i32) & VIS_INHERIT_PLANE != 0);
            if !inherit {
                if let Some(p) = plane_of(node) {
                    plane = p;
                }
            }
        }
        plane
    }

    /// Resolve server-side fallback alpha inheritance `(inherited_alpha, force_reset_alpha)`
    /// for a world `client.images` entry whose `loc` cannot be inherited purely from the
    /// client's live `view.atoms` table:
    /// - `is_override == true`: returns `(255.0, false)` (override replaces `loc`).
    /// - `vis_parent == Some(_)`: client already inherits `vis_parent`'s live (static + animated)
    ///   alpha; return `(child.alpha, child_has_reset_alpha)` so child-local alpha and
    ///   `RESET_ALPHA` are also honored.
    /// - `!loc_in_incoming`: `loc` is absent from `view.atoms` (invisible `loc`), so return
    ///   `(loc.alpha, false)` to fold into the image's serialized appearance unless `RESET_ALPHA`.
    /// - `loc_in_incoming && vis_parent.is_none()`: `loc` is directly present in `view.atoms`, so
    ///   clients inherit `loc`'s live static + animated alpha directly; return `(255.0, false)`.
    pub(crate) fn effective_image_loc_alpha(
        &self,
        loc: ObjId,
        vis_parent: Option<ObjId>,
        loc_in_incoming: bool,
        is_override: bool,
    ) -> (f32, bool) {
        if is_override {
            return (255.0, false);
        }
        if vis_parent.is_some() {
            let Some(o) = self.obj(loc) else {
                return (255.0, false);
            };
            let child_reset = o
                .vars
                .get_sym(sym::APPEARANCE_FLAGS)
                .and_then(Value::as_num)
                .is_some_and(|f| (f as i32) & RESET_ALPHA != 0);
            let child_alpha = o
                .vars
                .get_sym(sym::ALPHA)
                .and_then(Value::as_num)
                .unwrap_or(255.0)
                .clamp(0.0, 255.0);
            return (child_alpha, child_reset);
        }
        if !loc_in_incoming {
            let loc_alpha = self
                .obj(loc)
                .and_then(|o| o.vars.get_sym(sym::ALPHA))
                .and_then(Value::as_num)
                .unwrap_or(255.0)
                .clamp(0.0, 255.0);
            return (loc_alpha, false);
        }
        (255.0, false)
    }

    /// Resolve effective inherited alpha (`0.0..=255.0`) along a `client.screen`
    /// anchor chain `[host, ..., loc]`, respecting `RESET_ALPHA` on nested `vis_contents`.
    pub(crate) fn effective_screen_chain_alpha(&self, chain: &[ObjId]) -> f32 {
        let mut alpha = 255.0f32;
        for (idx, &node) in chain.iter().enumerate() {
            let Some(o) = self.obj(node) else { continue };
            if idx > 0 {
                let reset = o
                    .vars
                    .get_sym(sym::APPEARANCE_FLAGS)
                    .and_then(Value::as_num)
                    .is_some_and(|f| (f as i32) & RESET_ALPHA != 0);
                if reset {
                    alpha = 255.0;
                }
            }
            if let Some(a) = o.vars.get_sym(sym::ALPHA).and_then(Value::as_num) {
                alpha = (alpha * (a.clamp(0.0, 255.0) / 255.0)).clamp(0.0, 255.0);
            }
        }
        alpha
    }

    /// What `x.appearance` returns, and what an overlay list stores for x:
    /// an immutable appearance shared by everything that looks the same.
    /// Text is an icon_state (the icon comes from whatever it is drawn on),
    /// a file an icon, a type path its compile-time look.
    pub fn to_appearance(&mut self, v: &Value) -> RtResult<Value> {
        self.appearance_snapshot(v, false)
    }

    fn try_appearance_cache_hit(&mut self, id: ObjId, as_layer: bool) -> Option<ObjId> {
        let mut dir_mode = {
            let o = self.obj(id)?;
            if let Some(icon_val) = o.vars.get_sym(sym::ICON) {
                match icon_val {
                    Value::Icon(_) => return None,
                    Value::Resource(p) if p.contains('\\') => return None,
                    Value::Ref(_) if self.is_icon_obj(icon_val).is_some() => return None,
                    _ => {}
                }
            }
            for sym_k in [sym::OVERLAYS, sym::UNDERLAYS, sym::FILTERS] {
                match o.vars.get_sym(sym_k) {
                    None | Some(Value::Null) | Some(Value::LazyEmptyList) => {}
                    Some(Value::List(l)) if l.try_borrow().is_ok_and(|b| b.items.is_empty()) => {}
                    _ => return None,
                }
            }
            o.dir_mode
        };
        let strip_dir = as_layer && dir_mode.overridden() && !dir_mode.explicit();
        if strip_dir {
            dir_mode.set_overridden(false);
        }
        let mut values = std::mem::take(&mut self.appearance_key_buf);
        values.clear();
        let o = self.obj(id).unwrap();
        let mut present = 0u64;
        let mut zeros = 0u64;
        for (i, &sym_k) in APPEARANCE_VAR_SYMS.iter().enumerate() {
            if i == IDX_OVERLAYS || i == IDX_UNDERLAYS || i == IDX_FILTERS {
                continue;
            }
            if i == IDX_DIR && strip_dir {
                zeros |= 1_u64 << IDX_DIR;
                continue;
            }
            let Some(raw) = o.vars.get_sym(sym_k) else { continue };
            let part = if i == IDX_TRANSFORM && self.is_matrix(raw) {
                let m = self.mat_of(raw.as_ref().unwrap());
                if m == crate::natives::matrix::IDENTITY {
                    AKey::V(Key::Null)
                } else {
                    AKey::L(m.iter().map(|n| Key::Num(n.to_bits())).collect())
                }
            } else {
                let k = match raw {
                    Value::Ref(r) if self.obj(*r).is_none() => Key::Null,
                    Value::List(l) => {
                        let Ok(b) = l.try_borrow() else {
                            values.clear();
                            self.appearance_key_buf = values;
                            return None;
                        };
                        if b.contents_of().is_some_and(|oid| self.obj(oid).is_none())
                            || b.vis_contents_of().is_some_and(|oid| self.obj(oid).is_none())
                            || b.vis_locs_of().is_some_and(|oid| self.obj(oid).is_none())
                        {
                            Key::Null
                        } else {
                            let list_key = AKey::L(b.items.iter().map(|x| x.key()).collect());
                            present |= 1_u64 << i;
                            values.push(list_key);
                            continue;
                        }
                    }
                    other => other.key(),
                };
                AKey::V(k)
            };
            match part {
                AKey::V(Key::Null) => {}
                AKey::V(Key::Num(0)) => zeros |= 1_u64 << i,
                part => {
                    present |= 1_u64 << i;
                    values.push(part);
                }
            }
        }
        let key = AppearanceKey { dir_mode, present, zeros, values };
        let hit = self.appearance_cache.get(&key).copied().filter(|&hid| self.obj(hid).is_some());
        let mut buf = key.values;
        buf.clear();
        self.appearance_key_buf = buf;
        hit
    }

    pub(crate) fn appearance_snapshot(&mut self, v: &Value, as_layer: bool) -> RtResult<Value> {
        let mut dir_mode = AppearanceDir::default();
        let mut fields = match v {
            Value::Null => return Ok(Value::Null),
            Value::Ref(id) => {
                let id = *id;
                let Some((kind, ty, dm)) = self.obj(id).map(|o| (o.kind, o.ty, o.dir_mode)) else {
                    return Ok(Value::Null);
                };
                dir_mode = dm;
                if kind == Kind::Appearance && !(as_layer && dir_mode.overridden() && !dir_mode.explicit()) {
                    return Ok(v.clone());
                }
                if Some(ty) == self.ty_icon {
                    let mut f = self.float_fields();
                    f[IDX_ICON] = self.icon_var_value(v.clone());
                    f
                } else if kind != Kind::Appearance {
                    if self.snapshot_stack.contains(&id) {
                        return Ok(Value::Null);
                    }
                    self.snapshot_stack.push(id);
                    let res = self.appearance_snapshot_obj(id, kind, ty, dir_mode, as_layer);
                    self.snapshot_stack.pop();
                    return res;
                } else {
                    let o = self.obj(id).unwrap();
                    let mut f: Vec<Value> = APPEARANCE_VAR_SYMS.iter()
                        .map(|&k| self.live(o.vars.get_sym(k).cloned().unwrap_or(Value::Null)))
                        .collect();
                    f[IDX_ICON] = self.icon_var_value(std::mem::replace(&mut f[IDX_ICON], Value::Null));
                    f
                }
            }
            Value::Text(_) => {
                let mut f = self.float_fields();
                f[IDX_ICON_STATE] = v.clone();
                f
            }
            Value::Resource(_) | Value::Icon(_) => {
                let mut f = self.float_fields();
                f[IDX_ICON] = self.icon_var_value(v.clone());
                f
            }
            Value::Path(t) => {
                let t = *t;
                let mut f = Vec::with_capacity(APPEARANCE_VARS.len());
                for k in APPEARANCE_VARS {
                    f.push(self.type_var_default(t, k).unwrap_or(Value::Null));
                }
                if matches!(f[IDX_COLOR], Value::Text(_)) {
                    // A type used directly as an overlay retains its declared
                    // alpha default, even when its color contains an alpha.
                    let (color, _) = normalize_color(&f[IDX_COLOR]);
                    f[IDX_COLOR] = color;
                }
                let atom = self.kind_of_type(t).is_atom();
                if (atom || self.has_type_flag(t, crate::interp::tflags::IMAGE)) && matches!(f[IDX_DIR], Value::Num(0.0)) {
                    f[IDX_DIR] = Value::Num(2.0);
                }
                f
            }
            other => return err(format!("bad appearance source {}", other.type_name())),
        };
        if as_layer && dir_mode.overridden() && !dir_mode.explicit() {
            // BYOND preserves the live dir in I.appearance, but converts an
            // unpinned write to zero when either I or its snapshot enters a layer.
            fields[IDX_DIR] = Value::Num(0.0);
            dir_mode.set_overridden(false);
        }
        self.intern_appearance(&mut fields, dir_mode)
    }

    fn appearance_snapshot_obj(
        &mut self,
        id: ObjId,
        kind: Kind,
        ty: dm::objtree::NodeIndex,
        mut dir_mode: AppearanceDir,
        as_layer: bool,
    ) -> RtResult<Value> {
        let is_ma = self.is_mutable_appearance_obj(kind, ty);
        if let Some(hit) = self.try_appearance_cache_hit(id, as_layer) {
            if is_ma {
                // BYOND replaces /mutable_appearance overlay/underlay lists with
                // fresh plain lists on snapshot even when empty, detaching aliases.
                self.gc_assign_own_sym(id, sym::OVERLAYS, Value::list(Vec::new()));
                self.gc_assign_own_sym(id, sym::UNDERLAYS, Value::list(Vec::new()));
            }
            return Ok(Value::Ref(hit));
        }
        let o = self.obj(id).unwrap();
        let mut fields: Vec<Value> = APPEARANCE_VAR_SYMS.iter()
            .map(|&k| self.live(o.vars.get_sym(k).cloned().unwrap_or(Value::Null)))
            .collect();
        fields[IDX_ICON] = self.icon_var_value(std::mem::replace(&mut fields[IDX_ICON], Value::Null));
        if as_layer && dir_mode.overridden() && !dir_mode.explicit() {
            fields[IDX_DIR] = Value::Num(0.0);
            dir_mode.set_overridden(false);
        }
        let result = self.intern_appearance(&mut fields, dir_mode)?;
        if is_ma {
            // Normalize /mutable_appearance overlays/underlays in place to fresh
            // plain lists of immutable appearances (matching BYOND 516).
            let overlays = match &fields[IDX_OVERLAYS] {
                Value::List(l) => l.borrow().items.to_vec(),
                _ => Vec::new(),
            };
            let underlays = match &fields[IDX_UNDERLAYS] {
                Value::List(l) => l.borrow().items.to_vec(),
                _ => Vec::new(),
            };
            self.gc_assign_own_sym(id, sym::OVERLAYS, Value::list(overlays));
            self.gc_assign_own_sym(id, sym::UNDERLAYS, Value::list(underlays));
        }
        Ok(result)
    }

    /// The look of a bare `new /image`: what text and icon overlays start from.
    fn float_fields(&mut self) -> Vec<Value> {
        if let Some(cached) = &self.float_fields_cache {
            return cached.clone();
        }
        let ty = self.ty_image.expect("/image");
        let fields: Vec<Value> = APPEARANCE_VARS.iter().map(|k| self.type_var_default(ty, k).unwrap_or(Value::Null)).collect();
        self.float_fields_cache = Some(fields.clone());
        fields
    }

    fn intern_appearance(&mut self, fields: &mut [Value], dir_mode: AppearanceDir) -> RtResult<Value> {
        let mut key = AppearanceKey { dir_mode, present: 0, zeros: 0, values: Vec::new() };
        for (i, name) in APPEARANCE_VARS.iter().enumerate() {
            let part = match *name {
                "overlays" | "underlays" => {
                    let items = match &fields[i] {
                        Value::List(l) => l.borrow().items.to_vec(),
                        Value::Null | Value::LazyEmptyList => Vec::new(),
                        other => vec![other.clone()],
                    };
                    let mut out = Vec::with_capacity(items.len());
                    for it in &items {
                        let a = self.appearance_snapshot(it, true)?;
                        if !matches!(a, Value::Null) {
                            out.push(a);
                        }
                    }
                    if out.is_empty() {
                        // Empty layers contribute no key. Only a new owner needs a list.
                        fields[i] = Value::Null;
                        continue;
                    }
                    let part = AKey::L(out.iter().map(|x| x.key()).collect());
                    fields[i] = Value::list(out);
                    part
                }
                "filters" => {
                    let items = match &fields[i] {
                        Value::List(l) => l.borrow().items.to_vec(),
                        Value::Null | Value::LazyEmptyList => Vec::new(),
                        other => vec![other.clone()],
                    };
                    let mut filter_ids = Vec::with_capacity(items.len());
                    for it in &items {
                        if let Some(fid) = it.as_ref() {
                            if self.obj(fid).is_some_and(|f| self.ty_dm_filter == Some(f.ty)) {
                                filter_ids.push(fid);
                            }
                        }
                    }
                    if filter_ids.is_empty() {
                        fields[i] = Value::Null;
                        continue;
                    }
                    let mut flat_key = Vec::new();
                    for &fid in &filter_ids {
                        flat_key.push(Key::Path(usize::MAX));
                        for (fi, &fkey) in crate::natives::appearance::FILTER_FIELDS.iter().enumerate() {
                            let Some(raw) = self.obj(fid).and_then(|f| f.vars.get(&self.syms, fkey).cloned()) else {
                                continue;
                            };
                            if matches!(raw, Value::Null) {
                                continue;
                            }
                            flat_key.push(Key::Path(fi));
                            if fkey == "icon" {
                                let norm = self.icon_var_value(raw);
                                flat_key.push(norm.key());
                            } else if fkey == "transform" && self.is_matrix(&raw) {
                                let m = self.mat_of(raw.as_ref().unwrap());
                                for n in m {
                                    flat_key.push(Key::Num(n.to_bits()));
                                }
                            } else if let Value::List(l) = &raw {
                                let b = l.borrow();
                                flat_key.push(Key::Num((b.items.len() as f32).to_bits()));
                                for x in &b.items {
                                    flat_key.push(x.key());
                                }
                            } else {
                                flat_key.push(raw.key());
                            }
                        }
                    }
                    fields[i] = Value::list(filter_ids.into_iter().map(Value::Ref).collect());
                    AKey::L(flat_key)
                }
                "transform" if self.is_matrix(&fields[i]) => {
                    let m = self.mat_of(fields[i].as_ref().unwrap());
                    if m == crate::natives::matrix::IDENTITY {
                        AKey::V(Key::Null)
                    } else {
                        AKey::L(m.iter().map(|n| Key::Num(n.to_bits())).collect())
                    }
                }
                _ => match &fields[i] {
                    Value::List(l) => AKey::L(l.borrow().items.iter().map(|x| x.key()).collect()),
                    v => AKey::V(v.key()),
                },
            };
            match part {
                AKey::V(Key::Null) => {}
                AKey::V(Key::Num(0)) => key.zeros |= 1_u64 << i,
                part => {
                    key.present |= 1_u64 << i;
                    key.values.push(part);
                }
            }
        }
        if let Some(&id) = self.appearance_cache.get(&key) {
            if self.obj(id).is_some() {
                return Ok(Value::Ref(id));
            }
        }
        for idx in [IDX_OVERLAYS, IDX_UNDERLAYS, IDX_FILTERS] {
            let field = &mut fields[idx];
            if matches!(field, Value::Null) {
                *field = Value::list(Vec::new());
            }
        }
        // A new appearance: copy what is mutable (matrix, color list, filters).
        if self.is_matrix(&fields[IDX_TRANSFORM]) {
            let m = self.mat_of(fields[IDX_TRANSFORM].as_ref().unwrap());
            fields[IDX_TRANSFORM] = self.new_matrix(m)?;
        }
        if let Value::List(l) = &fields[IDX_COLOR] {
            let c = l.borrow().items.to_vec();
            fields[IDX_COLOR] = Value::list(c);
        }
        if let Value::List(l) = &fields[IDX_FILTERS] {
            if !l.borrow().items.is_empty() {
                let copied = self.copy_filter(&fields[IDX_FILTERS])?;
                // Snapshot any /icon datum on a filter into a resource so later mutations
                // to the source /icon cannot alter this immutable interned appearance.
                if let Value::List(cl) = &copied {
                    let fids: Vec<ObjId> = cl.borrow().items.iter().filter_map(Value::as_ref).collect();
                    let icon_sym = self.intern("icon");
                    for fid in fids {
                        if let Some(icon_val) = self.obj(fid).and_then(|f| f.vars.get_sym(icon_sym).cloned()) {
                            if !matches!(icon_val, Value::Null) {
                                let norm = self.icon_var_value(icon_val);
                                self.gc_assign_own_sym(fid, icon_sym, norm);
                            }
                        }
                    }
                }
                fields[IDX_FILTERS] = copied;
            }
        }
        let ty = self.ty_image.expect("/image");
        let vars: Vec<_> = APPEARANCE_VAR_SYMS.iter().copied().zip(fields.iter().cloned()).collect();
        let id = self.alloc_appearance(ty, vars, dir_mode);
        for k in [sym::OVERLAYS, sym::UNDERLAYS] {
            if let Some(Value::List(l)) = self.obj(id).and_then(|o| o.vars.get_sym(k)) {
                l.borrow_mut().set_appearances(id);
            }
        }
        if let Some(Value::List(l)) = self.obj(id).and_then(|o| o.vars.get_sym(sym::FILTERS)) {
            l.borrow_mut().set_filters_of(id);
        }
        key.values.shrink_to_fit();
        self.appearance_cache.insert(key, id);
        Ok(Value::Ref(id))
    }

    /// Sweep unreferenced interned `Kind::Appearance` objects once
    /// `appearance_cache` crosses its high-water mark. Must only be invoked at
    /// a top-level safe point outside `appearance_snapshot` / GC collection so
    /// no Rust stack frame holds an unrooted `Kind::Appearance` `ObjId`.
    pub(crate) fn maybe_sweep_appearance_cache(&mut self) -> usize {
        if self.appearance_cache.len() < self.appearance_cache_sweep_at {
            return 0;
        }
        let swept = self.sweep_appearance_cache();
        let remaining = self.appearance_cache.len();
        self.appearance_cache_sweep_at = (remaining + (remaining / 2)).max(APPEARANCE_CACHE_HIGH_WATER);
        swept
    }

    /// Reclaim all `Kind::Appearance` objects held solely by `appearance_cache`
    /// (zero stored references and zero expression-stack references).
    pub(crate) fn sweep_appearance_cache(&mut self) -> usize {
        if self.appearance_cache.is_empty()
            || !self.snapshot_stack.is_empty()
            || self.gc_collection_running()
        {
            return 0;
        }
        self.ensure_gc_census();
        let mut total_swept = 0usize;
        // Up to `MAX_DEPTH + 1` passes so destroying an unreferenced parent
        // appearance also reclaims child appearances whose refcount just hit 0.
        for _ in 0..=(MAX_DEPTH as usize) {
            let mut dead: Vec<ObjId> = Vec::new();
            {
                let Some(counts) = self.gc_counts.as_ref() else { break };
                let Some(expr) = self.gc_expr_counts.as_ref() else { break };
                let objs = &self.objs;
                #[cfg(test)]
                let test_high_objs = &self.test_high_objs;
                self.appearance_cache.retain(|_, &mut id| {
                    let obj = objs.get(id.0 as usize).or_else(|| {
                        #[cfg(test)]
                        { test_high_objs.get(&id).map(|o| o.as_ref()) }
                        #[cfg(not(test))]
                        { None }
                    });
                    let Some(obj) = obj else {
                        return false;
                    };
                    if obj.kind == Kind::Appearance && counts.count(id) == 0 && expr.count(id) == 0 {
                        dead.push(id);
                        return false;
                    }
                    true
                });
            }
            if dead.is_empty() {
                break;
            }
            total_swept += dead.len();
            for id in dead {
                self.destroy_without_del(id);
            }
        }
        let max_cap = self.appearance_cache.len().saturating_mul(4).max(APPEARANCE_CACHE_HIGH_WATER);
        if total_swept > 0 && self.appearance_cache.capacity() > max_cap {
            self.appearance_cache.shrink_to(self.appearance_cache.len().saturating_mul(2).max(1024));
        }
        total_swept
    }

    /// Items headed into `owner`'s overlay list (for +=, -=, Add, Remove...):
    /// each one as an appearance.
    pub fn overlay_items(&mut self, owner: ObjId, v: &Value) -> RtResult<Value> {
        if self.obj(owner).is_some_and(|o| o.kind == Kind::Appearance) {
            return err("Cannot modify an appearance");
        }
        let items = match v {
            Value::List(l) => self.list_items_vec(l),
            other => vec![other.clone()],
        };
        let mut out = Vec::with_capacity(items.len());
        for it in &items {
            let a = self.appearance_snapshot(it, true)?;
            if !matches!(a, Value::Null) {
                out.push(a);
            }
        }
        Ok(Value::list(out))
    }

    /// Make `l` the appearance list of `owner`: convert its items and tag it.
    pub fn adopt_overlay_list(&mut self, owner: ObjId, l: &crate::value::ListRef) -> RtResult<()> {
        let items = Value::List(l.clone());
        let conv = self.overlay_items(owner, &items)?;
        let Value::List(c) = conv else { unreachable!() };
        let old_values: Vec<Value> = {
            let current = l.borrow();
            current.items.iter().cloned().chain(current.assoc.values().cloned()).collect()
        };
        let mut lm = l.borrow_mut();
        lm.items = std::mem::take(&mut c.borrow_mut().items);
        lm.assoc.clear();
        lm.set_appearances(owner);
        drop(lm);
        let new_values: Vec<Value> = {
            let current = l.borrow();
            current.items.iter().cloned().chain(current.assoc.values().cloned()).collect()
        };
        // Match normal indexed/list assignment: retain incoming edges before
        // releasing outgoing ones, and only when this list is itself rooted.
        for value in &new_values {
            self.gc_list_retain_item(l, value);
        }
        for value in &old_values {
            self.gc_list_release_item(l, value);
        }
        Ok(())
    }

    /// `x.appearance = a`: x takes on every appearance var it has.
    pub fn set_appearance(&mut self, id: ObjId, v: &Value) -> RtResult<()> {
        if matches!(v, Value::List(_)) {
            return Ok(());
        }
        let app = self.to_appearance(v)?;
        let Some(app) = app.as_ref() else { return Ok(()) };
        let atom = self.obj(id).is_some_and(|o| o.kind.is_atom());
        let live_owner = self.obj(id).is_some_and(|o| self.is_live_overlay_owner(o.kind, o.ty));
        // BYOND: an atom keeps its dir and screen_loc when given an immutable
        // appearance (anything's `.appearance`, or an /image); assigning a
        // /mutable_appearance object itself sets them too.
        let mutable = v.as_ref().is_some_and(|m| {
            self.obj(m).is_some_and(|o| o.kind != Kind::Appearance) && self.is_subtype_path(m, "/mutable_appearance")
        });
        let keep_dir = !mutable && !self.is_subtype_path(id, "/mutable_appearance");
        self.obj_mut(id).unwrap().dir_mode = self.obj(app).unwrap().dir_mode;
        crate::interp::note_changed(id);
        for &k in APPEARANCE_VAR_SYMS {
            if (k == sym::DIR && keep_dir) || (k == sym::SCREEN_LOC && atom && !mutable) {
                continue;
            }
            if !self.obj(id).is_some_and(|o| o.vars.contains_sym(k)) {
                continue;
            }
            let val = self.obj(app).and_then(|o| o.vars.get_sym(k)).cloned().unwrap_or(Value::Null);
            let val = match val {
                Value::List(l) if k == sym::FILTERS => {
                    let copy = self.assign_filters(&Value::List(l))?;
                    if self.obj(id).is_some_and(|o| o.kind.is_atom() || o.kind == Kind::Appearance || self.has_type_flag(o.ty, tflags::IMAGE)) {
                        if let Value::List(r) = &copy {
                            r.borrow_mut().set_filters_of(id);
                        }
                    }
                    copy
                }
                Value::List(l) => {
                    let mut c = l.borrow().copy();
                    if live_owner && matches!(k, sym::OVERLAYS | sym::UNDERLAYS) {
                        c.set_appearances(id);
                    }
                    Value::List(crate::value::ListCell::new_rc(c))
                }
                m if k == sym::TRANSFORM && self.is_matrix(&m) => {
                    let mat = self.mat_of(m.as_ref().unwrap());
                    self.new_matrix(mat)?
                }
                other => other,
            };
            self.gc_retain(&val);
            let old = self.obj_mut(id).unwrap().vars.insert_sym(k, val);
            if let Some(old) = old {
                self.gc_release(&old);
            }
        }
        if self.obj(id).is_some_and(|o| o.kind.is_movable()) {
            self.sync_oversized_transform(id);
        }
        Ok(())
    }
}


pub(crate) const MAX_DEPTH: u32 = 4;
pub(crate) const MAX_LAYERS: usize = 256;

/// `/atom/var/vis_flags`: how an atom in another atom's visual contents takes
/// its look and input identity from the atom it is drawn on.
const VIS_INHERIT_ICON: i32 = 1;
const VIS_INHERIT_ICON_STATE: i32 = 2;
const VIS_INHERIT_DIR: i32 = 4;
const VIS_INHERIT_LAYER: i32 = 8;
const VIS_INHERIT_PLANE: i32 = 16;
pub(crate) const VIS_INHERIT_ID: i32 = 32;
const VIS_UNDERLAY: i32 = 64;
pub(crate) const VIS_HIDE: i32 = 128;

/// Visibility of movables reached through a turf in vis_contents. Record the
/// interval of viewers that would get the same row, including hidden children.
pub(crate) struct TurfVisibility {
    see: f32,
    pub(crate) range: std::ops::Range<f32>,
}

impl TurfVisibility {
    pub(crate) fn new(see: f32) -> Self {
        Self { see, range: f32::NEG_INFINITY..f32::INFINITY }
    }

    fn includes(&mut self, invisibility: f32) -> bool {
        if invisibility >= 101.0 {
            return false;
        }
        if invisibility <= 0.0 {
            return true;
        }
        if invisibility <= self.see {
            self.range.start = self.range.start.max(invisibility);
            true
        } else {
            self.range.end = self.range.end.min(invisibility);
            false
        }
    }
}

/// The look a visual-contents child inherits when its vis_flags ask for it.
/// These are the parent's *resolved* values, so a chain of children inherits
/// what is actually drawn rather than a raw var that is itself inherited.
struct VisParent<'a> {
    icon: Option<&'a str>,
    state: Option<&'a str>,
    dir: Option<f32>,
    layer: Option<f32>,
    plane: f32,
    offset: [f32; 2],
    from_turf: bool,
    track_turf: bool,
}

/// Optional root-only overrides when serializing a `client.images` entry whose
/// anchor properties must be folded at root (screen-anchored images, invisible
/// `loc` images, or `vis_contents` child alpha/RESET_ALPHA).
#[derive(Clone, Copy, Default)]
pub(crate) struct ImageAppearanceOverrides {
    /// Effective plane of the screen anchor chain (`host..=loc`), used when the
    /// root image's own `plane` is unset or `<= FLOAT_PLANE`.
    pub resolved_plane: Option<f32>,
    /// Effective layer of the image's `loc` (or screen anchor chain), used when
    /// the root image's own `layer` is unset or `< 0` (`FLOAT_LAYER`).
    pub resolved_layer: Option<f32>,
    /// Override root `mouse_opacity` (e.g. `Some(0)` when `img.override == 0` so
    /// floating screen images never steal clicks from the underlying HUD item).
    pub force_mouse_opacity: Option<u8>,
    /// Inherited parent alpha (`0.0..=255.0`, `< 255.0`), applied at root only
    /// when `(img.appearance_flags & RESET_ALPHA) == 0`.
    pub inherited_alpha: Option<f32>,
    /// Force `RESET_ALPHA` on serialized root `appearance_flags` (used when a
    /// `vis_contents` child itself sets `RESET_ALPHA` so the client does not also
    /// multiply by `vis_parent`'s alpha).
    pub force_reset_alpha: bool,
}

impl Vm {
    /// Stream active `animate()` tracks for `id` directly into `out` as canonical
    /// compact JSON (zero temporary `serde_json::Value`/`Map`/`Vec` allocations).
    ///
    /// Omits `"parallel":false` and `"e":0` (both Web `client/src/animate.ts` and
    /// Native `native-client/src/protocol/types.rs` default missing `parallel` to
    /// `false` and missing `e` to `0`/linear). Always emits `"l"` because Web's
    /// `loopCount(undefined)` would treat a missing `l` as an infinite loop.
    pub(crate) fn write_anim_tracks_json(
        &self,
        out: &mut String,
        id: ObjId,
        now: f32,
        alpha_scale: Option<f32>,
    ) -> bool {
        use std::fmt::Write as _;
        if self.caches.own_look {
            return false;
        }
        let Some(tracks) = self.ext.animations.get(&id) else {
            return false;
        };
        let live = |t: &&crate::natives::AnimTrack| {
            t.loops <= 0 || t.start + t.duration() * t.loops as f32 > now
        };
        let mut any = false;
        for t in tracks.iter().filter(live) {
            if !any {
                out.push('[');
                any = true;
            } else {
                out.push(',');
            }
            out.push_str("{\"l\":");
            let _ = write!(out, "{}", t.loops);
            if t.parallel {
                out.push_str(",\"parallel\":true");
            }
            out.push_str(",\"s\":");
            push_json_compact_f32(out, t.start);
            out.push_str(",\"st\":[");
            for (si, st) in t.steps.iter().enumerate() {
                if si > 0 {
                    out.push(',');
                }
                out.push('{');
                if st.easing != 0 {
                    out.push_str("\"e\":");
                    let _ = write!(out, "{}", st.easing);
                    out.push_str(",\"t\":");
                } else {
                    out.push_str("\"t\":");
                }
                push_json_compact_f32(out, st.time);
                out.push_str(",\"v\":[");
                for (vi, (k, from, to)) in st.vars.iter().enumerate() {
                    if vi > 0 {
                        out.push(',');
                    }
                    out.push('[');
                    push_json_str(out, k);
                    out.push(',');
                    write_anim_step_val(out, k, from, alpha_scale);
                    out.push(',');
                    write_anim_step_val(out, k, to, alpha_scale);
                    out.push(']');
                }
                out.push_str("]}");
            }
            out.push_str("]}");
        }
        if any {
            out.push(']');
        }
        any
    }

    /// Stream an object's `filters` list directly into `out` as canonical compact
    /// JSON (zero temporary `serde_json::Value`/`Map`/`Vec` allocations).
    fn write_filters_json(&mut self, out: &mut String, filters: &ListRef, now: f32) -> bool {
        let filter_ids: smallvec::SmallVec<[ObjId; 8]> = filters
            .borrow()
            .items
            .iter()
            .filter_map(Value::as_ref)
            .collect();
        if filter_ids.is_empty() {
            return false;
        }
        let arr_start = out.len();
        out.push('[');
        let mut emitted_any = false;
        for fid in filter_ids {
            if self.obj(fid).is_none_or(|f| self.ty_dm_filter != Some(f.ty)) {
                continue;
            }
            if emitted_any {
                out.push(',');
            }
            emitted_any = true;
            let obj_start = out.len();
            out.push('{');
            let is_rays = self
                .obj(fid)
                .unwrap()
                .vars
                .get_sym(sym::TYPE)
                .is_some_and(|v| self.flat(v).as_ref() == "rays");
            // Resolve `icon` up-front because `icon_var_value` takes `&mut self`.
            let resolved_icon = self
                .obj(fid)
                .and_then(|f| f.vars.get(&self.syms, "icon").cloned())
                .and_then(|icon_val| match self.icon_var_value(icon_val) {
                    Value::Resource(r) => Some(Value::Resource(r)),
                    Value::Text(t) => Some(Value::Text(t)),
                    _ => None,
                });
            #[inline]
            fn write_filter_key(out: &mut String, obj_start: usize, key: &str) {
                if out.len() > obj_start + 1 {
                    out.push(',');
                }
                out.push('"');
                out.push_str(key);
                out.push_str("\":");
            }
            for &key in FILTER_WIRE_FIELDS {
                match key {
                    "an" => {
                        if self.ext.animations.contains_key(&fid) {
                            let before = out.len();
                            write_filter_key(out, obj_start, "an");
                            if !self.write_anim_tracks_json(out, fid, now, None) {
                                out.truncate(before);
                            }
                        }
                    }
                    "icon" => match &resolved_icon {
                        Some(Value::Resource(r)) => {
                            write_filter_key(out, obj_start, "icon");
                            push_json_str(out, r);
                        }
                        Some(Value::Text(t)) => {
                            write_filter_key(out, obj_start, "icon");
                            push_json_str(out, &t.flat());
                        }
                        _ => {}
                    },
                    "transform" => {
                        if let Some(tr_val) = self.obj(fid).and_then(|f| f.vars.get(&self.syms, "transform")) {
                            let mat = if self.is_matrix(tr_val) {
                                let m = self.mat_of(tr_val.as_ref().unwrap());
                                m.iter().all(|n| n.is_finite()).then_some(m)
                            } else if let Value::List(list) = tr_val {
                                let b = list.borrow();
                                if b.items.len() == 6 {
                                    let mut m = [0.0f32; 6];
                                    let mut ok = true;
                                    for (slot, item) in m.iter_mut().zip(&b.items) {
                                        match item.as_num() {
                                            Some(n) if n.is_finite() => *slot = n,
                                            _ => {
                                                ok = false;
                                                break;
                                            }
                                        }
                                    }
                                    ok.then_some(m)
                                } else {
                                    None
                                }
                            } else {
                                None
                            };
                            if let Some(m) = mat {
                                write_filter_key(out, obj_start, "transform");
                                out.push('[');
                                for (idx, n) in m.iter().enumerate() {
                                    if idx > 0 {
                                        out.push(',');
                                    }
                                    push_json_compact_f32(out, *n);
                                }
                                out.push(']');
                            }
                        }
                    }
                    _ => {
                        let Some(val) = self.obj(fid).unwrap().vars.get(&self.syms, key) else {
                            continue;
                        };
                        match val {
                            Value::Num(n) if key != "color" && n.is_finite() => {
                                write_filter_key(out, obj_start, key);
                                push_json_compact_f32(out, *n);
                            }
                            Value::Text(t) => {
                                write_filter_key(out, obj_start, key);
                                push_json_str(out, &t.flat());
                            }
                            Value::List(list) if key == "color" => {
                                let list = list.borrow();
                                write_filter_key(out, obj_start, "color");
                                if is_rays {
                                    if let Some(hex) = crate::natives::appearance::filter_color_matrix_to_hex(&list) {
                                        push_json_str(out, &hex);
                                        continue;
                                    }
                                }
                                out.push('[');
                                for (idx, item) in list.items.iter().enumerate() {
                                    if idx > 0 {
                                        out.push(',');
                                    }
                                    match item {
                                        Value::Num(n) if n.is_finite() => push_json_compact_f32(out, *n),
                                        Value::Text(t) => push_json_str(out, &t.flat()),
                                        _ => out.push_str("null"),
                                    }
                                }
                                out.push(']');
                            }
                            _ => {}
                        }
                    }
                }
            }
            out.push('}');
        }
        if !emitted_any {
            out.truncate(arr_start);
            return false;
        }
        out.push(']');
        true
    }

    /// Serialize the constant values of a particle set. Weighted icon and
    /// state lists retain their order and weights instead of becoming a JSON
    /// object, whose keys could not distinguish files from text.
    fn particle_value(&mut self, value: &Value, weighted: bool) -> Option<Json> {
        match value {
            Value::Null => None,
            Value::Num(n) => Some(json!(n)),
            Value::Text(t) => Some(json!(t.flat().to_string())),
            Value::Resource(r) => Some(json!(r.to_string())),
            Value::List(list) => {
                let list = list.borrow();
                if weighted {
                    let choices: Vec<_> = list.items.iter().map(|item| {
                        (item.clone(), list.assoc.get(&item.key()).and_then(Value::as_num).unwrap_or(1.0))
                    }).collect();
                    drop(list);
                    Some(json!({"choices": choices.iter().filter_map(|(item, weight)| {
                        Some(json!([self.particle_value(item, false)?, weight]))
                    }).collect::<Vec<_>>()}))
                } else {
                    let items = list.items.clone();
                    drop(list);
                    Some(Json::Array(items.iter().map(|item| self.particle_value(item, false).unwrap_or(Json::Null)).collect()))
                }
            }
            Value::Icon(_) => match self.icon_var_value(value.clone()) {
                Value::Resource(path) => Some(json!(path.to_string())),
                _ => None,
            },
            Value::Ref(id) if self.ext.icons.contains_key(id) => match self.icon_resource(*id) {
                Value::Resource(path) => Some(json!(path.to_string())),
                _ => None,
            },
            Value::Ref(id) if self.is_vector(value) => {
                let (parts, len) = self.vector_parts(*id);
                Some(json!(&parts[..len.min(parts.len())]))
            }
            Value::Ref(id) if self.is_matrix(value) => Some(json!(self.mat_of(*id))),
            Value::Ref(id) => self.generator_json(*id),
            _ => None,
        }
    }

    /// Legacy gradients remain arrays. A gradient with an explicit color space
    /// uses an object so its association is not mistaken for a color stop.
    fn particle_gradient(&mut self, value: &Value) -> Option<Json> {
        let Value::List(list) = value else { return self.particle_value(value, false) };
        let marker = Value::str("space");
        let (items, space) = {
            let list = list.borrow();
            let has_space = list.assoc.contains_key(&marker.key());
            let space = list.assoc.get(&marker.key()).and_then(Value::as_num);
            if has_space {
                let items: Vec<_> = list.items.iter().filter(|item| item.key() != marker.key()).cloned().collect();
                (items, space)
            } else {
                (list.items.to_vec(), None)
            }
        };
        let stops = items.iter().map(|item| self.particle_value(item, false).unwrap_or(Json::Null)).collect::<Vec<_>>();
        match space {
            Some(space) => Some(json!({"stops": stops, "space": space})),
            None => Some(Json::Array(stops)),
        }
    }

    pub(crate) fn particle_json(&mut self, id: ObjId) -> Option<Json> {
        if !self.is_subtype_path(id, "/particles") { return None; }
        let particle = self.obj(id)?;
        let fields: Vec<_> = ["width", "height", "count", "spawning", "bound1", "bound2", "gravity", "gradient", "transform",
            "lifespan", "fade", "fadein", "icon", "icon_state", "color", "color_change", "position", "velocity",
            "scale", "grow", "rotation", "spin", "friction", "drift"].iter()
            .filter_map(|key| particle.vars.get(&self.syms, key).map(|value| (*key, value.clone()))).collect();
        let mut result = Map::new();
        result.insert("id".into(), json!(id.0));
        for (key, input) in fields {
            let value = if key == "gradient" { self.particle_gradient(&input) } else { self.particle_value(&input, matches!(key, "icon" | "icon_state")) };
            if let Some(value) = value {
                result.insert(key.into(), value);
            }
        }
        Some(Json::Object(result))
    }

    pub(crate) fn invalidate_appearance_json_cache(&mut self, id: ObjId) {
        self.atom_app_cache.remove(&id);
        for depth in 0..=(MAX_DEPTH as u8) {
            self.appearance_json_cache.remove(&(id, depth));
            self.appearance_json_inherited_cache.remove(&(id, depth));
        }
    }

    pub(crate) fn area_has_visuals(&self, area_id: ObjId) -> bool {
        let Some(o) = self.obj(area_id) else { return false };
        if o.kind != Kind::Area {
            return false;
        }
        let inv = o.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).unwrap_or(0.0);
        if inv >= 101.0 {
            return false;
        }
        let non_empty_list = |v: Option<&Value>| matches!(v, Some(Value::List(l)) if !l.borrow().items.is_empty());
        if non_empty_list(o.vars.get_sym(sym::OVERLAYS))
            || non_empty_list(o.vars.get_sym(sym::UNDERLAYS))
            || non_empty_list(o.vars.get_sym(sym::VIS_CONTENTS))
            || self.vis_contents_lists.get(&area_id).is_some_and(|l| !l.borrow().items.is_empty())
            || matches!(o.vars.get_sym(sym::PARTICLES), Some(Value::Ref(_)))
            || matches!(o.vars.get_sym(sym::RENDER_SOURCE), Some(Value::Text(s)) if !s.is_empty())
        {
            return true;
        }
        if inv <= 0.0 {
            let has_icon = matches!(
                o.vars.get_sym(sym::ICON),
                Some(Value::Resource(_) | Value::Ref(_) | Value::Icon(_))
            );
            let has_mt = matches!(o.vars.get_sym(sym::MAPTEXT), Some(Value::Text(s)) if !s.is_empty());
            if has_icon || has_mt {
                return true;
            }
        }
        false
    }

    fn simple_atom_cache_rev(&self, id: ObjId, depth: u32) -> Option<u64> {
        if depth != 0 {
            return None;
        }
        let o = self.obj(id)?;
        // `own_look` omits movable pixel/step offsets for DreamSeeker (`Mirror` caches
        // its own records), so never share `atom_app_cache` with browser views.
        if self.caches.own_look && o.kind.is_movable() {
            return None;
        }
        if o.vars.rev() == crate::interp::VarStore::LAST_REV { return None; }
        if o.kind == Kind::Turf && o.loc.is_some_and(|aid| self.area_has_visuals(aid)) {
            return None;
        }
        let empty_or_null = |v: Option<&Value>| match v {
            None | Some(Value::Null) => true,
            Some(Value::List(l)) => l.borrow().items.is_empty(),
            _ => false,
        };
        if !matches!(o.kind, Kind::Turf | Kind::Obj | Kind::Mob | Kind::Movable)
            || self.ext.animations.contains_key(&id)
            || self.vis_contents_lists.contains_key(&id)
            || !matches!(o.vars.get_sym(sym::ICON), None | Some(Value::Null) | Some(Value::Resource(_)))
            || matches!(o.vars.get_sym(sym::COLOR), Some(Value::List(_)))
            || !empty_or_null(o.vars.get_sym(sym::FILTERS))
            || !empty_or_null(o.vars.get_sym(sym::VIS_CONTENTS))
            || !matches!(o.vars.get_sym(sym::PARTICLES), None | Some(Value::Null))
            || !matches!(o.vars.get_sym(sym::TRANSFORM), None | Some(Value::Null))
            || !matches!(o.vars.get_sym(sym::MAPTEXT), None | Some(Value::Null))
        {
            return None;
        }
        // An aliased layer list (or a descendant's filter) can change without
        // touching this store. Only the browser row witness tracks those edges.
        (empty_or_null(o.vars.get_sym(sym::OVERLAYS)) && empty_or_null(o.vars.get_sym(sym::UNDERLAYS)))
            .then_some(u64::from(o.vars.rev()))
    }

    #[inline]
    pub(crate) fn bump_appearance_rev_for_list(&mut self, l: &ListRef) {
        let owner = {
            let lb = l.borrow();
            lb.appearances().or_else(|| lb.filters_of())
        };
        if let Some(id) = owner {
            if let Some(o) = self.obj_mut(id) {
                o.vars.bump_rev();
            }
            self.mark_replay_dirty(id);
            self.invalidate_appearance_json_cache(id);
        }
    }

    /// The appearance of an object or overlay value, or None if it draws nothing.
    pub fn appearance_json(&mut self, v: &Value, parent_icon: Option<&str>, depth: u32) -> Option<Json> {
        let raw = self.appearance_json_str(v, parent_icon, depth)?;
        serde_json::from_str(&raw).ok()
    }

    /// Pre-serialized appearance JSON for cached overlays and view serialization.
    pub fn appearance_json_str(&mut self, v: &Value, parent_icon: Option<&str>, depth: u32) -> Option<Rc<str>> {
        let mut atom_rev = None;
        if let Value::Ref(id) = *v {
            if let Some(hit) = self.cached_appearance_json(id, parent_icon, depth) {
                return hit;
            }
            atom_rev = self.simple_atom_cache_rev(id, depth);
            if let Some(rev) = atom_rev {
                if let Some((cached_rev, cached_json)) = self.atom_app_cache.get(&id) {
                    if *cached_rev == rev {
                        return cached_json.clone();
                    }
                }
            }
        }
        let res = self.serialize_appearance(v, parent_icon, depth, true, 0.0);
        if let (&Value::Ref(id), Some(_)) = (v, atom_rev) {
            if let Some(rev) = self.simple_atom_cache_rev(id, depth) {
                self.atom_app_cache.insert(id, (rev, res.clone()));
            }
        }
        res
    }

    pub(crate) fn serialize_appearance(&mut self, v: &Value, parent_icon: Option<&str>, depth: u32, cache_leaves: bool, see: f32) -> Option<Rc<str>> {
        let mut out = String::with_capacity(128);
        if self.appearance_json_str_inner(&mut out, v, parent_icon, depth, None, None, cache_leaves, None, false, None, &mut TurfVisibility::new(see)) {
            Some(Rc::from(out))
        } else {
            None
        }
    }

    /// What DreamSeeker needs of an atom: areas, visual children and animations reach it by themselves.
    pub(crate) fn own_appearance_json(&mut self, id: ObjId, parent_icon: Option<&str>, depth: u32) -> Option<Rc<str>> {
        self.caches.own_look = true;
        let json = self.appearance_json_str(&Value::Ref(id), parent_icon, depth);
        self.caches.own_look = false;
        json
    }

    /// Write directly into a new wire row after its exact dependency check missed.
    pub(crate) fn write_view_appearance(&mut self, out: &mut String, id: ObjId, visibility: &mut TurfVisibility) -> bool {
        self.appearance_json_str_inner(out, &Value::Ref(id), None, 0, None, None, false, None, false, None, visibility)
    }

    pub(crate) fn write_view_appearance_excluding(
        &mut self,
        out: &mut String,
        id: ObjId,
        hidden_vis: &crate::fast::HashSet<ObjId>,
        visibility: &mut TurfVisibility,
    ) -> bool {
        self.appearance_json_str_inner(out, &Value::Ref(id), None, 0, None, None, false, Some(hidden_vis), false, None, visibility)
    }

    /// Write a `client.images` appearance with optional root-only overrides
    /// (plane resolution, `mouse_opacity`, and fallback inherited `alpha`).
    pub(crate) fn write_view_appearance_image(
        &mut self,
        out: &mut String,
        id: ObjId,
        overrides: ImageAppearanceOverrides,
        visibility: &mut TurfVisibility,
    ) -> bool {
        self.appearance_json_str_inner(out, &Value::Ref(id), None, 0, None, None, false, None, false, Some(overrides), visibility)
    }

    fn appearance_cache_slot(&self, id: ObjId, depth: u32) -> Option<(u8, bool)> {
        let o = self.obj(id)?;
        if o.kind != Kind::Appearance
            || self.ext.animations.contains_key(&id)
            || !matches!(o.vars.get_sym(sym::ICON), None | Some(Value::Null) | Some(Value::Resource(_)))
            || matches!(o.vars.get_sym(sym::COLOR), Some(Value::List(_)))
        {
            return None;
        }
        // Cache only self-contained leaves here. The recursive serializer
        // can also reach mutable lists through an interned appearance.
        for key in [sym::OVERLAYS, sym::UNDERLAYS, sym::VIS_CONTENTS, sym::FILTERS] {
            match o.vars.get_sym(key) {
                None | Some(Value::Null) => {}
                Some(Value::List(list)) if list.borrow().items.is_empty() => {}
                _ => return None,
            }
        }
        if self.vis_contents_lists.contains_key(&id) || [sym::TRANSFORM, sym::PARTICLES, sym::MAPTEXT].iter()
            .any(|&k| !matches!(o.vars.get_sym(k), None | Some(Value::Null))) {
            return None;
        }
        let own_icon = matches!(o.vars.get_sym(sym::ICON), Some(Value::Resource(_)));
        let has_state = matches!(o.vars.get_sym(sym::ICON_STATE), Some(Value::Text(s)) if !s.is_empty());
        let depth_key = u8::from(depth > 0);
        let use_inherited = depth > 0 && !own_icon && has_state;
        Some((depth_key, use_inherited))
    }

    fn cached_appearance_json(&self, id: ObjId, parent_icon: Option<&str>, depth: u32) -> Option<Option<Rc<str>>> {
        let (depth_key, use_inherited) = self.appearance_cache_slot(id, depth)?;
        if !use_inherited {
            return self.appearance_json_cache.get(&(id, depth_key)).cloned();
        }
        let entries = self.appearance_json_inherited_cache.get(&(id, depth_key))?;
        entries.iter().find(|(pi, _)| pi.as_deref() == parent_icon).map(|(_, json)| json.clone())
    }

    fn store_appearance_json_cache(&mut self, id: ObjId, parent_icon: Option<&str>, depth: u32, json: Option<Rc<str>>) {
        let Some((depth_key, use_inherited)) = self.appearance_cache_slot(id, depth) else { return };
        if !use_inherited {
            self.appearance_json_cache.insert((id, depth_key), json);
            return;
        }
        let entries = self.appearance_json_inherited_cache.entry((id, depth_key)).or_default();
        if entries.iter().all(|(pi, _)| pi.as_deref() != parent_icon) && entries.len() < 16 {
            entries.push((parent_icon.map(Box::<str>::from), json));
        }
    }

    /// `vis` is set for an atom in another atom's visual contents, whose
    /// vis_flags may borrow the parent's look.
    #[allow(clippy::too_many_arguments)]
    fn appearance_json_str_inner(
        &mut self,
        out: &mut String,
        v: &Value,
        parent_icon: Option<&str>,
        depth: u32,
        vis: Option<&VisParent<'_>>,
        oid_if_particles: Option<ObjId>,
        cache_leaves: bool,
        hidden_vis: Option<&crate::fast::HashSet<ObjId>>,
        area_overlay: bool,
        root_overrides: Option<ImageAppearanceOverrides>,
        visibility: &mut TurfVisibility,
    ) -> bool {
        use std::fmt::Write as _;
        #[inline]
        fn write_field(out: &mut String, start_len: usize, key: &str) {
            if out.len() > start_len + 1 {
                out.push(',');
            }
            out.push('"');
            out.push_str(key);
            out.push_str("\":");
        }
        match v {
            // An icon_state in the parent's icon.
            Value::Text(t) => {
                let Some(pi) = parent_icon else { return false };
                out.push_str("{\"i\":");
                push_json_str(out, pi);
                out.push_str(",\"s\":");
                push_json_str(out, t.as_str());
                out.push('}');
                true
            }
            Value::Resource(r) => {
                out.push_str("{\"i\":");
                push_json_str(out, r);
                out.push('}');
                true
            }
            Value::Path(t) => {
                let t = *t;
                let icon = match self.type_var_default(t, "icon").ok() {
                    Some(Value::Resource(r)) => r,
                    _ => return false,
                };
                out.push_str("{\"i\":");
                push_json_str(out, &icon);
                if let Ok(Value::Text(s)) = self.type_var_default(t, "icon_state") {
                    out.push_str(",\"s\":");
                    push_json_str(out, s.as_str());
                }
                if let Ok(Value::Num(l)) = self.type_var_default(t, "layer") {
                    out.push_str(",\"l\":");
                    push_json_f32(out, l);
                }
                out.push('}');
                true
            }
            Value::Ref(id) => {
                let id = *id;
                let Some(o) = self.obj(id) else { return false };
                if o.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).is_some_and(|n| n >= 101.0) {
                    return false;
                }
                let cacheable = !area_overlay
                    && hidden_vis.is_none()
                    && root_overrides.is_none()
                    && cache_leaves
                    && vis.is_none()
                    && self.appearance_cache_slot(id, depth).is_some();
                if cacheable {
                    if let Some(hit) = self.cached_appearance_json(id, parent_icon, depth) {
                        if let Some(cached) = hit {
                            out.push_str(&cached);
                            return true;
                        }
                        return false;
                    }
                }
                // An /icon object as the icon: the file it renders to.
                let rendered = match self.obj(id).and_then(|o| o.vars.get_sym(sym::ICON)) {
                    Some(Value::Ref(ic)) if self.ext.icons.contains_key(ic) => match self.icon_resource(*ic) {
                        Value::Resource(r) => Some(r),
                        _ => None,
                    },
                    _ => None,
                };
                let particle_id = self.obj(id).and_then(|o| o.vars.get_sym(sym::PARTICLES)).and_then(Value::as_ref);
                let particles = particle_id.and_then(|pid| self.particle_json(pid));
                let Some(o) = self.obj(id) else { return false };
                let num = |k: Sym| match o.vars.get_sym(k) {
                    Some(Value::Num(n)) => Some(*n),
                    _ => None,
                };
                let flags = vis.map_or(0, |v| {
                    let flags = num(sym::VIS_FLAGS).unwrap_or(0.0) as i32;
                    // Movables on a projected turf can inherit the visual holder's
                    // plane even when the turf itself uses a different plane.
                    if v.from_turf { flags & VIS_INHERIT_PLANE } else { flags }
                });
                let mut plane = match flags & VIS_INHERIT_PLANE {
                    0 => num(sym::PLANE).unwrap_or(FLOAT_PLANE),
                    _ => vis.map_or(FLOAT_PLANE, |p| p.plane),
                };
                if let Some(resolved) = root_overrides.and_then(|ov| ov.resolved_plane) {
                    if plane <= FLOAT_PLANE {
                        plane = resolved;
                    }
                }
                let is_master = num(sym::APPEARANCE_FLAGS).unwrap_or(0.0) as i32 & 128 != 0;
                if hidden_plane(plane) && !is_master && !render_pipeline() {
                    if cacheable {
                        self.store_appearance_json_cache(id, parent_icon, depth, None);
                    }
                    return false;
                }
                let suppress_area_base = area_overlay && num(sym::INVISIBILITY).unwrap_or(0.0) > 0.0;
                // icon() objects keep the file (and state) they were made from.
                let mut icon_obj_state = None;
                let icon = if suppress_area_base {
                    None
                } else {
                    match o.vars.get_sym(sym::ICON) {
                        Some(Value::Resource(r)) => Some(r.clone()),
                        Some(Value::Ref(_)) if rendered.is_some() => rendered,
                        Some(Value::Ref(ic)) => {
                            let io = self.obj(*ic);
                            if let Some(Value::Text(s)) = io.and_then(|i| i.vars.get_sym(sym::ICON_STATE)) {
                                icon_obj_state = Some(s.flat());
                            }
                            match io.and_then(|i| i.vars.get_sym(sym::ICON)) {
                                Some(Value::Resource(r)) => Some(r.clone()),
                                _ => None,
                            }
                        }
                        _ => None,
                    }
                };
                let own_state;
                let state = if suppress_area_base {
                    None
                } else {
                    match flags & VIS_INHERIT_ICON_STATE {
                        0 => {
                            own_state = match o.vars.get_sym(sym::ICON_STATE) {
                                Some(Value::Text(s)) if !s.is_empty() => Some(s.flat()),
                                _ => icon_obj_state.filter(|s| !s.is_empty()),
                            };
                            own_state.as_deref()
                        }
                        _ => vis.and_then(|p| p.state),
                    }
                };
                // An overlay without an icon inherits the parent's icon only when it specifies
                // an icon_state. Pure maptext/container overlays (icon = null, icon_state = "")
                // must NOT inherit parent_icon, otherwise DMIs with a default "" error state draw it.
                let icon = if suppress_area_base {
                    None
                } else {
                    match flags & VIS_INHERIT_ICON {
                        0 => icon.as_deref().or_else(|| {
                            if depth > 0 && !area_overlay && state.is_some() {
                                parent_icon
                            } else {
                                None
                            }
                        }),
                        _ => vis.and_then(|p| p.icon),
                    }
                };
                let dir = match flags & VIS_INHERIT_DIR {
                    0 => num(sym::DIR),
                    _ => vis.and_then(|p| p.dir),
                };
                let mut layer = match flags & VIS_INHERIT_LAYER {
                    0 => num(sym::LAYER),
                    _ => vis.and_then(|p| p.layer),
                };
                if let Some(resolved) = root_overrides.and_then(|ov| ov.resolved_layer) {
                    if layer.is_none_or(|l| l < 0.0) {
                        layer = Some(resolved);
                    }
                }
                let mut plane_var = match flags & VIS_INHERIT_PLANE {
                    0 => num(sym::PLANE),
                    _ => vis.map(|p| p.plane),
                };
                if let Some(resolved) = root_overrides.and_then(|ov| ov.resolved_plane) {
                    if plane_var.is_none_or(|p| p <= FLOAT_PLANE) {
                        plane_var = Some(resolved);
                    }
                }
                let start_len = out.len();
                out.push('{');
                let mut has_icon = false;
                let mut has_over = false;
                let mut has_under = false;
                let mut has_rs = false;
                let mut has_mt = false;
                let mut has_particles = false;
                if let Some(particles) = particles {
                    write_field(out, start_len, "particles");
                    push_json_val(out, &particles);
                    has_particles = true;
                }
                if let Some(i) = icon {
                    write_field(out, start_len, "i");
                    push_json_str(out, i);
                    has_icon = true;
                }
                if let Some(s) = state {
                    write_field(out, start_len, "s");
                    push_json_str(out, s);
                }
                if depth == 0 || vis.is_some() || self.appearance_has_explicit_dir(id) {
                    if let Some(d) = dir {
                        write_field(out, start_len, "d");
                        push_json_f32(out, d);
                    }
                }
                let owns_input =
                    vis.is_some() && (o.kind.is_movable() || o.kind == Kind::Turf) && flags & VIS_INHERIT_ID == 0;
                if owns_input {
                    write_field(out, start_len, "vi");
                    out.push_str(&id.0.to_string());
                }
                if vis.is_some_and(|v| v.track_turf) && o.kind == Kind::Turf {
                    write_field(out, start_len, "ti");
                    out.push_str(&id.0.to_string());
                }
                let mouse = if let Some(forced) = root_overrides.and_then(|ov| ov.force_mouse_opacity) {
                    Some(f32::from(forced))
                } else if area_overlay {
                    Some(0.0)
                } else if depth == 0 || owns_input {
                    num(sym::MOUSE_OPACITY)
                } else {
                    num(sym::MOUSE_OPACITY).filter(|m| *m == 0.0)
                };
                if let Some(m) = mouse.filter(|m| *m != 1.0) {
                    write_field(out, start_len, "m");
                    push_json_f32(out, m);
                }
                if (depth == 0 || owns_input)
                    && o.kind.is_movable()
                    && mouse != Some(0.0)
                    && {
                        let dp = o.vars.get_sym(sym::MOUSE_DRAG_POINTER);
                        is_active_drag_pointer(dp)
                            || matches!(dp, Some(Value::Ref(ic)) if self.ext.icons.contains_key(ic))
                    }
                {
                    write_field(out, start_len, "dp");
                    out.push('1');
                }
                // DreamSeeker ignores movable pixel_*/step_* inside type-38 appearances
                // (they travel via type 7/8 Placed offsets). Omitting them from root
                // `own_look` JSON keeps `Record::key` & `view.looks` warm across sub-tile motion.
                let omit_movable_offsets =
                    self.caches.own_look && depth == 0 && o.kind.is_movable();
                let step = if !omit_movable_offsets
                    && (depth == 0 || vis.is_some_and(|v| v.from_turf))
                    && o.kind.is_movable()
                {
                    [num(sym::STEP_X).unwrap_or(0.0), num(sym::STEP_Y).unwrap_or(0.0)]
                } else { [0.0; 2] };
                let vis_off = vis.map_or([0.0, 0.0], |v| v.offset);
                if step != [0.0; 2] && depth == 0 {
                    write_field(out, start_len, "step");
                    out.push('[');
                    push_json_f32(out, step[0]);
                    out.push(',');
                    push_json_f32(out, step[1]);
                    out.push(']');
                }
                if vis.is_some_and(|v| v.from_turf) && o.kind.is_movable() {
                    let glide = if matches!(o.vars.get_sym(sym::ANIMATE_MOVEMENT), Some(Value::Num(0.0))) {
                        -1.0
                    } else {
                        num(sym::GLIDE_SIZE).unwrap_or(0.0).max(0.0)
                    };
                    write_field(out, start_len, "gs");
                    push_json_f32(out, glide);
                }
                if vis.is_some_and(|v| {
                    (v.track_turf && o.kind == Kind::Turf)
                        || (v.from_turf && o.kind.is_movable())
                }) && (num(sym::PIXEL_X).unwrap_or(0.0) != 0.0
                    || num(sym::PIXEL_Y).unwrap_or(0.0) != 0.0)
                {
                    write_field(out, start_len, "va");
                    out.push('[');
                    push_json_f32(out, vis_off[0] + step[0]);
                    out.push(',');
                    push_json_f32(out, vis_off[1] + step[1]);
                    out.push(']');
                }
                for (k, key) in [
                    (sym::LAYER, "l"),
                    (sym::PLANE, "p"),
                    (sym::PIXEL_X, "x"),
                    (sym::PIXEL_Y, "y"),
                    (sym::PIXEL_W, "w"),
                    (sym::PIXEL_Z, "z"),
                ] {
                    if omit_movable_offsets
                        && matches!(k, sym::PIXEL_X | sym::PIXEL_Y | sym::PIXEL_W | sym::PIXEL_Z)
                    {
                        continue;
                    }
                    let n = match k {
                        sym::LAYER => layer,
                        sym::PLANE => plane_var,
                        sym::PIXEL_X if step[0] != 0.0 || vis_off[0] != 0.0 => {
                            Some(num(k).unwrap_or(0.0) + step[0] + vis_off[0])
                        }
                        sym::PIXEL_Y if step[1] != 0.0 || vis_off[1] != 0.0 => {
                            Some(num(k).unwrap_or(0.0) + step[1] + vis_off[1])
                        }
                        _ => num(k),
                    };
                    if let Some(n) = n {
                        let emit_zero = k == sym::LAYER
                            || (k == sym::PLANE
                                && (depth > 0 || root_overrides.is_some() || self.has_type_flag(o.ty, tflags::IMAGE)));
                        if n != 0.0 || emit_zero {
                            write_field(out, start_len, key);
                            push_json_f32(out, n);
                        }
                    }
                }
                let own_flags = num(sym::APPEARANCE_FLAGS).unwrap_or(0.0) as i32;
                let inherited_alpha_scale = root_overrides
                    .and_then(|ov| ov.inherited_alpha)
                    .filter(|&a| a < 255.0 && (own_flags & RESET_ALPHA) == 0)
                    .map(|a| a.clamp(0.0, 255.0) / 255.0);
                let eff_alpha = if let Some(scale) = inherited_alpha_scale {
                    let own_a = num(sym::ALPHA).unwrap_or(255.0).clamp(0.0, 255.0);
                    Some((own_a * scale).clamp(0.0, 255.0))
                } else {
                    num(sym::ALPHA)
                };
                if let Some(a) = eff_alpha {
                    if a < 255.0 {
                        write_field(out, start_len, "a");
                        push_json_f32(out, a);
                    }
                }
                if !suppress_area_base {
                    if let Some(Value::Text(t)) = o.vars.get_sym(sym::MAPTEXT) {
                        let t = crate::text::strip_markers(t.as_str());
                        if !t.is_empty() {
                            has_mt = true;
                            write_field(out, start_len, "mt");
                            push_json_str(out, &t);
                            let (iw, ih) = self.world_icon_size();
                            for (k, key, wire_default, world_default) in [
                                (sym::MAPTEXT_WIDTH, "mw", 32.0, f32::from(iw)),
                                (sym::MAPTEXT_HEIGHT, "mh", 32.0, f32::from(ih)),
                                (sym::MAPTEXT_X, "mx", 0.0, 0.0),
                                (sym::MAPTEXT_Y, "my", 0.0, 0.0),
                            ] {
                                let value = num(k).map(|n| {
                                    if n == 0.0 && matches!(k, sym::MAPTEXT_WIDTH | sym::MAPTEXT_HEIGHT) {
                                        world_default
                                    } else {
                                        n
                                    }
                                });
                                if let Some(n) = value.filter(|n| *n != wire_default || *n != world_default) {
                                    write_field(out, start_len, key);
                                    push_json_f32(out, n);
                                }
                            }
                        }
                    }
                }
                match o.vars.get_sym(sym::COLOR) {
                    Some(Value::Text(c)) => {
                        let c = c.as_str();
                        if c.starts_with('#') && !c.eq_ignore_ascii_case("#ffffff") {
                            write_field(out, start_len, "c");
                            push_json_str(out, c);
                        }
                    }
                    Some(Value::List(list)) => {
                        write_field(out, start_len, "c");
                        out.push('[');
                        let list = list.borrow();
                        for (idx, v) in list.items.iter().enumerate() {
                            if idx > 0 {
                                out.push(',');
                            }
                            match v {
                                Value::Num(n) => push_json_f32(out, *n),
                                Value::Text(s) => push_json_str(out, s.as_str()),
                                _ => out.push_str("null"),
                            }
                        }
                        out.push(']');
                    }
                    _ => {}
                }
                let flags_val = if area_overlay {
                    (own_flags | 14) as f32
                } else if root_overrides.is_some_and(|ov| ov.force_reset_alpha) {
                    (own_flags | RESET_ALPHA) as f32
                } else {
                    num(sym::APPEARANCE_FLAGS).unwrap_or(0.0)
                };
                if flags_val != 0.0 {
                    write_field(out, start_len, "f");
                    push_json_f32(out, flags_val);
                }
                if self.ext.animations.contains_key(&id) {
                    let now = self.caches.view_time.unwrap_or(self.time);
                    let before = out.len();
                    write_field(out, start_len, "an");
                    if !self.write_anim_tracks_json(out, id, now, inherited_alpha_scale) {
                        out.truncate(before);
                    }
                }
                if let Some(blend) = num(sym::BLEND_MODE).filter(|n| *n != 0.0) {
                    write_field(out, start_len, "b");
                    push_json_f32(out, blend);
                }
                if let Some(transform) = o.vars.get_sym(sym::TRANSFORM) {
                    let matrix = if self.is_matrix(transform) {
                        Some(self.mat_of(transform.as_ref().unwrap()))
                    } else if let Value::List(list) = transform {
                        let list = list.borrow();
                        (list.items.len() == 6).then(|| std::array::from_fn(|i| list.items[i].as_num().unwrap_or(0.0)))
                    } else {
                        None
                    };
                    if let Some(matrix) = matrix
                        .map(|m| m.map(snap_zero_f32))
                        .filter(|m| *m != [1.0, 0.0, 0.0, 0.0, 1.0, 0.0])
                    {
                        write_field(out, start_len, "tr");
                        out.push('[');
                        for (idx, m) in matrix.iter().enumerate() {
                            if idx > 0 {
                                out.push(',');
                            }
                            push_json_compact_f32(out, *m);
                        }
                        out.push(']');
                    }
                }
                if render_pipeline() {
                    for (field_sym, key) in [(sym::RENDER_SOURCE, "rs"), (sym::RENDER_TARGET, "rt")] {
                        if let Some(Value::Text(s)) = o.vars.get_sym(field_sym) {
                            let flat = s.as_str();
                            if !flat.is_empty() {
                                if key == "rs" {
                                    has_rs = true;
                                }
                                write_field(out, start_len, key);
                                push_json_str(out, flat);
                            }
                        }
                    }
                    if let Some(Value::List(filters)) = o.vars.get_sym(sym::FILTERS).cloned() {
                        let now = self.caches.view_time.unwrap_or(self.time);
                        let before = out.len();
                        write_field(out, start_len, "filters");
                        if !self.write_filters_json(out, &filters, now) {
                            out.truncate(before);
                        }
                    }
                }
                if depth < MAX_DEPTH {
                    let o = self.obj(id).unwrap();
                    let ov = o.vars.get_sym(sym::OVERLAYS).cloned();
                    let un = o.vars.get_sym(sym::UNDERLAYS).cloned();
                    let vc = self
                        .vis_contents_lists
                        .get(&id)
                        .cloned()
                        .map(Value::List)
                        .or_else(|| o.vars.get_sym(sym::VIS_CONTENTS).cloned())
                        .filter(|_| !self.caches.own_look);
                    let max_layers = if self.caches.own_look && depth == 0 { usize::MAX } else { MAX_LAYERS };
                    let area_overlay_id = (depth == 0 && o.kind == Kind::Turf && !self.caches.own_look)
                        .then(|| o.loc.filter(|&aid| self.area_has_visuals(aid)))
                        .flatten()
                        .filter(|aid| hidden_vis.is_none_or(|hidden| !hidden.contains(aid)));
                    let pi = if area_overlay { icon } else { icon.or(parent_icon) };
                    let parent = VisParent {
                        icon,
                        state,
                        dir,
                        layer,
                        plane,
                        offset: [0.0, 0.0],
                        from_turf: false,
                        track_turf: o.kind.is_movable(),
                    };

                    let mut vis_over: Vec<(ObjId, [f32; 2], bool)> = Vec::new();
                    let mut vis_under: Vec<(ObjId, [f32; 2], bool)> = Vec::new();
                    if let Some(Value::List(l)) = vc {
                        let raw_items: Vec<ObjId> = l.borrow().items.iter().filter_map(|v| v.as_ref()).take(512).collect();
                        let has_turf = raw_items.iter().any(|&it| self.obj(it).is_some_and(|c| c.kind == Kind::Turf));
                        let (min_x, min_y) = if has_turf {
                            raw_items
                                .iter()
                                .filter_map(|&it| {
                                    self.obj(it)
                                        .filter(|c| c.kind == Kind::Turf)
                                        .and_then(|_| self.coords(it))
                                })
                                .fold((i32::MAX, i32::MAX), |(mx, my), (x, y, _)| (mx.min(x), my.min(y)))
                        } else {
                            (0, 0)
                        };
                        let (iw, ih) = self.world_icon_size();
                        let limit = if has_turf { 512 } else { MAX_LAYERS };
                        for it in raw_items.into_iter().take(limit) {
                            if it == id || hidden_vis.is_some_and(|set| set.contains(&it)) {
                                continue;
                            }
                            let (is_area, is_turf, child_flags, child_layer, turf_contents) = {
                                let Some(child) = self.obj(it) else { continue };
                                let flags = child.vars.get_sym(sym::VIS_FLAGS).and_then(Value::as_num).unwrap_or(0.0) as i32;
                                let layer = match flags & VIS_INHERIT_LAYER {
                                    0 => child.vars.get_sym(sym::LAYER).and_then(Value::as_num),
                                    _ => parent.layer,
                                };
                                let contents = (child.kind == Kind::Turf)
                                    .then(|| child.contents.iter().collect::<Vec<_>>());
                                (child.kind == Kind::Area, child.kind == Kind::Turf, flags, layer, contents)
                            };
                            if is_area {
                                continue;
                            }
                            if is_turf {
                                let offset = match self.coords(it) {
                                    Some((tx, ty, _)) if min_x != i32::MAX => [
                                        ((tx - min_x) as f32) * f32::from(iw),
                                        ((ty - min_y) as f32) * f32::from(ih),
                                    ],
                                    _ => [0.0, 0.0],
                                };
                                if child_flags & VIS_HIDE == 0 {
                                    if child_flags & VIS_UNDERLAY != 0
                                        && (child_flags & VIS_INHERIT_LAYER != 0 || child_layer.is_none_or(|l| l < 0.0))
                                    {
                                        vis_under.push((it, offset, false));
                                    } else {
                                        vis_over.push((it, offset, false));
                                    }
                                }
                                if let Some(contents) = turf_contents {
                                    for cid in contents {
                                        let Some(co) = self.obj(cid) else { continue };
                                        if !co.kind.is_movable() || co.loc != Some(it) {
                                            continue;
                                        }
                                        let cflags = co.vars.get_sym(sym::VIS_FLAGS).and_then(Value::as_num).unwrap_or(0.0) as i32;
                                        let invis = co.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).unwrap_or(0.0);
                                        if cflags & VIS_HIDE != 0 || !visibility.includes(invis) {
                                            continue;
                                        }
                                        vis_over.push((cid, offset, true));
                                    }
                                }
                                continue;
                            }
                            if child_flags & VIS_HIDE != 0 {
                                continue;
                            }
                            if child_flags & VIS_UNDERLAY != 0
                                && (child_flags & VIS_INHERIT_LAYER != 0 || child_layer.is_none_or(|l| l < 0.0))
                            {
                                vis_under.push((it, [0.0, 0.0], false));
                            } else {
                                vis_over.push((it, [0.0, 0.0], false));
                            }
                        }
                    }

                    // Overlays array: own overlays followed by non-underlay vis_contents.
                    let ov_items: Option<Vec<Value>> = match ov {
                        Some(Value::List(l)) => {
                            let l = l.borrow();
                            (!l.items.is_empty()).then(|| l.items.iter().take(max_layers).cloned().collect())
                        }
                        _ => None,
                    };
                    if ov_items.is_some() || !vis_over.is_empty() || area_overlay_id.is_some() {
                        let before_arr = out.len();
                        write_field(out, start_len, "o");
                        out.push('[');
                        let content_start = out.len();
                        if let Some(items) = ov_items {
                            for it in &items {
                                if out.len() > content_start {
                                    out.push(',');
                                }
                                let elem_pos = out.len();
                                if !self.appearance_json_str_inner(out, it, pi, depth + 1, None, None, cache_leaves, None, false, None, visibility) {
                                    out.truncate(if elem_pos > content_start { elem_pos - 1 } else { elem_pos });
                                }
                            }
                        }
                        for (it, offset, from_turf) in vis_over {
                            if out.len() > content_start {
                                out.push(',');
                            }
                            let elem_pos = out.len();
                            let vis_ctx = VisParent { offset, from_turf, ..parent };
                            if !self.appearance_json_str_inner(out, &Value::Ref(it), None, depth + 1, Some(&vis_ctx), Some(it), cache_leaves, hidden_vis, false, None, visibility) {
                                out.truncate(if elem_pos > content_start { elem_pos - 1 } else { elem_pos });
                            }
                        }
                        if let Some(aid) = area_overlay_id {
                            if out.len() > content_start {
                                out.push(',');
                            }
                            let elem_pos = out.len();
                            if !self.appearance_json_str_inner(out, &Value::Ref(aid), None, depth + 1, None, Some(aid), cache_leaves, None, true, None, visibility) {
                                out.truncate(if elem_pos > content_start { elem_pos - 1 } else { elem_pos });
                            }
                        }
                        if out.len() == content_start {
                            out.truncate(before_arr);
                        } else {
                            out.push(']');
                            has_over = true;
                        }
                    }

                    // Underlays array: qualifying VIS_UNDERLAY vis_contents first, then own underlays.
                    let un_items: Option<Vec<Value>> = match un {
                        Some(Value::List(l)) => {
                            let l = l.borrow();
                            (!l.items.is_empty()).then(|| l.items.iter().take(max_layers).cloned().collect())
                        }
                        _ => None,
                    };
                    if !vis_under.is_empty() || un_items.is_some() {
                        let before_arr = out.len();
                        write_field(out, start_len, "u");
                        out.push('[');
                        let content_start = out.len();
                        for (it, offset, from_turf) in vis_under {
                            if out.len() > content_start {
                                out.push(',');
                            }
                            let elem_pos = out.len();
                            let vis_ctx = VisParent { offset, from_turf, ..parent };
                            if !self.appearance_json_str_inner(out, &Value::Ref(it), None, depth + 1, Some(&vis_ctx), Some(it), cache_leaves, hidden_vis, false, None, visibility) {
                                out.truncate(if elem_pos > content_start { elem_pos - 1 } else { elem_pos });
                            }
                        }
                        if let Some(items) = un_items {
                            for it in &items {
                                if out.len() > content_start {
                                    out.push(',');
                                }
                                let elem_pos = out.len();
                                if !self.appearance_json_str_inner(out, it, pi, depth + 1, None, None, cache_leaves, None, false, None, visibility) {
                                    out.truncate(if elem_pos > content_start { elem_pos - 1 } else { elem_pos });
                                }
                            }
                        }
                        if out.len() == content_start {
                            out.truncate(before_arr);
                        } else {
                            out.push(']');
                            has_under = true;
                        }
                    }
                }
                if !is_master && !has_icon && !has_over && !has_under && !has_rs && !has_mt && !has_particles && mouse != Some(2.0) {
                    out.truncate(start_len);
                    if cacheable {
                        self.store_appearance_json_cache(id, parent_icon, depth, None);
                    }
                    return false;
                }
                if has_particles {
                    if let Some(oid) = oid_if_particles {
                        write_field(out, start_len, "oid");
                        let _ = write!(out, "{}", oid.0);
                    }
                }
                out.push('}');
                if cacheable {
                    let cached: Rc<str> = Rc::from(&out[start_len..]);
                    self.store_appearance_json_cache(id, parent_icon, depth, Some(cached));
                }
                true
            }
            _ => false,
        }
    }

    /// Whether `viewer` can see `id` (invisibility vs see_invisible).
    pub fn visible_to(&self, viewer: crate::value::ObjId, id: crate::value::ObjId) -> bool {
        let inv = self.obj(id).and_then(|o| o.vars.get_sym(sym::INVISIBILITY)).and_then(|v| v.as_num()).unwrap_or(0.0);
        if inv <= 0.0 {
            return true;
        }
        let see = self.obj(viewer).and_then(|o| o.vars.get_sym(sym::SEE_INVISIBLE)).and_then(|v| v.as_num()).unwrap_or(0.0);
        inv <= see
    }
}

#[allow(dead_code)]
pub const FLOAT: (f32, f32) = (FLOAT_LAYER, FLOAT_PLANE);

#[inline]
pub(crate) fn snap_zero_f32(n: f32) -> f32 {
    if n.abs() < WIRE_ZERO_EPSILON { 0.0 } else { n }
}

pub(crate) fn push_json_str(out: &mut String, s: &str) {
    if !s.bytes().any(|b| b < 0x20 || b == b'"' || b == b'\\') {
        out.push('"');
        out.push_str(s);
        out.push('"');
        return;
    }
    out.push('"');
    let bytes = s.as_bytes();
    let mut start = 0;
    for (i, &b) in bytes.iter().enumerate() {
        let esc = match b {
            b'"' => "\\\"",
            b'\\' => "\\\\",
            0x08 => "\\b",
            0x0c => "\\f",
            b'\n' => "\\n",
            b'\r' => "\\r",
            b'\t' => "\\t",
            0x00..=0x1f => {
                if i > start {
                    out.push_str(&s[start..i]);
                }
                const HEX: &[u8; 16] = b"0123456789abcdef";
                out.push_str("\\u00");
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0f) as usize] as char);
                start = i + 1;
                continue;
            }
            _ => continue,
        };
        if i > start {
            out.push_str(&s[start..i]);
        }
        out.push_str(esc);
        start = i + 1;
    }
    if start < s.len() {
        out.push_str(&s[start..]);
    }
    out.push('"');
}

pub(crate) fn push_json_f32(out: &mut String, n: f32) {
    if !n.is_finite() {
        out.push_str("null");
        return;
    }
    let mut buf = [0u8; 64];
    let mut cur = std::io::Cursor::new(&mut buf[..]);
    if serde_json::to_writer(&mut cur, &n).is_ok() {
        let len = cur.position() as usize;
        if let Ok(s) = std::str::from_utf8(&buf[..len]) {
            out.push_str(s);
            return;
        }
    }
    out.push_str("null");
}

/// Write a finite `f32` in compact JSON form: snaps near-zero float epsilons
/// (`|n| < 1e-6 -> 0`) and emits exact whole numbers as integers (`0` instead
/// of `0.0`, `1` instead of `1.0`) to shrink JSON/DMRB string-pool payloads.
#[inline]
pub(crate) fn push_json_compact_f32(out: &mut String, n: f32) {
    use std::fmt::Write as _;
    if !n.is_finite() {
        out.push_str("null");
        return;
    }
    let n = snap_zero_f32(n);
    if n.fract() == 0.0 && (-16_777_216.0..=16_777_216.0).contains(&n) {
        let _ = write!(out, "{}", n as i64);
        return;
    }
    push_json_f32(out, n);
}

#[inline]
fn push_json_f64_fallback(out: &mut String, n: f64) {
    if !n.is_finite() {
        out.push_str("null");
        return;
    }
    let mut buf = [0u8; 64];
    let mut cur = std::io::Cursor::new(&mut buf[..]);
    if serde_json::to_writer(&mut cur, &n).is_ok() {
        let len = cur.position() as usize;
        if let Ok(s) = std::str::from_utf8(&buf[..len]) {
            out.push_str(s);
            return;
        }
    }
    out.push_str("null");
}

#[inline]
fn write_anim_step_val(out: &mut String, key: &str, v: &Json, alpha_scale: Option<f32>) {
    if key == "a" {
        if let (Some(scale), Some(n)) = (alpha_scale, v.as_f64()) {
            push_json_compact_f32(out, (n * f64::from(scale)).clamp(0.0, 255.0) as f32);
            return;
        }
    }
    write_anim_json_value(out, v);
}

fn write_anim_json_value(out: &mut String, v: &Json) {
    use std::fmt::Write as _;
    match v {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Number(n) => {
            if let Some(i) = n.as_i64() {
                let _ = write!(out, "{i}");
            } else if let Some(u) = n.as_u64() {
                let _ = write!(out, "{u}");
            } else if let Some(f) = n.as_f64() {
                // DM values are `f32` promoted to `f64` inside `serde_json::Value`.
                // Narrowing back to `f32` strips `f32->f64` noise (e.g. `0.10000000149011612`
                // -> `0.1`) and snaps near-zero trig epsilons (`1.2246468e-16` -> `0`).
                let f32_val = f as f32;
                if f32_val.is_finite() {
                    push_json_compact_f32(out, f32_val);
                } else {
                    push_json_f64_fallback(out, f);
                }
            } else {
                out.push_str("null");
            }
        }
        Json::String(s) => push_json_str(out, s),
        Json::Array(arr) => {
            out.push('[');
            for (idx, item) in arr.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                write_anim_json_value(out, item);
            }
            out.push(']');
        }
        Json::Object(map) => {
            out.push('{');
            for (idx, (k, val)) in map.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                push_json_str(out, k);
                out.push(':');
                write_anim_json_value(out, val);
            }
            out.push('}');
        }
    }
}

pub(crate) fn push_json_val(out: &mut String, v: &Json) {
    if let Ok(s) = serde_json::to_string(v) {
        out.push_str(&s);
    } else {
        out.push_str("null");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interp::Vm;

    #[test]
    fn simple_atom_appearance_cache_hits_and_invalidates_on_mutations() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("app.dme");
        std::fs::write(&dme, r#"
/obj/item
    icon = 'test.dmi'
    icon_state = "a"

/obj/child
    icon = 'different.dmi'
    icon_state = "child"
    vis_flags = 3
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let ty = vm.find_type("/obj/item").unwrap();
        let id = vm.instantiate(ty).unwrap();

        let first = vm.appearance_json_str(&Value::Ref(id), None, 0).unwrap();
        let second = vm.appearance_json_str(&Value::Ref(id), None, 0).unwrap();
        assert!(Rc::ptr_eq(&first, &second));
        assert!(first.contains("\"s\":\"a\""));

        vm.set_var(&Value::Ref(id), "icon_state", Value::str("b")).unwrap();
        let third = vm.appearance_json_str(&Value::Ref(id), None, 0).unwrap();
        assert!(third.contains("\"s\":\"b\""));
        assert!(!Rc::ptr_eq(&first, &third));

        let ov = Value::str("b");
        let ov_list = vm.get_var(&Value::Ref(id), "overlays").unwrap();
        let empty_ov = vm.appearance_json_str(&Value::Ref(id), None, 0).unwrap();
        let empty_ov2 = vm.appearance_json_str(&Value::Ref(id), None, 0).unwrap();
        assert!(Rc::ptr_eq(&empty_ov, &empty_ov2), "empty overlays list should still hit atom_app_cache");
        if let Value::List(l) = ov_list.clone() {
            l.borrow_mut().items.push(ov);
        }
        let with_ov = vm.appearance_json_str(&Value::Ref(id), None, 0).unwrap();
        assert!(with_ov.contains("\"o\":"), "{with_ov}");

        vm.call_value_method(ov_list, "Cut", vec![]).unwrap();
        let after_cut = vm.appearance_json_str(&Value::Ref(id), None, 0).unwrap();
        assert!(!after_cut.contains("\"o\":"), "{after_cut}");

        let child_ty = vm.find_type("/obj/child").unwrap();
        let child = vm.instantiate(child_ty).unwrap();
        let children = vm.get_var(&Value::Ref(id), "vis_contents").unwrap();
        vm.call_value_method(children, "Add", vec![Value::Ref(child)]).unwrap();
        let inherited = vm.appearance_json(&Value::Ref(id), None, 0).unwrap();
        assert_eq!(inherited["o"][0]["i"], "test.dmi");
        assert_eq!(inherited["o"][0]["s"], "b");
    }

    #[test]
    fn vis_contents_serializes_turfs_contents_and_child_animations() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("cam.dme");
        std::fs::write(&dme, r#"
/turf/floor
    icon = 'floor.dmi'
    icon_state = "tile"
/obj/item
    icon = 'item.dmi'
    icon_state = "box"
    glide_size = 8
/obj/static_item
    icon = 'item.dmi'
    icon_state = "static"
    animate_movement = 0
/obj/screen/cam
    icon = 'cam.dmi'
/obj/layer
    icon = 'space.dmi'
/world
    maxx = 5
    maxy = 5
    maxz = 1
/world/New()
    ..()
    var/turf/t1 = new /turf/floor(locate(2, 2, 1))
    var/turf/t2 = new /turf/floor(locate(4, 3, 1))
    var/obj/item/it = new /obj/item(t2)
    it.tag = "item"
    var/obj/static_item/st = new /obj/static_item(t2)
    st.tag = "static"
    var/obj/screen/cam/c = new()
    c.tag = "cam"
    c.vis_contents = list(t1, t2)
    var/obj/layer/l = new()
    l.pixel_x = 10
    animate(l, pixel_x = 0, time = 5, loop = -1)
    c.vis_contents += l
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let cam = vm.tags["cam"];
        let item = vm.tags["item"];
        let static_item = vm.tags["static"];
        let t1 = *vm.grid.get(&(2, 2, 1)).unwrap();
        let t2 = *vm.grid.get(&(4, 3, 1)).unwrap();
        let json = vm.appearance_json(&Value::Ref(cam), None, 0).unwrap();
        let o = json["o"].as_array().unwrap();
        assert!(o.iter().any(|c| c["i"] == "floor.dmi" && c["x"].is_null() && c["y"].is_null() && c["vi"] == t1.0 && c["ti"] == t1.0));
        assert!(o.iter().any(|c| c["i"] == "floor.dmi" && c["x"] == 64.0 && c["y"] == 32.0 && c["vi"] == t2.0 && c["ti"] == t2.0));
        assert!(o.iter().any(|c| c["i"] == "item.dmi" && c["s"] == "box" && c["x"] == 64.0 && c["y"] == 32.0 && c["vi"] == item.0 && c["gs"] == 8.0));
        assert!(o.iter().any(|c| c["i"] == "item.dmi" && c["s"] == "static" && c["vi"] == static_item.0 && c["gs"] == -1.0));
        assert!(o.iter().any(|c| c["i"] == "space.dmi" && c["an"].is_array()));
    }

    #[test]
    fn vis_contents_inherit_id_turf_emits_tracking_id_and_physical_anchor_without_vi() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("vis_turf_tracking.dme");
        std::fs::write(&dme, r#"
#define VIS_INHERIT_ID 32
/turf/floor
    icon = 'floor.dmi'
    vis_flags = VIS_INHERIT_ID
/turf/openspace
    icon = 'space.dmi'
/obj/poster
    icon = 'item.dmi'
    icon_state = "poster"
    pixel_x = 4
    pixel_y = -6
    glide_size = 8
/obj/screen/cam
    icon = 'cam.dmi'
/world
    maxx = 5
    maxy = 5
    maxz = 2
/world/New()
    ..()
    var/turf/t1 = new /turf/floor(locate(2, 2, 1))
    var/turf/t2 = new /turf/floor(locate(4, 3, 1))
    var/obj/poster/p = new /obj/poster(t2)
    p.tag = "poster"
    var/obj/screen/cam/c = new()
    c.tag = "cam"
    c.vis_contents = list(t1, t2)
    var/turf/above = new /turf/openspace(locate(2, 2, 2))
    above.tag = "above"
    above.vis_contents += t1
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let cam = vm.tags["cam"];
        let poster = vm.tags["poster"];
        let above = vm.tags["above"];
        let t1 = *vm.grid.get(&(2, 2, 1)).unwrap();
        let t2 = *vm.grid.get(&(4, 3, 1)).unwrap();

        let json = vm.appearance_json(&Value::Ref(cam), None, 0).unwrap();
        let o = json["o"].as_array().unwrap();
        let jt1 = o.iter().find(|c| c["ti"] == t1.0).expect("VIS_INHERIT_ID turf t1 must emit ti");
        assert!(jt1.get("vi").is_none(), "VIS_INHERIT_ID turf must NOT emit click target vi: {jt1}");
        let jt2 = o.iter().find(|c| c["ti"] == t2.0).expect("VIS_INHERIT_ID turf t2 must emit ti");
        assert!(jt2.get("vi").is_none(), "VIS_INHERIT_ID turf must NOT emit click target vi: {jt2}");
        assert_eq!(jt2["x"], 64.0);
        assert_eq!(jt2["y"], 32.0);

        let jp = o.iter().find(|c| c["vi"] == poster.0).expect("turf-projected movable must appear");
        assert_eq!(jp["x"], 68.0);
        assert_eq!(jp["y"], 26.0);
        assert_eq!(jp["va"], serde_json::json!([64.0, 32.0]));
        assert_eq!(jp["gs"], 8.0);

        // Multi-Z openspace (turf -> turf) must NOT emit ti to avoid chunk-cache / string-pool bloat.
        let jabove = vm.appearance_json(&Value::Ref(above), None, 0).unwrap();
        let ao = jabove["o"].as_array().unwrap();
        assert!(ao.iter().all(|c| c.get("ti").is_none()), "openspace turf->turf must omit ti: {jabove}");
    }

    #[test]
    fn particle_json_serializes_plain_and_spaced_gradients_bounds_and_owner_transform() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("particles.dme");
        std::fs::write(&dme, r##"
#define COLORSPACE_HSV 1
#define COLORSPACE_HCY 3
/obj/plain
/obj/spaced
/world/New()
    ..()
    var/obj/plain/A = new()
    A.tag = "plain"
    A.transform = matrix(0, -1, 4, 1, 0, -2)
    var/particles/PA = new()
    PA.width = 64
    PA.height = 48
    PA.bound1 = vector(-20, -10, -5)
    PA.bound2 = vector(20, 10, 5)
    PA.gradient = list("#ff0000", "#0000ff", "loop")
    PA.transform = list(1,0,0,0, 0,1,0,0, 0,0,1,0.01, 0,0,0,1)
    A.particles = PA

    var/obj/spaced/B = new()
    var/particles/PB = new()
    PB.gradient = list(0, "#ff0000", 1, "#00ff00", "space" = COLORSPACE_HCY)
    PB.transform = matrix(2, 0, 1, 0, 3, -1)
    B.particles = PB
    A.vis_contents += B
"##).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let a = vm.tags["plain"];
        let json = vm.appearance_json(&Value::Ref(a), None, 0).unwrap();
        assert_eq!(json["tr"], json!([0, -1, 4, 1, 0, -2]));
        assert_eq!(json["particles"]["width"], 64.0);
        assert_eq!(json["particles"]["height"], 48.0);
        assert_eq!(json["particles"]["bound1"], json!([-20.0, -10.0, -5.0]));
        assert_eq!(json["particles"]["bound2"], json!([20.0, 10.0, 5.0]));
        assert_eq!(json["particles"]["gradient"], json!(["#ff0000", "#0000ff", "loop"]));
        assert_eq!(json["particles"]["transform"].as_array().unwrap().len(), 16);
        let child = &json["o"][0];
        assert!(child["oid"].is_u64());
        assert_eq!(child["particles"]["gradient"]["space"], 3.0);
        assert_eq!(child["particles"]["gradient"]["stops"], json!([0.0, "#ff0000", 1.0, "#00ff00"]));
        assert_eq!(child["particles"]["transform"], json!([2.0, 0.0, 1.0, 0.0, 3.0, -1.0]));
    }

    #[test]
    fn filter_serialization_validates_color_and_transform_lengths() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("filter_guard.dme");
        std::fs::write(&dme, r##"
/obj/item
    icon = 'a.dmi'
/world/New()
    ..()
    var/obj/item/A = new()
    A.tag = "a"
    A.filters += filter(type = "outline", size = 1, color = "#ffffff")
    A.filters += filter(type = "alpha", x = 1, y = 2)
    A.filters += filter(type = "outline", size = 1, color = "#ff00aa")
    A.filters += filter(type = "alpha", x = 3, y = 4)
"##).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let a = vm.tags["a"];
        let filter_ids: Vec<ObjId> = match vm.obj(a).unwrap().vars.get_sym(sym::FILTERS) {
            Some(Value::List(l)) => l.borrow().items.iter().filter_map(Value::as_ref).collect(),
            _ => panic!("expected filters list"),
        };
        assert_eq!(filter_ids.len(), 4);
        // Inject raw invalid values directly onto the filter datums (simulating DM runtime var writes / NaN).
        let color_sym = vm.intern("color");
        let tr_sym = vm.intern("transform");
        let x_sym = vm.intern("x");
        vm.obj_mut(filter_ids[0]).unwrap().vars.insert_sym(color_sym, Value::Num(123.0));
        vm.obj_mut(filter_ids[1]).unwrap().vars.insert_sym(
            tr_sym,
            Value::list(vec![Value::Num(1.0), Value::Num(0.0), Value::Num(0.0)]),
        );
        vm.obj_mut(filter_ids[1]).unwrap().vars.insert_sym(x_sym, Value::Num(f32::NAN));
        vm.obj_mut(filter_ids[3]).unwrap().vars.insert_sym(
            tr_sym,
            Value::list(vec![
                Value::Num(1.0), Value::Num(0.0), Value::Num(0.0),
                Value::Num(0.0), Value::Num(1.0), Value::Num(0.0),
            ]),
        );

        let json = vm.appearance_json(&Value::Ref(a), None, 0).unwrap();
        let filters = json["filters"].as_array().unwrap();
        assert_eq!(filters.len(), 4);
        // Numeric `color`, non-finite `x`, and non-6-element `transform` list must be omitted.
        assert!(filters[0].get("color").is_none());
        assert!(filters[1].get("transform").is_none());
        assert!(filters[1].get("x").is_none());
        // Valid hex `color` and 6-element `transform` list must be emitted.
        assert_eq!(filters[2]["color"], "#ff00aa");
        assert_eq!(filters[3]["transform"], json!([1, 0, 0, 0, 1, 0]));
    }

    #[test]
    fn reequipped_overlay_beyond_64_overlays_is_not_truncated() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("many_overlays.dme");
        std::fs::write(&dme, r##"
/mob/human
    icon = 'human.dmi'
    icon_state = "body"
/world/New()
    ..()
    var/mob/human/H = new()
    H.tag = "h"
    var/mutable_appearance/hat = new()
    hat.icon = 'hat.dmi'
    hat.icon_state = "cap"
    hat.layer = 10
    H.overlays += hat
    for(var/i = 1 to 80)
        var/mutable_appearance/part = new()
        part.icon = 'parts.dmi'
        part.icon_state = "part_[i]"
        part.layer = i
        H.overlays += part
    // Unequip and re-equip hat: overlays += appends it to the tail (index 80 >= 64).
    H.overlays -= hat
    H.overlays += hat
"##).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let h = vm.tags["h"];
        let json = vm.appearance_json(&Value::Ref(h), None, 0).unwrap();
        let overlays = json["o"].as_array().unwrap();
        assert_eq!(overlays.len(), 81);
        assert_eq!(overlays.last().unwrap()["s"], "cap");
    }

    #[test]
    fn child_overlay_and_underlay_emit_explicit_zero_mouse_opacity() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("child_mouse_opacity.dme");
        std::fs::write(&dme, r##"
/obj/lamp
    icon = 'lamp.dmi'
    icon_state = "base"
/world/New()
    ..()
    var/obj/lamp/L = new()
    L.tag = "lamp"
    var/mutable_appearance/glow = new()
    glow.icon = 'lamp.dmi'
    glow.icon_state = "glow"
    glow.mouse_opacity = 0
    var/mutable_appearance/frame = new()
    frame.icon = 'lamp.dmi'
    frame.icon_state = "frame"
    frame.mouse_opacity = 2
    var/mutable_appearance/normal = new()
    normal.icon = 'lamp.dmi'
    normal.icon_state = "normal"
    L.overlays = list(glow, frame, normal)
    var/mutable_appearance/shadow = new()
    shadow.icon = 'lamp.dmi'
    shadow.icon_state = "shadow"
    shadow.mouse_opacity = 0
    L.underlays = list(shadow)
"##).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let lamp = vm.tags["lamp"];
        let json = vm.appearance_json(&Value::Ref(lamp), None, 0).unwrap();
        let overlays = json["o"].as_array().unwrap();
        assert_eq!(overlays.len(), 3);
        assert_eq!(overlays[0]["s"], "glow");
        assert_eq!(overlays[0]["m"], 0.0);
        // Non-zero child mouse_opacity (2 or default 1) is still omitted on non-input-owning overlays.
        assert_eq!(overlays[1]["s"], "frame");
        assert!(overlays[1].get("m").is_none());
        assert_eq!(overlays[2]["s"], "normal");
        assert!(overlays[2].get("m").is_none());
        let underlays = json["u"].as_array().unwrap();
        assert_eq!(underlays.len(), 1);
        assert_eq!(underlays[0]["s"], "shadow");
        assert_eq!(underlays[0]["m"], 0.0);
        // Verify DMRB binary_view round-trips child mouse_opacity = 0 losslessly.
        let bin = dmrun_protocol::binary_view::app_from_json(&json).unwrap();
        let back = dmrun_protocol::binary_view::app_to_json(&bin);
        assert_eq!(back["o"][0]["m"], 0);
        assert_eq!(back["u"][0]["m"], 0);
    }

    #[test]
    fn filter_animation_serializes_tracks_on_healthdoll_outline_filter() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("filter_anim.dme");
        std::fs::write(&dme, r##"
/obj/limb
    icon = 'hud.dmi'
    icon_state = "chest0"
/world/New()
    ..()
    var/obj/limb/L = new()
    L.tag = "limb"
    L.filters += filter(type = "outline", name = "wound_outline", color = "#FF0033", alpha = 0, size = 1.2)
    var/f = L.filters[1]
    animate(f, alpha = 200, time = 15, loop = -1)
    animate(alpha = 0, time = 15)
"##).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let limb = vm.tags["limb"];
        let json = vm.appearance_json(&Value::Ref(limb), None, 0).unwrap();
        let filters = json["filters"].as_array().expect("filters emitted");
        assert_eq!(filters.len(), 1);
        assert_eq!(filters[0]["type"], "outline");
        let an = filters[0]["an"].as_array().expect("filter animation tracks emitted");
        assert_eq!(an.len(), 1);
        assert_eq!(an[0]["l"], -1);
        let steps = an[0]["st"].as_array().unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0]["v"][0], json!(["a", 0, 200]));
        assert_eq!(steps[1]["v"][0], json!(["a", 200, 0]));
    }

    #[test]
    fn fishing_hud_serializes_frame_overlay_and_animated_vis_contents_completion_mask() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("fishing_hud.dme");
        std::fs::write(&dme, r##"
/atom/movable/screen
    layer = 3
    plane = 40
    appearance_flags = 526

/atom/movable/screen/fishing_hud
    icon = 'fishing_hud.dmi'
    icon_state = "background_default"
    appearance_flags = 558

/atom/movable/screen/hud_completion
    icon = 'fishing_hud.dmi'
    icon_state = "completion_overlay"
    vis_flags = 32

/world/New()
    ..()
    var/atom/movable/screen/fishing_hud/H = new()
    H.tag = "fishing_hud"
    var/mutable_appearance/frame = new()
    frame.icon = 'fishing_hud.dmi'
    frame.icon_state = "frame_wood"
    frame.layer = -1
    H.overlays += frame

    var/atom/movable/screen/hud_completion/C = new()
    var/list/args = list("type" = "alpha", "icon" = 'completion_mask.dmi', "name" = "completion_mask")
    C.filters = list(filter(arglist(args)))
    H.vis_contents += C

    var/f = C.filters["completion_mask"]
    animate(f, y = -56, time = 0)
    animate(f, y = -40, time = 2)
"##).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let hud = vm.tags["fishing_hud"];
        let json = vm.appearance_json(&Value::Ref(hud), None, 0).unwrap();
        assert_eq!(json["s"], "background_default");
        assert_eq!(json["l"], 3.0);
        let overlays = json["o"].as_array().expect("overlays + vis_contents emitted");
        assert_eq!(overlays.len(), 2);
        assert_eq!(overlays[0]["s"], "frame_wood");
        assert_eq!(overlays[0]["l"], -1.0);
        assert_eq!(overlays[1]["s"], "completion_overlay");
        assert_eq!(overlays[1]["l"], 3.0);
        let filters = overlays[1]["filters"].as_array().expect("completion_mask filter emitted");
        assert_eq!(filters.len(), 1);
        assert_eq!(filters[0]["type"], "alpha");
        assert_eq!(filters[0]["name"], "completion_mask");
        assert_eq!(filters[0]["icon"], "completion_mask.dmi");
        assert_eq!(filters[0]["y"], -40);
        let an = filters[0]["an"].as_array().expect("completion_mask y animation emitted");
        assert_eq!(an.len(), 1);
        assert_eq!(an[0]["st"][0]["v"][0], json!(["y", -56, -40]));

        // Verify DMRB binary_view round-trips the animated alpha mask filter losslessly.
        let bin = dmrun_protocol::binary_view::app_from_json(&json).unwrap();
        let back = dmrun_protocol::binary_view::app_to_json(&bin);
        assert_eq!(back["o"][1]["filters"][0]["icon"], "completion_mask.dmi");
        assert_eq!(back["o"][1]["filters"][0]["y"], -40);
        assert_eq!(back["o"][1]["filters"][0]["an"][0]["st"][0]["v"][0], json!(["y", -56, -40]));
    }

    #[test]
    fn ai_holopad_make_hologram_serializes_color_alpha_mask_scanline_and_emissive_glow() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("holopad_hologram.dme");
        std::fs::write(&dme, r##"
/atom
    plane = -4

/atom/movable/render_step_emissive
    layer = -1
    plane = -46
    appearance_flags = 104

/obj/effect/overlay/holo_pad_hologram
    appearance_flags = 32

/world/New()
    ..()
    var/mutable_appearance/work_off = new()
    work_off.icon = 'ai.dmi'
    work_off.icon_state = "default"
    work_off.plane = -32767

    var/obj/effect/overlay/holo_pad_hologram/H = new()
    H.tag = "holo"
    H.icon = work_off.icon
    H.icon_state = work_off.icon_state
    H.overlays = work_off.overlays.Copy()

    var/color_value = rgb(125, 180, 225, 0.5 * 255)
    var/list/c_args = list("type" = "color", "color" = color_value, "name" = "HOLO: Color and Transparent")
    var/atom/movable/scanline = new()
    scanline.icon = 'effects.dmi'
    scanline.icon_state = "scanline"
    scanline.appearance_flags |= 8
    scanline.render_target = "*HoloScanline 0"
    var/list/a_args = list("type" = "alpha", "render_source" = scanline.render_target, "name" = "HOLO: Scanline")
    H.filters = list(filter(arglist(c_args)), filter(arglist(a_args)))
    H.overlays += list(scanline)
    del(scanline)

    H.render_target = "HOLOGRAM 0"
    var/atom/movable/render_step_emissive/glow = new()
    glow.render_source = H.render_target
    var/mutable_appearance/glow_app = new(glow)
    H.overlays += list(glow_app)
    H.layer = 5
    H.plane = -3
"##).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let holo = vm.tags["holo"];
        let json = vm.appearance_json(&Value::Ref(holo), None, 0).unwrap();

        assert_eq!(json["i"], "ai.dmi");
        assert_eq!(json["s"], "default");
        assert_eq!(json["p"], -3.0);
        assert_eq!(json["rt"], "HOLOGRAM 0");

        let filters = json["filters"].as_array().expect("hologram filters emitted");
        assert_eq!(filters.len(), 2);
        assert_eq!(filters[0]["type"], "color");
        let mat = filters[0]["color"].as_array().expect("expanded 20-element color matrix");
        assert_eq!(mat.len(), 20);
        assert!((mat[0].as_f64().unwrap() - 125.0 / 255.0).abs() < 1e-3);
        assert!((mat[5].as_f64().unwrap() - 180.0 / 255.0).abs() < 1e-3);
        assert!((mat[10].as_f64().unwrap() - 225.0 / 255.0).abs() < 1e-3);
        assert!((mat[15].as_f64().unwrap() - 127.0 / 255.0).abs() < 1e-3);
        assert_eq!(filters[1]["type"], "alpha");
        assert_eq!(filters[1]["render_source"], "*HoloScanline 0");

        let overlays = json["o"].as_array().expect("scanline and emissive glow overlays emitted");
        assert_eq!(overlays.len(), 2);
        assert_eq!(overlays[0]["i"], "effects.dmi");
        assert_eq!(overlays[0]["s"], "scanline");
        assert_eq!(overlays[0]["p"], -4.0);
        assert_eq!(overlays[0]["rt"], "*HoloScanline 0");
        assert_eq!(overlays[1]["p"], -46.0);
        assert_eq!(overlays[1]["rs"], "HOLOGRAM 0");

        // Verify DMRB binary_view round-trips every hologram field losslessly.
        let bin = dmrun_protocol::binary_view::app_from_json(&json).unwrap();
        let back = dmrun_protocol::binary_view::app_to_json(&bin);
        assert_eq!(back["rt"], "HOLOGRAM 0");
        assert_eq!(back["filters"][1]["render_source"], "*HoloScanline 0");
        assert_eq!(back["o"][0]["rt"], "*HoloScanline 0");
        assert_eq!(back["o"][1]["rs"], "HOLOGRAM 0");
    }

    #[test]
    fn normalize_color_list_and_hex_matrices() {
        let as_str = |v: &Value| match v {
            Value::Null => None,
            Value::Text(t) => Some(t.as_str().to_owned()),
            other => panic!("unexpected color value: {other:?}"),
        };
        let (c, a) = normalize_color(&Value::list(vec![Value::Num(1.0), Value::Num(2.0), Value::Num(3.0)]));
        assert_eq!((as_str(&c).as_deref(), a), (Some("#010203"), None));
        let (c, a) = normalize_color(&Value::list(vec![Value::Num(255.0), Value::Num(255.0), Value::Num(255.0)]));
        assert_eq!((as_str(&c), a), (None, None));
        let (c, a) = normalize_color(&Value::list(vec![Value::Num(10.0), Value::Num(20.0), Value::Num(30.0), Value::Num(40.0)]));
        assert_eq!((as_str(&c).as_deref(), a), (Some("#0a141e"), Some(40.0)));
        let id9 = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0].map(Value::Num).to_vec();
        let (c, a) = normalize_color(&Value::list(id9));
        assert_eq!((as_str(&c), a), (None, None));
        let hex4 = ["#de000000", "#00ad0000", "#0000be00", "#000000ef"].map(Value::str).to_vec();
        let (c, a) = normalize_color(&Value::list(hex4));
        assert_eq!((as_str(&c).as_deref(), a), (Some("#deadbe"), Some(239.0)));
        let hex5_zero = ["#de000000", "#00ad0000", "#0000be00", "#000000ef", "#00000000"].map(Value::str).to_vec();
        let (c, a) = normalize_color(&Value::list(hex5_zero));
        assert_eq!((as_str(&c).as_deref(), a), (Some("#deadbe"), Some(239.0)));
        let hex5_off = ["#de000000", "#00ad0000", "#0000be00", "#000000ef", "#01000000"].map(Value::str).to_vec();
        let (expanded, alpha) = normalize_color(&Value::list(hex5_off));
        assert_eq!(alpha, Some(239.0));
        match expanded {
            Value::List(l) => assert_eq!(l.borrow().items.len(), 20),
            other => panic!("expected 20-element matrix, got {other:?}"),
        }

        // FB-321: 4 RGB strings without alpha (e.g. TianGuan13 freon_color_matrix) are a
        // 3x3 RGB matrix + constant RGB offset row, leaving alpha untouched.
        let freon = ["#2E5E69", "#60A2A8", "#A1AFB1", "#000000"].map(Value::str).to_vec();
        let (expanded, alpha) = normalize_color(&Value::list(freon));
        assert_eq!(alpha, None);
        match expanded {
            Value::List(l) => {
                let items = &l.borrow().items;
                assert_eq!(items.len(), 12);
                assert!((items[0].as_num().unwrap() - 0x2e as f32 / 255.0).abs() < 1e-6);
                assert!((items[1].as_num().unwrap() - 0x5e as f32 / 255.0).abs() < 1e-6);
                assert!((items[2].as_num().unwrap() - 0x69 as f32 / 255.0).abs() < 1e-6);
                assert!((items[3].as_num().unwrap() - 0x60 as f32 / 255.0).abs() < 1e-6);
                assert!((items[8].as_num().unwrap() - 0xb1 as f32 / 255.0).abs() < 1e-6);
                assert_eq!(items[9].as_num(), Some(0.0));
                assert_eq!(items[10].as_num(), Some(0.0));
                assert_eq!(items[11].as_num(), Some(0.0));
            }
            other => panic!("expected 12-element RGB+offset matrix, got {other:?}"),
        }

        // 4-element RGB list with null rows and non-zero constant offset.
        let offset_only = vec![Value::Null, Value::Null, Value::Null, Value::str("#102030")];
        let (expanded, alpha) = normalize_color(&Value::list(offset_only));
        assert_eq!(alpha, None);
        match expanded {
            Value::List(l) => {
                let items = &l.borrow().items;
                assert_eq!(items.len(), 12);
                assert_eq!(items[0].as_num(), Some(1.0));
                assert_eq!(items[4].as_num(), Some(1.0));
                assert_eq!(items[8].as_num(), Some(1.0));
                assert!((items[9].as_num().unwrap() - 0x10 as f32 / 255.0).abs() < 1e-6);
                assert!((items[10].as_num().unwrap() - 0x20 as f32 / 255.0).abs() < 1e-6);
                assert!((items[11].as_num().unwrap() - 0x30 as f32 / 255.0).abs() < 1e-6);
            }
            other => panic!("expected 12-element matrix, got {other:?}"),
        }

        // 4-element RGBA list with null alpha row preserves alpha row identity (255).
        let rgba_null_alpha = vec![
            Value::str("#ff8000ff"),
            Value::str("#00ff0000"),
            Value::str("#0000ff00"),
            Value::Null,
        ];
        let (expanded, alpha) = normalize_color(&Value::list(rgba_null_alpha));
        assert_eq!(alpha, Some(255.0));
        match expanded {
            Value::List(l) => {
                let items = &l.borrow().items;
                assert_eq!(items.len(), 20);
                assert_eq!(items[15].as_num(), Some(1.0));
            }
            other => panic!("expected 20-element matrix, got {other:?}"),
        }

        // Non-diagonal 3 RGB strings expand to a 9-element RGB matrix with alpha untouched.
        let rgb3 = ["#2E5E69", "#60A2A8", "#A1AFB1"].map(Value::str).to_vec();
        let (expanded, alpha) = normalize_color(&Value::list(rgb3));
        assert_eq!(alpha, None);
        match expanded {
            Value::List(l) => assert_eq!(l.borrow().items.len(), 9),
            other => panic!("expected 9-element matrix, got {other:?}"),
        }
    }

    #[test]
    fn iconless_stateless_maptext_overlay_does_not_inherit_parent_icon() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("maptext_overlay_no_icon.dme");
        std::fs::write(&dme, r##"
/atom/movable/screen/spell_button
    icon = 'actions_spells.dmi'
    icon_state = "fireball"

/world/New()
    ..()
    var/atom/movable/screen/spell_button/B = new()
    B.tag = "spell_btn"

    // 1. Pure maptext hotkey overlay: icon = null, icon_state = "", maptext = "1".
    // Must emit "mt" WITHOUT inheriting "actions_spells.dmi" (avoids frame 49 "" ERROR sprite).
    var/mutable_appearance/hotkey = new()
    hotkey.icon = null
    hotkey.icon_state = ""
    hotkey.maptext = "1"
    B.overlays += hotkey

    // 2. State-only overlay: icon = null, icon_state = "glow".
    // Must STILL inherit parent_icon ("actions_spells.dmi").
    var/mutable_appearance/glow = new()
    glow.icon = null
    glow.icon_state = "glow"
    B.overlays += glow

    // 3. Stateless container overlay holding a state-only child overlay.
    // Container must NOT emit "i", while nested child STILL inherits parent_icon via `pi`.
    var/mutable_appearance/container = new()
    container.icon = null
    container.icon_state = ""
    var/mutable_appearance/child = new()
    child.icon = null
    child.icon_state = "sub_badge"
    container.overlays += child
    B.overlays += container
"##).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let btn = vm.tags["spell_btn"];
        let json = vm.appearance_json(&Value::Ref(btn), None, 0).unwrap();

        assert_eq!(json["i"], "actions_spells.dmi");
        assert_eq!(json["s"], "fireball");
        let overlays = json["o"].as_array().expect("overlays emitted");
        assert_eq!(overlays.len(), 3);

        // 1. Pure maptext overlay has "mt" and NO "i" or "s".
        assert_eq!(overlays[0]["mt"], "1");
        assert!(overlays[0].get("i").is_none(), "pure maptext overlay must not inherit parent icon: {:?}", overlays[0]);
        assert!(overlays[0].get("s").is_none());

        // 2. State-only overlay still inherits parent icon.
        assert_eq!(overlays[1]["i"], "actions_spells.dmi");
        assert_eq!(overlays[1]["s"], "glow");

        // 3. Stateless container has NO "i", while nested child still inherits parent icon.
        assert!(overlays[2].get("i").is_none(), "stateless container overlay must not inherit parent icon: {:?}", overlays[2]);
        let nested = overlays[2]["o"].as_array().expect("nested child overlay emitted");
        assert_eq!(nested.len(), 1);
        assert_eq!(nested[0]["i"], "actions_spells.dmi");
        assert_eq!(nested[0]["s"], "sub_badge");
    }

    #[test]
    fn mouse_drag_pointer_emits_dp_flag_for_movables_and_invalidates_cache() {
        use dmrun_protocol::binary_view::{
            app_from_json, app_to_json, decode_view_frame, encode_view_frame, frame_from_json,
            AppRef, EncodeOptions,
        };

        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("drag_pointer.dme");
        std::fs::write(&dme, r#"
/turf/floor
    icon = 'floor.dmi'
    icon_state = "tile"
    mouse_drag_pointer = MOUSE_ACTIVE_POINTER

/obj/wall
    icon = 'wall.dmi'
    icon_state = "wall"
    mouse_drag_pointer = MOUSE_INACTIVE_POINTER

/obj/item/active_num
    icon = 'item.dmi'
    icon_state = "num"
    mouse_drag_pointer = MOUSE_ACTIVE_POINTER

/obj/item/active_drag_const
    icon = 'item.dmi'
    icon_state = "drag"
    mouse_drag_pointer = MOUSE_DRAG_POINTER

/obj/item/active_rsc
    icon = 'item.dmi'
    icon_state = "rsc"
    mouse_drag_pointer = 'cursor.dmi'

/obj/item/active_state
    icon = 'item.dmi'
    icon_state = "state"
    mouse_drag_pointer = "grab"

/obj/item/click_through
    icon = 'item.dmi'
    icon_state = "ghost"
    mouse_opacity = 0
    mouse_drag_pointer = MOUSE_ACTIVE_POINTER

/obj/item/null_dp
    icon = 'item.dmi'
    icon_state = "none"
    mouse_drag_pointer = null

/obj/holder
    icon = 'holder.dmi'
    icon_state = "base"

/world
    maxx = 3
    maxy = 3
    maxz = 1
    turf = /turf/floor
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let mk = |vm: &mut Vm, path: &str| {
            let ty = vm.find_type(path).unwrap();
            vm.instantiate(ty).unwrap()
        };
        let turf_id = *vm.grid.get(&(2, 2, 1)).unwrap();
        let wall = mk(&mut vm, "/obj/wall");
        let num_item = mk(&mut vm, "/obj/item/active_num");
        let drag_const = mk(&mut vm, "/obj/item/active_drag_const");
        let rsc_item = mk(&mut vm, "/obj/item/active_rsc");
        let state_item = mk(&mut vm, "/obj/item/active_state");
        let click_through = mk(&mut vm, "/obj/item/click_through");
        let null_dp = mk(&mut vm, "/obj/item/null_dp");
        let holder = mk(&mut vm, "/obj/holder");

        // Turfs never emit "dp", even if mouse_drag_pointer is set.
        assert!(vm.appearance_json(&Value::Ref(turf_id), None, 0).unwrap().get("dp").is_none());
        // Inactive (0), null, and mouse_opacity=0 movables omit "dp".
        assert!(vm.appearance_json(&Value::Ref(wall), None, 0).unwrap().get("dp").is_none());
        assert!(vm.appearance_json(&Value::Ref(null_dp), None, 0).unwrap().get("dp").is_none());
        assert!(vm.appearance_json(&Value::Ref(click_through), None, 0).unwrap().get("dp").is_none());

        // Active movables (num != 0, resource, non-empty text) emit "dp": 1.
        for id in [num_item, drag_const, rsc_item, state_item] {
            let app = vm.appearance_json(&Value::Ref(id), None, 0).unwrap();
            assert_eq!(app["dp"], 1, "expected dp=1 for {app}");
        }

        // Decorative overlays (depth > 0, !owns_input) never emit "dp"; interactive vis_contents do.
        let overlays = vm.get_var(&Value::Ref(holder), "overlays").unwrap();
        vm.call_value_method(overlays, "Add", vec![Value::Ref(num_item)]).unwrap();
        let vis = vm.get_var(&Value::Ref(holder), "vis_contents").unwrap();
        vm.call_value_method(vis, "Add", vec![Value::Ref(rsc_item)]).unwrap();
        let holder_app = vm.appearance_json(&Value::Ref(holder), None, 0).unwrap();
        assert!(holder_app.get("dp").is_none());
        let layers = holder_app["o"].as_array().unwrap();
        let overlay_layer = layers.iter().find(|l| l["s"] == "num").unwrap();
        assert!(overlay_layer.get("dp").is_none(), "decorative overlay must not emit dp: {overlay_layer}");
        let vis_layer = layers.iter().find(|l| l["s"] == "rsc").unwrap();
        assert_eq!(vis_layer["vi"], u64::from(rsc_item.0));
        assert_eq!(vis_layer["dp"], 1, "interactive vis_contents movable must emit dp=1: {vis_layer}");

        // Runtime mutation of mouse_drag_pointer invalidates atom_app_cache and updates "dp".
        let cached_before = vm.appearance_json_str(&Value::Ref(wall), None, 0).unwrap();
        assert!(!cached_before.contains("\"dp\""));
        vm.set_var(&Value::Ref(wall), "mouse_drag_pointer", Value::Num(1.0)).unwrap();
        let after_enable = vm.appearance_json_str(&Value::Ref(wall), None, 0).unwrap();
        assert!(after_enable.contains("\"dp\":1"), "enabling mouse_drag_pointer must update cache: {after_enable}");
        vm.set_var(&Value::Ref(wall), "mouse_drag_pointer", Value::Num(0.0)).unwrap();
        let after_disable = vm.appearance_json_str(&Value::Ref(wall), None, 0).unwrap();
        assert!(!after_disable.contains("\"dp\""), "disabling mouse_drag_pointer must update cache: {after_disable}");

        // DMRB v1 binary round-trip preserves "dp": 1 through COMPLEX_EXTRA cleanly.
        let raw_json = vm.appearance_json(&Value::Ref(num_item), None, 0).unwrap();
        let bin_app = app_from_json(&raw_json).unwrap();
        assert!(bin_app.extra_json.as_deref().unwrap_or("").contains("\"dp\":1"));
        let view_json = serde_json::json!({
            "t": "view",
            "cx": 2, "cy": 2, "cz": 1, "rx": 1, "ry": 1, "tl": 0.5, "pipeline": true,
            "atoms": [[num_item.0, 2, 2, 1, "num", raw_json]],
            "screen": [],
        });
        let frame = frame_from_json(&view_json, 1, (32, 32)).unwrap();
        let bytes = encode_view_frame(&frame, EncodeOptions::default());
        let decoded = decode_view_frame(&bytes).unwrap();
        let AppRef::Inline(decoded_app) = &decoded.atoms[0].app else { panic!("expected inline app") };
        let rt_json = app_to_json(decoded_app);
        assert_eq!(rt_json["dp"], 1);
    }

    #[test]
    fn direct_streamed_an_and_filters_compact_encoding_escaping_and_dmrb_roundtrip() {
        use crate::natives::{AnimStep, AnimTrack};
        use dmrun_protocol::binary_view::{app_from_json, app_to_json};

        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("compact_an_filters.dme");
        std::fs::write(&dme, r##"
/obj/actor
    icon = 'actor.dmi'
    icon_state = "idle"
/world/New()
    ..()
    var/obj/actor/A = new()
    A.tag = "actor"
    A.filters += filter(type = "drop_shadow", name = "q\"\\line\n\t", color = "#112233", size = 1.5, x = 0, y = 2)
    A.filters += filter(type = "rays", name = "sun", color = "#ffaa00", size = 16, density = 10)
"##).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let actor = vm.tags["actor"];

        // Attach a matrix with near-zero trig epsilon on the first filter and animate it.
        let filter_ids: Vec<ObjId> = match vm.obj(actor).unwrap().vars.get_sym(sym::FILTERS) {
            Some(Value::List(l)) => l.borrow().items.iter().filter_map(Value::as_ref).collect(),
            _ => panic!("expected filters list"),
        };
        let tr_sym = vm.intern("transform");
        let eps_mat = vm.new_matrix([-1.0, 1.2246468e-16, -0.0, -1.2246468e-16, -1.0, 0.0]).unwrap();
        vm.gc_assign_own_sym(filter_ids[0], tr_sym, eps_mat);
        vm.ext.animations.insert(filter_ids[0], vec![AnimTrack {
            parallel: false,
            start: 10.0,
            loops: 1,
            steps: vec![AnimStep {
                time: 2.0,
                easing: 0,
                vars: vec![("size", json!(1.5_f32), json!(0.1_f32))],
            }],
        }].into());

        // Attach two actor animation tracks: one default non-parallel linear, one parallel cubic easing.
        vm.time = 10.0;
        vm.ext.animations.insert(actor, vec![
            AnimTrack {
                parallel: false,
                start: 10.0,
                loops: 1,
                steps: vec![AnimStep {
                    time: 2.0,
                    easing: 0,
                    vars: vec![
                        ("tr", json!([1.0_f32, 0.0_f32, 0.0_f32, 0.0_f32, 1.0_f32, 0.0_f32]),
                               json!([-1.0_f32, 1.2246468e-16_f32, -0.0_f32, -1.2246468e-16_f32, -1.0_f32, 5e-7_f32])),
                        ("x", json!(0.0_f32), json!(12.0_f32)),
                    ],
                }],
            },
            AnimTrack {
                parallel: true,
                start: 10.5,
                loops: -1,
                steps: vec![AnimStep {
                    time: 1.5,
                    easing: 3,
                    vars: vec![("a", json!(255.0_f32), json!(100.0_f32))],
                }],
            },
        ].into());

        let raw = vm.appearance_json_str(&Value::Ref(actor), None, 0).unwrap();
        // Default fields `"parallel":false` and `"e":0` must be omitted; `"l"` must remain present.
        assert!(!raw.contains("\"parallel\":false"), "parallel:false must be omitted: {raw}");
        assert!(!raw.contains("\"e\":0"), "e:0 must be omitted: {raw}");
        assert!(!raw.contains("e-16"), "near-zero trig epsilons must be snapped to 0: {raw}");
        assert!(!raw.contains("0.10000000149"), "f32->f64 noise must be stripped: {raw}");
        assert!(raw.contains("\"parallel\":true"), "parallel:true must be emitted: {raw}");
        assert!(raw.contains("\"e\":3"), "non-zero easing must be emitted: {raw}");
        assert!(raw.contains("\"l\":1"), "loop count l must always be emitted for web parity: {raw}");
        assert!(raw.contains("[-1,0,0,0,-1,0]"), "snapped 180-deg matrix must be compact: {raw}");

        // Must parse as valid RFC 8259 JSON with properly escaped filter name.
        let parsed: Json = serde_json::from_str(&raw).expect("valid RFC 8259 JSON");
        let filters = parsed["filters"].as_array().unwrap();
        assert_eq!(filters.len(), 2);
        assert_eq!(filters[0]["name"], "q\"\\line\n\t");
        assert_eq!(filters[0]["transform"], json!([-1, 0, 0, 0, -1, 0]));
        assert_eq!(filters[0]["an"][0]["st"][0]["v"][0], json!(["size", 1.5, 0.1]));
        assert_eq!(filters[1]["color"], "#ffaa00");

        let an = parsed["an"].as_array().unwrap();
        assert_eq!(an.len(), 2);
        assert!(an[0].get("parallel").is_none());
        assert_eq!(an[0]["l"], 1);
        assert!(an[0]["st"][0].get("e").is_none());
        assert_eq!(an[0]["st"][0]["v"][0], json!(["tr", [1, 0, 0, 0, 1, 0], [-1, 0, 0, 0, -1, 0]]));
        assert_eq!(an[1]["parallel"], true);
        assert_eq!(an[1]["l"], -1);
        assert_eq!(an[1]["st"][0]["e"], 3);

        // Verify alpha scaling helper streams scaled alpha cleanly.
        let mut scaled_out = String::new();
        assert!(vm.write_anim_tracks_json(&mut scaled_out, actor, 10.0, Some(0.5)));
        let scaled: Json = serde_json::from_str(&scaled_out).unwrap();
        assert_eq!(scaled[1]["st"][0]["v"][0], json!(["a", 127.5, 50]));

        // Verify DMRB binary_view round-trips compact `an` & `filters` cleanly.
        let bin = app_from_json(&parsed).unwrap();
        let back = app_to_json(&bin);
        assert_eq!(back["an"], parsed["an"]);
        assert_eq!(back["filters"], parsed["filters"]);
    }

    #[test]
    fn transform_epsilon_snapping_omits_near_identity_and_cleans_trig_noise() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("tr_epsilon.dme");
        std::fs::write(&dme, r#"
/obj/spinner
    icon = 'spin.dmi'
    icon_state = "s"
/world/New()
    ..()
    var/obj/spinner/A = new()
    A.tag = "rot180"
    var/obj/spinner/B = new()
    B.tag = "near_id"
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let rot180 = vm.tags["rot180"];
        let m180 = vm.new_matrix([-1.0, 1.2246468e-16, -0.0, -1.2246468e-16, -1.0, 5e-7]).unwrap();
        vm.set_var(&Value::Ref(rot180), "transform", m180).unwrap();
        let raw180 = vm.appearance_json_str(&Value::Ref(rot180), None, 0).unwrap();
        assert!(raw180.contains("\"tr\":[-1,0,0,0,-1,0]"), "expected snapped compact matrix, got: {raw180}");

        let near_id = vm.tags["near_id"];
        let mid = vm.new_matrix([1.0, 1.2246468e-16, -0.0, -1.2246468e-16, 1.0, -5e-7]).unwrap();
        vm.set_var(&Value::Ref(near_id), "transform", mid).unwrap();
        let raw_id = vm.appearance_json_str(&Value::Ref(near_id), None, 0).unwrap();
        assert!(!raw_id.contains("\"tr\""), "near-identity matrix must omit tr: {raw_id}");
    }

    #[test]
    fn appearance_cache_sweep_reclaims_dead_entries_preserves_live_identity_and_gc_integrity() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("app_cache_sweep.dme");
        std::fs::write(&dme, r##"
/obj/holder
    icon = 'a.dmi'
    icon_state = "base"
/world/New()
    ..()
    var/obj/holder/Live1 = new()
    Live1.tag = "live1"
    var/obj/holder/Live2 = new()
    Live2.tag = "live2"
    var/mutable_appearance/kept = new()
    kept.icon = 'a.dmi'
    kept.icon_state = "kept"
    var/mutable_appearance/kept_child = new()
    kept_child.icon = 'a.dmi'
    kept_child.icon_state = "kept_child"
    kept.overlays += kept_child
    Live1.overlays += kept
    Live2.overlays += kept

    // Generate 120 transient dynamic nested appearances with filters + transforms, then drop them.
    var/obj/holder/Temp = new()
    for(var/i = 1 to 120)
        var/mutable_appearance/child = new()
        child.icon = 'b.dmi'
        child.icon_state = "child_[i]"
        child.pixel_x = i
        var/mutable_appearance/parent = new()
        parent.icon = 'b.dmi'
        parent.icon_state = "parent_[i]"
        parent.transform = matrix(1, 0, i, 0, 1, 0)
        parent.filters += filter(type = "outline", size = 1, color = "#ff0000")
        parent.overlays += child
        Temp.overlays = list(parent)
    Temp.overlays = list()
    del(Temp)
"##).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.gc_verify_override = Some((1, true));
        vm.boot(&[]).unwrap();
        vm.collect_garbage().unwrap();

        let live1 = vm.tags["live1"];
        let live2 = vm.tags["live2"];
        let live1_ov_id = match vm.get_var(&Value::Ref(live1), "overlays").unwrap() {
            Value::List(l) => l.borrow().items[0].as_ref().unwrap(),
            _ => panic!("expected overlays list"),
        };
        let live2_ov_id = match vm.get_var(&Value::Ref(live2), "overlays").unwrap() {
            Value::List(l) => l.borrow().items[0].as_ref().unwrap(),
            _ => panic!("expected overlays list"),
        };
        assert_eq!(live1_ov_id, live2_ov_id, "identical live appearances must share ObjId");

        let before = vm.appearance_cache.len();
        assert!(before >= 240, "expected >= 240 interned appearances before sweep, got {before}");

        // Lower watermark artificially to exercise `maybe_sweep_appearance_cache` trigger too.
        vm.appearance_cache_sweep_at = 100;
        let swept = vm.maybe_sweep_appearance_cache();
        assert!(swept >= 238, "expected dead parent+child appearances to be swept, got {swept}");
        assert!(vm.appearance_cache.len() <= 10, "only live appearances should remain, got {}", vm.appearance_cache.len());
        assert_eq!(vm.appearance_cache_sweep_at, APPEARANCE_CACHE_HIGH_WATER);

        // Drain newly freed child /dm_filter and /matrix objects with fatal GC drift verification active!
        vm.collect_garbage().unwrap();

        // Live appearances & their nested children must remain intact and still intern identically.
        assert!(vm.obj(live1_ov_id).is_some(), "live interned appearance must survive sweep");
        let app1 = vm.to_appearance(&Value::Ref(live1)).unwrap().as_ref().expect("live1 appearance");
        let app2 = vm.to_appearance(&Value::Ref(live2)).unwrap().as_ref().expect("live2 appearance");
        assert_eq!(app1, app2, "identical live objects must still intern to identical appearance ObjId");
        let live_json = vm.appearance_json(&Value::Ref(live1), None, 0).unwrap();
        assert_eq!(live_json["o"][0]["s"], "kept");
        assert_eq!(live_json["o"][0]["o"][0]["s"], "kept_child");
    }

    #[test]
    fn vis_contents_multiz_openspace_serializes_multitile_movable_only_on_anchor_turf() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("bsa_openspace.dme");
        std::fs::write(
            &dme,
            r#"
/turf/floor
    icon = 'floor.dmi'
    icon_state = "steel"
/turf/openspace
    icon = 'space.dmi'
    icon_state = "open"
/obj/machinery/bsa/full
    icon = 'bsa.dmi'
    icon_state = "cannon"
    bound_width = 96
    bound_x = -32
/world
    maxx = 6
    maxy = 5
    maxz = 2
/world/New()
    ..()
    for(var/x = 2 to 5)
        var/turf/below = new /turf/floor(locate(x, 3, 1))
        var/turf/above = new /turf/openspace(locate(x, 3, 2))
        above.vis_contents += below
    var/obj/machinery/bsa/full/B = new(locate(3, 3, 1))
    B.tag = "bsa"
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let bsa = vm.tags["bsa"];
        let t2_z1 = *vm.grid.get(&(2, 3, 1)).unwrap();
        let t3_z1 = *vm.grid.get(&(3, 3, 1)).unwrap();
        let t4_z1 = *vm.grid.get(&(4, 3, 1)).unwrap();
        assert_eq!(vm.obj(bsa).unwrap().loc, Some(t3_z1));
        // Confirm multi-tile bound_locs actually populates both neighbor z=1 turfs' contents.
        assert!(vm.obj(t2_z1).unwrap().contents.iter().any(|id| id == bsa));
        assert!(vm.obj(t3_z1).unwrap().contents.iter().any(|id| id == bsa));
        assert!(vm.obj(t4_z1).unwrap().contents.iter().any(|id| id == bsa));

        let count_bsa = |vm: &mut Vm, x: i32| -> usize {
            let above = *vm.grid.get(&(x, 3, 2)).unwrap();
            let json = vm.appearance_json(&Value::Ref(above), None, 0).unwrap();
            json["o"]
                .as_array()
                .map_or(0, |arr| arr.iter().filter(|c| c["i"] == "bsa.dmi" && c["s"] == "cannon").count())
        };
        assert_eq!(count_bsa(&mut vm, 2), 0, "left overlapped openspace turf must not duplicate BSA");
        assert_eq!(count_bsa(&mut vm, 3), 1, "anchor openspace turf must serialize BSA once");
        assert_eq!(count_bsa(&mut vm, 4), 0, "right overlapped openspace turf must not duplicate BSA");
    }

}
