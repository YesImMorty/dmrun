//! `OpenDreamShared` wire protocol codecs: interface/DMF, `ImmutableAppearance`
//! TLV + Deflate + content-addressed interner/GC, resources, chat, stat panels,
//! TGUI/browse, audio (with BYOND volume calibration), networked entity events
//! (appearances, verbs, mouse input, screen HUD), and per-player ECS scene diffing.
//!
//! Verified field-for-field against `OpenDreamProject/OpenDream` commit
//! `15761a85e0a32943d79dd54337500de99b1e6ccc` and
//! `tools/ss14-client-pack/schema/opendream_299.2.2.json`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::sync::Arc;

use anyhow::{bail, Context, Result};
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use uuid::Uuid;

use crate::bitbuf::{BitReader, BitWriter};
use crate::netser::{MappedStrings, NetSerReader, NetSerWriter};
use crate::robust::{
    expect_msg_id, ChunkDatum, ComponentChange, ComponentState, EntityState, EyeComponentState,
    GameState, MapComponentState, MapGridComponentDeltaState, MapGridComponentState,
    MetaDataComponentState, MsgEntity, SessionState, SessionStatus, Tile,
    TransformComponentDeltaState, TransformComponentState, DEFAULT_CHUNK_SIZE,
};
pub use crate::robust::{
    sight_flags, DmiSpriteComponentState, DreamMobSightComponentState,
    DreamParticlesComponentState, GeneratorDistribution, GeneratorNum, HorizontalAnchor,
    ParticleData, ParticleVectorGenerator, ScreenLocation, VerticalAnchor,
};
use crate::schema::ProtocolSchema;

/// Maximum viewport dimension enforced by `OpenDreamClient`'s `DreamInterfaceManager`.
pub const MAX_VIEW_DIMENSION: i32 = 45;

/// Standard 9 hidden BYOND directional movement verbs expected by OpenDreamClient macros.
pub const STANDARD_MOVEMENT_VERBS: [&str; 9] = [
    ".north",
    ".south",
    ".east",
    ".west",
    ".northeast",
    ".southeast",
    ".northwest",
    ".southwest",
    ".center",
];

/// Identity 5×4 BYOND color matrix (`ColorMatrix.Identity`).
pub const IDENTITY_COLOR_MATRIX: [f32; 20] = [
    1.0, 0.0, 0.0, 0.0, // row 1
    0.0, 1.0, 0.0, 0.0, // row 2
    0.0, 0.0, 1.0, 0.0, // row 3
    0.0, 0.0, 0.0, 1.0, // row 4
    0.0, 0.0, 0.0, 0.0, // row 5 (offset)
];

/// Identity 2D affine transform `[a, d, b, e, c, f]` (`MutableAppearance.Default.Transform`).
pub const IDENTITY_TRANSFORM: [f32; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `OpenDreamShared.Dream.DreamValueType` bitflags.
pub mod dream_value_type {
    pub const ANYTHING: i32 = 0x0;
    pub const NULL: i32 = 0x1;
    pub const TEXT: i32 = 0x2;
    pub const OBJ: i32 = 0x4;
    pub const MOB: i32 = 0x8;
    pub const TURF: i32 = 0x10;
    pub const NUM: i32 = 0x20;
    pub const MESSAGE: i32 = 0x40;
    pub const AREA: i32 = 0x80;
    pub const COLOR: i32 = 0x100;
    pub const FILE: i32 = 0x200;
    pub const COMMAND_TEXT: i32 = 0x400;
    pub const SOUND: i32 = 0x800;
    pub const ICON: i32 = 0x1000;
    pub const ALL_ATOM_TYPES: i32 = OBJ | MOB | TURF | AREA;
}

// ============================================================================
// Interface, Client Info & DMF Skin Adapter
// ============================================================================

/// Cleans BYOND `.dmf` skin source so `OpenDreamShared.Interface.DMF.DMFLexer`
/// and `DMFParser` parse it cleanly:
/// - Strips UTF-8 BOM (`\u{FEFF}`).
/// - Normalizes CRLF/CR newlines to `\n`.
/// - Strips full-line `//` and `#` comments and leading/trailing blank lines
///   (OpenDream's `DMFParser.Interface()` fails if leading blank lines precede
///   the first `window`/`macro`/`menu` block).
/// - Strips `inner-background-color = ...` property lines (unknown on OpenDream's
///   `ControlDescriptorBrowser`).
/// - Sanitizes escape sequences inside quoted strings (`DMFLexer` only allows
///   `\"`, `\\`, `\t`, `\n`; converts `\'` -> `'` and strips unsupported backslashes).
/// - Strips non-ASCII characters outside quoted strings (`DMFLexer` emits an
///   error token on `!char.IsAscii(c)`).
///
/// Returns an empty string if the input contains no DMF declarations (in which
/// case [`MsgLoadInterface::from_dmf`] sends `None` so OpenDreamClient falls
/// back to its built-in default interface).
pub fn adapt_dmf_for_opendream(dmf: &str) -> String {
    let stripped = dmf.strip_prefix('\u{FEFF}').unwrap_or(dmf);
    let normalized = stripped.replace("\r\n", "\n").replace('\r', "\n");

    let mut out_lines: Vec<String> = Vec::new();
    for raw_line in normalized.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with('#') {
            // Preserve internal blank lines only after we have emitted content.
            if trimmed.is_empty() && !out_lines.is_empty() {
                out_lines.push(String::new());
            }
            continue;
        }
        if is_unsupported_dmf_property_line(trimmed) {
            continue;
        }
        out_lines.push(sanitize_dmf_line(raw_line));
    }

    while out_lines.last().is_some_and(|l| l.is_empty()) {
        out_lines.pop();
    }

    if out_lines.is_empty() {
        String::new()
    } else {
        out_lines.join("\n") + "\n"
    }
}

fn is_unsupported_dmf_property_line(trimmed: &str) -> bool {
    let Some((key, _)) = trimmed.split_once('=') else {
        return false;
    };
    key.trim().eq_ignore_ascii_case("inner-background-color")
}

fn sanitize_dmf_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    let mut quote: Option<char> = None;

    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            if c == '\\' {
                if let Some(&next) = chars.peek() {
                    chars.next();
                    match next {
                        '"' | '\\' | 't' | 'n' => {
                            out.push('\\');
                            out.push(next);
                        }
                        '\'' => out.push('\''),
                        'r' => {}
                        other => out.push(other),
                    }
                }
            } else {
                if c == q {
                    quote = None;
                }
                out.push(c);
            }
        } else {
            if c == '"' || c == '\'' {
                quote = Some(c);
                out.push(c);
            } else if c.is_ascii() {
                out.push(c);
            }
        }
    }
    out
}

/// `MsgLoadInterface` — sends optional `.dmf` source (no pad bits after `has_dmf`!).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MsgLoadInterface {
    pub interface_text: Option<String>,
}

impl MsgLoadInterface {
    /// Adapts a raw DMF string via [`adapt_dmf_for_opendream`], falling back to
    /// `None` (OpenDreamClient default skin) if empty.
    pub fn from_dmf(dmf: Option<&str>) -> Self {
        let adapted = dmf
            .map(adapt_dmf_for_opendream)
            .filter(|s| !s.trim().is_empty());
        Self {
            interface_text: adapted,
        }
    }

    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgLoadInterface")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        match &self.interface_text {
            None => w.write_bool(false),
            Some(dmf) => {
                w.write_bool(true);
                w.write_string(dmf);
            }
        }
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgLoadInterface")?;
        let mut r = expect_msg_id(buf, id, "MsgLoadInterface")?;
        let has_interface = r.read_bool()?;
        let interface_text = if has_interface {
            Some(r.read_string()?)
        } else {
            None
        };
        Ok(Self { interface_text })
    }
}

/// `MsgAckLoadInterface` — client acknowledgment after loading DMF interface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MsgAckLoadInterface;

impl MsgAckLoadInterface {
    pub fn encode(schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgAckLoadInterface")?;
        Ok(vec![id])
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgAckLoadInterface")?;
        let _ = expect_msg_id(buf, id, "MsgAckLoadInterface")?;
        Ok(Self)
    }
}

/// `MsgUpdateClientInfo` — icon size, view range (clamped `<= 45×45`), popup menus, cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MsgUpdateClientInfo {
    pub icon_size: i32,
    pub view_x: i32,
    pub view_y: i32,
    pub show_popup_menus: bool,
    pub cursor_resource: i32,
}

impl MsgUpdateClientInfo {
    pub fn new(icon_size: i32, view_x: i32, view_y: i32) -> Self {
        Self {
            icon_size,
            view_x: view_x.clamp(1, MAX_VIEW_DIMENSION),
            view_y: view_y.clamp(1, MAX_VIEW_DIMENSION),
            show_popup_menus: true,
            cursor_resource: 0,
        }
    }

    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgUpdateClientInfo")?;
        let mut w = BitWriter::with_capacity_bytes(20);
        w.write_u8(id);
        w.write_i32(self.icon_size);
        w.write_i32(self.view_x.clamp(1, MAX_VIEW_DIMENSION));
        w.write_i32(self.view_y.clamp(1, MAX_VIEW_DIMENSION));
        w.write_bool(self.show_popup_menus);
        w.write_i32(self.cursor_resource);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgUpdateClientInfo")?;
        let mut r = expect_msg_id(buf, id, "MsgUpdateClientInfo")?;
        let icon_size = r.read_i32()?;
        let view_x = r.read_i32()?;
        let view_y = r.read_i32()?;
        let show_popup_menus = r.read_bool()?;
        let cursor_resource = r.read_i32()?;
        Ok(Self {
            icon_size,
            view_x,
            view_y,
            show_popup_menus,
            cursor_resource,
        })
    }
}

// ============================================================================
// ImmutableAppearance TLV Codec + Deflate + Content-Addressed Interner & GC
// ============================================================================

/// Exact `OpenDreamShared.Dream.IconAppearanceProperty` TLV tag bytes (`0..=38`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum IconAppearanceProperty {
    Name = 0,
    Desc = 1,
    Icon = 2,
    IconState = 3,
    Direction = 4,
    DoesntInheritDirection = 5,
    PixelOffset = 6,
    PixelOffset2 = 7,
    Color = 8,
    Alpha = 9,
    GlideSize = 10,
    ColorMatrix = 11,
    Layer = 12,
    Plane = 13,
    BlendMode = 14,
    AppearanceFlags = 15,
    VisFlags = 16,
    Invisibility = 17,
    Opacity = 18,
    Override = 19,
    RenderSource = 20,
    RenderTarget = 21,
    MouseOpacity = 22,
    Overlays = 23,
    Underlays = 24,
    VisContents = 25,
    Filters = 26,
    Verbs = 27,
    Transform = 28,
    Maptext = 29,
    MaptextSize = 30,
    MaptextOffset = 31,
    EnabledMouseEvents = 32,
    MouseDragPointer = 33,
    MouseDropZone = 34,
    MouseOverPointer = 35,
    MouseDropPointer = 36,
    Id = 37,
    End = 38,
}

impl IconAppearanceProperty {
    pub fn from_u8(v: u8) -> Result<Self> {
        Ok(match v {
            0 => Self::Name,
            1 => Self::Desc,
            2 => Self::Icon,
            3 => Self::IconState,
            4 => Self::Direction,
            5 => Self::DoesntInheritDirection,
            6 => Self::PixelOffset,
            7 => Self::PixelOffset2,
            8 => Self::Color,
            9 => Self::Alpha,
            10 => Self::GlideSize,
            11 => Self::ColorMatrix,
            12 => Self::Layer,
            13 => Self::Plane,
            14 => Self::BlendMode,
            15 => Self::AppearanceFlags,
            16 => Self::VisFlags,
            17 => Self::Invisibility,
            18 => Self::Opacity,
            19 => Self::Override,
            20 => Self::RenderSource,
            21 => Self::RenderTarget,
            22 => Self::MouseOpacity,
            23 => Self::Overlays,
            24 => Self::Underlays,
            25 => Self::VisContents,
            26 => Self::Filters,
            27 => Self::Verbs,
            28 => Self::Transform,
            29 => Self::Maptext,
            30 => Self::MaptextSize,
            31 => Self::MaptextOffset,
            32 => Self::EnabledMouseEvents,
            33 => Self::MouseDragPointer,
            34 => Self::MouseDropZone,
            35 => Self::MouseOverPointer,
            36 => Self::MouseDropPointer,
            37 => Self::Id,
            38 => Self::End,
            _ => bail!("invalid IconAppearanceProperty tag {v}"),
        })
    }
}

/// Pure-Rust representation of `OpenDreamShared.Dream.ImmutableAppearance`.
///
/// [`Default`] matches `MutableAppearance.Default` field-for-field so default
/// properties are elided identically to `ImmutableAppearance.WriteToBuffer`.
#[derive(Clone, Debug, PartialEq)]
pub struct DreamAppearance {
    pub name: String,
    pub desc: Option<String>,
    pub icon: Option<i32>,
    pub icon_state: Option<String>,
    pub direction: u8,
    pub inherits_direction: bool,
    pub pixel_offset: (i32, i32),
    pub pixel_offset2: (i32, i32),
    pub color: [u8; 4],
    pub alpha: u8,
    pub glide_size: f32,
    pub color_matrix: [f32; 20],
    pub layer: f32,
    pub plane: i32,
    pub blend_mode: u8,
    pub appearance_flags: i32,
    pub vis_flags: u8,
    pub invisibility: i8,
    pub opacity: bool,
    pub override_flag: bool,
    pub render_source: Option<String>,
    pub render_target: Option<String>,
    pub mouse_opacity: u8,
    pub overlays: Vec<u32>,
    pub underlays: Vec<u32>,
    pub vis_contents: Vec<i32>,
    /// Pre-serialized `NetSerializer` `DreamFilter` blobs.
    pub filters: Vec<Vec<u8>>,
    pub verbs: Vec<i32>,
    pub transform: [f32; 6],
    pub maptext: Option<String>,
    pub maptext_size: (i32, i32),
    pub maptext_offset: (i32, i32),
    pub enabled_mouse_events: u8,
    pub mouse_drag_pointer: i32,
    pub mouse_drop_zone: bool,
    pub mouse_over_pointer: i32,
    pub mouse_drop_pointer: i32,
}

impl Default for DreamAppearance {
    fn default() -> Self {
        Self {
            name: String::new(),
            desc: Some(String::new()),
            icon: None,
            icon_state: None,
            direction: 2, // AtomDirection.South
            inherits_direction: true,
            pixel_offset: (0, 0),
            pixel_offset2: (0, 0),
            color: [255, 255, 255, 255],
            alpha: 255,
            glide_size: 0.0,
            color_matrix: IDENTITY_COLOR_MATRIX,
            layer: -1.0,
            plane: -32767,
            blend_mode: 0, // BlendMode.Default
            appearance_flags: 0,
            vis_flags: 0,
            invisibility: 0,
            opacity: false,
            override_flag: false,
            render_source: None,
            render_target: None,
            mouse_opacity: 1, // MouseOpacity.PixelOpaque
            overlays: Vec::new(),
            underlays: Vec::new(),
            vis_contents: Vec::new(),
            filters: Vec::new(),
            verbs: Vec::new(),
            transform: IDENTITY_TRANSFORM,
            maptext: None,
            maptext_size: (32, 32),
            maptext_offset: (0, 0),
            enabled_mouse_events: 0,
            mouse_drag_pointer: 0,
            mouse_drop_zone: false,
            mouse_over_pointer: 0,
            mouse_drop_pointer: 0,
        }
    }
}

impl DreamAppearance {
    /// Encodes this appearance into a Lidgren `BitWriter` matching
    /// `ImmutableAppearance.WriteToBuffer` bit-for-bit (including 1-bit Lidgren
    /// booleans for `Opacity` and `Override`).
    pub fn write_tlv(&self, id: u32, w: &mut BitWriter) {
        w.write_u8(IconAppearanceProperty::Id as u8);
        w.write_varuint32(id);
        self.write_tlv_fields_without_id(w);
        w.write_u8(IconAppearanceProperty::End as u8);
    }

    /// Encodes only the property fields (excluding leading `Id` and trailing `End`)
    /// into a fresh `BitWriter`, returning `(bytes, exact_bit_len)`.
    pub fn encode_tlv_fields(&self) -> (Vec<u8>, usize) {
        let mut w = BitWriter::with_capacity_bytes(32);
        self.write_tlv_fields_without_id(&mut w);
        let bit_len = w.bit_len();
        (w.into_bytes(), bit_len)
    }

    /// Canonical TLV byte signature (excluding `Id`) used for content-addressed deduplication.
    pub fn canonical_key(&self) -> Vec<u8> {
        self.encode_tlv_fields().0
    }

    fn write_tlv_fields_without_id(&self, w: &mut BitWriter) {
        if !self.name.is_empty() {
            w.write_u8(IconAppearanceProperty::Name as u8);
            w.write_string(&self.name);
        }
        if let Some(desc) = &self.desc {
            if !desc.is_empty() {
                w.write_u8(IconAppearanceProperty::Desc as u8);
                w.write_string(desc);
            }
        }
        if let Some(icon) = self.icon {
            w.write_u8(IconAppearanceProperty::Icon as u8);
            w.write_varint32(icon);
        }
        if let Some(state) = &self.icon_state {
            w.write_u8(IconAppearanceProperty::IconState as u8);
            w.write_string(state);
        }
        if self.direction != 2 {
            w.write_u8(IconAppearanceProperty::Direction as u8);
            w.write_u8(self.direction);
        }
        if !self.inherits_direction {
            w.write_u8(IconAppearanceProperty::DoesntInheritDirection as u8);
        }
        if self.pixel_offset != (0, 0) {
            w.write_u8(IconAppearanceProperty::PixelOffset as u8);
            w.write_varint32(self.pixel_offset.0);
            w.write_varint32(self.pixel_offset.1);
        }
        if self.pixel_offset2 != (0, 0) {
            w.write_u8(IconAppearanceProperty::PixelOffset2 as u8);
            w.write_varint32(self.pixel_offset2.0);
            w.write_varint32(self.pixel_offset2.1);
        }
        if self.color != [255, 255, 255, 255] {
            w.write_u8(IconAppearanceProperty::Color as u8);
            w.write_u8(self.color[0]);
            w.write_u8(self.color[1]);
            w.write_u8(self.color[2]);
            w.write_u8(self.color[3]);
        }
        if self.alpha != 255 {
            w.write_u8(IconAppearanceProperty::Alpha as u8);
            w.write_u8(self.alpha);
        }
        if self.glide_size.to_bits() != 0.0f32.to_bits() {
            w.write_u8(IconAppearanceProperty::GlideSize as u8);
            w.write_f32(self.glide_size);
        }
        if !f32_slice_bits_eq(&self.color_matrix, &IDENTITY_COLOR_MATRIX) {
            w.write_u8(IconAppearanceProperty::ColorMatrix as u8);
            for &v in &self.color_matrix {
                w.write_f32(v);
            }
        }
        if self.layer.to_bits() != (-1.0f32).to_bits() {
            w.write_u8(IconAppearanceProperty::Layer as u8);
            w.write_f32(self.layer);
        }
        if self.plane != -32767 {
            w.write_u8(IconAppearanceProperty::Plane as u8);
            w.write_varint32(self.plane);
        }
        if self.blend_mode != 0 {
            w.write_u8(IconAppearanceProperty::BlendMode as u8);
            w.write_u8(self.blend_mode);
        }
        if self.appearance_flags != 0 {
            w.write_u8(IconAppearanceProperty::AppearanceFlags as u8);
            w.write_i32(self.appearance_flags);
        }
        if self.vis_flags != 0 {
            w.write_u8(IconAppearanceProperty::VisFlags as u8);
            w.write_u8(self.vis_flags);
        }
        if self.invisibility != 0 {
            w.write_u8(IconAppearanceProperty::Invisibility as u8);
            w.write_i8(self.invisibility);
        }
        if self.opacity {
            w.write_u8(IconAppearanceProperty::Opacity as u8);
            w.write_bool(true); // 1-bit Lidgren bool!
        }
        if self.override_flag {
            w.write_u8(IconAppearanceProperty::Override as u8);
            w.write_bool(true); // 1-bit Lidgren bool!
        }
        if let Some(rs) = &self.render_source {
            if !rs.trim().is_empty() {
                w.write_u8(IconAppearanceProperty::RenderSource as u8);
                w.write_string(rs);
            }
        }
        if let Some(rt) = &self.render_target {
            if !rt.trim().is_empty() {
                w.write_u8(IconAppearanceProperty::RenderTarget as u8);
                w.write_string(rt);
            }
        }
        if self.mouse_opacity != 1 {
            w.write_u8(IconAppearanceProperty::MouseOpacity as u8);
            w.write_u8(self.mouse_opacity);
        }
        if !self.overlays.is_empty() {
            w.write_u8(IconAppearanceProperty::Overlays as u8);
            w.write_varint32(self.overlays.len() as i32);
            for &ov in &self.overlays {
                w.write_varuint32(ov);
            }
        }
        if !self.underlays.is_empty() {
            w.write_u8(IconAppearanceProperty::Underlays as u8);
            w.write_varint32(self.underlays.len() as i32);
            for &ul in &self.underlays {
                w.write_varuint32(ul);
            }
        }
        if !self.vis_contents.is_empty() {
            w.write_u8(IconAppearanceProperty::VisContents as u8);
            w.write_varint32(self.vis_contents.len() as i32);
            for &vc in &self.vis_contents {
                w.write_i32(vc);
            }
        }
        if !self.filters.is_empty() {
            w.write_u8(IconAppearanceProperty::Filters as u8);
            w.write_i32(self.filters.len() as i32);
            for f in &self.filters {
                w.write_varint32(f.len() as i32);
                w.write_bytes(f);
            }
        }
        if !self.verbs.is_empty() {
            w.write_u8(IconAppearanceProperty::Verbs as u8);
            w.write_varint32(self.verbs.len() as i32);
            for &v in &self.verbs {
                w.write_varint32(v);
            }
        }
        if !f32_slice_bits_eq(&self.transform, &IDENTITY_TRANSFORM) {
            w.write_u8(IconAppearanceProperty::Transform as u8);
            for &v in &self.transform {
                w.write_f32(v);
            }
        }
        if let Some(mt) = &self.maptext {
            if !mt.is_empty() {
                w.write_u8(IconAppearanceProperty::Maptext as u8);
                w.write_string(mt);
            }
        }
        if self.maptext_offset != (0, 0) {
            w.write_u8(IconAppearanceProperty::MaptextOffset as u8);
            w.write_varint32(self.maptext_offset.0);
            w.write_varint32(self.maptext_offset.1);
        }
        if self.maptext_size != (32, 32) {
            w.write_u8(IconAppearanceProperty::MaptextSize as u8);
            w.write_varint32(self.maptext_size.0);
            w.write_varint32(self.maptext_size.1);
        }
        if self.enabled_mouse_events != 0 {
            w.write_u8(IconAppearanceProperty::EnabledMouseEvents as u8);
            w.write_u8(self.enabled_mouse_events);
        }
        if self.mouse_drag_pointer != 0 {
            w.write_u8(IconAppearanceProperty::MouseDragPointer as u8);
            w.write_varint32(self.mouse_drag_pointer);
        }
        if self.mouse_drop_zone {
            w.write_u8(IconAppearanceProperty::MouseDropZone as u8);
        }
        if self.mouse_over_pointer != 0 {
            w.write_u8(IconAppearanceProperty::MouseOverPointer as u8);
            w.write_varint32(self.mouse_over_pointer);
        }
        if self.mouse_drop_pointer != 0 {
            w.write_u8(IconAppearanceProperty::MouseDropPointer as u8);
            w.write_varint32(self.mouse_drop_pointer);
        }
    }

    /// Decodes a single `ImmutableAppearance` TLV record from a Lidgren `BitReader`.
    pub fn read_tlv(r: &mut BitReader<'_>) -> Result<(u32, Self)> {
        let mut app = Self::default();
        let mut id: Option<u32> = None;

        loop {
            let prop = IconAppearanceProperty::from_u8(r.read_u8()?)?;
            match prop {
                IconAppearanceProperty::End => break,
                IconAppearanceProperty::Id => id = Some(r.read_varuint32()?),
                IconAppearanceProperty::Name => app.name = r.read_string()?,
                IconAppearanceProperty::Desc => app.desc = Some(r.read_string()?),
                IconAppearanceProperty::Icon => app.icon = Some(r.read_varint32()?),
                IconAppearanceProperty::IconState => app.icon_state = Some(r.read_string()?),
                IconAppearanceProperty::Direction => app.direction = r.read_u8()?,
                IconAppearanceProperty::DoesntInheritDirection => app.inherits_direction = false,
                IconAppearanceProperty::PixelOffset => {
                    app.pixel_offset = (r.read_varint32()?, r.read_varint32()?);
                }
                IconAppearanceProperty::PixelOffset2 => {
                    app.pixel_offset2 = (r.read_varint32()?, r.read_varint32()?);
                }
                IconAppearanceProperty::Color => {
                    app.color = [r.read_u8()?, r.read_u8()?, r.read_u8()?, r.read_u8()?];
                }
                IconAppearanceProperty::Alpha => app.alpha = r.read_u8()?,
                IconAppearanceProperty::GlideSize => app.glide_size = r.read_f32()?,
                IconAppearanceProperty::ColorMatrix => {
                    for slot in &mut app.color_matrix {
                        *slot = r.read_f32()?;
                    }
                }
                IconAppearanceProperty::Layer => app.layer = r.read_f32()?,
                IconAppearanceProperty::Plane => app.plane = r.read_varint32()?,
                IconAppearanceProperty::BlendMode => app.blend_mode = r.read_u8()?,
                IconAppearanceProperty::AppearanceFlags => app.appearance_flags = r.read_i32()?,
                IconAppearanceProperty::VisFlags => app.vis_flags = r.read_u8()?,
                IconAppearanceProperty::Invisibility => app.invisibility = r.read_i8()?,
                IconAppearanceProperty::Opacity => app.opacity = r.read_bool()?,
                IconAppearanceProperty::Override => app.override_flag = r.read_bool()?,
                IconAppearanceProperty::RenderSource => app.render_source = Some(r.read_string()?),
                IconAppearanceProperty::RenderTarget => app.render_target = Some(r.read_string()?),
                IconAppearanceProperty::MouseOpacity => app.mouse_opacity = r.read_u8()?,
                IconAppearanceProperty::Overlays => {
                    let count = r.read_varint32()?;
                    if !(0..=65_536).contains(&count) {
                        bail!("Overlays count {count} out of range");
                    }
                    let mut v =
                        Vec::with_capacity((count as usize).min(r.remaining_bits() / 8).min(1024));
                    for _ in 0..count {
                        v.push(r.read_varuint32()?);
                    }
                    app.overlays = v;
                }
                IconAppearanceProperty::Underlays => {
                    let count = r.read_varint32()?;
                    if !(0..=65_536).contains(&count) {
                        bail!("Underlays count {count} out of range");
                    }
                    let mut v =
                        Vec::with_capacity((count as usize).min(r.remaining_bits() / 8).min(1024));
                    for _ in 0..count {
                        v.push(r.read_varuint32()?);
                    }
                    app.underlays = v;
                }
                IconAppearanceProperty::VisContents => {
                    let count = r.read_varint32()?;
                    if !(0..=65_536).contains(&count) {
                        bail!("VisContents count {count} out of range");
                    }
                    let mut v =
                        Vec::with_capacity((count as usize).min(r.remaining_bits() / 32).min(1024));
                    for _ in 0..count {
                        v.push(r.read_i32()?);
                    }
                    app.vis_contents = v;
                }
                IconAppearanceProperty::Filters => {
                    let count = r.read_i32()?;
                    if !(0..=4096).contains(&count) {
                        bail!("Filters count {count} out of range");
                    }
                    let mut v =
                        Vec::with_capacity((count as usize).min(r.remaining_bits() / 8).min(1024));
                    for _ in 0..count {
                        let len = r.read_varint32()?;
                        if !(0..=1_048_576).contains(&len) {
                            bail!("Filter payload length {len} out of range");
                        }
                        v.push(r.read_bytes(len as usize)?);
                    }
                    app.filters = v;
                }
                IconAppearanceProperty::Verbs => {
                    let count = r.read_varint32()?;
                    if !(0..=65_536).contains(&count) {
                        bail!("Verbs count {count} out of range");
                    }
                    let mut v =
                        Vec::with_capacity((count as usize).min(r.remaining_bits() / 8).min(1024));
                    for _ in 0..count {
                        v.push(r.read_varint32()?);
                    }
                    app.verbs = v;
                }
                IconAppearanceProperty::Transform => {
                    for slot in &mut app.transform {
                        *slot = r.read_f32()?;
                    }
                }
                IconAppearanceProperty::Maptext => app.maptext = Some(r.read_string()?),
                IconAppearanceProperty::MaptextSize => {
                    app.maptext_size = (r.read_varint32()?, r.read_varint32()?);
                }
                IconAppearanceProperty::MaptextOffset => {
                    app.maptext_offset = (r.read_varint32()?, r.read_varint32()?);
                }
                IconAppearanceProperty::EnabledMouseEvents => app.enabled_mouse_events = r.read_u8()?,
                IconAppearanceProperty::MouseDragPointer => {
                    app.mouse_drag_pointer = r.read_varint32()?;
                }
                IconAppearanceProperty::MouseDropZone => app.mouse_drop_zone = true,
                IconAppearanceProperty::MouseOverPointer => {
                    app.mouse_over_pointer = r.read_varint32()?;
                }
                IconAppearanceProperty::MouseDropPointer => {
                    app.mouse_drop_pointer = r.read_varint32()?;
                }
            }
        }

        let Some(id) = id else {
            bail!("ImmutableAppearance TLV stream missing Id property");
        };
        Ok((id, app))
    }
}

#[inline]
fn f32_slice_bits_eq(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.to_bits() == y.to_bits())
}

/// Encodes a batch of pre-encoded TLV `(bytes, bit_len)` records with raw Deflate
/// matching `MsgAllAppearances.CompressAppearances` without re-encoding each
/// [`DreamAppearance`].
pub fn compress_preencoded_appearances<'a, I>(entries: I) -> Result<Vec<u8>>
where
    I: IntoIterator<Item = (&'a [u8], usize)>,
    I::IntoIter: ExactSizeIterator,
{
    let iter = entries.into_iter();
    let mut w = BitWriter::with_capacity_bytes(4 + iter.len() * 24);
    w.write_i32(iter.len() as i32);
    for (tlv_bytes, tlv_bit_len) in iter {
        w.write_bits_from(tlv_bytes, tlv_bit_len);
    }

    let raw = w.as_bytes();
    let mut enc = DeflateEncoder::new(Vec::with_capacity(raw.len() / 2 + 16), Compression::fast());
    enc.write_all(raw)
        .context("failed to Deflate-compress appearances")?;
    enc.finish().context("failed to finish Deflate appearances stream")
}

#[inline]
fn build_cached_tlv(id: u32, fields_bytes: &[u8], fields_bit_len: usize) -> (Vec<u8>, usize) {
    let mut w = BitWriter::with_capacity_bytes(7 + fields_bytes.len());
    w.write_u8(IconAppearanceProperty::Id as u8);
    w.write_varuint32(id);
    w.write_bits_from(fields_bytes, fields_bit_len);
    w.write_u8(IconAppearanceProperty::End as u8);
    let bit_len = w.bit_len();
    (w.into_bytes(), bit_len)
}

/// Encodes a batch of `(id, appearance)` entries with raw Deflate matching
/// `MsgAllAppearances.CompressAppearances` (used by both `MsgAllAppearances`
/// and `NewAppearancesEvent`).
pub fn compress_appearances<'a, I>(entries: I) -> Result<Vec<u8>>
where
    I: IntoIterator<Item = (u32, &'a DreamAppearance)>,
    I::IntoIter: ExactSizeIterator,
{
    let iter = entries.into_iter();
    let mut w = BitWriter::with_capacity_bytes(4 + iter.len() * 32);
    w.write_i32(iter.len() as i32);
    for (id, app) in iter {
        app.write_tlv(id, &mut w);
    }

    let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
    enc.write_all(w.as_bytes())
        .context("failed to Deflate-compress appearances")?;
    enc.finish().context("failed to finish Deflate appearances stream")
}

/// Maximum decompressed byte size allowed in [`decompress_appearances`] (64 MiB).
const MAX_DECOMPRESSED_APPEARANCES_BYTES: u64 = 64 * 1024 * 1024;

/// Decodes a raw-Deflate appearance batch (`MsgAllAppearances.DecompressAppearances`).
pub fn decompress_appearances(compressed: &[u8]) -> Result<Vec<(u32, DreamAppearance)>> {
    let dec = DeflateDecoder::new(compressed);
    let mut raw = Vec::new();
    dec.take(MAX_DECOMPRESSED_APPEARANCES_BYTES + 1)
        .read_to_end(&mut raw)
        .context("failed to Deflate-decompress appearances")?;
    if raw.len() as u64 > MAX_DECOMPRESSED_APPEARANCES_BYTES {
        bail!(
            "appearances Deflate stream exceeds {MAX_DECOMPRESSED_APPEARANCES_BYTES} byte limit"
        );
    }

    let mut r = BitReader::new(&raw);
    let count = r.read_i32()?;
    if !(0..=2_000_000).contains(&count) {
        bail!("appearance batch count {count} out of range");
    }
    let mut out = Vec::with_capacity((count as usize).min(r.remaining_bits() / 16).min(1024));
    for _ in 0..count {
        out.push(DreamAppearance::read_tlv(&mut r)?);
    }
    Ok(out)
}

/// `MsgAllAppearances` — initial full appearance table sent to a connecting client.
///
/// Always guarantees `id = 0` (blank default appearance) is present.
#[derive(Clone, Debug, PartialEq)]
pub struct MsgAllAppearances {
    pub appearances: BTreeMap<u32, DreamAppearance>,
}

impl MsgAllAppearances {
    pub fn new(mut appearances: BTreeMap<u32, DreamAppearance>) -> Self {
        appearances.entry(0).or_default();
        Self { appearances }
    }

    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgAllAppearances")?;
        let mut with_blank;
        let map = if self.appearances.contains_key(&0) {
            &self.appearances
        } else {
            with_blank = self.appearances.clone();
            with_blank.insert(0, DreamAppearance::default());
            &with_blank
        };

        let items: Vec<(u32, &DreamAppearance)> = map.iter().map(|(&k, v)| (k, v)).collect();
        let compressed = compress_appearances(items)?;
        let mut out = Vec::with_capacity(1 + compressed.len());
        out.push(id);
        out.extend_from_slice(&compressed);
        Ok(out)
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgAllAppearances")?;
        let r = expect_msg_id(buf, id, "MsgAllAppearances")?;
        let compressed = &buf[(r.bit_pos() >> 3)..];
        let list = decompress_appearances(compressed)?;
        let mut appearances = BTreeMap::new();
        for (aid, app) in list {
            appearances.insert(aid, app);
        }
        Ok(Self { appearances })
    }
}

#[derive(Clone, Debug)]
struct InternedAppearance {
    key: Arc<[u8]>,
    tlv_bytes: Vec<u8>,
    tlv_bit_len: usize,
    appearance: DreamAppearance,
    refcount: usize,
}

/// Collect unique non-zero, non-self child appearance IDs referenced by `overlays` and `underlays`.
fn unique_child_appearance_ids(app: &DreamAppearance, self_id: u32) -> Vec<u32> {
    let mut out = Vec::with_capacity(app.overlays.len() + app.underlays.len());
    for &cid in app.overlays.iter().chain(app.underlays.iter()) {
        if cid != 0 && cid != self_id && !out.contains(&cid) {
            out.push(cid);
        }
    }
    out
}

/// Content-addressed appearance interner with monotonic `u32` IDs (`0` = pinned
/// blank appearance), pre-encoded bit-exact TLV caching, refcount-based GC sweep,
/// and per-client delta tracking.
#[derive(Debug)]
pub struct AppearanceInterner {
    next_id: u32,
    by_key: HashMap<Arc<[u8]>, u32>,
    by_id: HashMap<u32, InternedAppearance>,
    client_sent: HashMap<u64, HashSet<u32>>,
    scratch_tlv: BitWriter,
    scratch_batch: BitWriter,
    interned_count: u64,
    cache_hits: u64,
}

impl Default for AppearanceInterner {
    fn default() -> Self {
        Self::new()
    }
}

impl AppearanceInterner {
    pub fn new() -> Self {
        let blank = DreamAppearance::default();
        let (fields_bytes, fields_bit_len) = blank.encode_tlv_fields();
        let (tlv_bytes, tlv_bit_len) = build_cached_tlv(0, &fields_bytes, fields_bit_len);
        let key: Arc<[u8]> = Arc::from(fields_bytes);
        let mut by_key = HashMap::new();
        let mut by_id = HashMap::new();
        by_key.insert(Arc::clone(&key), 0);
        by_id.insert(
            0,
            InternedAppearance {
                key,
                tlv_bytes,
                tlv_bit_len,
                appearance: blank,
                refcount: 1, // pinned forever
            },
        );
        Self {
            next_id: 1,
            by_key,
            by_id,
            client_sent: HashMap::new(),
            scratch_tlv: BitWriter::with_capacity_bytes(64),
            scratch_batch: BitWriter::with_capacity_bytes(256),
            interned_count: 0,
            cache_hits: 0,
        }
    }

    /// Interns an appearance and increments its refcount (deduplicating identical
    /// appearances to the same `u32` ID). `id = 0` is always the blank appearance.
    ///
    /// Reuses an internal scratch `BitWriter` so cache hits perform zero heap
    /// allocations, and caches the complete `(Id + fields + End)` bit-packed TLV
    /// bytes on miss so `MsgAllAppearances` and `NewAppearancesEvent` reuse them
    /// without re-serializing.
    pub fn intern(&mut self, appearance: DreamAppearance) -> u32 {
        self.scratch_tlv.clear();
        appearance.write_tlv_fields_without_id(&mut self.scratch_tlv);
        if let Some(&existing_id) = self.by_key.get(self.scratch_tlv.as_bytes()) {
            if let Some(entry) = self.by_id.get_mut(&existing_id) {
                entry.refcount = entry.refcount.saturating_add(1);
            }
            self.cache_hits = self.cache_hits.saturating_add(1);
            return existing_id;
        }
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1).expect("appearance ID space exhausted");
        let fields_bytes = self.scratch_tlv.as_bytes();
        let fields_bit_len = self.scratch_tlv.bit_len();
        let (tlv_bytes, tlv_bit_len) = build_cached_tlv(id, fields_bytes, fields_bit_len);
        let child_ids = unique_child_appearance_ids(&appearance, id);
        let key: Arc<[u8]> = Arc::from(fields_bytes);
        self.by_key.insert(Arc::clone(&key), id);
        self.by_id.insert(
            id,
            InternedAppearance {
                key,
                tlv_bytes,
                tlv_bit_len,
                appearance,
                refcount: 1,
            },
        );
        // Hold one ownership ref on each unique referenced overlay/underlay child while
        // this parent lives so live parents never have their children prematurely swept.
        for cid in child_ids {
            if let Some(child) = self.by_id.get_mut(&cid) {
                child.refcount = child.refcount.saturating_add(1);
            }
        }
        self.interned_count = self.interned_count.saturating_add(1);
        id
    }

    /// Number of newly interned unique appearances (intern cache misses, excluding initial `id = 0`).
    #[inline]
    pub fn interned_count(&self) -> u64 {
        self.interned_count
    }

    /// Number of [`Self::intern`] calls satisfied by an existing interned appearance.
    #[inline]
    pub fn cache_hits(&self) -> u64 {
        self.cache_hits
    }

    /// Returns the cached bit-packed TLV `(bytes, bit_len)` for an interned appearance ID.
    #[inline]
    pub fn cached_tlv(&self, id: u32) -> Option<(&[u8], usize)> {
        self.by_id
            .get(&id)
            .map(|e| (e.tlv_bytes.as_slice(), e.tlv_bit_len))
    }

    /// Increments the refcount of an existing appearance ID.
    pub fn acquire(&mut self, id: u32) -> bool {
        if let Some(entry) = self.by_id.get_mut(&id) {
            entry.refcount = entry.refcount.saturating_add(1);
            true
        } else {
            false
        }
    }

    /// Decrements the refcount of an appearance ID (`id = 0` remains pinned at `>= 1`).
    pub fn release(&mut self, id: u32) {
        if id == 0 {
            return;
        }
        if let Some(entry) = self.by_id.get_mut(&id) {
            entry.refcount = entry.refcount.saturating_sub(1);
        }
    }

    /// Internal O(N + removed) worklist sweep removing all appearances whose refcount
    /// dropped to `0` (never sweeps `id = 0`) and cascading child refcount decrements.
    fn sweep_unused_ids(&mut self) -> Vec<u32> {
        let mut worklist: Vec<u32> = self
            .by_id
            .iter()
            .filter(|(&id, entry)| id != 0 && entry.refcount == 0)
            .map(|(&id, _)| id)
            .collect();
        if worklist.is_empty() {
            return Vec::new();
        }
        let mut removed: Vec<u32> = Vec::with_capacity(worklist.len());
        while let Some(id) = worklist.pop() {
            let should_remove = self
                .by_id
                .get(&id)
                .is_some_and(|e| id != 0 && e.refcount == 0);
            if !should_remove {
                continue;
            }
            if let Some(entry) = self.by_id.remove(&id) {
                self.by_key.remove(&entry.key);
                let child_ids = unique_child_appearance_ids(&entry.appearance, id);
                for cid in child_ids {
                    if let Some(child) = self.by_id.get_mut(&cid) {
                        child.refcount = child.refcount.saturating_sub(1);
                        if cid != 0 && child.refcount == 0 {
                            worklist.push(cid);
                        }
                    }
                }
                removed.push(id);
            }
        }
        removed.sort_unstable();
        removed
    }

    /// Sweeps all appearances whose refcount dropped to `0` (never sweeps `id = 0`)
    /// using an O(N + removed) worklist loop that releases child overlay/underlay
    /// refcounts held by swept parents, removes them from all client sent sets,
    /// and returns the swept IDs for [`RemoveAppearancesEvent`].
    pub fn sweep_unused(&mut self) -> Vec<u32> {
        let removed = self.sweep_unused_ids();
        if !removed.is_empty() {
            for sent in self.client_sent.values_mut() {
                for &id in &removed {
                    sent.remove(&id);
                }
            }
        }
        removed
    }

    /// Like [`Self::sweep_unused`], but also returns only the swept appearance IDs
    /// that each tracked client had actually received (avoiding redundant
    /// `RemoveAppearancesEvent` packets to peers that never saw those appearances).
    pub fn sweep_unused_for_clients(&mut self) -> (usize, HashMap<u64, Vec<u32>>) {
        let removed = self.sweep_unused_ids();
        let count = removed.len();
        if count == 0 {
            return (0, HashMap::new());
        }
        let mut per_client: HashMap<u64, Vec<u32>> = HashMap::new();
        for (&client_id, sent) in &mut self.client_sent {
            let mut client_removed: Vec<u32> = Vec::new();
            for &id in &removed {
                if sent.remove(&id) {
                    client_removed.push(id);
                }
            }
            if !client_removed.is_empty() {
                per_client.insert(client_id, client_removed);
            }
        }
        (count, per_client)
    }

    #[inline]
    pub fn get(&self, id: u32) -> Option<&DreamAppearance> {
        self.by_id.get(&id).map(|e| &e.appearance)
    }

    #[inline]
    pub fn refcount(&self, id: u32) -> usize {
        self.by_id.get(&id).map_or(0, |e| e.refcount)
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// Snapshots all currently interned appearances into a [`MsgAllAppearances`]
    /// and marks them as sent for `client_id`.
    pub fn snapshot_for_client(&mut self, client_id: u64) -> MsgAllAppearances {
        let sent = self.client_sent.entry(client_id).or_default();
        sent.clear();
        let mut map = BTreeMap::new();
        for (&id, entry) in &self.by_id {
            sent.insert(id);
            map.insert(id, entry.appearance.clone());
        }
        MsgAllAppearances::new(map)
    }

    /// Computes iterative topological post-order (children strictly before parents,
    /// defensively breaking cycles) for `roots`, skipping any IDs present in `skip`.
    fn topological_post_order(&self, roots: Vec<u32>, skip: Option<&HashSet<u32>>) -> Vec<u32> {
        let mut visited: HashSet<u32> = HashSet::with_capacity(roots.len());
        let mut order: Vec<u32> = Vec::with_capacity(roots.len());
        let mut stack: Vec<(u32, bool)> = Vec::with_capacity(roots.len() * 2);

        for root in roots {
            if skip.is_some_and(|s| s.contains(&root))
                || visited.contains(&root)
                || !self.by_id.contains_key(&root)
            {
                continue;
            }
            stack.push((root, false));
            while let Some((id, expanded)) = stack.pop() {
                if expanded {
                    order.push(id);
                    continue;
                }
                if skip.is_some_and(|s| s.contains(&id)) || !visited.insert(id) {
                    continue;
                }
                let Some(entry) = self.by_id.get(&id) else {
                    continue;
                };
                stack.push((id, true));
                for &child in entry
                    .appearance
                    .underlays
                    .iter()
                    .rev()
                    .chain(entry.appearance.overlays.iter().rev())
                {
                    if !skip.is_some_and(|s| s.contains(&child))
                        && !visited.contains(&child)
                        && self.by_id.contains_key(&child)
                    {
                        stack.push((child, false));
                    }
                }
            }
        }

        order
    }

    /// Compress an ordered slice of interned appearance IDs using `self.scratch_batch`
    /// without allocating an intermediate `Vec<(&[u8], usize)>`.
    fn compress_ordered_ids(&mut self, ordered: &[u32]) -> Result<Vec<u8>> {
        self.scratch_batch.clear();
        let mut count = 0i32;
        for &id in ordered {
            if self.by_id.contains_key(&id) {
                count += 1;
            }
        }
        self.scratch_batch.write_i32(count);
        for &id in ordered {
            if let Some(e) = self.by_id.get(&id) {
                self.scratch_batch
                    .write_bits_from(&e.tlv_bytes, e.tlv_bit_len);
            }
        }
        let raw = self.scratch_batch.as_bytes();
        let mut enc =
            DeflateEncoder::new(Vec::with_capacity(raw.len() / 2 + 16), Compression::fast());
        enc.write_all(raw)
            .context("failed to Deflate-compress appearances")?;
        enc.finish()
            .context("failed to finish Deflate appearances stream")
    }

    /// Directly encodes a wire `MsgAllAppearances` packet for `client_id` from the
    /// interner's pre-encoded TLV cache without cloning any [`DreamAppearance`] or
    /// re-serializing TLV fields, skipping `refcount == 0` entries and ordering
    /// children strictly before parents.
    pub fn encode_all_for_client(
        &mut self,
        client_id: u64,
        schema: &ProtocolSchema,
    ) -> Result<Vec<u8>> {
        let msg_id = schema.require_msg_id("MsgAllAppearances")?;
        let mut live_roots: Vec<u32> = self
            .by_id
            .iter()
            .filter(|(&id, e)| id == 0 || e.refcount > 0)
            .map(|(&id, _)| id)
            .collect();
        live_roots.sort_unstable();
        let ordered = self.topological_post_order(live_roots, None);
        let sent = self.client_sent.entry(client_id).or_default();
        sent.clear();
        sent.reserve(ordered.len());
        for &id in &ordered {
            sent.insert(id);
        }
        let compressed = self.compress_ordered_ids(&ordered)?;
        let mut out = Vec::with_capacity(1 + compressed.len());
        out.push(msg_id);
        out.extend_from_slice(&compressed);
        Ok(out)
    }

    /// Builds a delta [`NewAppearancesEvent`] containing any referenced appearances
    /// (plus recursively referenced overlay/underlay IDs) not yet sent to `client_id`,
    /// ordered in topological post-order (children strictly before parents, breaking
    /// cycles defensively). Returns `None` if the client already has all of them.
    ///
    /// Fast paths:
    /// - Zero-allocation O(k) check when all `required_ids` are already sent to `client_id`.
    /// - Skips topological DFS/HashSet allocations when all unsent IDs are leaves (no
    ///   unsent overlay/underlay children).
    /// - Reuses pre-encoded cached TLV bytes and internal `BitWriter` scratch buffer.
    pub fn drain_new_for_client(
        &mut self,
        client_id: u64,
        required_ids: impl IntoIterator<Item = u32>,
    ) -> Result<Option<NewAppearancesEvent>> {
        let mut roots: Vec<u32> = Vec::new();
        {
            let sent = self.client_sent.get(&client_id);
            for id in required_ids {
                if !sent.is_some_and(|s| s.contains(&id)) && self.by_id.contains_key(&id) {
                    roots.push(id);
                }
            }
        }
        if roots.is_empty() {
            return Ok(None);
        }
        if roots.len() > 1 {
            roots.sort_unstable();
            roots.dedup();
        }

        // Fast path: skip HashSet + DFS stack allocation when all roots have no unsent children.
        let needs_topo = {
            let sent = self.client_sent.get(&client_id);
            roots.iter().any(|&id| {
                self.by_id.get(&id).is_some_and(|e| {
                    e.appearance
                        .overlays
                        .iter()
                        .chain(e.appearance.underlays.iter())
                        .any(|&child| {
                            !sent.is_some_and(|s| s.contains(&child))
                                && self.by_id.contains_key(&child)
                        })
                })
            })
        };

        let pending_order = if needs_topo {
            let sent = self.client_sent.get(&client_id);
            self.topological_post_order(roots, sent)
        } else {
            roots
        };
        if pending_order.is_empty() {
            return Ok(None);
        }

        let sent = self.client_sent.entry(client_id).or_default();
        for &id in &pending_order {
            sent.insert(id);
        }

        let data = self.compress_ordered_ids(&pending_order)?;
        Ok(Some(NewAppearancesEvent { data }))
    }

    pub fn remove_client(&mut self, client_id: u64) {
        self.client_sent.remove(&client_id);
    }
}

// ============================================================================
// Resource Transfer Messages
// ============================================================================

/// `MsgRequestResource` (C->S).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MsgRequestResource {
    pub resource_id: i32,
}

impl MsgRequestResource {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgRequestResource")?;
        let mut w = BitWriter::with_capacity_bytes(5);
        w.write_u8(id);
        w.write_i32(self.resource_id);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgRequestResource")?;
        let mut r = expect_msg_id(buf, id, "MsgRequestResource")?;
        Ok(Self {
            resource_id: r.read_i32()?,
        })
    }
}

/// `MsgResource` (S->C).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgResource {
    pub resource_id: i32,
    pub resource_data: Vec<u8>,
}

impl MsgResource {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgResource")?;
        let mut w = BitWriter::with_capacity_bytes(10 + self.resource_data.len());
        w.write_u8(id);
        w.write_i32(self.resource_id);
        w.write_varint32(self.resource_data.len() as i32);
        w.write_bytes(&self.resource_data);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgResource")?;
        let mut r = expect_msg_id(buf, id, "MsgResource")?;
        let resource_id = r.read_i32()?;
        let len = r.read_varint32()?;
        if len < 0 || len as usize > 32 * 1024 * 1024 {
            bail!("MsgResource length {len} out of range");
        }
        let resource_data = r.read_bytes(len as usize)?;
        Ok(Self {
            resource_id,
            resource_data,
        })
    }
}

/// `MsgNotifyResourceUpdate` (S->C).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MsgNotifyResourceUpdate {
    pub resource_id: i32,
}

impl MsgNotifyResourceUpdate {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgNotifyResourceUpdate")?;
        let mut w = BitWriter::with_capacity_bytes(5);
        w.write_u8(id);
        w.write_i32(self.resource_id);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgNotifyResourceUpdate")?;
        let mut r = expect_msg_id(buf, id, "MsgNotifyResourceUpdate")?;
        Ok(Self {
            resource_id: r.read_i32()?,
        })
    }
}

/// `MsgLookupResource` (C->S).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgLookupResource {
    pub resource_path_or_ref: String,
}

impl MsgLookupResource {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgLookupResource")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_string(&self.resource_path_or_ref);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgLookupResource")?;
        let mut r = expect_msg_id(buf, id, "MsgLookupResource")?;
        Ok(Self {
            resource_path_or_ref: r.read_string()?,
        })
    }
}

/// `MsgLookupResourceResponse` (S->C).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgLookupResourceResponse {
    pub resource_id: i32,
    pub resource_path_or_ref: String,
    pub success: bool,
}

impl MsgLookupResourceResponse {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgLookupResourceResponse")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_i32(self.resource_id);
        w.write_string(&self.resource_path_or_ref);
        w.write_bool(self.success);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgLookupResourceResponse")?;
        let mut r = expect_msg_id(buf, id, "MsgLookupResourceResponse")?;
        let resource_id = r.read_i32()?;
        let resource_path_or_ref = r.read_string()?;
        let success = r.read_bool()?;
        Ok(Self {
            resource_id,
            resource_path_or_ref,
            success,
        })
    }
}

// ============================================================================
// Chat, Stat Panels, TGUI/Browse, Window Controls & Prompts
// ============================================================================

/// `MsgOutput` (S->C): chat/text output to a control (or `None` / `""` for default output).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgOutput {
    pub value: String,
    pub control: Option<String>,
}

impl MsgOutput {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgOutput")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_string(&self.value);
        w.write_string(self.control.as_deref().unwrap_or(""));
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgOutput")?;
        let mut r = expect_msg_id(buf, id, "MsgOutput")?;
        let value = r.read_string()?;
        let ctrl = r.read_string()?;
        let control = if ctrl.is_empty() { None } else { Some(ctrl) };
        Ok(Self { value, control })
    }
}

/// Single line inside a stat panel tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatPanelLine {
    pub name: String,
    pub value: String,
    pub atom_ref: Option<String>,
}

/// `MsgUpdateStatPanels` (S->C).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MsgUpdateStatPanels {
    pub panels: Vec<(String, Vec<StatPanelLine>)>,
}

impl MsgUpdateStatPanels {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgUpdateStatPanels")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_varint32(self.panels.len() as i32);
        for (title, lines) in &self.panels {
            w.write_string(title);
            w.write_varint32(lines.len() as i32);
            for line in lines {
                w.write_string(&line.name);
                w.write_string(&line.value);
                w.write_bool(line.atom_ref.is_some());
                if let Some(aref) = &line.atom_ref {
                    w.write_string(aref);
                }
            }
        }
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgUpdateStatPanels")?;
        let mut r = expect_msg_id(buf, id, "MsgUpdateStatPanels")?;
        let tab_count = r.read_varint32()?;
        if !(0..=1024).contains(&tab_count) {
            bail!("MsgUpdateStatPanels tab_count {tab_count} out of range");
        }
        let mut panels =
            Vec::with_capacity((tab_count as usize).min(r.remaining_bits() / 16).min(1024));
        for _ in 0..tab_count {
            let title = r.read_string()?;
            let line_count = r.read_varint32()?;
            if !(0..=65_536).contains(&line_count) {
                bail!("MsgUpdateStatPanels line_count {line_count} out of range");
            }
            let mut lines =
                Vec::with_capacity((line_count as usize).min(r.remaining_bits() / 17).min(1024));
            for _ in 0..line_count {
                let name = r.read_string()?;
                let value = r.read_string()?;
                let atom_ref = if r.read_bool()? {
                    Some(r.read_string()?)
                } else {
                    None
                };
                lines.push(StatPanelLine {
                    name,
                    value,
                    atom_ref,
                });
            }
            panels.push((title, lines));
        }
        Ok(Self { panels })
    }
}

/// `MsgSelectStatPanel` (bidirectional).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgSelectStatPanel {
    pub stat_panel: String,
}

impl MsgSelectStatPanel {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgSelectStatPanel")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_string(&self.stat_panel);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgSelectStatPanel")?;
        let mut r = expect_msg_id(buf, id, "MsgSelectStatPanel")?;
        Ok(Self {
            stat_panel: r.read_string()?,
        })
    }
}

/// `MsgBrowse` (S->C): opens/updates/closes a browser/TGUI window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgBrowse {
    pub window: Option<String>,
    pub html_source: Option<String>,
    pub size: (u16, u16),
}

impl MsgBrowse {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgBrowse")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_bool(self.window.is_some());
        w.write_bool(self.html_source.is_some());
        w.write_pad_bits();
        if let Some(win) = &self.window {
            w.write_string(win);
        }
        if let Some(html) = &self.html_source {
            w.write_string(html);
        }
        w.write_u16(self.size.0);
        w.write_u16(self.size.1);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgBrowse")?;
        let mut r = expect_msg_id(buf, id, "MsgBrowse")?;
        let has_window = r.read_bool()?;
        let has_html = r.read_bool()?;
        r.skip_pad_bits();
        let window = if has_window {
            Some(r.read_string()?)
        } else {
            None
        };
        let html_source = if has_html {
            Some(r.read_string()?)
        } else {
            None
        };
        let size = (r.read_u16()?, r.read_u16()?);
        Ok(Self {
            window,
            html_source,
            size,
        })
    }
}

/// `MsgBrowseResource` (S->C): advertises a `browse_rsc` file and its 32-byte BLAKE2b hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgBrowseResource {
    pub filename: String,
    pub data_hash: [u8; 32],
}

impl MsgBrowseResource {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgBrowseResource")?;
        let mut w = BitWriter::with_capacity_bytes(36 + self.filename.len());
        w.write_u8(id);
        w.write_string(&self.filename);
        w.write_bytes(&self.data_hash);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgBrowseResource")?;
        let mut r = expect_msg_id(buf, id, "MsgBrowseResource")?;
        let filename = r.read_string()?;
        let mut data_hash = [0u8; 32];
        r.read_bytes_into(&mut data_hash)?;
        Ok(Self {
            filename,
            data_hash,
        })
    }
}

/// `MsgBrowseResourceRequest` (C->S).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgBrowseResourceRequest {
    pub filename: String,
}

impl MsgBrowseResourceRequest {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgBrowseResourceRequest")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_string(&self.filename);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgBrowseResourceRequest")?;
        let mut r = expect_msg_id(buf, id, "MsgBrowseResourceRequest")?;
        Ok(Self {
            filename: r.read_string()?,
        })
    }
}

/// `MsgBrowseResourceResponse` (S->C).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgBrowseResourceResponse {
    pub filename: String,
    pub data: Vec<u8>,
}

impl MsgBrowseResourceResponse {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgBrowseResourceResponse")?;
        let mut w = BitWriter::with_capacity_bytes(10 + self.filename.len() + self.data.len());
        w.write_u8(id);
        w.write_string(&self.filename);
        w.write_varint32(self.data.len() as i32);
        w.write_bytes(&self.data);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgBrowseResourceResponse")?;
        let mut r = expect_msg_id(buf, id, "MsgBrowseResourceResponse")?;
        let filename = r.read_string()?;
        let len = r.read_varint32()?;
        if len < 0 || len as usize > 32 * 1024 * 1024 {
            bail!("MsgBrowseResourceResponse len {len} out of range");
        }
        let data = r.read_bytes(len as usize)?;
        Ok(Self { filename, data })
    }
}

/// `MsgTopic` (C->S): `byond://` / TGUI Topic query string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgTopic {
    pub query: String,
}

impl MsgTopic {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgTopic")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_string(&self.query);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgTopic")?;
        let mut r = expect_msg_id(buf, id, "MsgTopic")?;
        Ok(Self {
            query: r.read_string()?,
        })
    }
}

/// `MsgWinSet` (S->C).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgWinSet {
    pub control_id: String,
    pub params: String,
}

impl MsgWinSet {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgWinSet")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_string(&self.control_id);
        w.write_string(&self.params);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgWinSet")?;
        let mut r = expect_msg_id(buf, id, "MsgWinSet")?;
        Ok(Self {
            control_id: r.read_string()?,
            params: r.read_string()?,
        })
    }
}

/// `MsgWinGet` (S->C).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgWinGet {
    pub prompt_id: i32,
    pub control_id: String,
    pub query_value: String,
}

impl MsgWinGet {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgWinGet")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_varint32(self.prompt_id);
        w.write_string(&self.control_id);
        w.write_string(&self.query_value);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgWinGet")?;
        let mut r = expect_msg_id(buf, id, "MsgWinGet")?;
        Ok(Self {
            prompt_id: r.read_varint32()?,
            control_id: r.read_string()?,
            query_value: r.read_string()?,
        })
    }
}

/// `MsgWinClone` (S->C).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgWinClone {
    pub control_id: String,
    pub clone_id: String,
}

impl MsgWinClone {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgWinClone")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_string(&self.control_id);
        w.write_string(&self.clone_id);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgWinClone")?;
        let mut r = expect_msg_id(buf, id, "MsgWinClone")?;
        Ok(Self {
            control_id: r.read_string()?,
            clone_id: r.read_string()?,
        })
    }
}

/// `MsgWinExists` (S->C).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgWinExists {
    pub prompt_id: i32,
    pub control_id: String,
}

impl MsgWinExists {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgWinExists")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_varint32(self.prompt_id);
        w.write_string(&self.control_id);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgWinExists")?;
        let mut r = expect_msg_id(buf, id, "MsgWinExists")?;
        Ok(Self {
            prompt_id: r.read_varint32()?,
            control_id: r.read_string()?,
        })
    }
}

/// `MsgAlert` (S->C).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgAlert {
    pub prompt_id: i32,
    pub title: String,
    pub message: String,
    pub button1: String,
    pub button2: String,
    pub button3: String,
}

impl MsgAlert {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgAlert")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_varint32(self.prompt_id);
        w.write_string(&self.title);
        w.write_string(&self.message);
        w.write_string(&self.button1);
        w.write_string(&self.button2);
        w.write_string(&self.button3);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgAlert")?;
        let mut r = expect_msg_id(buf, id, "MsgAlert")?;
        Ok(Self {
            prompt_id: r.read_varint32()?,
            title: r.read_string()?,
            message: r.read_string()?,
            button1: r.read_string()?,
            button2: r.read_string()?,
            button3: r.read_string()?,
        })
    }
}

/// `MsgPrompt` (S->C).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgPrompt {
    pub prompt_id: i32,
    pub types: u16,
    pub title: String,
    pub message: String,
    pub default_value: String,
}

impl MsgPrompt {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgPrompt")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_varint32(self.prompt_id);
        w.write_u16(self.types);
        w.write_string(&self.title);
        w.write_string(&self.message);
        w.write_string(&self.default_value);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgPrompt")?;
        let mut r = expect_msg_id(buf, id, "MsgPrompt")?;
        Ok(Self {
            prompt_id: r.read_varint32()?,
            types: r.read_u16()?,
            title: r.read_string()?,
            message: r.read_string()?,
            default_value: r.read_string()?,
        })
    }
}

/// `MsgPromptList` (S->C).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgPromptList {
    pub prompt_id: i32,
    pub title: String,
    pub message: String,
    pub default_value: String,
    pub can_cancel: bool,
    pub values: Vec<String>,
}

impl MsgPromptList {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgPromptList")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_varint32(self.prompt_id);
        w.write_string(&self.title);
        w.write_string(&self.message);
        w.write_string(&self.default_value);
        w.write_bool(self.can_cancel);
        w.write_varint32(self.values.len() as i32);
        for v in &self.values {
            w.write_string(v);
        }
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgPromptList")?;
        let mut r = expect_msg_id(buf, id, "MsgPromptList")?;
        let prompt_id = r.read_varint32()?;
        let title = r.read_string()?;
        let message = r.read_string()?;
        let default_value = r.read_string()?;
        let can_cancel = r.read_bool()?;
        let count = r.read_varint32()?;
        if !(0..=65_536).contains(&count) {
            bail!("MsgPromptList values count {count} out of range");
        }
        let mut values =
            Vec::with_capacity((count as usize).min(r.remaining_bits() / 8).min(1024));
        for _ in 0..count {
            values.push(r.read_string()?);
        }
        Ok(Self {
            prompt_id,
            title,
            message,
            default_value,
            can_cancel,
            values,
        })
    }
}

/// Typed value returned in [`MsgPromptResponse`].
#[derive(Clone, Debug, PartialEq)]
pub enum PromptValue {
    Null,
    Text(String),
    Message(String),
    Num(f32),
    Color([u8; 4]),
}

/// `MsgPromptResponse` (C->S).
#[derive(Clone, Debug, PartialEq)]
pub struct MsgPromptResponse {
    pub prompt_id: i32,
    pub value: PromptValue,
}

impl MsgPromptResponse {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgPromptResponse")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_varint32(self.prompt_id);
        match &self.value {
            PromptValue::Null => w.write_u16(dream_value_type::NULL as u16),
            PromptValue::Text(s) => {
                w.write_u16(dream_value_type::TEXT as u16);
                w.write_string(s);
            }
            PromptValue::Message(s) => {
                w.write_u16(dream_value_type::MESSAGE as u16);
                w.write_string(s);
            }
            PromptValue::Num(n) => {
                w.write_u16(dream_value_type::NUM as u16);
                w.write_f32(*n);
            }
            PromptValue::Color([r, g, b, a]) => {
                w.write_u16(dream_value_type::COLOR as u16);
                w.write_u8(*r);
                w.write_u8(*g);
                w.write_u8(*b);
                w.write_u8(*a);
            }
        }
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgPromptResponse")?;
        let mut r = expect_msg_id(buf, id, "MsgPromptResponse")?;
        let prompt_id = r.read_varint32()?;
        let type_code = i32::from(r.read_u16()?);
        let value = match type_code {
            dream_value_type::NULL => PromptValue::Null,
            dream_value_type::TEXT => PromptValue::Text(r.read_string()?),
            dream_value_type::MESSAGE => PromptValue::Message(r.read_string()?),
            dream_value_type::NUM => PromptValue::Num(r.read_f32()?),
            dream_value_type::COLOR => {
                PromptValue::Color([r.read_u8()?, r.read_u8()?, r.read_u8()?, r.read_u8()?])
            }
            _ => bail!("MsgPromptResponse unsupported DreamValueType 0x{type_code:X}"),
        };
        Ok(Self { prompt_id, value })
    }
}

/// `MsgLink` (S->C).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgLink {
    pub url: String,
}

impl MsgLink {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgLink")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_string(&self.url);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgLink")?;
        let mut r = expect_msg_id(buf, id, "MsgLink")?;
        Ok(Self {
            url: r.read_string()?,
        })
    }
}

/// `MsgFtp` (S->C).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgFtp {
    pub resource_id: i32,
    pub suggested_name: String,
}

impl MsgFtp {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgFtp")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_i32(self.resource_id);
        w.write_string(&self.suggested_name);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgFtp")?;
        let mut r = expect_msg_id(buf, id, "MsgFtp")?;
        Ok(Self {
            resource_id: r.read_i32()?,
            suggested_name: r.read_string()?,
        })
    }
}

/// `MsgCommandRepeatStart` / `MsgCommandRepeatStop` (C->S).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgCommandRepeat {
    pub start: bool,
    pub command: String,
}

impl MsgCommandRepeat {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let name = if self.start {
            "MsgCommandRepeatStart"
        } else {
            "MsgCommandRepeatStop"
        };
        let id = schema.require_msg_id(name)?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_string(&self.command);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], start: bool, schema: &ProtocolSchema) -> Result<Self> {
        let name = if start {
            "MsgCommandRepeatStart"
        } else {
            "MsgCommandRepeatStop"
        };
        let id = schema.require_msg_id(name)?;
        let mut r = expect_msg_id(buf, id, name)?;
        Ok(Self {
            start,
            command: r.read_string()?,
        })
    }
}

// ============================================================================
// Audio (MsgSound, MsgSoundQuery, MsgSoundQueryResponse)
// ============================================================================

/// Calibrates BYOND linear sound volume (`0.0..=100.0`) to OpenDream's
/// `20 * log10(vol / 100)` OpenAL volume curve via `round(sqrt(vol * 100))`.
#[inline]
pub fn calibrate_byond_volume_for_opendream(byond_volume: f32) -> u16 {
    let clamped = byond_volume.clamp(0.0, 100.0);
    ((clamped * 100.0).sqrt().round() as u16).min(100)
}

/// `OpenDreamShared.Network.Messages.MsgSound.FormatType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SoundFormat {
    Ogg = 0,
    Wav = 1,
}

impl SoundFormat {
    pub fn from_u8(v: u8) -> Result<Self> {
        match v {
            0 => Ok(Self::Ogg),
            1 => Ok(Self::Wav),
            _ => bail!("invalid SoundFormat {v}"),
        }
    }
}

/// `OpenDreamShared.Network.Messages.SoundData`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundData {
    pub channel: u16,
    pub volume: u16,
    pub offset: f32,
    pub length: f32,
    pub repeat: u8,
    pub file: String,
}

impl SoundData {
    /// Creates `SoundData` applying [`calibrate_byond_volume_for_opendream`].
    pub fn from_byond_volume(
        channel: u16,
        byond_volume: f32,
        offset: f32,
        length: f32,
        repeat: u8,
        file: impl Into<String>,
    ) -> Self {
        Self {
            channel,
            volume: calibrate_byond_volume_for_opendream(byond_volume),
            offset,
            length,
            repeat,
            file: file.into(),
        }
    }

    pub fn write(&self, w: &mut BitWriter) {
        w.write_u16(self.channel);
        w.write_u16(self.volume);
        w.write_f32(self.offset);
        w.write_f32(self.length);
        w.write_u8(self.repeat);
        w.write_string(&self.file);
    }

    pub fn read(r: &mut BitReader<'_>) -> Result<Self> {
        Ok(Self {
            channel: r.read_u16()?,
            volume: r.read_u16()?,
            offset: r.read_f32()?,
            length: r.read_f32()?,
            repeat: r.read_u8()?,
            file: r.read_string()?,
        })
    }
}

/// `MsgSound` (S->C). When `resource` is `None`, stops `sound_data.channel`.
#[derive(Clone, Debug, PartialEq)]
pub struct MsgSound {
    pub sound_data: SoundData,
    pub resource: Option<(i32, SoundFormat)>,
}

impl MsgSound {
    /// Constructs a play-sound packet using BYOND linear volume calibration.
    #[allow(clippy::too_many_arguments)]
    pub fn play_byond(
        channel: u16,
        byond_volume: f32,
        offset: f32,
        length: f32,
        repeat: u8,
        file: impl Into<String>,
        resource_id: i32,
        format: SoundFormat,
    ) -> Self {
        Self {
            sound_data: SoundData::from_byond_volume(
                channel,
                byond_volume,
                offset,
                length,
                repeat,
                file,
            ),
            resource: Some((resource_id, format)),
        }
    }

    /// Constructs a stop-channel packet (`resource = None`).
    pub fn stop_channel(channel: u16) -> Self {
        Self {
            sound_data: SoundData {
                channel,
                ..Default::default()
            },
            resource: None,
        }
    }

    /// Constructs a stop-all-sounds packet (`channel = 0, resource = None`).
    ///
    /// Note: In `OpenDreamClient` commit `15761a85`, `DreamSoundEngine.RxSound`
    /// forwards `msg.SoundData.Channel` directly to `StopChannel(int channel)` which
    /// indexes `_channels[channel - 1]` without special-casing `0 -> StopAllChannels()`.
    /// Callers targeting unpatched `15761a85` clients should track active channels
    /// (`1..=1024`) and issue [`Self::stop_channel`] per active channel instead.
    pub fn stop_all() -> Self {
        Self::stop_channel(0)
    }

    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgSound")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        self.sound_data.write(&mut w);
        match self.resource {
            None => w.write_bool(false),
            Some((res_id, fmt)) => {
                w.write_bool(true);
                w.write_i32(res_id);
                w.write_u8(fmt as u8);
            }
        }
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgSound")?;
        let mut r = expect_msg_id(buf, id, "MsgSound")?;
        let sound_data = SoundData::read(&mut r)?;
        let resource = if r.read_bool()? {
            let res_id = r.read_i32()?;
            let fmt = SoundFormat::from_u8(r.read_u8()?)?;
            Some((res_id, fmt))
        } else {
            None
        };
        Ok(Self {
            sound_data,
            resource,
        })
    }
}

/// `MsgSoundQuery` (S->C).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MsgSoundQuery {
    pub prompt_id: i32,
}

impl MsgSoundQuery {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgSoundQuery")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_varint32(self.prompt_id);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgSoundQuery")?;
        let mut r = expect_msg_id(buf, id, "MsgSoundQuery")?;
        Ok(Self {
            prompt_id: r.read_varint32()?,
        })
    }
}

/// `MsgSoundQueryResponse` (C->S).
#[derive(Clone, Debug, PartialEq)]
pub struct MsgSoundQueryResponse {
    pub prompt_id: i32,
    pub sounds: Vec<SoundData>,
}

impl MsgSoundQueryResponse {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgSoundQueryResponse")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        w.write_varint32(self.prompt_id);
        w.write_u16(self.sounds.len() as u16);
        for s in &self.sounds {
            s.write(&mut w);
        }
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgSoundQueryResponse")?;
        let mut r = expect_msg_id(buf, id, "MsgSoundQueryResponse")?;
        let prompt_id = r.read_varint32()?;
        let count = usize::from(r.read_u16()?);
        let mut sounds = Vec::with_capacity(count.min(r.remaining_bits() / 112).min(1024));
        for _ in 0..count {
            sounds.push(SoundData::read(&mut r)?);
        }
        Ok(Self { prompt_id, sounds })
    }
}

// ============================================================================
// Entity Events (NetSerializer Polymorphic Payloads Inside MsgEntity)
// ============================================================================

/// `OpenDreamShared.Dream.ClientObjectReference+RefType` (underlying `System.Int32`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum ClientObjectRefType {
    #[default]
    Client = 0,
    Turf = 1,
    Entity = 2,
}

impl ClientObjectRefType {
    pub fn from_i32(v: i32) -> Result<Self> {
        match v {
            0 => Ok(Self::Client),
            1 => Ok(Self::Turf),
            2 => Ok(Self::Entity),
            _ => bail!("invalid ClientObjectReference.RefType {v}"),
        }
    }
}

/// `OpenDreamShared.Dream.ClientObjectReference` (TypeID `275`, struct -> direct).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ClientObjectReference {
    pub entity: i32,
    pub turf_x: i32,
    pub turf_y: i32,
    pub turf_z: i32,
    pub ref_type: ClientObjectRefType,
}

impl ClientObjectReference {
    pub const CLIENT: Self = Self {
        entity: 0,
        turf_x: 0,
        turf_y: 0,
        turf_z: 0,
        ref_type: ClientObjectRefType::Client,
    };

    pub const fn entity(net_entity: i32) -> Self {
        Self {
            entity: net_entity,
            turf_x: 0,
            turf_y: 0,
            turf_z: 0,
            ref_type: ClientObjectRefType::Entity,
        }
    }

    pub const fn turf(x: i32, y: i32, z: i32) -> Self {
        Self {
            entity: 0,
            turf_x: x,
            turf_y: y,
            turf_z: z,
            ref_type: ClientObjectRefType::Turf,
        }
    }

    pub fn write(&self, w: &mut NetSerWriter<'_>) {
        // Exact order: 0: Entity, 1: TurfX, 2: TurfY, 3: TurfZ, 4: Type
        w.write_i32(self.entity);
        w.write_i32(self.turf_x);
        w.write_i32(self.turf_y);
        w.write_i32(self.turf_z);
        w.write_i32(self.ref_type as i32);
    }

    pub fn read(r: &mut NetSerReader<'_>) -> Result<Self> {
        let entity = r.read_i32()?;
        let turf_x = r.read_i32()?;
        let turf_y = r.read_i32()?;
        let turf_z = r.read_i32()?;
        let ref_type = ClientObjectRefType::from_i32(r.read_i32()?)?;
        Ok(Self {
            entity,
            turf_x,
            turf_y,
            turf_z,
            ref_type,
        })
    }
}

/// `OpenDreamShared.Input.SharedMouseInputSystem+ClickParams` (TypeID `301`, struct -> direct).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClickParams {
    pub alt: bool,
    pub ctrl: bool,
    pub icon_x: i32,
    pub icon_y: i32,
    pub middle: bool,
    pub right: bool,
    pub screen_loc: Option<ScreenLocation>,
    pub shift: bool,
}

impl ClickParams {
    pub fn write(&self, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        // Exact order: 0: Alt, 1: Ctrl, 2: IconX, 3: IconY, 4: Middle, 5: Right, 6: ScreenLoc, 7: Shift
        w.write_bool(self.alt);
        w.write_bool(self.ctrl);
        w.write_i32(self.icon_x);
        w.write_i32(self.icon_y);
        w.write_bool(self.middle);
        w.write_bool(self.right);
        ScreenLocation::write_field(self.screen_loc.as_ref(), w, schema);
        w.write_bool(self.shift);
    }

    pub fn read(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let alt = r.read_bool()?;
        let ctrl = r.read_bool()?;
        let icon_x = r.read_i32()?;
        let icon_y = r.read_i32()?;
        let middle = r.read_bool()?;
        let right = r.read_bool()?;
        let screen_loc = ScreenLocation::read_field(r, schema)?;
        let shift = r.read_bool()?;
        Ok(Self {
            alt,
            ctrl,
            icon_x,
            icon_y,
            middle,
            right,
            screen_loc,
            shift,
        })
    }
}

/// `OpenDreamShared.Dream.VerbSystem+VerbAccessibility` (underlying `System.Byte`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum VerbAccessibility {
    View = 0,
    InView = 1,
    OView = 2,
    InOView = 3,
    Range = 4,
    InRange = 5,
    ORange = 6,
    InORange = 7,
    InWorld = 8,
    #[default]
    Usr = 9,
    InUsr = 10,
    UsrLoc = 11,
    UsrGroup = 12,
}

impl VerbAccessibility {
    pub fn from_u8(v: u8) -> Result<Self> {
        Ok(match v {
            0 => Self::View,
            1 => Self::InView,
            2 => Self::OView,
            3 => Self::InOView,
            4 => Self::Range,
            5 => Self::InRange,
            6 => Self::ORange,
            7 => Self::InORange,
            8 => Self::InWorld,
            9 => Self::Usr,
            10 => Self::InUsr,
            11 => Self::UsrLoc,
            12 => Self::UsrGroup,
            _ => bail!("invalid VerbAccessibility {v}"),
        })
    }
}

/// `OpenDreamShared.Dream.VerbSystem+VerbArg` (TypeID `310`, struct -> direct).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerbArg {
    pub name: Option<String>,
    pub types: i32,
}

impl VerbArg {
    pub fn write(&self, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        // Exact order: 0: Name, 1: Types
        w.write_mapped_string_field(self.name.as_deref(), schema.core.string);
        w.write_i32(self.types);
    }

    pub fn read(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let name = r.read_mapped_string_field(schema.core.string)?;
        let types = r.read_i32()?;
        Ok(Self { name, types })
    }
}

/// `OpenDreamShared.Dream.VerbSystem+VerbInfo` (TypeID `308`, struct -> direct).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerbInfo {
    pub accessibility: VerbAccessibility,
    pub arguments: Vec<VerbArg>,
    pub category: Option<String>,
    pub hidden_attribute: bool,
    pub invisibility: i8,
    pub name: Option<String>,
    pub range: i32,
    pub show_in_popup_attribute: bool,
}

impl VerbInfo {
    /// Creates a hidden client movement verb (e.g. `".north"`, `".center"`).
    pub fn hidden_client_verb(name: impl Into<String>) -> Self {
        Self {
            accessibility: VerbAccessibility::Usr,
            arguments: Vec::new(),
            category: Some(String::new()),
            hidden_attribute: true,
            invisibility: 0,
            name: Some(name.into()),
            range: 0,
            show_in_popup_attribute: false,
        }
    }

    pub fn write(&self, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        // Exact order: 0: Accessibility, 1: Arguments, 2: Category, 3: HiddenAttribute,
        // 4: Invisibility, 5: Name, 6: Range, 7: ShowInPopupAttribute
        w.write_u8(self.accessibility as u8);
        w.write_array(Some(&self.arguments), |w, arg| arg.write(w, schema));
        w.write_mapped_string_field(self.category.as_deref(), schema.core.string);
        w.write_bool(self.hidden_attribute);
        w.write_i8(self.invisibility);
        w.write_mapped_string_field(self.name.as_deref(), schema.core.string);
        w.write_i32(self.range);
        w.write_bool(self.show_in_popup_attribute);
    }

    pub fn read(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let accessibility = VerbAccessibility::from_u8(r.read_u8()?)?;
        let arguments = r.read_array(|r| VerbArg::read(r, schema))?.unwrap_or_default();
        let category = r.read_mapped_string_field(schema.core.string)?;
        let hidden_attribute = r.read_bool()?;
        let invisibility = r.read_i8()?;
        let name = r.read_mapped_string_field(schema.core.string)?;
        let range = r.read_i32()?;
        let show_in_popup_attribute = r.read_bool()?;
        Ok(Self {
            accessibility,
            arguments,
            category,
            hidden_attribute,
            invisibility,
            name,
            range,
            show_in_popup_attribute,
        })
    }
}

/// Returns the 9 pre-registered hidden BYOND movement verbs (`.north` .. `.center`).
pub fn standard_movement_verbs() -> Vec<VerbInfo> {
    STANDARD_MOVEMENT_VERBS
        .iter()
        .map(|&name| VerbInfo::hidden_client_verb(name))
        .collect()
}

// ---------- S->C Entity Events ----------

/// `NewAppearancesEvent` (TypeID `273`): Deflate-compressed delta appearances.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewAppearancesEvent {
    pub data: Vec<u8>,
}

impl NewAppearancesEvent {
    pub fn encode_payload(&self, schema: &ProtocolSchema, dict: &MappedStrings) -> Vec<u8> {
        let mut w = NetSerWriter::with_capacity(dict, 8 + self.data.len());
        w.write_varuint32(schema.core.new_appearances_event);
        w.write_bytes(Some(&self.data));
        w.into_bytes()
    }

    pub fn into_msg_entity(
        &self,
        tick: u32,
        seq: u32,
        schema: &ProtocolSchema,
        dict: &MappedStrings,
    ) -> MsgEntity {
        MsgEntity::system_message(tick, seq, self.encode_payload(schema, dict))
    }

    pub fn decode_body(r: &mut NetSerReader<'_>) -> Result<Self> {
        let data = r.read_bytes()?.unwrap_or_default();
        Ok(Self { data })
    }
}

/// `RemoveAppearancesEvent` (TypeID `271`): sweeps unused appearance IDs on client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoveAppearancesEvent {
    pub appearances: Vec<u32>,
}

impl RemoveAppearancesEvent {
    pub fn encode_payload(&self, schema: &ProtocolSchema, dict: &MappedStrings) -> Vec<u8> {
        let mut w = NetSerWriter::with_capacity(dict, 8 + self.appearances.len() * 2);
        w.write_varuint32(schema.core.remove_appearances_event);
        w.write_array(Some(&self.appearances), |w, &id| w.write_u32(id));
        w.into_bytes()
    }

    pub fn into_msg_entity(
        &self,
        tick: u32,
        seq: u32,
        schema: &ProtocolSchema,
        dict: &MappedStrings,
    ) -> MsgEntity {
        MsgEntity::system_message(tick, seq, self.encode_payload(schema, dict))
    }

    pub fn decode_body(r: &mut NetSerReader<'_>) -> Result<Self> {
        let appearances = r.read_array(|r| r.read_u32())?.unwrap_or_default();
        Ok(Self { appearances })
    }
}

/// `AnimationEvent` (TypeID `277`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnimationEvent {
    pub chain_anim: bool,
    pub delay: i32,
    pub duration_ticks_100ns: i64,
    pub easing: i32,
    pub entity: i32,
    pub flags: i32,
    pub loop_count: i32,
    pub target_appearance_id: u32,
    pub turf_id: Option<u32>,
}

impl AnimationEvent {
    pub fn encode_payload(&self, schema: &ProtocolSchema, dict: &MappedStrings) -> Vec<u8> {
        // Exact order: 0: ChainAnim, 1: Delay, 2: Duration, 3: Easing, 4: Entity,
        // 5: Flags, 6: Loop, 7: TargetAppearanceId, 8: TurfId
        let mut w = NetSerWriter::with_capacity(dict, 32);
        w.write_varuint32(schema.core.animation_event);
        w.write_bool(self.chain_anim);
        w.write_i32(self.delay);
        w.write_timespan(self.duration_ticks_100ns);
        w.write_i32(self.easing);
        w.write_i32(self.entity);
        w.write_i32(self.flags);
        w.write_i32(self.loop_count);
        w.write_u32(self.target_appearance_id);
        w.write_nullable(self.turf_id, |w, id| w.write_u32(id));
        w.into_bytes()
    }

    pub fn decode_body(r: &mut NetSerReader<'_>) -> Result<Self> {
        Ok(Self {
            chain_anim: r.read_bool()?,
            delay: r.read_i32()?,
            duration_ticks_100ns: r.read_timespan()?,
            easing: r.read_i32()?,
            entity: r.read_i32()?,
            flags: r.read_i32()?,
            loop_count: r.read_i32()?,
            target_appearance_id: r.read_u32()?,
            turf_id: r.read_nullable(|r| r.read_u32())?,
        })
    }
}

/// `FlickEvent` (TypeID `274`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlickEvent {
    pub client_ref: ClientObjectReference,
    pub icon_id: i32,
    pub icon_state: Option<String>,
}

impl FlickEvent {
    pub fn encode_payload(&self, schema: &ProtocolSchema, dict: &MappedStrings) -> Vec<u8> {
        // Exact order: 0: ClientRef, 1: IconId, 2: IconState
        let mut w = NetSerWriter::new(dict);
        w.write_varuint32(schema.core.flick_event);
        self.client_ref.write(&mut w);
        w.write_i32(self.icon_id);
        w.write_mapped_string_field(self.icon_state.as_deref(), schema.core.string);
        w.into_bytes()
    }

    pub fn decode_body(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let client_ref = ClientObjectReference::read(r)?;
        let icon_id = r.read_i32()?;
        let icon_state = r.read_mapped_string_field(schema.core.string)?;
        Ok(Self {
            client_ref,
            icon_id,
            icon_state,
        })
    }
}

/// `AddScreenObjectEvent` (TypeID `263`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddScreenObjectEvent {
    pub screen_object: i32,
}

impl AddScreenObjectEvent {
    pub fn encode_payload(&self, schema: &ProtocolSchema, dict: &MappedStrings) -> Vec<u8> {
        let mut w = NetSerWriter::with_capacity(dict, 8);
        w.write_varuint32(schema.core.add_screen_object_event);
        w.write_i32(self.screen_object);
        w.into_bytes()
    }

    pub fn into_msg_entity(
        &self,
        tick: u32,
        seq: u32,
        schema: &ProtocolSchema,
        dict: &MappedStrings,
    ) -> MsgEntity {
        MsgEntity::system_message(tick, seq, self.encode_payload(schema, dict))
    }

    pub fn decode_body(r: &mut NetSerReader<'_>) -> Result<Self> {
        Ok(Self {
            screen_object: r.read_i32()?,
        })
    }
}

/// `RemoveScreenObjectEvent` (TypeID `262`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemoveScreenObjectEvent {
    pub screen_object: i32,
}

impl RemoveScreenObjectEvent {
    pub fn encode_payload(&self, schema: &ProtocolSchema, dict: &MappedStrings) -> Vec<u8> {
        let mut w = NetSerWriter::with_capacity(dict, 8);
        w.write_varuint32(schema.core.remove_screen_object_event);
        w.write_i32(self.screen_object);
        w.into_bytes()
    }

    pub fn into_msg_entity(
        &self,
        tick: u32,
        seq: u32,
        schema: &ProtocolSchema,
        dict: &MappedStrings,
    ) -> MsgEntity {
        MsgEntity::system_message(tick, seq, self.encode_payload(schema, dict))
    }

    pub fn decode_body(r: &mut NetSerReader<'_>) -> Result<Self> {
        Ok(Self {
            screen_object: r.read_i32()?,
        })
    }
}

/// `AddClientImageEvent` (TypeID `270`, S->C): attaches a nullspace `ImageEntity`
/// to an existing `AttachedEntity` (`!= 0`) or to a turf at `TurfCoords = [x, y, z]`
/// (when `AttachedEntity == 0`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AddClientImageEvent {
    pub attached_entity: i32,
    pub image_entity: i32,
    pub turf_coords: [f32; 3],
}

impl AddClientImageEvent {
    #[inline]
    pub const fn for_entity(attached_entity: i32, image_entity: i32) -> Self {
        Self {
            attached_entity,
            image_entity,
            turf_coords: [0.0, 0.0, 0.0],
        }
    }

    #[inline]
    pub const fn for_turf(turf_x: i32, turf_y: i32, turf_z: i32, image_entity: i32) -> Self {
        Self {
            attached_entity: 0,
            image_entity,
            turf_coords: [turf_x as f32, turf_y as f32, turf_z as f32],
        }
    }

    pub fn encode_payload(&self, schema: &ProtocolSchema, dict: &MappedStrings) -> Vec<u8> {
        // Exact Ordinal order from schema/opendream_299.2.2.json:
        // 0: AttachedEntity (NetEntity), 1: ImageEntity (NetEntity), 2: TurfCoords (Vector3)
        let mut w = NetSerWriter::with_capacity(dict, 24);
        w.write_varuint32(schema.core.add_client_image_event);
        w.write_i32(self.attached_entity);
        w.write_i32(self.image_entity);
        w.write_vec3(
            self.turf_coords[0],
            self.turf_coords[1],
            self.turf_coords[2],
        );
        w.into_bytes()
    }

    pub fn into_msg_entity(
        &self,
        tick: u32,
        seq: u32,
        schema: &ProtocolSchema,
        dict: &MappedStrings,
    ) -> MsgEntity {
        MsgEntity::system_message(tick, seq, self.encode_payload(schema, dict))
    }

    pub fn decode_body(r: &mut NetSerReader<'_>) -> Result<Self> {
        let attached_entity = r.read_i32()?;
        let image_entity = r.read_i32()?;
        let turf_coords = r.read_vec3()?;
        Ok(Self {
            attached_entity,
            image_entity,
            turf_coords,
        })
    }
}

/// `RemoveClientImageEvent` (TypeID `269`, S->C): detaches a nullspace `ImageEntity`
/// from `AttachedEntity` (`!= 0`) or turf `TurfCoords` (`AttachedEntity == 0`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemoveClientImageEvent {
    pub attached_entity: i32,
    pub image_entity: i32,
    pub turf_coords: [f32; 3],
}

impl RemoveClientImageEvent {
    #[inline]
    pub const fn for_entity(attached_entity: i32, image_entity: i32) -> Self {
        Self {
            attached_entity,
            image_entity,
            turf_coords: [0.0, 0.0, 0.0],
        }
    }

    #[inline]
    pub const fn for_turf(turf_x: i32, turf_y: i32, turf_z: i32, image_entity: i32) -> Self {
        Self {
            attached_entity: 0,
            image_entity,
            turf_coords: [turf_x as f32, turf_y as f32, turf_z as f32],
        }
    }

    pub fn encode_payload(&self, schema: &ProtocolSchema, dict: &MappedStrings) -> Vec<u8> {
        // Exact Ordinal order from schema/opendream_299.2.2.json:
        // 0: AttachedEntity (NetEntity), 1: ImageEntity (NetEntity), 2: TurfCoords (Vector3)
        let mut w = NetSerWriter::with_capacity(dict, 24);
        w.write_varuint32(schema.core.remove_client_image_event);
        w.write_i32(self.attached_entity);
        w.write_i32(self.image_entity);
        w.write_vec3(
            self.turf_coords[0],
            self.turf_coords[1],
            self.turf_coords[2],
        );
        w.into_bytes()
    }

    pub fn into_msg_entity(
        &self,
        tick: u32,
        seq: u32,
        schema: &ProtocolSchema,
        dict: &MappedStrings,
    ) -> MsgEntity {
        MsgEntity::system_message(tick, seq, self.encode_payload(schema, dict))
    }

    pub fn decode_body(r: &mut NetSerReader<'_>) -> Result<Self> {
        let attached_entity = r.read_i32()?;
        let image_entity = r.read_i32()?;
        let turf_coords = r.read_vec3()?;
        Ok(Self {
            attached_entity,
            image_entity,
            turf_coords,
        })
    }
}

/// `AllVerbsEvent` (TypeID `319`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllVerbsEvent {
    pub verbs: Vec<VerbInfo>,
}

impl AllVerbsEvent {
    /// Creates an `AllVerbsEvent` pre-seeded with the 9 hidden movement verbs
    /// (`.north`..`.center`) followed by any extra verbs.
    pub fn with_movement_verbs(mut extra_verbs: Vec<VerbInfo>) -> Self {
        let mut verbs = standard_movement_verbs();
        verbs.append(&mut extra_verbs);
        Self { verbs }
    }

    pub fn encode_payload(&self, schema: &ProtocolSchema, dict: &MappedStrings) -> Vec<u8> {
        let mut w = NetSerWriter::new(dict);
        w.write_varuint32(schema.core.all_verbs_event);
        w.write_list_field(Some(&self.verbs), schema.core.list_verb_info, |w, v| {
            v.write(w, schema)
        });
        w.into_bytes()
    }

    pub fn into_msg_entity(
        &self,
        tick: u32,
        seq: u32,
        schema: &ProtocolSchema,
        dict: &MappedStrings,
    ) -> MsgEntity {
        MsgEntity::system_message(tick, seq, self.encode_payload(schema, dict))
    }

    pub fn decode_body(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let verbs = r
            .read_list_field(schema.core.list_verb_info, |r| VerbInfo::read(r, schema))?
            .unwrap_or_default();
        Ok(Self { verbs })
    }
}

/// `RegisterVerbEvent` (TypeID `316`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegisterVerbEvent {
    pub verb_id: i32,
    pub verb_info: VerbInfo,
}

impl RegisterVerbEvent {
    pub fn encode_payload(&self, schema: &ProtocolSchema, dict: &MappedStrings) -> Vec<u8> {
        // Exact order: 0: VerbId, 1: VerbInfo
        let mut w = NetSerWriter::new(dict);
        w.write_varuint32(schema.core.register_verb_event);
        w.write_i32(self.verb_id);
        self.verb_info.write(&mut w, schema);
        w.into_bytes()
    }

    pub fn decode_body(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let verb_id = r.read_i32()?;
        let verb_info = VerbInfo::read(r, schema)?;
        Ok(Self { verb_id, verb_info })
    }
}

/// `UpdateClientVerbsEvent` (TypeID `313`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateClientVerbsEvent {
    pub verb_ids: Vec<i32>,
}

impl UpdateClientVerbsEvent {
    /// Creates an `UpdateClientVerbsEvent` granting the 9 standard movement verb IDs (`0..9`)
    /// plus any extra verb IDs.
    pub fn with_movement_verb_ids(extra: impl IntoIterator<Item = i32>) -> Self {
        let mut verb_ids: Vec<i32> = (0..STANDARD_MOVEMENT_VERBS.len() as i32).collect();
        verb_ids.extend(extra);
        Self { verb_ids }
    }

    pub fn encode_payload(&self, schema: &ProtocolSchema, dict: &MappedStrings) -> Vec<u8> {
        let mut w = NetSerWriter::new(dict);
        w.write_varuint32(schema.core.update_client_verbs_event);
        w.write_list_field(Some(&self.verb_ids), schema.core.list_int32, |w, &id| {
            w.write_i32(id)
        });
        w.into_bytes()
    }

    pub fn into_msg_entity(
        &self,
        tick: u32,
        seq: u32,
        schema: &ProtocolSchema,
        dict: &MappedStrings,
    ) -> MsgEntity {
        MsgEntity::system_message(tick, seq, self.encode_payload(schema, dict))
    }

    pub fn decode_body(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let verb_ids = r
            .read_list_field(schema.core.list_int32, |r| r.read_i32())?
            .unwrap_or_default();
        Ok(Self { verb_ids })
    }
}

// ---------- C->S Entity Events ----------

/// `AtomClickedEvent` (TypeID `307`, C->S).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtomClickedEvent {
    pub clicked_atom: ClientObjectReference,
    pub params: ClickParams,
}

impl AtomClickedEvent {
    pub fn encode_payload(&self, schema: &ProtocolSchema, dict: &MappedStrings) -> Vec<u8> {
        // Exact order: 0: ClickedAtom, 1: Params
        let mut w = NetSerWriter::new(dict);
        w.write_varuint32(schema.core.atom_clicked_event);
        self.clicked_atom.write(&mut w);
        self.params.write(&mut w, schema);
        w.into_bytes()
    }

    pub fn decode_body(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let clicked_atom = ClientObjectReference::read(r)?;
        let params = ClickParams::read(r, schema)?;
        Ok(Self {
            clicked_atom,
            params,
        })
    }
}

/// `AtomDraggedEvent` (TypeID `305`, C->S).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtomDraggedEvent {
    pub over_atom: Option<ClientObjectReference>,
    pub params: ClickParams,
    pub src_atom: ClientObjectReference,
}

impl AtomDraggedEvent {
    pub fn encode_payload(&self, schema: &ProtocolSchema, dict: &MappedStrings) -> Vec<u8> {
        // Exact order: 0: OverAtom, 1: Params, 2: SrcAtom
        let mut w = NetSerWriter::new(dict);
        w.write_varuint32(schema.core.atom_dragged_event);
        w.write_nullable(self.over_atom, |w, r| r.write(w));
        self.params.write(&mut w, schema);
        self.src_atom.write(&mut w);
        w.into_bytes()
    }

    pub fn decode_body(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let over_atom = r.read_nullable(ClientObjectReference::read)?;
        let params = ClickParams::read(r, schema)?;
        let src_atom = ClientObjectReference::read(r)?;
        Ok(Self {
            over_atom,
            params,
            src_atom,
        })
    }
}

/// `StatClickedEvent` (TypeID `300`, C->S).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatClickedEvent {
    pub params: ClickParams,
    pub atom_ref: String,
}

impl StatClickedEvent {
    pub fn encode_payload(&self, schema: &ProtocolSchema, dict: &MappedStrings) -> Vec<u8> {
        // Exact order: 0: Params, 1: AtomRef
        let mut w = NetSerWriter::new(dict);
        w.write_varuint32(schema.core.stat_clicked_event);
        self.params.write(&mut w, schema);
        w.write_mapped_string_field(Some(&self.atom_ref), schema.core.string);
        w.into_bytes()
    }

    pub fn decode_body(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let params = ClickParams::read(r, schema)?;
        let atom_ref = r
            .read_mapped_string_field(schema.core.string)?
            .unwrap_or_default();
        Ok(Self { params, atom_ref })
    }
}

/// Shared layout for `MouseEnteredEvent` (`304`), `MouseExitedEvent` (`303`),
/// and `MouseMoveEvent` (`302`): `[0] Params`, `[1] Atom`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MouseAtomEvent {
    pub params: ClickParams,
    pub atom: ClientObjectReference,
}

impl MouseAtomEvent {
    pub fn encode_payload(
        &self,
        event_type_id: u32,
        schema: &ProtocolSchema,
        dict: &MappedStrings,
    ) -> Vec<u8> {
        let mut w = NetSerWriter::new(dict);
        w.write_varuint32(event_type_id);
        self.params.write(&mut w, schema);
        self.atom.write(&mut w);
        w.into_bytes()
    }

    pub fn decode_body(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let params = ClickParams::read(r, schema)?;
        let atom = ClientObjectReference::read(r)?;
        Ok(Self { params, atom })
    }
}

/// Polymorphic `object?` argument value carried by `ExecuteVerbEvent.Arguments`.
#[derive(Clone, Debug, PartialEq)]
pub enum VerbArgValue {
    Null,
    String(String),
    Int(i32),
    Float(f32),
    Double(f64),
    Bool(bool),
    Color([f32; 4]),
    ObjectRef(ClientObjectReference),
}

impl VerbArgValue {
    pub fn write_polymorphic(&self, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        let c = &schema.core;
        match self {
            Self::Null => w.write_varuint32(0),
            Self::String(s) => w.write_mapped_string_field(Some(s), c.string),
            Self::Int(v) => {
                w.write_varuint32(c.int32);
                w.write_i32(*v);
            }
            Self::Float(v) => {
                w.write_varuint32(c.single);
                w.write_f32(*v);
            }
            Self::Double(v) => {
                w.write_varuint32(c.double);
                w.write_f64(*v);
            }
            Self::Bool(v) => {
                w.write_varuint32(c.boolean);
                w.write_bool(*v);
            }
            Self::Color([r, g, b, a]) => {
                w.write_varuint32(c.color);
                w.write_color_rgba_f32(*r, *g, *b, *a);
            }
            Self::ObjectRef(obj) => {
                w.write_varuint32(c.client_object_reference);
                obj.write(w);
            }
        }
    }

    pub fn read_polymorphic(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let Some(tid) = r.read_polymorphic_type_id()? else {
            return Ok(Self::Null);
        };
        let c = &schema.core;
        if tid == c.string {
            Ok(match r.read_mapped_string()? {
                Some(s) => Self::String(s),
                None => Self::Null,
            })
        } else if tid == c.int32 {
            Ok(Self::Int(r.read_i32()?))
        } else if tid == c.single {
            Ok(Self::Float(r.read_f32()?))
        } else if tid == c.double {
            Ok(Self::Double(r.read_f64()?))
        } else if tid == c.boolean {
            Ok(Self::Bool(r.read_bool()?))
        } else if tid == c.color {
            Ok(Self::Color(r.read_color_rgba_f32()?))
        } else if tid == c.client_object_reference {
            Ok(Self::ObjectRef(ClientObjectReference::read(r)?))
        } else {
            bail!(
                "ExecuteVerbEvent unsupported argument TypeID {tid} ({})",
                schema.type_name(tid).unwrap_or("unknown")
            );
        }
    }
}

/// `ExecuteVerbEvent` (TypeID `318`, C->S).
#[derive(Clone, Debug, PartialEq)]
pub struct ExecuteVerbEvent {
    pub arguments: Vec<VerbArgValue>,
    pub src: ClientObjectReference,
    pub verb_id: i32,
}

impl ExecuteVerbEvent {
    pub fn encode_payload(&self, schema: &ProtocolSchema, dict: &MappedStrings) -> Vec<u8> {
        // Exact order: 0: Arguments (object[]), 1: Src, 2: VerbId
        let mut w = NetSerWriter::new(dict);
        w.write_varuint32(schema.core.execute_verb_event);
        w.write_array(Some(&self.arguments), |w, arg| {
            arg.write_polymorphic(w, schema)
        });
        self.src.write(&mut w);
        w.write_i32(self.verb_id);
        w.into_bytes()
    }

    pub fn decode_body(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let arguments = r
            .read_array(|r| VerbArgValue::read_polymorphic(r, schema))?
            .unwrap_or_default();
        let src = ClientObjectReference::read(r)?;
        let verb_id = r.read_i32()?;
        Ok(Self {
            arguments,
            src,
            verb_id,
        })
    }
}

/// `RegisterRepeatVerbEvent` (`317`) and `UnregisterRepeatVerbEvent` (`315`) (C->S).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepeatVerbEvent {
    pub src: ClientObjectReference,
    pub verb_id: i32,
}

impl RepeatVerbEvent {
    pub fn encode_payload(
        &self,
        register: bool,
        schema: &ProtocolSchema,
        dict: &MappedStrings,
    ) -> Vec<u8> {
        // Exact order: 0: Src, 1: VerbId
        let mut w = NetSerWriter::new(dict);
        w.write_varuint32(if register {
            schema.core.register_repeat_verb_event
        } else {
            schema.core.unregister_repeat_verb_event
        });
        self.src.write(&mut w);
        w.write_i32(self.verb_id);
        w.into_bytes()
    }

    pub fn decode_body(r: &mut NetSerReader<'_>) -> Result<Self> {
        let src = ClientObjectReference::read(r)?;
        let verb_id = r.read_i32()?;
        Ok(Self { src, verb_id })
    }
}

/// Decoded Client -> Server OpenDream entity event from [`MsgEntity::payload`].
#[derive(Clone, Debug, PartialEq)]
pub enum ClientEntityEvent {
    AtomClicked(AtomClickedEvent),
    AtomDragged(AtomDraggedEvent),
    StatClicked(StatClickedEvent),
    MouseEntered(MouseAtomEvent),
    MouseExited(MouseAtomEvent),
    MouseMove(MouseAtomEvent),
    ExecuteVerb(ExecuteVerbEvent),
    RegisterRepeatVerb(RepeatVerbEvent),
    UnregisterRepeatVerb(RepeatVerbEvent),
    Unknown { type_id: u32 },
}

impl ClientEntityEvent {
    /// Decodes a polymorphic C->S `EntityEventArgs` payload from [`MsgEntity`].
    pub fn decode_payload(
        payload: &[u8],
        schema: &ProtocolSchema,
        dict: &MappedStrings,
    ) -> Result<Self> {
        let mut r = NetSerReader::new(payload, dict);
        let Some(tid) = r.read_polymorphic_type_id()? else {
            bail!("MsgEntity payload had null EntityEventArgs (TypeID 0)");
        };
        let c = &schema.core;
        if tid == c.atom_clicked_event {
            Ok(Self::AtomClicked(AtomClickedEvent::decode_body(&mut r, schema)?))
        } else if tid == c.atom_dragged_event {
            Ok(Self::AtomDragged(AtomDraggedEvent::decode_body(&mut r, schema)?))
        } else if tid == c.stat_clicked_event {
            Ok(Self::StatClicked(StatClickedEvent::decode_body(&mut r, schema)?))
        } else if tid == c.mouse_entered_event {
            Ok(Self::MouseEntered(MouseAtomEvent::decode_body(&mut r, schema)?))
        } else if tid == c.mouse_exited_event {
            Ok(Self::MouseExited(MouseAtomEvent::decode_body(&mut r, schema)?))
        } else if tid == c.mouse_move_event {
            Ok(Self::MouseMove(MouseAtomEvent::decode_body(&mut r, schema)?))
        } else if tid == c.execute_verb_event {
            Ok(Self::ExecuteVerb(ExecuteVerbEvent::decode_body(&mut r, schema)?))
        } else if tid == c.register_repeat_verb_event {
            Ok(Self::RegisterRepeatVerb(RepeatVerbEvent::decode_body(&mut r)?))
        } else if tid == c.unregister_repeat_verb_event {
            Ok(Self::UnregisterRepeatVerb(RepeatVerbEvent::decode_body(&mut r)?))
        } else {
            Ok(Self::Unknown { type_id: tid })
        }
    }
}

// ============================================================================
// Per-Player Minimal 5-Component ECS Scene Diff Tracker (Ss14PlayerScene)
// ============================================================================

/// Movable atom tracked in [`Ss14PlayerScene`].
#[derive(Clone, Debug, PartialEq)]
pub struct SceneAtom {
    pub name: String,
    pub position: [f32; 2],
    pub appearance_id: u32,
}

/// Nullspace HUD screen object tracked in [`Ss14PlayerScene`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneScreenObject {
    pub name: String,
    pub appearance_id: u32,
    pub screen_location: ScreenLocation,
}

/// Attachment target for a BYOND `client.images` overlay ([`SceneClientImage`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClientImageTarget {
    /// Attached to an existing world entity (`NetEntity != 0`, e.g. a movable atom or Eye).
    Entity(i32),
    /// Attached to a turf at world coordinates `(x, y, z)` (`AttachedEntity = 0`).
    Turf { x: i32, y: i32, z: i32 },
}

impl ClientImageTarget {
    /// Sentinel target for nullspace-only child entities (such as clickable `vis_contents`
    /// children) that `OpenDreamClient` resolves directly via `EntityManager` rather than
    /// `ClientImagesSystem`. Spawns/updates/deletes the nullspace entity in `MsgState`
    /// without emitting redundant `AddClientImageEvent` / `RemoveClientImageEvent` packets.
    pub const NULLSPACE_ONLY: Self = Self::Turf {
        x: -1_000_000,
        y: -1_000_000,
        z: -1,
    };

    /// Returns `true` when this target is an unrenderable nullspace-only sentinel
    /// (`Turf` with `z < 0`, which can never match any real 1-based BYOND/OpenDream `MapId`).
    #[inline]
    pub const fn is_nullspace_only(self) -> bool {
        matches!(self, Self::Turf { z, .. } if z < 0)
    }

    #[inline]
    pub const fn to_add_event(self, image_entity: i32) -> AddClientImageEvent {
        match self {
            Self::Entity(attached) => AddClientImageEvent::for_entity(attached, image_entity),
            Self::Turf { x, y, z } => AddClientImageEvent::for_turf(x, y, z, image_entity),
        }
    }

    #[inline]
    pub const fn to_remove_event(self, image_entity: i32) -> RemoveClientImageEvent {
        match self {
            Self::Entity(attached) => RemoveClientImageEvent::for_entity(attached, image_entity),
            Self::Turf { x, y, z } => RemoveClientImageEvent::for_turf(x, y, z, image_entity),
        }
    }
}

/// Nullspace BYOND `client.images` overlay tracked in [`Ss14PlayerScene`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneClientImage {
    pub name: String,
    pub appearance_id: u32,
    pub target: ClientImageTarget,
}

#[derive(Clone, Debug)]
struct SentAtom {
    state: SceneAtom,
    last_modified_tick: u32,
}

#[derive(Clone, Debug)]
struct SentScreenObject {
    state: SceneScreenObject,
    last_modified_tick: u32,
}

#[derive(Clone, Debug)]
struct SentClientImage {
    state: SceneClientImage,
    last_modified_tick: u32,
}

/// Output of [`Ss14PlayerScene::build_tick_diff`] for a single simulation tick.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneTickDiff {
    pub game_state: GameState,
    pub screen_adds: Vec<AddScreenObjectEvent>,
    pub screen_removes: Vec<RemoveScreenObjectEvent>,
    pub client_image_adds: Vec<AddClientImageEvent>,
    pub client_image_removes: Vec<RemoveClientImageEvent>,
}

#[inline]
fn scene_atom_eq(a: &SceneAtom, b: &SceneAtom) -> bool {
    a.name == b.name
        && a.appearance_id == b.appearance_id
        && a.position[0].to_bits() == b.position[0].to_bits()
        && a.position[1].to_bits() == b.position[1].to_bits()
}

/// First dynamic `NetEntity` ID reserved for movable atoms and HUD screen objects.
///
/// IDs `1..FIRST_DYNAMIC_NET_ENTITY` are reserved for per-player infrastructure
/// entities (`1`/`2` initial Map/Grid, `3` Eye, `4..9999` fresh Map/Grid pairs
/// allocated on Z-level transitions) so infra and gameplay entities never collide.
pub const FIRST_DYNAMIC_NET_ENTITY: i32 = 10_000;
const FIRST_INFRA_NET_ENTITY: i32 = 4;

#[derive(Clone, Debug)]
struct SceneChunk {
    tiles: Vec<Tile>,
    non_empty_count: usize,
}

/// Manages the minimal ECS graph for a single connected SS14 / OpenDream client:
/// - Map entity (`MetaData`, `Transform`, `Map`)
/// - 16×16 `MapGrid` entity (`MetaData`, `Transform`, `MapGrid`) with chunk-level
///   diffing (`MapGridComponentState` on initial/full sync and Z-level transitions,
///   `MapGridComponentDeltaState` on subsequent ticks)
/// - Eye entity (`MetaData`, `Transform`, `DMISprite`, `DreamMobSight`) bound to
///   `SessionState.controlled_entity`
/// - Visible movable atom entities (spawn, transform/sprite delta, and `entity_deletions`)
/// - Nullspace HUD screen entities (`parent_id = 0` + `AddScreenObjectEvent` /
///   `RemoveScreenObjectEvent`)
#[derive(Debug)]
pub struct Ss14PlayerScene {
    pub user_id: Uuid,
    pub user_name: String,
    pub map_id: i32,
    pub map_entity: i32,
    pub grid_entity: i32,
    pub eye_entity: i32,
    ping_ms: i16,
    sent_ping_ms: i16,

    // Z-level infrastructure entity lifecycle (avoids mutating MapComponent.MapId in place)
    next_infra_entity: i32,
    infra_dirty: bool,
    grid_dirty: bool,
    eye_parent_dirty: bool,
    atoms_need_reparent: bool,
    pending_infra_deletions: Vec<i32>,
    sent_map_id: Option<i32>,
    sent_map_entity: Option<i32>,
    sent_grid_entity: Option<i32>,

    // Grid 16x16 chunk storage + dirty tracker
    chunks: HashMap<(i32, i32), SceneChunk>,
    dirty_chunks: HashSet<(i32, i32)>,
    last_tile_modified_tick: u32,

    // Eye state
    eye_name: String,
    eye_position: [f32; 2],
    eye_appearance_id: u32,
    eye_sight: DreamMobSightComponentState,
    eye_dirty_metadata: bool,
    eye_dirty_transform: bool,
    eye_dirty_sprite: bool,
    eye_dirty_sight: bool,
    eye_dirty_particles: bool,

    // Desired vs sent movable atoms + incremental dirty set
    desired_atoms: HashMap<i32, SceneAtom>,
    sent_atoms: HashMap<i32, SentAtom>,
    dirty_atoms: HashSet<i32>,

    // Optional DreamParticlesComponent state keyed by NetEntity (atoms or Eye)
    desired_particles: HashMap<i32, ParticleData>,
    sent_particles: HashMap<i32, ParticleData>,

    // Desired vs sent nullspace HUD screen objects + incremental dirty set
    desired_screen: HashMap<i32, SceneScreenObject>,
    sent_screen: HashMap<i32, SentScreenObject>,
    dirty_screen: HashSet<i32>,

    // Desired vs sent nullspace BYOND client.images + incremental dirty set
    desired_client_images: HashMap<i32, SceneClientImage>,
    sent_client_images: HashMap<i32, SentClientImage>,
    dirty_client_images: HashSet<i32>,
    /// Reverse index `attached_entity -> [client_image_net_entity]` for O(1) detachment
    /// when a movable atom is removed instead of scanning all `desired_client_images`.
    images_by_entity: HashMap<i32, Vec<i32>>,

    // Incremental appearance IDs introduced/changed since last delta drain
    dirty_appearance_ids: HashSet<u32>,

    has_sent_initial: bool,
    last_sent_tick: u32,
}

impl Ss14PlayerScene {
    /// Creates a new per-player scene with dedicated Map (`1`), Grid (`2`), and Eye (`3`) IDs.
    pub fn new(user_id: Uuid, user_name: impl Into<String>, map_id: i32) -> Self {
        Self {
            user_id,
            user_name: user_name.into(),
            map_id,
            map_entity: 1,
            grid_entity: 2,
            eye_entity: 3,
            ping_ms: 0,
            sent_ping_ms: 0,
            next_infra_entity: FIRST_INFRA_NET_ENTITY,
            infra_dirty: false,
            grid_dirty: false,
            eye_parent_dirty: false,
            atoms_need_reparent: false,
            pending_infra_deletions: Vec::new(),
            sent_map_id: None,
            sent_map_entity: None,
            sent_grid_entity: None,
            chunks: HashMap::new(),
            dirty_chunks: HashSet::new(),
            last_tile_modified_tick: 0,
            eye_name: "Eye".to_string(),
            eye_position: [0.5, 0.5],
            eye_appearance_id: 0,
            eye_sight: DreamMobSightComponentState::default(),
            eye_dirty_metadata: false,
            eye_dirty_transform: true,
            eye_dirty_sprite: true,
            eye_dirty_sight: true,
            eye_dirty_particles: false,
            desired_atoms: HashMap::new(),
            sent_atoms: HashMap::new(),
            dirty_atoms: HashSet::new(),
            desired_particles: HashMap::new(),
            sent_particles: HashMap::new(),
            desired_screen: HashMap::new(),
            sent_screen: HashMap::new(),
            dirty_screen: HashSet::new(),
            desired_client_images: HashMap::new(),
            sent_client_images: HashMap::new(),
            dirty_client_images: HashSet::new(),
            images_by_entity: HashMap::new(),
            dirty_appearance_ids: HashSet::new(),
            has_sent_initial: false,
            last_sent_tick: 0,
        }
    }

    /// Returns `true` once the initial full `GameState` snapshot has been built.
    #[inline]
    pub fn has_sent_initial(&self) -> bool {
        self.has_sent_initial
    }

    /// Updates the player's reported ping in milliseconds echoed in [`SessionState::ping`].
    #[inline]
    pub fn set_ping_ms(&mut self, ping_ms: i16) {
        self.ping_ms = ping_ms;
    }

    /// Updates the display name of the player's Eye entity.
    pub fn set_eye_name(&mut self, name: impl Into<String>) {
        let name = name.into();
        if self.eye_name != name {
            self.eye_name = name;
            self.eye_dirty_metadata = true;
        }
    }

    /// Allocates a fresh `(map_entity, grid_entity)` pair in `4..FIRST_DYNAMIC_NET_ENTITY`
    /// that never collides with `eye_entity`, currently active/retired infra IDs, or
    /// any ID queued in `pending_infra_deletions`.
    fn alloc_infra_pair(&mut self, avoid_a: i32, avoid_b: i32) -> (i32, i32) {
        loop {
            if self.next_infra_entity + 1 >= FIRST_DYNAMIC_NET_ENTITY {
                self.next_infra_entity = FIRST_INFRA_NET_ENTITY;
            }
            let map_id = self.next_infra_entity;
            let grid_id = map_id + 1;
            self.next_infra_entity = map_id + 2;
            let collides = map_id == self.map_entity
                || map_id == self.grid_entity
                || map_id == self.eye_entity
                || map_id == avoid_a
                || map_id == avoid_b
                || grid_id == self.map_entity
                || grid_id == self.grid_entity
                || grid_id == self.eye_entity
                || grid_id == avoid_a
                || grid_id == avoid_b
                || self.pending_infra_deletions.contains(&map_id)
                || self.pending_infra_deletions.contains(&grid_id);
            if !collides {
                return (map_id, grid_id);
            }
        }
    }

    /// Switches the active z-level / `MapId`, clearing cached tiles from the old map.
    ///
    /// Once the initial full state has been sent, RobustToolbox's `SharedMapSystem`
    /// forbids mutating `MapComponent.MapId` on an existing entity. Instead, we stay
    /// in incremental delta mode (`from_sequence = last_sent_tick`), retire the old
    /// Map & Grid entities into `pending_infra_deletions`, allocate a fresh Map & Grid
    /// pair, and reparent `Eye` and surviving movable atoms onto the new Grid in the
    /// same `GameState` (where `entity_states` are applied before `entity_deletions`).
    pub fn set_map_id(&mut self, map_id: i32) {
        if self.map_id == map_id {
            return;
        }
        self.map_id = map_id;
        self.chunks.clear();
        self.dirty_chunks.clear();

        if !self.has_sent_initial {
            return;
        }

        let old_map = self.sent_map_entity.unwrap_or(self.map_entity);
        let old_grid = self.sent_grid_entity.unwrap_or(self.grid_entity);

        if self.sent_map_id == Some(map_id) {
            // Same-tick roundtrip back to the MapId currently live on the client
            // (e.g. Z=1 -> Z=2 -> Z=1 before flush): reuse the live Map entity so
            // RobustToolbox never sees two MapComponents with the same MapId in one
            // tick, while still replacing the Grid cleanly so old chunks are wiped.
            self.map_entity = old_map;
            if self.grid_entity == old_grid {
                let (_, fresh_grid) = self.alloc_infra_pair(old_map, old_grid);
                self.grid_entity = fresh_grid;
            }
            self.pending_infra_deletions.clear();
            self.pending_infra_deletions.push(old_grid);
            self.infra_dirty = false;
            self.grid_dirty = true;
            self.eye_parent_dirty = true;
            self.atoms_need_reparent = true;
            return;
        }

        if !self.infra_dirty {
            let (new_map, new_grid) = self.alloc_infra_pair(old_map, old_grid);
            self.map_entity = new_map;
            self.grid_entity = new_grid;
        }
        self.pending_infra_deletions.clear();
        self.pending_infra_deletions.push(old_grid);
        self.pending_infra_deletions.push(old_map);
        self.infra_dirty = true;
        self.grid_dirty = true;
        self.eye_parent_dirty = true;
        self.atoms_need_reparent = true;
    }

    /// Clears all tiles in the current map and marks existing chunks dirty for deletion.
    pub fn clear_tiles(&mut self) {
        for coords in self.chunks.keys().copied() {
            self.dirty_chunks.insert(coords);
        }
        self.chunks.clear();
    }

    /// Removes any movable atom whose `net_entity` does not satisfy `predicate`,
    /// also cleaning up any particles or client images attached to removed atoms.
    pub fn retain_atoms(&mut self, mut predicate: impl FnMut(i32) -> bool) {
        let mut removed_ids = Vec::new();
        self.desired_atoms.retain(|&id, _| {
            let keep = predicate(id);
            if !keep {
                removed_ids.push(id);
            }
            keep
        });
        for id in removed_ids {
            if !self.desired_particles.is_empty() {
                self.desired_particles.remove(&id);
            }
            if self.sent_atoms.contains_key(&id) {
                self.dirty_atoms.insert(id);
            } else {
                self.dirty_atoms.remove(&id);
            }
            self.detach_client_images_for_entity(id);
        }
    }

    /// Removes any nullspace screen object whose `net_entity` does not satisfy `predicate`.
    pub fn retain_screen_objects(&mut self, mut predicate: impl FnMut(i32) -> bool) {
        let mut removed_ids = Vec::new();
        self.desired_screen.retain(|&id, _| {
            let keep = predicate(id);
            if !keep {
                removed_ids.push(id);
            }
            keep
        });
        for id in removed_ids {
            if self.sent_screen.contains_key(&id) {
                self.dirty_screen.insert(id);
            } else {
                self.dirty_screen.remove(&id);
            }
        }
    }

    #[inline]
    fn index_client_image_target(&mut self, img_id: i32, target: ClientImageTarget) {
        if let ClientImageTarget::Entity(ent) = target {
            self.images_by_entity.entry(ent).or_default().push(img_id);
        }
    }

    #[inline]
    fn unindex_client_image_target(&mut self, img_id: i32, target: ClientImageTarget) {
        if let ClientImageTarget::Entity(ent) = target {
            if let Some(list) = self.images_by_entity.get_mut(&ent) {
                if let Some(pos) = list.iter().position(|&id| id == img_id) {
                    list.swap_remove(pos);
                }
                if list.is_empty() {
                    self.images_by_entity.remove(&ent);
                }
            }
        }
    }

    /// Removes any BYOND `client.images` overlay whose `net_entity` does not satisfy `predicate`.
    pub fn retain_client_images(&mut self, mut predicate: impl FnMut(i32) -> bool) {
        let mut removed = Vec::new();
        self.desired_client_images.retain(|&id, img| {
            let keep = predicate(id);
            if !keep {
                removed.push((id, img.target));
            }
            keep
        });
        for (id, target) in removed {
            self.unindex_client_image_target(id, target);
            if self.sent_client_images.contains_key(&id) {
                self.dirty_client_images.insert(id);
            } else {
                self.dirty_client_images.remove(&id);
            }
        }
    }

    fn detach_client_images_for_entity(&mut self, attached_entity: i32) {
        let Some(detached) = self.images_by_entity.remove(&attached_entity) else {
            return;
        };
        for img_id in detached {
            if self.desired_client_images.remove(&img_id).is_some() {
                if self.sent_client_images.contains_key(&img_id) {
                    self.dirty_client_images.insert(img_id);
                } else {
                    self.dirty_client_images.remove(&img_id);
                }
            }
        }
    }

    /// Returns `true` if the scene has any unsent tile, eye, movable, particles,
    /// screen, client image, or Z-level changes (O(1) via incremental dirty sets).
    #[inline]
    pub fn has_pending_changes(&self) -> bool {
        !self.has_sent_initial
            || self.infra_dirty
            || self.grid_dirty
            || self.eye_parent_dirty
            || self.atoms_need_reparent
            || !self.pending_infra_deletions.is_empty()
            || !self.dirty_chunks.is_empty()
            || self.eye_dirty_metadata
            || self.eye_dirty_transform
            || self.eye_dirty_sprite
            || self.eye_dirty_sight
            || self.eye_dirty_particles
            || !self.dirty_atoms.is_empty()
            || !self.dirty_screen.is_empty()
            || !self.dirty_client_images.is_empty()
    }

    /// Read-only view of appearance IDs newly added or changed since the last delta drain.
    #[inline]
    pub fn dirty_appearance_ids(&self) -> &HashSet<u32> {
        &self.dirty_appearance_ids
    }

    /// Drains and returns all non-zero appearance IDs added or changed since the last drain.
    ///
    /// Used on incremental delta ticks (`!force_full`) to avoid scanning every tile
    /// and entity in the scene.
    pub fn take_dirty_appearance_ids(&mut self) -> Vec<u32> {
        if self.dirty_appearance_ids.is_empty() {
            return Vec::new();
        }
        self.dirty_appearance_ids.drain().collect()
    }

    /// Zero-allocation iterator draining all non-zero appearance IDs added or changed
    /// since the last drain.
    #[inline]
    pub fn drain_dirty_appearance_ids(&mut self) -> std::collections::hash_set::Drain<'_, u32> {
        self.dirty_appearance_ids.drain()
    }

    /// Clears the incremental dirty appearance set (called when performing a full resync).
    #[inline]
    pub fn clear_dirty_appearance_ids(&mut self) {
        self.dirty_appearance_ids.clear();
    }

    /// Collects all non-zero appearance IDs referenced by the scene's eye, atoms,
    /// particle texture lists, screen objects, client images, and tiles
    /// (dirty chunks for delta ticks, or all chunks for full syncs).
    pub fn referenced_appearance_ids(&self, include_all_chunks: bool) -> Vec<u32> {
        let mut ids = Vec::with_capacity(
            1 + self.desired_atoms.len()
                + self.desired_screen.len()
                + self.desired_client_images.len()
                + self.dirty_chunks.len() * 16,
        );
        if self.eye_appearance_id != 0 {
            ids.push(self.eye_appearance_id);
        }
        for atom in self.desired_atoms.values() {
            if atom.appearance_id != 0 {
                ids.push(atom.appearance_id);
            }
        }
        for particles in self.desired_particles.values() {
            for &tex_id in &particles.texture_list {
                if tex_id != 0 {
                    ids.push(tex_id);
                }
            }
        }
        for scr in self.desired_screen.values() {
            if scr.appearance_id != 0 {
                ids.push(scr.appearance_id);
            }
        }
        for img in self.desired_client_images.values() {
            if img.appearance_id != 0 {
                ids.push(img.appearance_id);
            }
        }
        if include_all_chunks || !self.has_sent_initial || self.infra_dirty || self.grid_dirty {
            for chunk in self.chunks.values() {
                for tile in &chunk.tiles {
                    if tile.type_id > 0 {
                        ids.push(tile.type_id as u32);
                    }
                }
            }
        } else {
            for coords in &self.dirty_chunks {
                if let Some(chunk) = self.chunks.get(coords) {
                    for tile in &chunk.tiles {
                        if tile.type_id > 0 {
                            ids.push(tile.type_id as u32);
                        }
                    }
                }
            }
        }
        ids
    }

    /// Updates a single turf tile at grid coordinates `(x, y)` (marks its `16×16` chunk dirty).
    pub fn set_tile(&mut self, x: i32, y: i32, tile: Tile) {
        let cs = i32::from(DEFAULT_CHUNK_SIZE);
        let cx = x.div_euclid(cs);
        let cy = y.div_euclid(cs);
        if tile.is_empty() && !self.chunks.contains_key(&(cx, cy)) {
            return;
        }
        let lx = x.rem_euclid(cs) as usize;
        let ly = y.rem_euclid(cs) as usize;
        let idx = lx * usize::from(DEFAULT_CHUNK_SIZE) + ly;

        let chunk = self.chunks.entry((cx, cy)).or_insert_with(|| SceneChunk {
            tiles: vec![Tile::EMPTY; 256],
            non_empty_count: 0,
        });
        let prev = chunk.tiles[idx];
        if prev != tile {
            if prev.is_empty() && !tile.is_empty() {
                chunk.non_empty_count += 1;
            } else if !prev.is_empty() && tile.is_empty() {
                chunk.non_empty_count = chunk.non_empty_count.saturating_sub(1);
            }
            chunk.tiles[idx] = tile;
            self.dirty_chunks.insert((cx, cy));
            if tile.type_id > 0 {
                self.dirty_appearance_ids.insert(tile.type_id as u32);
            }
            // Drop completely empty chunks in O(1) while keeping them in dirty_chunks so a deletion datum is emitted.
            if chunk.non_empty_count == 0 {
                self.chunks.remove(&(cx, cy));
            }
        }
    }

    /// Updates the player's Eye position, appearance, and sight settings.
    pub fn update_eye(
        &mut self,
        position: [f32; 2],
        appearance_id: u32,
        sight: DreamMobSightComponentState,
    ) {
        if self.eye_position[0].to_bits() != position[0].to_bits()
            || self.eye_position[1].to_bits() != position[1].to_bits()
        {
            self.eye_position = position;
            self.eye_dirty_transform = true;
        }
        if self.eye_appearance_id != appearance_id {
            self.eye_appearance_id = appearance_id;
            self.eye_dirty_sprite = true;
            if appearance_id != 0 {
                self.dirty_appearance_ids.insert(appearance_id);
            }
        }
        if self.eye_sight != sight {
            self.eye_sight = sight;
            self.eye_dirty_sight = true;
        }
    }

    /// Inserts or updates a visible movable atom entity.
    pub fn upsert_atom(&mut self, net_entity: i32, atom: SceneAtom) {
        let appearance_changed = match self.desired_atoms.get(&net_entity) {
            Some(cur) if scene_atom_eq(cur, &atom) => return,
            Some(cur) => cur.appearance_id != atom.appearance_id,
            None => true,
        };
        if appearance_changed && atom.appearance_id != 0 {
            self.dirty_appearance_ids.insert(atom.appearance_id);
        }
        let particles_match = (self.desired_particles.is_empty() && self.sent_particles.is_empty())
            || self.desired_particles.get(&net_entity) == self.sent_particles.get(&net_entity);
        let matches_sent = particles_match
            && self
                .sent_atoms
                .get(&net_entity)
                .is_some_and(|prev| scene_atom_eq(&prev.state, &atom));
        self.desired_atoms.insert(net_entity, atom);
        if matches_sent {
            self.dirty_atoms.remove(&net_entity);
        } else {
            self.dirty_atoms.insert(net_entity);
        }
    }

    /// Attaches, updates, or detaches a BYOND `particles` emitter (`DreamParticlesComponent`)
    /// on a movable atom or the Eye entity without changing [`SceneAtom`]'s struct layout.
    pub fn set_atom_particles(&mut self, net_entity: i32, particles: Option<ParticleData>) {
        if self.desired_particles.get(&net_entity) == particles.as_ref() {
            return;
        }
        match particles {
            Some(data) => {
                for &tex_id in &data.texture_list {
                    if tex_id != 0 {
                        self.dirty_appearance_ids.insert(tex_id);
                    }
                }
                self.desired_particles.insert(net_entity, data);
            }
            None => {
                self.desired_particles.remove(&net_entity);
            }
        }
        if net_entity == self.eye_entity {
            self.eye_dirty_particles =
                self.desired_particles.get(&net_entity) != self.sent_particles.get(&net_entity);
        } else if self.desired_atoms.contains_key(&net_entity)
            || self.sent_atoms.contains_key(&net_entity)
        {
            let matches_sent = match (
                self.desired_atoms.get(&net_entity),
                self.sent_atoms.get(&net_entity),
            ) {
                (Some(d), Some(s)) => {
                    scene_atom_eq(d, &s.state)
                        && self.desired_particles.get(&net_entity)
                            == self.sent_particles.get(&net_entity)
                }
                _ => false,
            };
            if matches_sent {
                self.dirty_atoms.remove(&net_entity);
            } else {
                self.dirty_atoms.insert(net_entity);
            }
        }
    }

    /// Removes a visible movable atom entity (will be emitted in `entity_deletions`)
    /// and cleans up any attached particles or client images.
    pub fn remove_atom(&mut self, net_entity: i32) {
        let removed_atom = self.desired_atoms.remove(&net_entity).is_some();
        let removed_particles = !self.desired_particles.is_empty()
            && self.desired_particles.remove(&net_entity).is_some();
        if removed_atom || removed_particles {
            if self.sent_atoms.contains_key(&net_entity) {
                self.dirty_atoms.insert(net_entity);
            } else {
                self.dirty_atoms.remove(&net_entity);
            }
            self.detach_client_images_for_entity(net_entity);
        }
    }

    /// Inserts or updates a nullspace HUD screen entity.
    pub fn upsert_screen_object(&mut self, net_entity: i32, obj: SceneScreenObject) {
        let appearance_changed = match self.desired_screen.get(&net_entity) {
            Some(cur) if *cur == obj => return,
            Some(cur) => cur.appearance_id != obj.appearance_id,
            None => true,
        };
        if appearance_changed && obj.appearance_id != 0 {
            self.dirty_appearance_ids.insert(obj.appearance_id);
        }
        let matches_sent = self
            .sent_screen
            .get(&net_entity)
            .is_some_and(|prev| prev.state == obj);
        self.desired_screen.insert(net_entity, obj);
        if matches_sent {
            self.dirty_screen.remove(&net_entity);
        } else {
            self.dirty_screen.insert(net_entity);
        }
    }

    /// Removes a nullspace HUD screen entity (emits `RemoveScreenObjectEvent` + `entity_deletions`).
    pub fn remove_screen_object(&mut self, net_entity: i32) {
        if self.desired_screen.remove(&net_entity).is_some() {
            if self.sent_screen.contains_key(&net_entity) {
                self.dirty_screen.insert(net_entity);
            } else {
                self.dirty_screen.remove(&net_entity);
            }
        }
    }

    /// Inserts or updates a nullspace BYOND `client.images` overlay entity.
    ///
    /// Spawns a nullspace entity (`parent_id = 0`) with `MetaData`, `Transform`, and
    /// `DMISprite` in `MsgState` and emits [`AddClientImageEvent`] / [`RemoveClientImageEvent`]
    /// in [`SceneTickDiff`].
    pub fn upsert_client_image(&mut self, net_entity: i32, image: SceneClientImage) {
        let (appearance_changed, prev_target) = match self.desired_client_images.get(&net_entity) {
            Some(cur) if *cur == image => return,
            Some(cur) => (cur.appearance_id != image.appearance_id, Some(cur.target)),
            None => (true, None),
        };
        if appearance_changed && image.appearance_id != 0 {
            self.dirty_appearance_ids.insert(image.appearance_id);
        }
        if prev_target != Some(image.target) {
            if let Some(old_target) = prev_target {
                self.unindex_client_image_target(net_entity, old_target);
            }
            self.index_client_image_target(net_entity, image.target);
        }
        let matches_sent = self
            .sent_client_images
            .get(&net_entity)
            .is_some_and(|prev| prev.state == image);
        self.desired_client_images.insert(net_entity, image);
        if matches_sent {
            self.dirty_client_images.remove(&net_entity);
        } else {
            self.dirty_client_images.insert(net_entity);
        }
    }

    /// Removes a nullspace BYOND `client.images` overlay entity (emits
    /// [`RemoveClientImageEvent`] before `entity_deletions`).
    pub fn remove_client_image(&mut self, net_entity: i32) {
        if let Some(removed) = self.desired_client_images.remove(&net_entity) {
            self.unindex_client_image_target(net_entity, removed.target);
            if self.sent_client_images.contains_key(&net_entity) {
                self.dirty_client_images.insert(net_entity);
            } else {
                self.dirty_client_images.remove(&net_entity);
            }
        }
    }

    /// Computes the full or incremental `GameState` + screen & client image overlay events for `tick`.
    pub fn build_tick_diff(
        &mut self,
        tick: u32,
        last_processed_input: u32,
        force_full: bool,
        schema: &ProtocolSchema,
    ) -> SceneTickDiff {
        let comp = &schema.components;
        let full = !self.has_sent_initial || force_full;
        let from_sequence = if full { 0 } else { self.last_sent_tick };

        let mut entity_states: Vec<EntityState> = Vec::new();
        let mut entity_deletions: Vec<i32> = Vec::new();
        let mut screen_adds: Vec<AddScreenObjectEvent> = Vec::new();
        let mut screen_removes: Vec<RemoveScreenObjectEvent> = Vec::new();
        let mut client_image_adds: Vec<AddClientImageEvent> = Vec::new();
        let mut client_image_removes: Vec<RemoveClientImageEvent> = Vec::new();

        if full {
            // On a full resync of an already-initialized client, detach previously sent
            // client images so OpenDreamClient's List<NetEntity> never accumulates duplicates.
            if self.has_sent_initial && !self.sent_client_images.is_empty() {
                let mut prev_imgs: Vec<(i32, ClientImageTarget)> =
                    std::mem::take(&mut self.sent_client_images)
                        .into_iter()
                        .filter(|(_, prev)| !prev.state.target.is_nullspace_only())
                        .map(|(id, prev)| (id, prev.state.target))
                        .collect();
                prev_imgs.sort_unstable_by_key(|&(id, _)| id);
                for (id, target) in prev_imgs {
                    client_image_removes.push(target.to_remove_event(id));
                }
            } else {
                self.sent_client_images.clear();
            }
            // Also emit RemoveScreenObjectEvent for previously sent screen objects no longer in desired_screen.
            if self.has_sent_initial && !self.sent_screen.is_empty() {
                let mut removed_scr: Vec<i32> = std::mem::take(&mut self.sent_screen)
                    .into_keys()
                    .filter(|id| !self.desired_screen.contains_key(id))
                    .collect();
                removed_scr.sort_unstable();
                for id in removed_scr {
                    screen_removes.push(RemoveScreenObjectEvent { screen_object: id });
                }
            } else {
                self.sent_screen.clear();
            }
            self.sent_atoms.clear();
            self.sent_particles.clear();
            self.dirty_atoms.clear();
            self.dirty_screen.clear();
            self.dirty_client_images.clear();
            self.dirty_appearance_ids.clear();
            self.pending_infra_deletions.clear();
            self.infra_dirty = false;
            self.grid_dirty = false;
            self.eye_parent_dirty = false;
            self.atoms_need_reparent = false;
            self.eye_dirty_metadata = false;
            self.eye_dirty_particles = false;
        }

        // 1. Map + MapGrid entities
        let emit_full_map = full || self.infra_dirty;
        let emit_full_grid = full || self.infra_dirty || self.grid_dirty;

        if emit_full_map {
            entity_states.push(EntityState {
                net_entity: self.map_entity,
                entity_last_modified: tick,
                net_components: Some(vec![comp.metadata, comp.transform, comp.map]),
                component_changes: Some(vec![
                    ComponentChange::new(
                        tick,
                        comp.metadata,
                        ComponentState::MetaData(MetaDataComponentState::named(format!(
                            "Map {}",
                            self.map_id
                        ))),
                    ),
                    ComponentChange::new(
                        tick,
                        comp.transform,
                        ComponentState::Transform(TransformComponentState {
                            anchored: false,
                            local_position: [0.0, 0.0],
                            no_local_rotation: false,
                            parent_id: 0,
                            rotation: 0.0,
                        }),
                    ),
                    ComponentChange::new(
                        tick,
                        comp.map,
                        ComponentState::Map(MapComponentState::new(self.map_id)),
                    ),
                ]),
            });
        }

        if emit_full_grid {
            let mut chunk_coords: Vec<(i32, i32)> = self.chunks.keys().copied().collect();
            chunk_coords.sort_unstable();
            let mut full_grid_data = Vec::with_capacity(chunk_coords.len());
            for coords in chunk_coords {
                let Some(chunk) = self.chunks.get(&coords) else {
                    continue;
                };
                if chunk.non_empty_count == 0 {
                    continue;
                }
                if let Ok(datum) = ChunkDatum::from_tiles_ref(DEFAULT_CHUNK_SIZE, &chunk.tiles) {
                    if !datum.is_deleted() {
                        full_grid_data.push((coords, datum));
                    }
                }
            }
            self.dirty_chunks.clear();
            self.last_tile_modified_tick = tick;

            entity_states.push(EntityState {
                net_entity: self.grid_entity,
                entity_last_modified: tick,
                net_components: Some(vec![comp.metadata, comp.transform, comp.map_grid]),
                component_changes: Some(vec![
                    ComponentChange::new(
                        tick,
                        comp.metadata,
                        ComponentState::MetaData(MetaDataComponentState::named(format!(
                            "Grid {}",
                            self.map_id
                        ))),
                    ),
                    ComponentChange::new(
                        tick,
                        comp.transform,
                        ComponentState::Transform(TransformComponentState {
                            anchored: false,
                            local_position: [0.0, 0.0],
                            no_local_rotation: false,
                            parent_id: self.map_entity,
                            rotation: 0.0,
                        }),
                    ),
                    ComponentChange::new(
                        tick,
                        comp.map_grid,
                        ComponentState::MapGrid(MapGridComponentState {
                            chunk_size: DEFAULT_CHUNK_SIZE,
                            full_grid_data,
                            last_tile_modified_tick: tick,
                        }),
                    ),
                ]),
            });
        } else if !self.dirty_chunks.is_empty() {
            let mut dirty_sorted: Vec<(i32, i32)> = self.dirty_chunks.drain().collect();
            dirty_sorted.sort_unstable();
            let mut chunk_data = Vec::with_capacity(dirty_sorted.len());
            for coords in dirty_sorted {
                let datum = match self.chunks.get(&coords) {
                    Some(chunk) if chunk.non_empty_count > 0 => {
                        ChunkDatum::from_tiles_ref(DEFAULT_CHUNK_SIZE, &chunk.tiles)
                            .unwrap_or_else(|_| ChunkDatum::deleted())
                    }
                    _ => ChunkDatum::deleted(),
                };
                chunk_data.push((coords, datum));
            }
            self.last_tile_modified_tick = tick;
            entity_states.push(EntityState {
                net_entity: self.grid_entity,
                entity_last_modified: tick,
                net_components: None,
                component_changes: Some(vec![ComponentChange::new(
                    tick,
                    comp.map_grid,
                    ComponentState::MapGridDelta(MapGridComponentDeltaState {
                        chunk_data: Some(chunk_data),
                        chunk_size: DEFAULT_CHUNK_SIZE,
                        last_tile_modified_tick: tick,
                    }),
                )]),
            });
        }
        self.infra_dirty = false;
        self.grid_dirty = false;

        // 2. Eye entity
        if full {
            let mut eye_comps = vec![
                comp.metadata,
                comp.transform,
                comp.eye,
                comp.dmi_sprite,
                comp.dream_mob_sight,
            ];
            let mut eye_changes = vec![
                ComponentChange::new(
                    tick,
                    comp.metadata,
                    ComponentState::MetaData(MetaDataComponentState::named(self.eye_name.clone())),
                ),
                ComponentChange::new(
                    tick,
                    comp.transform,
                    ComponentState::Transform(TransformComponentState {
                        anchored: false,
                        local_position: self.eye_position,
                        no_local_rotation: true,
                        parent_id: self.grid_entity,
                        rotation: 0.0,
                    }),
                ),
                ComponentChange::new(
                    tick,
                    comp.eye,
                    ComponentState::Eye(EyeComponentState::opendream_default()),
                ),
                ComponentChange::new(
                    tick,
                    comp.dmi_sprite,
                    ComponentState::DmiSprite(DmiSpriteComponentState::world_sprite(
                        self.eye_appearance_id,
                    )),
                ),
                ComponentChange::new(
                    tick,
                    comp.dream_mob_sight,
                    ComponentState::DreamMobSight(self.eye_sight),
                ),
            ];
            if let Some(p) = self.desired_particles.get(&self.eye_entity).cloned() {
                eye_comps.push(comp.dream_particles);
                eye_changes.push(ComponentChange::new(
                    tick,
                    comp.dream_particles,
                    ComponentState::DreamParticles(DreamParticlesComponentState::new(p.clone())),
                ));
                self.sent_particles.insert(self.eye_entity, p);
            }
            entity_states.push(EntityState {
                net_entity: self.eye_entity,
                entity_last_modified: tick,
                net_components: Some(eye_comps),
                component_changes: Some(eye_changes),
            });
            self.eye_dirty_metadata = false;
            self.eye_dirty_transform = false;
            self.eye_dirty_sprite = false;
            self.eye_dirty_sight = false;
            self.eye_dirty_particles = false;
            self.eye_parent_dirty = false;
        } else {
            let mut changes = Vec::new();
            let mut eye_net_components = None;
            if self.eye_dirty_metadata {
                changes.push(ComponentChange::new(
                    tick,
                    comp.metadata,
                    ComponentState::MetaData(MetaDataComponentState::named(
                        self.eye_name.clone(),
                    )),
                ));
                self.eye_dirty_metadata = false;
            }
            if self.eye_parent_dirty {
                changes.push(ComponentChange::new(
                    tick,
                    comp.transform,
                    ComponentState::Transform(TransformComponentState {
                        anchored: false,
                        local_position: self.eye_position,
                        no_local_rotation: true,
                        parent_id: self.grid_entity,
                        rotation: 0.0,
                    }),
                ));
                self.eye_parent_dirty = false;
                self.eye_dirty_transform = false;
            } else if self.eye_dirty_transform {
                changes.push(ComponentChange::new(
                    tick,
                    comp.transform,
                    ComponentState::TransformDelta(TransformComponentDeltaState {
                        local_position: Some(self.eye_position),
                        ..Default::default()
                    }),
                ));
                self.eye_dirty_transform = false;
            }
            if self.eye_dirty_sprite {
                changes.push(ComponentChange::new(
                    tick,
                    comp.dmi_sprite,
                    ComponentState::DmiSprite(DmiSpriteComponentState::world_sprite(
                        self.eye_appearance_id,
                    )),
                ));
                self.eye_dirty_sprite = false;
            }
            if self.eye_dirty_sight {
                changes.push(ComponentChange::new(
                    tick,
                    comp.dream_mob_sight,
                    ComponentState::DreamMobSight(self.eye_sight),
                ));
                self.eye_dirty_sight = false;
            }
            if self.eye_dirty_particles {
                let had_particles = self.sent_particles.contains_key(&self.eye_entity);
                match self.desired_particles.get(&self.eye_entity).cloned() {
                    Some(p) => {
                        if !had_particles {
                            eye_net_components = Some(vec![
                                comp.metadata,
                                comp.transform,
                                comp.eye,
                                comp.dmi_sprite,
                                comp.dream_mob_sight,
                                comp.dream_particles,
                            ]);
                        }
                        changes.push(ComponentChange::new(
                            tick,
                            comp.dream_particles,
                            ComponentState::DreamParticles(DreamParticlesComponentState::new(
                                p.clone(),
                            )),
                        ));
                        self.sent_particles.insert(self.eye_entity, p);
                    }
                    None if had_particles => {
                        eye_net_components = Some(vec![
                            comp.metadata,
                            comp.transform,
                            comp.eye,
                            comp.dmi_sprite,
                            comp.dream_mob_sight,
                        ]);
                        self.sent_particles.remove(&self.eye_entity);
                    }
                    None => {}
                }
                self.eye_dirty_particles = false;
            }
            if !changes.is_empty() || eye_net_components.is_some() {
                entity_states.push(EntityState {
                    net_entity: self.eye_entity,
                    entity_last_modified: tick,
                    net_components: eye_net_components,
                    component_changes: if changes.is_empty() {
                        None
                    } else {
                        Some(changes)
                    },
                });
            }
        }

        // 3. Movable atoms: full/reparent pass or O(dirty) incremental pass
        let reparent_atoms = !full && self.atoms_need_reparent;
        self.atoms_need_reparent = false;
        let has_particles = !self.desired_particles.is_empty() || !self.sent_particles.is_empty();

        if full || reparent_atoms {
            self.dirty_atoms.clear();
            let mut removed_atoms: Vec<i32> = self
                .sent_atoms
                .keys()
                .copied()
                .filter(|id| !self.desired_atoms.contains_key(id))
                .collect();
            removed_atoms.sort_unstable();
            for id in removed_atoms {
                self.sent_atoms.remove(&id);
                if has_particles {
                    self.sent_particles.remove(&id);
                }
                entity_deletions.push(id);
            }

            let mut desired_ids: Vec<i32> = self.desired_atoms.keys().copied().collect();
            desired_ids.sort_unstable();
            for id in desired_ids {
                let desired = &self.desired_atoms[&id];
                let desired_p = if has_particles {
                    self.desired_particles.get(&id)
                } else {
                    None
                };
                match self.sent_atoms.get_mut(&id) {
                    None => {
                        let mut comps = vec![comp.metadata, comp.transform, comp.dmi_sprite];
                        let mut changes = vec![
                            ComponentChange::new(
                                tick,
                                comp.metadata,
                                ComponentState::MetaData(MetaDataComponentState::named(
                                    desired.name.clone(),
                                )),
                            ),
                            ComponentChange::new(
                                tick,
                                comp.transform,
                                ComponentState::Transform(TransformComponentState {
                                    anchored: false,
                                    local_position: desired.position,
                                    no_local_rotation: true,
                                    parent_id: self.grid_entity,
                                    rotation: 0.0,
                                }),
                            ),
                            ComponentChange::new(
                                tick,
                                comp.dmi_sprite,
                                ComponentState::DmiSprite(DmiSpriteComponentState::world_sprite(
                                    desired.appearance_id,
                                )),
                            ),
                        ];
                        if let Some(p) = desired_p {
                            comps.push(comp.dream_particles);
                            changes.push(ComponentChange::new(
                                tick,
                                comp.dream_particles,
                                ComponentState::DreamParticles(DreamParticlesComponentState::new(
                                    p.clone(),
                                )),
                            ));
                            self.sent_particles.insert(id, p.clone());
                        }
                        entity_states.push(EntityState {
                            net_entity: id,
                            entity_last_modified: tick,
                            net_components: Some(comps),
                            component_changes: Some(changes),
                        });
                        self.sent_atoms.insert(
                            id,
                            SentAtom {
                                state: desired.clone(),
                                last_modified_tick: tick,
                            },
                        );
                    }
                    Some(prev) => {
                        let mut changes = Vec::new();
                        let mut net_components = None;
                        if prev.state.name != desired.name {
                            changes.push(ComponentChange::new(
                                tick,
                                comp.metadata,
                                ComponentState::MetaData(MetaDataComponentState::named(
                                    desired.name.clone(),
                                )),
                            ));
                        }
                        // reparent_atoms is true here
                        changes.push(ComponentChange::new(
                            tick,
                            comp.transform,
                            ComponentState::Transform(TransformComponentState {
                                anchored: false,
                                local_position: desired.position,
                                no_local_rotation: true,
                                parent_id: self.grid_entity,
                                rotation: 0.0,
                            }),
                        ));
                        if prev.state.appearance_id != desired.appearance_id {
                            changes.push(ComponentChange::new(
                                tick,
                                comp.dmi_sprite,
                                ComponentState::DmiSprite(DmiSpriteComponentState::world_sprite(
                                    desired.appearance_id,
                                )),
                            ));
                        }
                        if has_particles && self.sent_particles.get(&id) != desired_p {
                            let had_p = self.sent_particles.contains_key(&id);
                            match desired_p {
                                Some(p) => {
                                    if !had_p {
                                        net_components = Some(vec![
                                            comp.metadata,
                                            comp.transform,
                                            comp.dmi_sprite,
                                            comp.dream_particles,
                                        ]);
                                    }
                                    changes.push(ComponentChange::new(
                                        tick,
                                        comp.dream_particles,
                                        ComponentState::DreamParticles(
                                            DreamParticlesComponentState::new(p.clone()),
                                        ),
                                    ));
                                    self.sent_particles.insert(id, p.clone());
                                }
                                None if had_p => {
                                    net_components =
                                        Some(vec![comp.metadata, comp.transform, comp.dmi_sprite]);
                                    self.sent_particles.remove(&id);
                                }
                                None => {}
                            }
                        }
                        prev.state = desired.clone();
                        prev.last_modified_tick = tick;
                        entity_states.push(EntityState {
                            net_entity: id,
                            entity_last_modified: tick,
                            net_components,
                            component_changes: Some(changes),
                        });
                    }
                }
            }
        } else if !self.dirty_atoms.is_empty() {
            let mut dirty_ids: Vec<i32> = self.dirty_atoms.drain().collect();
            dirty_ids.sort_unstable();
            for id in dirty_ids {
                match self.desired_atoms.get(&id) {
                    None => {
                        if self.sent_atoms.remove(&id).is_some() {
                            if has_particles {
                                self.sent_particles.remove(&id);
                            }
                            entity_deletions.push(id);
                        }
                    }
                    Some(desired) => {
                        let desired_p = if has_particles {
                            self.desired_particles.get(&id)
                        } else {
                            None
                        };
                        match self.sent_atoms.get_mut(&id) {
                            None => {
                                let mut comps =
                                    vec![comp.metadata, comp.transform, comp.dmi_sprite];
                                let mut changes = vec![
                                    ComponentChange::new(
                                        tick,
                                        comp.metadata,
                                        ComponentState::MetaData(MetaDataComponentState::named(
                                            desired.name.clone(),
                                        )),
                                    ),
                                    ComponentChange::new(
                                        tick,
                                        comp.transform,
                                        ComponentState::Transform(TransformComponentState {
                                            anchored: false,
                                            local_position: desired.position,
                                            no_local_rotation: true,
                                            parent_id: self.grid_entity,
                                            rotation: 0.0,
                                        }),
                                    ),
                                    ComponentChange::new(
                                        tick,
                                        comp.dmi_sprite,
                                        ComponentState::DmiSprite(
                                            DmiSpriteComponentState::world_sprite(
                                                desired.appearance_id,
                                            ),
                                        ),
                                    ),
                                ];
                                if let Some(p) = desired_p {
                                    comps.push(comp.dream_particles);
                                    changes.push(ComponentChange::new(
                                        tick,
                                        comp.dream_particles,
                                        ComponentState::DreamParticles(
                                            DreamParticlesComponentState::new(p.clone()),
                                        ),
                                    ));
                                    self.sent_particles.insert(id, p.clone());
                                }
                                entity_states.push(EntityState {
                                    net_entity: id,
                                    entity_last_modified: tick,
                                    net_components: Some(comps),
                                    component_changes: Some(changes),
                                });
                                self.sent_atoms.insert(
                                    id,
                                    SentAtom {
                                        state: desired.clone(),
                                        last_modified_tick: tick,
                                    },
                                );
                            }
                            Some(prev) => {
                                let mut changes = Vec::new();
                                let mut net_components = None;
                                if prev.state.name != desired.name {
                                    changes.push(ComponentChange::new(
                                        tick,
                                        comp.metadata,
                                        ComponentState::MetaData(MetaDataComponentState::named(
                                            desired.name.clone(),
                                        )),
                                    ));
                                }
                                if prev.state.position[0].to_bits() != desired.position[0].to_bits()
                                    || prev.state.position[1].to_bits()
                                        != desired.position[1].to_bits()
                                {
                                    changes.push(ComponentChange::new(
                                        tick,
                                        comp.transform,
                                        ComponentState::TransformDelta(
                                            TransformComponentDeltaState {
                                                local_position: Some(desired.position),
                                                ..Default::default()
                                            },
                                        ),
                                    ));
                                }
                                if prev.state.appearance_id != desired.appearance_id {
                                    changes.push(ComponentChange::new(
                                        tick,
                                        comp.dmi_sprite,
                                        ComponentState::DmiSprite(
                                            DmiSpriteComponentState::world_sprite(
                                                desired.appearance_id,
                                            ),
                                        ),
                                    ));
                                }
                                if has_particles && self.sent_particles.get(&id) != desired_p {
                                    let had_p = self.sent_particles.contains_key(&id);
                                    match desired_p {
                                        Some(p) => {
                                            if !had_p {
                                                net_components = Some(vec![
                                                    comp.metadata,
                                                    comp.transform,
                                                    comp.dmi_sprite,
                                                    comp.dream_particles,
                                                ]);
                                            }
                                            changes.push(ComponentChange::new(
                                                tick,
                                                comp.dream_particles,
                                                ComponentState::DreamParticles(
                                                    DreamParticlesComponentState::new(p.clone()),
                                                ),
                                            ));
                                            self.sent_particles.insert(id, p.clone());
                                        }
                                        None if had_p => {
                                            net_components = Some(vec![
                                                comp.metadata,
                                                comp.transform,
                                                comp.dmi_sprite,
                                            ]);
                                            self.sent_particles.remove(&id);
                                        }
                                        None => {}
                                    }
                                }
                                if !changes.is_empty() || net_components.is_some() {
                                    prev.state = desired.clone();
                                    prev.last_modified_tick = tick;
                                    entity_states.push(EntityState {
                                        net_entity: id,
                                        entity_last_modified: tick,
                                        net_components,
                                        component_changes: if changes.is_empty() {
                                            None
                                        } else {
                                            Some(changes)
                                        },
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        // 4. Nullspace HUD screen objects (parent_id = 0)
        if full {
            let mut screen_ids: Vec<i32> = self.desired_screen.keys().copied().collect();
            screen_ids.sort_unstable();
            for id in screen_ids {
                let desired = &self.desired_screen[&id];
                entity_states.push(EntityState {
                    net_entity: id,
                    entity_last_modified: tick,
                    net_components: Some(vec![comp.metadata, comp.transform, comp.dmi_sprite]),
                    component_changes: Some(vec![
                        ComponentChange::new(
                            tick,
                            comp.metadata,
                            ComponentState::MetaData(MetaDataComponentState::named(
                                desired.name.clone(),
                            )),
                        ),
                        ComponentChange::new(
                            tick,
                            comp.transform,
                            ComponentState::Transform(TransformComponentState {
                                anchored: false,
                                local_position: [0.0, 0.0],
                                no_local_rotation: true,
                                parent_id: 0, // nullspace!
                                rotation: 0.0,
                            }),
                        ),
                        ComponentChange::new(
                            tick,
                            comp.dmi_sprite,
                            ComponentState::DmiSprite(DmiSpriteComponentState::screen_sprite(
                                desired.appearance_id,
                                desired.screen_location.clone(),
                            )),
                        ),
                    ]),
                });
                screen_adds.push(AddScreenObjectEvent { screen_object: id });
                self.sent_screen.insert(
                    id,
                    SentScreenObject {
                        state: desired.clone(),
                        last_modified_tick: tick,
                    },
                );
            }
        } else if !self.dirty_screen.is_empty() {
            let mut dirty_ids: Vec<i32> = self.dirty_screen.drain().collect();
            dirty_ids.sort_unstable();
            for id in dirty_ids {
                match self.desired_screen.get(&id) {
                    None => {
                        if self.sent_screen.remove(&id).is_some() {
                            screen_removes.push(RemoveScreenObjectEvent { screen_object: id });
                            entity_deletions.push(id);
                        }
                    }
                    Some(desired) => match self.sent_screen.get_mut(&id) {
                        None => {
                            entity_states.push(EntityState {
                                net_entity: id,
                                entity_last_modified: tick,
                                net_components: Some(vec![
                                    comp.metadata,
                                    comp.transform,
                                    comp.dmi_sprite,
                                ]),
                                component_changes: Some(vec![
                                    ComponentChange::new(
                                        tick,
                                        comp.metadata,
                                        ComponentState::MetaData(MetaDataComponentState::named(
                                            desired.name.clone(),
                                        )),
                                    ),
                                    ComponentChange::new(
                                        tick,
                                        comp.transform,
                                        ComponentState::Transform(TransformComponentState {
                                            anchored: false,
                                            local_position: [0.0, 0.0],
                                            no_local_rotation: true,
                                            parent_id: 0, // nullspace!
                                            rotation: 0.0,
                                        }),
                                    ),
                                    ComponentChange::new(
                                        tick,
                                        comp.dmi_sprite,
                                        ComponentState::DmiSprite(
                                            DmiSpriteComponentState::screen_sprite(
                                                desired.appearance_id,
                                                desired.screen_location.clone(),
                                            ),
                                        ),
                                    ),
                                ]),
                            });
                            screen_adds.push(AddScreenObjectEvent { screen_object: id });
                            self.sent_screen.insert(
                                id,
                                SentScreenObject {
                                    state: desired.clone(),
                                    last_modified_tick: tick,
                                },
                            );
                        }
                        Some(prev) => {
                            let mut changes = Vec::new();
                            if prev.state.name != desired.name {
                                changes.push(ComponentChange::new(
                                    tick,
                                    comp.metadata,
                                    ComponentState::MetaData(MetaDataComponentState::named(
                                        desired.name.clone(),
                                    )),
                                ));
                            }
                            if prev.state.appearance_id != desired.appearance_id
                                || prev.state.screen_location != desired.screen_location
                            {
                                changes.push(ComponentChange::new(
                                    tick,
                                    comp.dmi_sprite,
                                    ComponentState::DmiSprite(
                                        DmiSpriteComponentState::screen_sprite(
                                            desired.appearance_id,
                                            desired.screen_location.clone(),
                                        ),
                                    ),
                                ));
                            }
                            if !changes.is_empty() {
                                prev.state = desired.clone();
                                prev.last_modified_tick = tick;
                                entity_states.push(EntityState {
                                    net_entity: id,
                                    entity_last_modified: tick,
                                    net_components: None,
                                    component_changes: Some(changes),
                                });
                            }
                        }
                    },
                }
            }
        }

        // 5. Nullspace BYOND client.images (parent_id = 0 + Add/RemoveClientImageEvent)
        // Entities whose target is `is_nullspace_only()` (e.g. `vis_contents` nullspace
        // children) are still synced via `GameState` so `OpenDreamClient` can resolve
        // `vis_contents` NetEntities, without emitting pointless `Add/RemoveClientImageEvent`
        // `MsgEntity` frames.
        if full {
            let mut img_ids: Vec<i32> = self.desired_client_images.keys().copied().collect();
            img_ids.sort_unstable();
            for id in img_ids {
                let desired = &self.desired_client_images[&id];
                entity_states.push(EntityState {
                    net_entity: id,
                    entity_last_modified: tick,
                    net_components: Some(vec![comp.metadata, comp.transform, comp.dmi_sprite]),
                    component_changes: Some(vec![
                        ComponentChange::new(
                            tick,
                            comp.metadata,
                            ComponentState::MetaData(MetaDataComponentState::named(
                                desired.name.clone(),
                            )),
                        ),
                        ComponentChange::new(
                            tick,
                            comp.transform,
                            ComponentState::Transform(TransformComponentState {
                                anchored: false,
                                local_position: [0.0, 0.0],
                                no_local_rotation: true,
                                parent_id: 0, // nullspace!
                                rotation: 0.0,
                            }),
                        ),
                        ComponentChange::new(
                            tick,
                            comp.dmi_sprite,
                            ComponentState::DmiSprite(DmiSpriteComponentState::world_sprite(
                                desired.appearance_id,
                            )),
                        ),
                    ]),
                });
                if !desired.target.is_nullspace_only() {
                    client_image_adds.push(desired.target.to_add_event(id));
                }
                self.sent_client_images.insert(
                    id,
                    SentClientImage {
                        state: desired.clone(),
                        last_modified_tick: tick,
                    },
                );
            }
        } else if !self.dirty_client_images.is_empty() {
            let mut dirty_ids: Vec<i32> = self.dirty_client_images.drain().collect();
            dirty_ids.sort_unstable();
            for id in dirty_ids {
                match self.desired_client_images.get(&id) {
                    None => {
                        if let Some(prev) = self.sent_client_images.remove(&id) {
                            if !prev.state.target.is_nullspace_only() {
                                client_image_removes.push(prev.state.target.to_remove_event(id));
                            }
                            entity_deletions.push(id);
                        }
                    }
                    Some(desired) => match self.sent_client_images.get_mut(&id) {
                        None => {
                            entity_states.push(EntityState {
                                net_entity: id,
                                entity_last_modified: tick,
                                net_components: Some(vec![
                                    comp.metadata,
                                    comp.transform,
                                    comp.dmi_sprite,
                                ]),
                                component_changes: Some(vec![
                                    ComponentChange::new(
                                        tick,
                                        comp.metadata,
                                        ComponentState::MetaData(MetaDataComponentState::named(
                                            desired.name.clone(),
                                        )),
                                    ),
                                    ComponentChange::new(
                                        tick,
                                        comp.transform,
                                        ComponentState::Transform(TransformComponentState {
                                            anchored: false,
                                            local_position: [0.0, 0.0],
                                            no_local_rotation: true,
                                            parent_id: 0, // nullspace!
                                            rotation: 0.0,
                                        }),
                                    ),
                                    ComponentChange::new(
                                        tick,
                                        comp.dmi_sprite,
                                        ComponentState::DmiSprite(
                                            DmiSpriteComponentState::world_sprite(
                                                desired.appearance_id,
                                            ),
                                        ),
                                    ),
                                ]),
                            });
                            if !desired.target.is_nullspace_only() {
                                client_image_adds.push(desired.target.to_add_event(id));
                            }
                            self.sent_client_images.insert(
                                id,
                                SentClientImage {
                                    state: desired.clone(),
                                    last_modified_tick: tick,
                                },
                            );
                        }
                        Some(prev) => {
                            let mut changes = Vec::new();
                            if prev.state.name != desired.name {
                                changes.push(ComponentChange::new(
                                    tick,
                                    comp.metadata,
                                    ComponentState::MetaData(MetaDataComponentState::named(
                                        desired.name.clone(),
                                    )),
                                ));
                            }
                            if prev.state.appearance_id != desired.appearance_id {
                                changes.push(ComponentChange::new(
                                    tick,
                                    comp.dmi_sprite,
                                    ComponentState::DmiSprite(
                                        DmiSpriteComponentState::world_sprite(
                                            desired.appearance_id,
                                        ),
                                    ),
                                ));
                            }
                            let target_changed = prev.state.target != desired.target;
                            if target_changed {
                                if !prev.state.target.is_nullspace_only() {
                                    client_image_removes
                                        .push(prev.state.target.to_remove_event(id));
                                }
                                if !desired.target.is_nullspace_only() {
                                    client_image_adds.push(desired.target.to_add_event(id));
                                }
                            }
                            if !changes.is_empty() || target_changed {
                                prev.state = desired.clone();
                                prev.last_modified_tick = tick;
                            }
                            if !changes.is_empty() {
                                entity_states.push(EntityState {
                                    net_entity: id,
                                    entity_last_modified: tick,
                                    net_components: None,
                                    component_changes: Some(changes),
                                });
                            }
                        }
                    },
                }
            }
        }

        // 6. Queue retired Map/Grid infrastructure entities for deletion AFTER
        //    entity_states spawns the new Map/Grid and reparents Eye & surviving atoms.
        for old_id in self.pending_infra_deletions.drain(..) {
            if !entity_deletions.contains(&old_id) {
                entity_deletions.push(old_id);
            }
        }

        // Structural invariant: entity_deletions must never overlap entity_states.
        if !entity_deletions.is_empty() && !entity_states.is_empty() {
            if entity_deletions.len() * entity_states.len() <= 64 {
                entity_deletions.retain(|id| !entity_states.iter().any(|e| e.net_entity == *id));
            } else {
                let state_ids: HashSet<i32> = entity_states.iter().map(|e| e.net_entity).collect();
                entity_deletions.retain(|id| !state_ids.contains(id));
            }
        }

        let player_states = if full || self.ping_ms.abs_diff(self.sent_ping_ms) >= 5 {
            self.sent_ping_ms = self.ping_ms;
            Some(vec![SessionState {
                controlled_entity: Some(self.eye_entity),
                name: Some(self.user_name.clone()),
                ping: self.ping_ms,
                status: SessionStatus::InGame,
                user_id: self.user_id,
            }])
        } else {
            None
        };

        self.has_sent_initial = true;
        self.last_sent_tick = tick;
        self.sent_map_id = Some(self.map_id);
        self.sent_map_entity = Some(self.map_entity);
        self.sent_grid_entity = Some(self.grid_entity);

        let game_state = GameState {
            entity_deletions: if entity_deletions.is_empty() {
                None
            } else {
                Some(entity_deletions)
            },
            entity_states: if entity_states.is_empty() {
                None
            } else {
                Some(entity_states)
            },
            force_send_reliably: full,
            from_sequence,
            last_processed_input,
            player_states,
            to_sequence: tick,
        };

        SceneTickDiff {
            game_state,
            screen_adds,
            screen_removes,
            client_image_adds,
            client_image_removes,
        }
    }

    /// Advances `last_sent_tick -> tick` and returns `(from_sequence, to_sequence)` for
    /// a zero-allocation empty heartbeat `MsgState`.
    #[inline]
    pub fn advance_empty_tick(&mut self, tick: u32) -> (u32, u32) {
        let from_sequence = self.last_sent_tick;
        self.last_sent_tick = tick;
        (from_sequence, tick)
    }

    /// Builds a minimal empty delta `GameState` heartbeat advancing
    /// `last_sent_tick -> tick` so `Robust.Client`'s `ClientGameStateManager`
    /// keeps filling its jitter buffer and advancing `CurTick` on static maps.
    pub fn build_empty_tick(&mut self, tick: u32, last_processed_input: u32) -> GameState {
        let (from_sequence, to_sequence) = self.advance_empty_tick(tick);
        GameState {
            entity_deletions: None,
            entity_states: None,
            force_send_reliably: false,
            from_sequence,
            last_processed_input,
            player_states: None,
            to_sequence,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appearance_tlv_deflate_roundtrips_with_id_0_blank_and_bitpacked_bools() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let rich = DreamAppearance {
            name: "Toolbox".into(),
            desc: Some("Robust red toolbox".into()),
            icon: Some(42),
            icon_state: Some("red".into()),
            direction: 4, // East
            inherits_direction: false,
            pixel_offset: (4, -6),
            pixel_offset2: (-1, 2),
            color: [255, 64, 32, 200],
            alpha: 180,
            glide_size: 8.0,
            layer: 3.5,
            plane: -2,
            blend_mode: 2, // Add
            appearance_flags: 32 | 128,
            vis_flags: 3,
            invisibility: 15,
            opacity: true, // 1-bit Lidgren bool!
            override_flag: true, // 1-bit Lidgren bool!
            render_source: Some("*light".into()),
            render_target: Some("target0".into()),
            mouse_opacity: 2,
            overlays: vec![10, 11],
            underlays: vec![12],
            vis_contents: vec![50, 51],
            verbs: vec![1, 2, 3],
            transform: [0.0, 1.0, -1.0, 0.0, 16.0, 0.0],
            maptext: Some("<b>Hi</b>".into()),
            maptext_size: (64, 24),
            maptext_offset: (-8, 12),
            enabled_mouse_events: 1 | 4,
            mouse_drag_pointer: 5,
            mouse_drop_zone: true,
            mouse_over_pointer: 6,
            mouse_drop_pointer: 7,
            ..Default::default()
        };

        let mut map = BTreeMap::new();
        map.insert(1, rich.clone());
        // MsgAllAppearances::new must automatically include id = 0 blank appearance!
        let msg = MsgAllAppearances::new(map);
        assert!(msg.appearances.contains_key(&0));

        let wire = msg.encode(schema).unwrap();
        let decoded = MsgAllAppearances::decode(&wire, schema).unwrap();
        assert_eq!(decoded.appearances.len(), 2);
        assert_eq!(decoded.appearances[&0], DreamAppearance::default());
        assert_eq!(decoded.appearances[&1], rich);
    }

    #[test]
    fn appearance_interner_dedups_tracks_deltas_and_sweeps_unused() {
        let mut interner = AppearanceInterner::new();
        assert_eq!(interner.len(), 1); // id 0 blank pinned

        // Interning default appearance returns 0
        assert_eq!(interner.intern(DreamAppearance::default()), 0);

        let floor = DreamAppearance {
            icon: Some(1),
            icon_state: Some("floor".into()),
            ..Default::default()
        };

        let wall = DreamAppearance {
            icon: Some(1),
            icon_state: Some("wall".into()),
            opacity: true,
            ..Default::default()
        };

        let f1 = interner.intern(floor.clone());
        let f2 = interner.intern(floor.clone());
        let w1 = interner.intern(wall.clone());
        assert_eq!(f1, 1);
        assert_eq!(f2, 1); // deduplicated!
        assert_eq!(w1, 2);
        assert_eq!(interner.refcount(f1), 2);
        assert_eq!(interner.refcount(w1), 1);

        // Snapshot marks all current appearances as sent for client 7
        let snap = interner.snapshot_for_client(7);
        assert_eq!(snap.appearances.len(), 3);
        assert!(interner.drain_new_for_client(7, [0, f1, w1]).unwrap().is_none());

        // New appearance with overlay referencing f1 -> client 7 receives ONLY new appearance
        let table = DreamAppearance {
            icon: Some(2),
            icon_state: Some("table".into()),
            overlays: vec![f1],
            ..Default::default()
        };
        let t1 = interner.intern(table.clone());
        assert_eq!(t1, 3);

        let delta = interner
            .drain_new_for_client(7, [t1])
            .unwrap()
            .expect("client 7 must receive new appearance t1");
        let decoded_delta = decompress_appearances(&delta.data).unwrap();
        assert_eq!(decoded_delta.len(), 1);
        assert_eq!(decoded_delta[0].0, t1);
        assert_eq!(decoded_delta[0].1, table);

        // Release w1 & try releasing id 0 (must stay pinned)
        interner.release(0);
        interner.release(w1);
        let swept = interner.sweep_unused();
        assert_eq!(swept, vec![w1]);
        assert!(interner.get(0).is_some());
        assert!(interner.get(w1).is_none());
        assert!(interner.get(f1).is_some());
    }

    #[test]
    fn roundtrips_interface_dmf_output_browse_prompts_and_sound_calibration() {
        let schema = ProtocolSchema::opendream_299_2_2();

        // DMF adaptation: strips BOM, comments, leading blanks, unsupported escapes, and inner-background-color
        let messy_dmf = "\u{FEFF}\r\n// header comment\r\nwindow \"default\"\r\n\telem \"map\"\r\n\t\ttype = MAP\r\n\t\tinner-background-color = transparent\r\n\t\ttext = \"it\\'s ok\"\r\n";
        let clean = adapt_dmf_for_opendream(messy_dmf);
        assert!(clean.starts_with("window \"default\"\n"));
        assert!(clean.contains("text = \"it's ok\""));
        assert!(!clean.contains("inner-background-color"));
        assert!(!clean.contains('\u{FEFF}'));
        assert!(!clean.contains("//"));

        // Empty/comment-only DMF falls back to None (OpenDreamClient default interface)
        let fallback = MsgLoadInterface::from_dmf(Some("  // only comment\n"));
        assert_eq!(fallback.interface_text, None);
        assert_eq!(
            MsgLoadInterface::decode(&fallback.encode(schema).unwrap(), schema).unwrap(),
            fallback
        );

        let loaded = MsgLoadInterface::from_dmf(Some(messy_dmf));
        assert!(loaded.interface_text.is_some());
        assert_eq!(
            MsgLoadInterface::decode(&loaded.encode(schema).unwrap(), schema).unwrap(),
            loaded
        );

        // MsgUpdateClientInfo clamps view to <= 45x45
        let info = MsgUpdateClientInfo {
            icon_size: 32,
            view_x: 99,
            view_y: 60,
            show_popup_menus: true,
            cursor_resource: 7,
        };
        let dec_info =
            MsgUpdateClientInfo::decode(&info.encode(schema).unwrap(), schema).unwrap();
        assert_eq!(dec_info.view_x, 45);
        assert_eq!(dec_info.view_y, 45);
        assert_eq!(dec_info.cursor_resource, 7);

        // MsgOutput
        let chat = MsgOutput {
            value: "<b>Welcome to Space Station 13!</b>".into(),
            control: Some("outputwindow.output".into()),
        };
        assert_eq!(
            MsgOutput::decode(&chat.encode(schema).unwrap(), schema).unwrap(),
            chat
        );

        // MsgBrowse & MsgBrowseResource
        let browse = MsgBrowse {
            window: Some("tgui_0".into()),
            html_source: Some("<html><body>TGUI</body></html>".into()),
            size: (640, 480),
        };
        assert_eq!(
            MsgBrowse::decode(&browse.encode(schema).unwrap(), schema).unwrap(),
            browse
        );
        let bres = MsgBrowseResource {
            filename: "tgui.bundle.js".into(),
            data_hash: [0x42; 32],
        };
        assert_eq!(
            MsgBrowseResource::decode(&bres.encode(schema).unwrap(), schema).unwrap(),
            bres
        );

        // MsgSound + BYOND volume calibration round(sqrt(vol * 100))
        assert_eq!(calibrate_byond_volume_for_opendream(0.0), 0);
        assert_eq!(calibrate_byond_volume_for_opendream(25.0), 50);
        assert_eq!(calibrate_byond_volume_for_opendream(50.0), 71);
        assert_eq!(calibrate_byond_volume_for_opendream(100.0), 100);
        let snd = MsgSound::play_byond(
            1,
            25.0,
            0.5,
            12.0,
            1,
            "sound/ambience.ogg",
            88,
            SoundFormat::Ogg,
        );
        assert_eq!(snd.sound_data.volume, 50);
        assert_eq!(
            MsgSound::decode(&snd.encode(schema).unwrap(), schema).unwrap(),
            snd
        );

        // MsgUpdateStatPanels + MsgPromptResponse
        let stats = MsgUpdateStatPanels {
            panels: vec![(
                "Status".into(),
                vec![StatPanelLine {
                    name: "CPU:".into(),
                    value: "12%".into(),
                    atom_ref: Some("[0x2000001]".into()),
                }],
            )],
        };
        assert_eq!(
            MsgUpdateStatPanels::decode(&stats.encode(schema).unwrap(), schema).unwrap(),
            stats
        );
        let resp = MsgPromptResponse {
            prompt_id: 5,
            value: PromptValue::Color([10, 20, 30, 255]),
        };
        assert_eq!(
            MsgPromptResponse::decode(&resp.encode(schema).unwrap(), schema).unwrap(),
            resp
        );
    }

    #[test]
    fn roundtrips_verbs_and_decodes_client_entity_events() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let dict = MappedStrings::from_strings([".north", ".center", "Say", "IC"]);

        // AllVerbsEvent with standard 9 hidden movement verbs + custom Say verb
        let say = VerbInfo {
            accessibility: VerbAccessibility::Usr,
            arguments: vec![VerbArg {
                name: Some("message".into()),
                types: dream_value_type::TEXT,
            }],
            category: Some("IC".into()),
            hidden_attribute: false,
            invisibility: 0,
            name: Some("Say".into()),
            range: 0,
            show_in_popup_attribute: false,
        };
        let all_verbs = AllVerbsEvent::with_movement_verbs(vec![say]);
        assert_eq!(all_verbs.verbs.len(), 10);
        assert_eq!(all_verbs.verbs[0].name.as_deref(), Some(".north"));
        assert_eq!(all_verbs.verbs[8].name.as_deref(), Some(".center"));
        assert!(all_verbs.verbs[0].hidden_attribute);

        let payload = all_verbs.encode_payload(schema, &dict);
        let mut r = NetSerReader::new(&payload, &dict);
        assert_eq!(
            r.read_polymorphic_type_id().unwrap(),
            Some(schema.core.all_verbs_event)
        );
        assert_eq!(AllVerbsEvent::decode_body(&mut r, schema).unwrap(), all_verbs);
        assert_eq!(r.remaining(), 0);

        // C->S AtomClickedEvent roundtrip
        let click = AtomClickedEvent {
            clicked_atom: ClientObjectReference::entity(42),
            params: ClickParams {
                alt: false,
                ctrl: true,
                icon_x: 16,
                icon_y: 20,
                middle: false,
                right: false,
                screen_loc: Some(ScreenLocation::new(7, 8, 12, 4)),
                shift: true,
            },
        };
        let click_payload = click.encode_payload(schema, &dict);
        assert_eq!(
            ClientEntityEvent::decode_payload(&click_payload, schema, &dict).unwrap(),
            ClientEntityEvent::AtomClicked(click)
        );

        // C->S ExecuteVerbEvent with polymorphic object[] arguments
        let exec = ExecuteVerbEvent {
            arguments: vec![
                VerbArgValue::String("Hello station!".into()),
                VerbArgValue::Int(42),
                VerbArgValue::ObjectRef(ClientObjectReference::turf(10, 20, 1)),
                VerbArgValue::Null,
            ],
            src: ClientObjectReference::CLIENT,
            verb_id: 9,
        };
        let exec_payload = exec.encode_payload(schema, &dict);
        assert_eq!(
            ClientEntityEvent::decode_payload(&exec_payload, schema, &dict).unwrap(),
            ClientEntityEvent::ExecuteVerb(exec)
        );

        // C->S RegisterRepeatVerbEvent
        let rep = RepeatVerbEvent {
            src: ClientObjectReference::CLIENT,
            verb_id: 0, // .north
        };
        let rep_payload = rep.encode_payload(true, schema, &dict);
        assert_eq!(
            ClientEntityEvent::decode_payload(&rep_payload, schema, &dict).unwrap(),
            ClientEntityEvent::RegisterRepeatVerb(rep)
        );
    }

    #[test]
    fn player_scene_emits_initial_full_state_then_chunk_entity_and_hud_deltas() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let dict = MappedStrings::new_empty();
        let uid = Uuid::parse_str("11111111-2222-3333-4444-555555555555").unwrap();

        let mut scene = Ss14PlayerScene::new(uid, "Assistant", 1);
        scene.set_tile(2, 3, Tile::from_appearance_id(1));
        scene.set_tile(17, 1, Tile::from_appearance_id(2)); // chunk (1, 0)
        scene.update_eye([2.5, 3.5], 10, DreamMobSightComponentState::default());
        scene.upsert_atom(
            100,
            SceneAtom {
                name: "Toolbox".into(),
                position: [4.5, 5.5],
                appearance_id: 20,
            },
        );
        scene.upsert_screen_object(
            200,
            SceneScreenObject {
                name: "HUD_Intent".into(),
                appearance_id: 30,
                screen_location: ScreenLocation::new(1, 1, 0, 0),
            },
        );

        // Tick 1: Full initial state
        let d1 = scene.build_tick_diff(1, 0, false, schema);
        assert_eq!(d1.game_state.from_sequence, 0);
        assert_eq!(d1.game_state.to_sequence, 1);
        assert!(d1.game_state.force_send_reliably);
        assert_eq!(d1.game_state.player_states.as_ref().unwrap().len(), 1);
        // Entities: Map(1), Grid(2), Eye(3), Atom(100), Screen(200)
        let ents1 = d1.game_state.entity_states.as_ref().unwrap();
        assert_eq!(ents1.len(), 5);
        let eye1 = ents1.iter().find(|e| e.net_entity == 3).expect("Eye (3)");
        assert_eq!(
            eye1.net_components.as_deref(),
            Some(&[
                schema.components.metadata,
                schema.components.transform,
                schema.components.eye,
                schema.components.dmi_sprite,
                schema.components.dream_mob_sight,
            ][..])
        );
        assert!(eye1.component_changes.as_ref().unwrap().iter().any(|ch| {
            ch.net_id == schema.components.eye
                && ch.state == Some(ComponentState::Eye(EyeComponentState::opendream_default()))
        }));
        assert_eq!(d1.screen_adds, vec![AddScreenObjectEvent { screen_object: 200 }]);
        assert!(d1.screen_removes.is_empty());

        // Verify MsgState encodes & decodes cleanly!
        let wire1 = crate::robust::MsgState::new(d1.game_state.clone())
            .encode(schema, &dict)
            .unwrap();
        let dec1 = crate::robust::MsgState::decode(&wire1, schema, &dict).unwrap();
        assert_eq!(dec1.state, d1.game_state);

        // Tick 2: Modify ONE tile in chunk (0, 0), move atom 100, remove screen object 200
        scene.set_tile(2, 4, Tile::from_appearance_id(3));
        scene.upsert_atom(
            100,
            SceneAtom {
                name: "Toolbox".into(),
                position: [5.5, 5.5],
                appearance_id: 20,
            },
        );
        scene.remove_screen_object(200);

        let d2 = scene.build_tick_diff(2, 1, false, schema);
        assert_eq!(d2.game_state.from_sequence, 1);
        assert_eq!(d2.game_state.to_sequence, 2);
        assert!(!d2.game_state.force_send_reliably);
        assert_eq!(d2.game_state.entity_deletions, Some(vec![200]));
        assert!(d2.screen_adds.is_empty());
        assert_eq!(
            d2.screen_removes,
            vec![RemoveScreenObjectEvent { screen_object: 200 }]
        );

        let ents2 = d2.game_state.entity_states.as_ref().unwrap();
        // Only Grid (MapGridDelta with chunk (0,0) only!) and Atom 100 (TransformDelta only!)
        assert_eq!(ents2.len(), 2);
        assert_eq!(ents2[0].net_entity, scene.grid_entity);
        match ents2[0].component_changes.as_ref().unwrap()[0]
            .state
            .as_ref()
            .unwrap()
        {
            ComponentState::MapGridDelta(delta) => {
                let chunks = delta.chunk_data.as_ref().unwrap();
                assert_eq!(chunks.len(), 1);
                assert_eq!(chunks[0].0, (0, 0));
            }
            other => panic!("expected MapGridDelta, got {other:?}"),
        }
        assert_eq!(ents2[1].net_entity, 100);
        match ents2[1].component_changes.as_ref().unwrap()[0]
            .state
            .as_ref()
            .unwrap()
        {
            ComponentState::TransformDelta(td) => {
                assert_eq!(td.local_position, Some([5.5, 5.5]));
                assert_eq!(td.changed_fields_mask(), 1);
            }
            other => panic!("expected TransformDelta, got {other:?}"),
        }

        // Tick 3: Remove atom 100 & clear all tiles in chunk (1, 0) -> chunk deletion datum!
        scene.remove_atom(100);
        scene.set_tile(17, 1, Tile::EMPTY);
        let d3 = scene.build_tick_diff(3, 2, false, schema);
        assert_eq!(d3.game_state.entity_deletions, Some(vec![100]));
        let ents3 = d3.game_state.entity_states.as_ref().unwrap();
        assert_eq!(ents3.len(), 1);
        assert_eq!(ents3[0].net_entity, scene.grid_entity);
        match ents3[0].component_changes.as_ref().unwrap()[0]
            .state
            .as_ref()
            .unwrap()
        {
            ComponentState::MapGridDelta(delta) => {
                let chunks = delta.chunk_data.as_ref().unwrap();
                assert_eq!(chunks.len(), 1);
                assert_eq!(chunks[0].0, (1, 0));
                assert!(chunks[0].1.is_deleted());
            }
            other => panic!("expected MapGridDelta chunk deletion, got {other:?}"),
        }

        // Ticks 4 & 5: Empty heartbeat ticks advance from_sequence -> to_sequence seamlessly,
        // and Tick 6 real delta resumes cleanly from Tick 5!
        assert!(!scene.has_pending_changes());
        let hb4 = scene.build_empty_tick(4, 2);
        assert_eq!(hb4.from_sequence, 3);
        assert_eq!(hb4.to_sequence, 4);
        assert_eq!(hb4.last_processed_input, 2);
        assert!(!hb4.force_send_reliably);
        assert!(hb4.entity_states.is_none());
        assert!(hb4.player_states.is_none());
        assert!(hb4.entity_deletions.is_none());

        let hb5 = scene.build_empty_tick(5, 3);
        assert_eq!(hb5.from_sequence, 4);
        assert_eq!(hb5.to_sequence, 5);
        assert_eq!(hb5.last_processed_input, 3);
        let hb5_wire = crate::robust::MsgState::new(hb5.clone())
            .encode(schema, &dict)
            .unwrap();
        assert_eq!(
            crate::robust::MsgState::decode(&hb5_wire, schema, &dict)
                .unwrap()
                .state,
            hb5
        );

        scene.set_tile(2, 3, Tile::from_appearance_id(9));
        let d6 = scene.build_tick_diff(6, 3, false, schema);
        assert_eq!(d6.game_state.from_sequence, 5);
        assert_eq!(d6.game_state.to_sequence, 6);
    }

    #[test]
    fn player_scene_z_level_transitions_spawn_fresh_map_grid_reparent_eye_and_atoms_and_delete_old_infra() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let dict = MappedStrings::new_empty();
        let uid = Uuid::parse_str("11111111-2222-3333-4444-555555555555").unwrap();

        let assert_no_state_deletion_overlap = |gs: &GameState| {
            let state_ids: HashSet<i32> = gs
                .entity_states
                .iter()
                .flatten()
                .map(|e| e.net_entity)
                .collect();
            for del_id in gs.entity_deletions.iter().flatten() {
                assert!(
                    !state_ids.contains(del_id),
                    "NetEntity {del_id} appeared in BOTH entity_states and entity_deletions"
                );
            }
        };

        // 1. Initial full state on Z=1 (Lobby: map=1, grid=2, eye=3)
        let mut scene = Ss14PlayerScene::new(uid, "Assistant", 1);
        scene.set_tile(1, 1, Tile::from_appearance_id(10));
        scene.update_eye([1.5, 1.5], 11, DreamMobSightComponentState::default());
        scene.upsert_atom(
            FIRST_DYNAMIC_NET_ENTITY,
            SceneAtom {
                name: "SurvivingItem".into(),
                position: [2.0, 2.0],
                appearance_id: 12,
            },
        );
        scene.upsert_atom(
            FIRST_DYNAMIC_NET_ENTITY + 1,
            SceneAtom {
                name: "LobbyOnlyProp".into(),
                position: [3.0, 3.0],
                appearance_id: 13,
            },
        );
        scene.upsert_screen_object(
            FIRST_DYNAMIC_NET_ENTITY + 2,
            SceneScreenObject {
                name: "HUD".into(),
                appearance_id: 14,
                screen_location: ScreenLocation::new(1, 1, 0, 0),
            },
        );

        let d1 = scene.build_tick_diff(1, 0, false, schema);
        assert_eq!(d1.game_state.from_sequence, 0);
        assert_eq!(d1.game_state.to_sequence, 1);
        assert!(d1.game_state.force_send_reliably);
        assert_eq!(scene.map_entity, 1);
        assert_eq!(scene.grid_entity, 2);
        assert_eq!(scene.eye_entity, 3);
        assert!(d1.game_state.entity_deletions.is_none());
        assert_no_state_deletion_overlap(&d1.game_state);

        // 2. Switch to Z=2 (MetaStation): incremental delta, fresh map=4 & grid=5,
        //    reparent eye=3 & surviving atom 10_000, spawn new atom 10_003, delete 10_001 + old grid 2 + old map 1.
        scene.set_map_id(2);
        scene.set_tile(50, 60, Tile::from_appearance_id(20));
        scene.set_eye_name("MetaStation Crew");
        scene.update_eye([50.5, 60.5], 21, DreamMobSightComponentState::default());
        // Surviving atom keeps exact same position & appearance to ensure atoms_need_reparent still emits full Transform!
        scene.remove_atom(FIRST_DYNAMIC_NET_ENTITY + 1);
        scene.upsert_atom(
            FIRST_DYNAMIC_NET_ENTITY + 3,
            SceneAtom {
                name: "StationTable".into(),
                position: [51.0, 60.0],
                appearance_id: 22,
            },
        );

        assert!(scene.has_pending_changes());
        assert!(
            scene.referenced_appearance_ids(false).contains(&20),
            "referenced_appearance_ids must include new Z-level grid tiles before flush"
        );

        let d2 = scene.build_tick_diff(2, 1, false, schema);
        assert_eq!(d2.game_state.from_sequence, 1, "Z-level transition must be incremental (from_sequence != 0)");
        assert_eq!(d2.game_state.to_sequence, 2);
        assert!(!d2.game_state.force_send_reliably);
        assert!(d2.game_state.player_states.is_none());
        assert_eq!(scene.map_entity, 4);
        assert_eq!(scene.grid_entity, 5);
        assert_eq!(scene.eye_entity, 3);
        assert_no_state_deletion_overlap(&d2.game_state);

        let ents2 = d2.game_state.entity_states.as_ref().expect("Z=2 entity_states");
        let find_ent = |id: i32| ents2.iter().find(|e| e.net_entity == id);

        // Fresh Map(4) with MapId = 2
        let map2 = find_ent(4).expect("fresh Map entity 4");
        assert!(map2.net_components.is_some());
        assert!(map2.component_changes.as_ref().unwrap().iter().any(|ch| {
            matches!(ch.state, Some(ComponentState::Map(ref m)) if m.map_id == 2)
        }));

        // Fresh Grid(5) parented to Map(4) with full MapGridComponentState
        let grid2 = find_ent(5).expect("fresh Grid entity 5");
        assert!(grid2.net_components.is_some());
        assert!(grid2.component_changes.as_ref().unwrap().iter().any(|ch| {
            matches!(ch.state, Some(ComponentState::Transform(ref t)) if t.parent_id == 4)
        }));
        assert!(grid2.component_changes.as_ref().unwrap().iter().any(|ch| {
            matches!(ch.state, Some(ComponentState::MapGrid(ref g)) if !g.full_grid_data.is_empty())
        }));

        // Eye(3) reparented via full TransformComponentState (parent_id = 5)
        let eye2 = find_ent(3).expect("reparented Eye entity 3");
        assert!(eye2.net_components.is_none());
        assert!(eye2.component_changes.as_ref().unwrap().iter().any(|ch| {
            matches!(
                ch.state,
                Some(ComponentState::Transform(ref t))
                    if t.parent_id == 5 && t.local_position == [50.5, 60.5]
            )
        }));

        // Surviving atom reparented via full TransformComponentState (parent_id = 5)
        let surv2 = find_ent(FIRST_DYNAMIC_NET_ENTITY).expect("reparented surviving atom");
        assert!(surv2.net_components.is_none());
        assert!(surv2.component_changes.as_ref().unwrap().iter().any(|ch| {
            matches!(
                ch.state,
                Some(ComponentState::Transform(ref t))
                    if t.parent_id == 5 && t.local_position == [2.0, 2.0]
            )
        }));

        // New atom spawned on Grid(5)
        let new_atom2 = find_ent(FIRST_DYNAMIC_NET_ENTITY + 3).expect("new atom on Z=2");
        assert!(new_atom2.component_changes.as_ref().unwrap().iter().any(|ch| {
            matches!(ch.state, Some(ComponentState::Transform(ref t)) if t.parent_id == 5)
        }));

        // Old atom + old Grid(2) + old Map(1) deleted
        let dels2 = d2.game_state.entity_deletions.as_ref().expect("Z=2 deletions");
        assert!(dels2.contains(&(FIRST_DYNAMIC_NET_ENTITY + 1)));
        assert!(dels2.contains(&2));
        assert!(dels2.contains(&1));
        assert!(d2.screen_adds.is_empty());
        assert!(d2.screen_removes.is_empty());

        // Wire roundtrip check
        let wire2 = crate::robust::MsgState::new(d2.game_state.clone())
            .encode(schema, &dict)
            .unwrap();
        let dec2 = crate::robust::MsgState::decode(&wire2, schema, &dict).unwrap();
        assert_eq!(dec2.state, d2.game_state);

        // 3. Switch again to Z=3 -> fresh map=6, grid=7; old 5 and 4 deleted cleanly!
        scene.set_map_id(3);
        scene.set_tile(10, 10, Tile::from_appearance_id(30));
        let d3 = scene.build_tick_diff(3, 2, false, schema);
        assert_eq!(d3.game_state.from_sequence, 2);
        assert_eq!(d3.game_state.to_sequence, 3);
        assert_eq!(scene.map_entity, 6);
        assert_eq!(scene.grid_entity, 7);
        assert_no_state_deletion_overlap(&d3.game_state);

        let ents3 = d3.game_state.entity_states.as_ref().expect("Z=3 entity_states");
        assert!(ents3.iter().any(|e| {
            e.net_entity == 6
                && e.component_changes
                    .as_ref()
                    .unwrap()
                    .iter()
                    .any(|ch| matches!(ch.state, Some(ComponentState::Map(ref m)) if m.map_id == 3))
        }));
        assert!(ents3.iter().any(|e| {
            e.net_entity == 7
                && e.component_changes
                    .as_ref()
                    .unwrap()
                    .iter()
                    .any(|ch| matches!(ch.state, Some(ComponentState::Transform(ref t)) if t.parent_id == 6))
        }));
        assert!(ents3.iter().any(|e| {
            e.net_entity == 3
                && e.component_changes
                    .as_ref()
                    .unwrap()
                    .iter()
                    .any(|ch| matches!(ch.state, Some(ComponentState::Transform(ref t)) if t.parent_id == 7))
        }));
        let dels3 = d3.game_state.entity_deletions.as_ref().expect("Z=3 deletions");
        assert_eq!(dels3, &vec![5, 4]);

        // 4. force_full (MsgStateRequestFull) clears pending_infra_deletions and emits clean full state!
        scene.set_map_id(4);
        scene.set_tile(4, 4, Tile::from_appearance_id(40));
        let d4 = scene.build_tick_diff(4, 3, true, schema);
        assert_eq!(d4.game_state.from_sequence, 0);
        assert!(d4.game_state.force_send_reliably);
        assert_eq!(scene.map_entity, 8);
        assert_eq!(scene.grid_entity, 9);
        assert!(d4.game_state.entity_deletions.is_none());
        assert_no_state_deletion_overlap(&d4.game_state);
        let ents4 = d4.game_state.entity_states.as_ref().expect("full resync entity_states");
        assert!(ents4.iter().any(|e| e.net_entity == 8));
        assert!(ents4.iter().any(|e| e.net_entity == 9));
        assert!(ents4.iter().any(|e| e.net_entity == 3));
        assert!(ents4.iter().any(|e| e.net_entity == FIRST_DYNAMIC_NET_ENTITY));
        assert!(ents4.iter().any(|e| e.net_entity == FIRST_DYNAMIC_NET_ENTITY + 2));

        // 5. Same-tick roundtrip (Z=4 -> Z=5 -> Z=4 before flush) reuses live Map(8) without
        //    duplicate MapId, replaces only Grid(9) -> fresh grid, and has zero overlap.
        scene.set_map_id(5);
        scene.set_map_id(4);
        scene.set_tile(5, 5, Tile::from_appearance_id(41));
        let d5 = scene.build_tick_diff(5, 4, false, schema);
        assert_eq!(d5.game_state.from_sequence, 4);
        assert_eq!(scene.map_entity, 8);
        assert_ne!(scene.grid_entity, 9);
        assert_no_state_deletion_overlap(&d5.game_state);
        let dels5 = d5.game_state.entity_deletions.as_ref().expect("roundtrip deletes old grid only");
        assert_eq!(dels5, &vec![9]);
    }

    #[test]
    fn roundtrips_remaining_opendream_messages_and_entity_events() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let dict = MappedStrings::new_empty();

        // Resource messages
        let req = MsgRequestResource { resource_id: 17 };
        assert_eq!(
            MsgRequestResource::decode(&req.encode(schema).unwrap(), schema).unwrap(),
            req
        );
        let res = MsgResource {
            resource_id: 17,
            resource_data: vec![0x89, b'P', b'N', b'G'],
        };
        assert_eq!(
            MsgResource::decode(&res.encode(schema).unwrap(), schema).unwrap(),
            res
        );
        let notify = MsgNotifyResourceUpdate { resource_id: 17 };
        assert_eq!(
            MsgNotifyResourceUpdate::decode(&notify.encode(schema).unwrap(), schema).unwrap(),
            notify
        );
        let lookup = MsgLookupResource {
            resource_path_or_ref: "icons/mob.dmi".into(),
        };
        assert_eq!(
            MsgLookupResource::decode(&lookup.encode(schema).unwrap(), schema).unwrap(),
            lookup
        );
        let lookup_resp = MsgLookupResourceResponse {
            resource_id: 17,
            resource_path_or_ref: "icons/mob.dmi".into(),
            success: true,
        };
        assert_eq!(
            MsgLookupResourceResponse::decode(&lookup_resp.encode(schema).unwrap(), schema).unwrap(),
            lookup_resp
        );

        // UI / window / prompt / browse / audio query / repeat commands
        assert_eq!(
            MsgAckLoadInterface::decode(&MsgAckLoadInterface::encode(schema).unwrap(), schema)
                .unwrap(),
            MsgAckLoadInterface
        );
        let sel = MsgSelectStatPanel {
            stat_panel: "Status".into(),
        };
        assert_eq!(
            MsgSelectStatPanel::decode(&sel.encode(schema).unwrap(), schema).unwrap(),
            sel
        );
        let breq = MsgBrowseResourceRequest {
            filename: "tgui.js".into(),
        };
        assert_eq!(
            MsgBrowseResourceRequest::decode(&breq.encode(schema).unwrap(), schema).unwrap(),
            breq
        );
        let bresp = MsgBrowseResourceResponse {
            filename: "tgui.js".into(),
            data: b"console.log(1);".to_vec(),
        };
        assert_eq!(
            MsgBrowseResourceResponse::decode(&bresp.encode(schema).unwrap(), schema).unwrap(),
            bresp
        );
        let topic = MsgTopic {
            query: "src=[0x2000001];action=open".into(),
        };
        assert_eq!(
            MsgTopic::decode(&topic.encode(schema).unwrap(), schema).unwrap(),
            topic
        );
        let ws = MsgWinSet {
            control_id: "mainwindow".into(),
            params: "title=\"DMRun\"".into(),
        };
        assert_eq!(
            MsgWinSet::decode(&ws.encode(schema).unwrap(), schema).unwrap(),
            ws
        );
        let wg = MsgWinGet {
            prompt_id: 1,
            control_id: "mapwindow.map".into(),
            query_value: "size".into(),
        };
        assert_eq!(
            MsgWinGet::decode(&wg.encode(schema).unwrap(), schema).unwrap(),
            wg
        );
        let wc = MsgWinClone {
            control_id: "popup".into(),
            clone_id: "popup_1".into(),
        };
        assert_eq!(
            MsgWinClone::decode(&wc.encode(schema).unwrap(), schema).unwrap(),
            wc
        );
        let we = MsgWinExists {
            prompt_id: 2,
            control_id: "popup_1".into(),
        };
        assert_eq!(
            MsgWinExists::decode(&we.encode(schema).unwrap(), schema).unwrap(),
            we
        );
        let alert = MsgAlert {
            prompt_id: 3,
            title: "Notice".into(),
            message: "Ready?".into(),
            button1: "Yes".into(),
            button2: "No".into(),
            button3: String::new(),
        };
        assert_eq!(
            MsgAlert::decode(&alert.encode(schema).unwrap(), schema).unwrap(),
            alert
        );
        let prompt = MsgPrompt {
            prompt_id: 4,
            types: dream_value_type::TEXT as u16,
            title: "Name".into(),
            message: "Enter name".into(),
            default_value: "John".into(),
        };
        assert_eq!(
            MsgPrompt::decode(&prompt.encode(schema).unwrap(), schema).unwrap(),
            prompt
        );
        let plist = MsgPromptList {
            prompt_id: 5,
            title: "Pick".into(),
            message: "Select job".into(),
            default_value: "Engineer".into(),
            can_cancel: true,
            values: vec!["Captain".into(), "Engineer".into()],
        };
        assert_eq!(
            MsgPromptList::decode(&plist.encode(schema).unwrap(), schema).unwrap(),
            plist
        );
        let link = MsgLink {
            url: "https://example.com".into(),
        };
        assert_eq!(
            MsgLink::decode(&link.encode(schema).unwrap(), schema).unwrap(),
            link
        );
        let ftp = MsgFtp {
            resource_id: 9,
            suggested_name: "log.txt".into(),
        };
        assert_eq!(
            MsgFtp::decode(&ftp.encode(schema).unwrap(), schema).unwrap(),
            ftp
        );
        let sq = MsgSoundQuery { prompt_id: 11 };
        assert_eq!(
            MsgSoundQuery::decode(&sq.encode(schema).unwrap(), schema).unwrap(),
            sq
        );
        let sqr = MsgSoundQueryResponse {
            prompt_id: 11,
            sounds: vec![SoundData::from_byond_volume(
                2,
                50.0,
                1.25,
                10.0,
                0,
                "beep.wav",
            )],
        };
        assert_eq!(
            MsgSoundQueryResponse::decode(&sqr.encode(schema).unwrap(), schema).unwrap(),
            sqr
        );
        let rep_start = MsgCommandRepeat {
            start: true,
            command: ".north".into(),
        };
        assert_eq!(
            MsgCommandRepeat::decode(&rep_start.encode(schema).unwrap(), true, schema).unwrap(),
            rep_start
        );

        // Remaining C->S and S->C entity events
        let drag = AtomDraggedEvent {
            over_atom: Some(ClientObjectReference::turf(5, 6, 1)),
            params: ClickParams::default(),
            src_atom: ClientObjectReference::entity(12),
        };
        assert_eq!(
            ClientEntityEvent::decode_payload(&drag.encode_payload(schema, &dict), schema, &dict)
                .unwrap(),
            ClientEntityEvent::AtomDragged(drag)
        );
        let stat_click = StatClickedEvent {
            params: ClickParams::default(),
            atom_ref: "[0x2000010]".into(),
        };
        assert_eq!(
            ClientEntityEvent::decode_payload(
                &stat_click.encode_payload(schema, &dict),
                schema,
                &dict
            )
            .unwrap(),
            ClientEntityEvent::StatClicked(stat_click)
        );
        let mouse_ev = MouseAtomEvent {
            params: ClickParams::default(),
            atom: ClientObjectReference::entity(77),
        };
        assert_eq!(
            ClientEntityEvent::decode_payload(
                &mouse_ev.encode_payload(schema.core.mouse_entered_event, schema, &dict),
                schema,
                &dict
            )
            .unwrap(),
            ClientEntityEvent::MouseEntered(mouse_ev.clone())
        );
        assert_eq!(
            ClientEntityEvent::decode_payload(
                &mouse_ev.encode_payload(schema.core.mouse_exited_event, schema, &dict),
                schema,
                &dict
            )
            .unwrap(),
            ClientEntityEvent::MouseExited(mouse_ev.clone())
        );
        assert_eq!(
            ClientEntityEvent::decode_payload(
                &mouse_ev.encode_payload(schema.core.mouse_move_event, schema, &dict),
                schema,
                &dict
            )
            .unwrap(),
            ClientEntityEvent::MouseMove(mouse_ev)
        );
        let unrep = RepeatVerbEvent {
            src: ClientObjectReference::CLIENT,
            verb_id: 0,
        };
        assert_eq!(
            ClientEntityEvent::decode_payload(
                &unrep.encode_payload(false, schema, &dict),
                schema,
                &dict
            )
            .unwrap(),
            ClientEntityEvent::UnregisterRepeatVerb(unrep)
        );

        let flick = FlickEvent {
            client_ref: ClientObjectReference::entity(5),
            icon_id: 3,
            icon_state: Some("spark".into()),
        };
        let flick_bytes = flick.encode_payload(schema, &dict);
        let mut fr = NetSerReader::new(&flick_bytes, &dict);
        assert_eq!(
            fr.read_polymorphic_type_id().unwrap(),
            Some(schema.core.flick_event)
        );
        assert_eq!(FlickEvent::decode_body(&mut fr, schema).unwrap(), flick);

        let anim = AnimationEvent {
            chain_anim: false,
            delay: 0,
            duration_ticks_100ns: 5_000_000,
            easing: 0,
            entity: 5,
            flags: 0,
            loop_count: 1,
            target_appearance_id: 12,
            turf_id: None,
        };
        let anim_bytes = anim.encode_payload(schema, &dict);
        let mut ar = NetSerReader::new(&anim_bytes, &dict);
        assert_eq!(
            ar.read_polymorphic_type_id().unwrap(),
            Some(schema.core.animation_event)
        );
        assert_eq!(AnimationEvent::decode_body(&mut ar).unwrap(), anim);

        let rem = RemoveAppearancesEvent {
            appearances: vec![4, 8, 15],
        };
        let rem_bytes = rem.encode_payload(schema, &dict);
        let mut rr = NetSerReader::new(&rem_bytes, &dict);
        assert_eq!(
            rr.read_polymorphic_type_id().unwrap(),
            Some(schema.core.remove_appearances_event)
        );
        assert_eq!(RemoveAppearancesEvent::decode_body(&mut rr).unwrap(), rem);

        let upd = UpdateClientVerbsEvent::with_movement_verb_ids([9, 10]);
        assert_eq!(upd.verb_ids.len(), 11);
        let upd_bytes = upd.encode_payload(schema, &dict);
        let mut ur = NetSerReader::new(&upd_bytes, &dict);
        assert_eq!(
            ur.read_polymorphic_type_id().unwrap(),
            Some(schema.core.update_client_verbs_event)
        );
        assert_eq!(
            UpdateClientVerbsEvent::decode_body(&mut ur, schema).unwrap(),
            upd
        );

        let reg = RegisterVerbEvent {
            verb_id: 12,
            verb_info: VerbInfo::hidden_client_verb(".custom"),
        };
        let reg_bytes = reg.encode_payload(schema, &dict);
        let mut rvr = NetSerReader::new(&reg_bytes, &dict);
        assert_eq!(
            rvr.read_polymorphic_type_id().unwrap(),
            Some(schema.core.register_verb_event)
        );
        assert_eq!(
            RegisterVerbEvent::decode_body(&mut rvr, schema).unwrap(),
            reg
        );
    }

    #[test]
    fn appearance_interner_preencoded_tlv_cache_matches_write_tlv_including_bitpacked_bools() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let mut interner = AppearanceInterner::new();
        assert_eq!(interner.interned_count(), 0);
        assert_eq!(interner.cache_hits(), 0);

        // Cover every combination of bit-packed 1-bit flags (opacity / override_flag) so
        // non-byte-aligned BitWriter stitching is thoroughly validated.
        let variants = [
            DreamAppearance {
                name: "floor".into(),
                icon: Some(10),
                icon_state: Some("plating".into()),
                opacity: false,
                override_flag: false,
                ..Default::default()
            },
            DreamAppearance {
                name: "wall".into(),
                icon: Some(10),
                icon_state: Some("rwall".into()),
                opacity: true,
                override_flag: false,
                layer: 2.5,
                plane: -1,
                alpha: 240,
                ..Default::default()
            },
            DreamAppearance {
                name: "overlay_img".into(),
                icon: Some(11),
                icon_state: Some("spark".into()),
                opacity: false,
                override_flag: true,
                pixel_offset: (3, -5),
                ..Default::default()
            },
            DreamAppearance {
                name: "opaque_override".into(),
                icon: Some(12),
                icon_state: Some("door".into()),
                opacity: true,
                override_flag: true,
                color: [128, 64, 255, 200],
                ..Default::default()
            },
        ];

        let mut ids = Vec::new();
        for app in &variants {
            let id = interner.intern(app.clone());
            ids.push(id);
            // Re-interning identical appearance must hit cache & return identical ID
            assert_eq!(interner.intern(app.clone()), id);

            // Cached TLV bytes + bit_len must match DreamAppearance::write_tlv bit-for-bit
            let (cached_bytes, cached_bits) = interner.cached_tlv(id).expect("cached TLV");
            let mut ref_w = BitWriter::new();
            app.write_tlv(id, &mut ref_w);
            assert_eq!(cached_bits, ref_w.bit_len());
            assert_eq!(cached_bytes, ref_w.as_bytes());
        }
        assert_eq!(interner.interned_count(), variants.len() as u64);
        assert_eq!(interner.cache_hits(), variants.len() as u64);

        // encode_all_for_client (pre-encoded TLV path) must decode identically to snapshot_for_client
        let fast_all_wire = interner.encode_all_for_client(1, schema).unwrap();
        let snap_all_wire = interner.snapshot_for_client(2).encode(schema).unwrap();
        let fast_decoded = MsgAllAppearances::decode(&fast_all_wire, schema).unwrap();
        let snap_decoded = MsgAllAppearances::decode(&snap_all_wire, schema).unwrap();
        assert_eq!(fast_decoded.appearances, snap_decoded.appearances);
        assert_eq!(fast_decoded.appearances.len(), variants.len() + 1); // includes pinned id=0

        // Fast-path drain_new_for_client returns None with zero work when all IDs already sent
        assert!(interner
            .drain_new_for_client(1, ids.iter().copied())
            .unwrap()
            .is_none());

        // Adding a new appearance sends ONLY the new one via pre-encoded TLV compression
        let fresh = DreamAppearance {
            name: "flame".into(),
            icon: Some(99),
            icon_state: Some("fire".into()),
            opacity: true,
            ..Default::default()
        };
        let fresh_id = interner.intern(fresh.clone());
        let delta_ev = interner
            .drain_new_for_client(1, [ids[0], fresh_id])
            .unwrap()
            .expect("new appearance event");
        let unpacked = decompress_appearances(&delta_ev.data).unwrap();
        assert_eq!(unpacked, vec![(fresh_id, fresh)]);

        // Releasing all refcounts on ids[1..4] and sweeping removes entries & their cached TLV
        for &id in &ids[1..] {
            // interned twice -> release twice
            interner.release(id);
            interner.release(id);
        }
        let removed = interner.sweep_unused();
        assert_eq!(removed.len(), 3);
        assert!(interner.cached_tlv(ids[1]).is_none());
        assert!(interner.cached_tlv(ids[0]).is_some());
        assert!(interner.cached_tlv(fresh_id).is_some());
    }

    #[test]
    fn roundtrips_client_image_events_and_sound_stop_all() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let dict = MappedStrings::new_empty();
        assert_eq!(schema.core.remove_client_image_event, 269);
        assert_eq!(schema.core.add_client_image_event, 270);

        // 1. Entity-attached AddClientImageEvent (TypeID 270 = LEB128 [0x8E, 0x02])
        let add_ent = AddClientImageEvent::for_entity(10_010, 20_001);
        let add_ent_bytes = add_ent.encode_payload(schema, &dict);
        assert_eq!(&add_ent_bytes[..2], &[0x8E, 0x02]);
        let mut r = NetSerReader::new(&add_ent_bytes, &dict);
        assert_eq!(
            r.read_polymorphic_type_id().unwrap(),
            Some(schema.core.add_client_image_event)
        );
        assert_eq!(AddClientImageEvent::decode_body(&mut r).unwrap(), add_ent);
        assert_eq!(r.remaining(), 0);

        // 2. Turf-attached AddClientImageEvent (AttachedEntity = 0, TurfCoords = [12, 34, 1])
        let add_turf = AddClientImageEvent::for_turf(12, 34, 1, 20_002);
        assert_eq!(add_turf.attached_entity, 0);
        assert_eq!(add_turf.turf_coords, [12.0, 34.0, 1.0]);
        let add_turf_bytes = add_turf.encode_payload(schema, &dict);
        let mut r2 = NetSerReader::new(&add_turf_bytes, &dict);
        assert_eq!(
            r2.read_polymorphic_type_id().unwrap(),
            Some(schema.core.add_client_image_event)
        );
        assert_eq!(AddClientImageEvent::decode_body(&mut r2).unwrap(), add_turf);
        assert_eq!(r2.remaining(), 0);

        // 3. RemoveClientImageEvent (TypeID 269 = LEB128 [0x8D, 0x02]) wrapped in MsgEntity
        let rem_turf = RemoveClientImageEvent::for_turf(12, 34, 1, 20_002);
        let rem_msg = rem_turf.into_msg_entity(7, 3, schema, &dict);
        let rem_wire = rem_msg.encode(schema).unwrap();
        let rem_decoded = MsgEntity::decode(&rem_wire, schema).unwrap();
        assert_eq!(&rem_decoded.payload[..2], &[0x8D, 0x02]);
        let mut r3 = NetSerReader::new(&rem_decoded.payload, &dict);
        assert_eq!(
            r3.read_polymorphic_type_id().unwrap(),
            Some(schema.core.remove_client_image_event)
        );
        assert_eq!(
            RemoveClientImageEvent::decode_body(&mut r3).unwrap(),
            rem_turf
        );
        assert_eq!(r3.remaining(), 0);

        // 4. MsgSound::stop_all() encodes channel = 0, resource = None
        let stop_all = MsgSound::stop_all();
        assert_eq!(stop_all.sound_data.channel, 0);
        assert_eq!(stop_all.resource, None);
        let stop_wire = stop_all.encode(schema).unwrap();
        let stop_dec = MsgSound::decode(&stop_wire, schema).unwrap();
        assert_eq!(stop_dec.sound_data.channel, 0);
        assert_eq!(stop_dec.resource, None);
    }

    #[test]
    fn player_scene_client_images_particles_and_incremental_dirty_tracking() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let mut scene = Ss14PlayerScene::new(Uuid::nil(), "Tester", 1);

        // Populate initial tile, atom, particles, and two client images (entity + turf)
        scene.set_tile(4, 5, Tile::from_appearance_id(100));
        scene.upsert_atom(
            10_001,
            SceneAtom {
                name: "PlasmaCanister".into(),
                position: [4.5, 5.5],
                appearance_id: 200,
            },
        );
        let particles = ParticleData {
            count: 64,
            texture_list: vec![300, 301],
            ..Default::default()
        };
        scene.set_atom_particles(10_001, Some(particles.clone()));
        scene.upsert_client_image(
            20_001,
            SceneClientImage {
                name: "EntityOverlay".into(),
                appearance_id: 400,
                target: ClientImageTarget::Entity(10_001),
            },
        );
        scene.upsert_client_image(
            20_002,
            SceneClientImage {
                name: "TurfMarker".into(),
                appearance_id: 401,
                target: ClientImageTarget::Turf { x: 4, y: 5, z: 1 },
            },
        );

        // Initial full diff
        let dirty_initial = scene.take_dirty_appearance_ids();
        assert!(dirty_initial.contains(&100));
        assert!(dirty_initial.contains(&200));
        assert!(dirty_initial.contains(&300));
        assert!(dirty_initial.contains(&301));
        assert!(dirty_initial.contains(&400));
        assert!(dirty_initial.contains(&401));
        assert!(scene.take_dirty_appearance_ids().is_empty());

        let diff1 = scene.build_tick_diff(1, 0, false, schema);
        assert_eq!(diff1.game_state.from_sequence, 0);
        assert_eq!(diff1.client_image_adds.len(), 2);
        assert!(diff1.client_image_removes.is_empty());
        assert!(!scene.has_pending_changes());

        // Verify atom 10_001 carries DreamParticles component in net_components and component_changes
        let atom_state = diff1
            .game_state
            .entity_states
            .as_ref()
            .unwrap()
            .iter()
            .find(|e| e.net_entity == 10_001)
            .expect("atom 10_001 state");
        assert!(atom_state
            .net_components
            .as_ref()
            .unwrap()
            .contains(&schema.components.dream_particles));
        assert!(atom_state
            .component_changes
            .as_ref()
            .unwrap()
            .iter()
            .any(|c| matches!(
                &c.state,
                Some(ComponentState::DreamParticles(DreamParticlesComponentState { data: Some(d) })) if d.as_ref() == &particles
            )));

        // Moving atom without changing appearance MUST NOT dirty dirty_appearance_ids!
        scene.upsert_atom(
            10_001,
            SceneAtom {
                name: "PlasmaCanister".into(),
                position: [5.5, 5.5],
                appearance_id: 200,
            },
        );
        assert!(scene.has_pending_changes());
        assert!(
            scene.take_dirty_appearance_ids().is_empty(),
            "position-only move must not emit dirty appearance IDs"
        );
        let diff2 = scene.build_tick_diff(2, 0, false, schema);
        assert_eq!(diff2.game_state.from_sequence, 1);
        assert_eq!(diff2.game_state.entity_states.as_ref().unwrap().len(), 1);
        assert!(!scene.has_pending_changes());

        // Empty tick fast path
        assert_eq!(scene.advance_empty_tick(3), (2, 3));

        // Removing particles reconciles net_components (omits DreamParticles)
        scene.set_atom_particles(10_001, None);
        let diff4 = scene.build_tick_diff(4, 0, false, schema);
        let atom_no_particles = diff4
            .game_state
            .entity_states
            .as_ref()
            .unwrap()
            .iter()
            .find(|e| e.net_entity == 10_001)
            .expect("atom after particle removal");
        assert!(!atom_no_particles
            .net_components
            .as_ref()
            .unwrap()
            .contains(&schema.components.dream_particles));

        // Retargeting client image 20_002 to new turf emits RemoveClientImageEvent + AddClientImageEvent
        scene.upsert_client_image(
            20_002,
            SceneClientImage {
                name: "TurfMarker".into(),
                appearance_id: 402,
                target: ClientImageTarget::Turf { x: 7, y: 8, z: 1 },
            },
        );
        assert_eq!(scene.take_dirty_appearance_ids(), vec![402]);
        let diff5 = scene.build_tick_diff(5, 0, false, schema);
        assert_eq!(
            diff5.client_image_removes,
            vec![RemoveClientImageEvent::for_turf(4, 5, 1, 20_002)]
        );
        assert_eq!(
            diff5.client_image_adds,
            vec![AddClientImageEvent::for_turf(7, 8, 1, 20_002)]
        );

        // Removing atom 10_001 automatically detaches & deletes attached client image 20_001!
        scene.remove_atom(10_001);
        let diff6 = scene.build_tick_diff(6, 0, false, schema);
        assert_eq!(
            diff6.client_image_removes,
            vec![RemoveClientImageEvent::for_entity(10_001, 20_001)]
        );
        let deletions = diff6.game_state.entity_deletions.unwrap();
        assert!(deletions.contains(&10_001));
        assert!(deletions.contains(&20_001));

        // force_full resync on initialized scene emits remove + re-add for surviving client image 20_002
        let diff7 = scene.build_tick_diff(7, 0, true, schema);
        assert_eq!(diff7.game_state.from_sequence, 0);
        assert_eq!(
            diff7.client_image_removes,
            vec![RemoveClientImageEvent::for_turf(7, 8, 1, 20_002)]
        );
        assert_eq!(
            diff7.client_image_adds,
            vec![AddClientImageEvent::for_turf(7, 8, 1, 20_002)]
        );
    }

    #[test]
    fn appearance_interner_topological_order_and_fixed_point_child_refcount_sweep() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let mut interner = AppearanceInterner::new();

        // Intern child (id=1), grandchild (id=2), then parent (id=3) -> test child-before-parent
        // AND test reverse numeric order where a lower ID references a higher ID!
        let grandchild = interner.intern(DreamAppearance {
            name: "gc".into(),
            icon: Some(1),
            icon_state: Some("gc".into()),
            ..Default::default()
        });
        let child_ov = interner.intern(DreamAppearance {
            name: "child_ov".into(),
            icon: Some(1),
            icon_state: Some("ov".into()),
            overlays: vec![grandchild, grandchild], // duplicate ref must only hold 1 child ref!
            ..Default::default()
        });
        let child_ul = interner.intern(DreamAppearance {
            name: "child_ul".into(),
            icon: Some(1),
            icon_state: Some("ul".into()),
            ..Default::default()
        });
        let parent = interner.intern(DreamAppearance {
            name: "parent".into(),
            icon: Some(1),
            icon_state: Some("parent".into()),
            overlays: vec![child_ov],
            underlays: vec![child_ul],
            ..Default::default()
        });

        // Also test reverse numeric ID case (lower_id references higher_id):
        // Simulate an appearance with lower ID referencing a higher ID by interning
        // parent_early referencing future ID, then interning that higher ID!
        let future_child_id = parent + 2;
        let early_parent = interner.intern(DreamAppearance {
            name: "early_parent".into(),
            icon: Some(2),
            icon_state: Some("ep".into()),
            overlays: vec![future_child_id],
            ..Default::default()
        });
        let late_child = interner.intern(DreamAppearance {
            name: "late_child".into(),
            icon: Some(2),
            icon_state: Some("lc".into()),
            ..Default::default()
        });
        assert_eq!(late_child, future_child_id);
        assert!(early_parent < late_child);

        // 1. drain_new_for_client MUST emit children strictly before parents even when parent ID < child ID!
        let delta = interner
            .drain_new_for_client(42, [parent, early_parent])
            .unwrap()
            .expect("delta event");
        let order: Vec<u32> = decompress_appearances(&delta.data)
            .unwrap()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        let pos = |id: u32| order.iter().position(|&x| x == id).unwrap();
        assert!(pos(grandchild) < pos(child_ov));
        assert!(pos(child_ov) < pos(parent));
        assert!(pos(child_ul) < pos(parent));
        assert!(
            pos(late_child) < pos(early_parent),
            "topological post-order must emit late_child ({late_child}) before early_parent ({early_parent}), got {order:?}"
        );

        // 2. Releasing children while parent is still live MUST NOT sweep children!
        interner.release(grandchild);
        interner.release(child_ov);
        interner.release(child_ul);
        assert_eq!(interner.refcount(grandchild), 1); // held by child_ov
        assert_eq!(interner.refcount(child_ov), 1); // held by parent
        assert_eq!(interner.refcount(child_ul), 1); // held by parent
        assert!(interner.sweep_unused().is_empty());

        // 3. Releasing an unreferenced leaf makes encode_all_for_client skip refcount == 0 entries!
        interner.release(early_parent);
        interner.release(late_child);
        let all_wire = interner.encode_all_for_client(99, schema).unwrap();
        let all_decoded = MsgAllAppearances::decode(&all_wire, schema).unwrap();
        assert!(!all_decoded.appearances.contains_key(&early_parent));
        assert!(!all_decoded.appearances.contains_key(&late_child));
        assert!(all_decoded.appearances.contains_key(&parent));
        assert!(all_decoded.appearances.contains_key(&grandchild));

        // 4. Now release parent -> fixed-point sweep must collect parent + child_ov + child_ul + grandchild + early/late in ONE sweep!
        interner.release(parent);
        let swept = interner.sweep_unused();
        for id in [grandchild, child_ov, child_ul, parent, early_parent, late_child] {
            assert!(swept.contains(&id), "expected {id} to be swept, got {swept:?}");
        }
        assert_eq!(interner.len(), 1, "only pinned blank appearance id=0 should remain");
    }

    #[test]
    fn player_scene_force_full_emits_remove_screen_objects_for_removed_ids_and_guards_empty_tiles() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let mut scene = Ss14PlayerScene::new(Uuid::nil(), "ScreenTester", 1);

        // Setting Tile::EMPTY on an untouched chunk must NOT allocate a chunk or dirty anything.
        scene.set_tile(100, 100, Tile::EMPTY);
        assert!(scene.chunks.is_empty());
        assert!(scene.dirty_chunks.is_empty());

        scene.upsert_screen_object(
            20_001,
            SceneScreenObject {
                name: "KeepHud".into(),
                appearance_id: 1,
                screen_location: ScreenLocation::new(1, 1, 0, 0),
            },
        );
        scene.upsert_screen_object(
            20_002,
            SceneScreenObject {
                name: "DropHud".into(),
                appearance_id: 2,
                screen_location: ScreenLocation::new(2, 1, 0, 0),
            },
        );
        let d1 = scene.build_tick_diff(1, 0, false, schema);
        assert_eq!(d1.screen_adds.len(), 2);

        // Remove 20_002 and immediately perform a force_full resync -> must emit RemoveScreenObjectEvent(20_002)!
        scene.remove_screen_object(20_002);
        let d2 = scene.build_tick_diff(2, 0, true, schema);
        assert_eq!(
            d2.screen_removes,
            vec![RemoveScreenObjectEvent {
                screen_object: 20_002
            }]
        );
        assert_eq!(
            d2.screen_adds,
            vec![AddScreenObjectEvent {
                screen_object: 20_001
            }]
        );
    }

    #[test]
    fn appearance_interner_fast_paths_and_per_client_sweep() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let mut interner = AppearanceInterner::new();

        // Simulate initial MsgAllAppearances handshake (sends pinned id = 0) for clients 1, 2, 3
        let _ = interner.encode_all_for_client(1, schema).unwrap();
        let _ = interner.encode_all_for_client(2, schema).unwrap();
        let _ = interner.encode_all_for_client(3, schema).unwrap();

        let leaf_a = interner.intern(DreamAppearance {
            name: "leaf_a".into(),
            icon: Some(1),
            icon_state: Some("a".into()),
            ..Default::default()
        });
        // Cache hit reuses scratch TLV buffer and increments cache_hits
        let leaf_a_dup = interner.intern(DreamAppearance {
            name: "leaf_a".into(),
            icon: Some(1),
            icon_state: Some("a".into()),
            ..Default::default()
        });
        assert_eq!(leaf_a, leaf_a_dup);
        assert_eq!(interner.cache_hits(), 1);
        interner.release(leaf_a_dup);

        let leaf_b = interner.intern(DreamAppearance {
            name: "leaf_b".into(),
            icon: Some(1),
            icon_state: Some("b".into()),
            ..Default::default()
        });
        let parent_c = interner.intern(DreamAppearance {
            name: "parent_c".into(),
            icon: Some(1),
            icon_state: Some("c".into()),
            overlays: vec![leaf_b],
            ..Default::default()
        });

        // Client 1 receives leaf_a only (leaf fast path)
        let ev1 = interner
            .drain_new_for_client(1, [leaf_a, 0])
            .unwrap()
            .expect("client 1 receives leaf_a");
        let ids1: Vec<u32> = decompress_appearances(&ev1.data)
            .unwrap()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(ids1, vec![leaf_a]);

        // Re-draining already-sent IDs hits the zero-alloc fast path and returns None
        assert!(interner
            .drain_new_for_client(1, [0, leaf_a, leaf_a])
            .unwrap()
            .is_none());

        // Client 2 receives parent_c (pulls leaf_b first in topological order), NOT leaf_a
        let ev2 = interner
            .drain_new_for_client(2, [parent_c])
            .unwrap()
            .expect("client 2 receives leaf_b + parent_c");
        let ids2: Vec<u32> = decompress_appearances(&ev2.data)
            .unwrap()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(ids2, vec![leaf_b, parent_c]);
        assert!(interner
            .drain_new_for_client(2, [leaf_b, parent_c])
            .unwrap()
            .is_none());

        // Client 3 receives nothing yet
        assert!(interner.drain_new_for_client(3, [0]).unwrap().is_none());

        // Release leaf_a + parent_c + leaf_b -> sweep_unused_for_clients notifies each peer ONLY for IDs it saw!
        interner.release(leaf_a);
        interner.release(parent_c);
        interner.release(leaf_b);

        let (swept, per_client) = interner.sweep_unused_for_clients();
        assert_eq!(swept, 3);
        let map: HashMap<u64, Vec<u32>> = per_client.into_iter().collect();
        assert_eq!(map.get(&1), Some(&vec![leaf_a]));
        let mut c2 = map.get(&2).cloned().unwrap_or_default();
        c2.sort_unstable();
        let mut expected_c2 = vec![leaf_b, parent_c];
        expected_c2.sort_unstable();
        assert_eq!(c2, expected_c2);
        assert!(
            !map.contains_key(&3),
            "client 3 never received swept IDs and must not receive RemoveAppearancesEvent"
        );
    }

    #[test]
    fn player_scene_nullspace_only_vis_contents_suppresses_msg_entity_and_reverse_index_detaches() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let mut scene = Ss14PlayerScene::new(Uuid::nil(), "VisTester", 1);

        scene.upsert_atom(
            10_001,
            SceneAtom {
                name: "AtomA".into(),
                position: [1.0, 1.0],
                appearance_id: 10,
            },
        );
        scene.upsert_atom(
            10_002,
            SceneAtom {
                name: "AtomB".into(),
                position: [2.0, 2.0],
                appearance_id: 11,
            },
        );

        // Nullspace-only vis_contents child (z < 0 sentinel) MUST sync as a GameState entity
        // WITHOUT emitting any Add/RemoveClientImageEvent MsgEntity!
        scene.upsert_client_image(
            30_001,
            SceneClientImage {
                name: "VisChild".into(),
                appearance_id: 50,
                target: ClientImageTarget::NULLSPACE_ONLY,
            },
        );
        // Real client.image attached to AtomA MUST still emit AddClientImageEvent
        scene.upsert_client_image(
            30_002,
            SceneClientImage {
                name: "RealOverlay".into(),
                appearance_id: 51,
                target: ClientImageTarget::Entity(10_001),
            },
        );

        let d1 = scene.build_tick_diff(1, 0, false, schema);
        let ents1 = d1.game_state.entity_states.as_ref().unwrap();
        assert!(
            ents1.iter().any(|e| e.net_entity == 30_001),
            "nullspace-only vis_contents child must still spawn in GameState"
        );
        assert!(ents1.iter().any(|e| e.net_entity == 30_002));
        assert_eq!(
            d1.client_image_adds,
            vec![AddClientImageEvent::for_entity(10_001, 30_002)],
            "nullspace-only vis_contents child must NOT emit AddClientImageEvent"
        );
        assert!(d1.client_image_removes.is_empty());

        // Delta add + update + delete of nullspace-only vis_contents children emit ZERO MsgEntity events
        scene.upsert_client_image(
            30_003,
            SceneClientImage {
                name: "VisChild2".into(),
                appearance_id: 52,
                target: ClientImageTarget::Turf {
                    x: -99,
                    y: -99,
                    z: -1,
                },
            },
        );
        scene.upsert_client_image(
            30_001,
            SceneClientImage {
                name: "VisChild".into(),
                appearance_id: 53,
                target: ClientImageTarget::NULLSPACE_ONLY,
            },
        );
        let d2 = scene.build_tick_diff(2, 0, false, schema);
        assert!(d2.client_image_adds.is_empty());
        assert!(d2.client_image_removes.is_empty());
        let ents2 = d2.game_state.entity_states.as_ref().unwrap();
        assert!(ents2.iter().any(|e| e.net_entity == 30_001));
        assert!(ents2.iter().any(|e| e.net_entity == 30_003));

        // Remove 30_003 -> deletes entity in GameState, emits ZERO RemoveClientImageEvent
        scene.remove_client_image(30_003);
        let d3 = scene.build_tick_diff(3, 0, false, schema);
        assert!(d3.client_image_removes.is_empty());
        assert!(d3
            .game_state
            .entity_deletions
            .as_ref()
            .unwrap()
            .contains(&30_003));

        // Retarget 30_002 from AtomA (10_001) -> AtomB (10_002), then delete AtomA:
        // reverse index MUST keep 30_002 alive on AtomB and detach it only when AtomB is removed!
        scene.upsert_client_image(
            30_002,
            SceneClientImage {
                name: "RealOverlay".into(),
                appearance_id: 51,
                target: ClientImageTarget::Entity(10_002),
            },
        );
        let d4 = scene.build_tick_diff(4, 0, false, schema);
        assert_eq!(
            d4.client_image_removes,
            vec![RemoveClientImageEvent::for_entity(10_001, 30_002)]
        );
        assert_eq!(
            d4.client_image_adds,
            vec![AddClientImageEvent::for_entity(10_002, 30_002)]
        );

        scene.remove_atom(10_001);
        let d5 = scene.build_tick_diff(5, 0, false, schema);
        assert!(
            d5.client_image_removes.is_empty(),
            "30_002 was moved to AtomB so removing AtomA must not detach it"
        );

        // force_full resync must only emit remove+re-add for real client image 30_002, NOT 30_001
        let d6 = scene.build_tick_diff(6, 0, true, schema);
        assert_eq!(
            d6.client_image_removes,
            vec![RemoveClientImageEvent::for_entity(10_002, 30_002)]
        );
        assert_eq!(
            d6.client_image_adds,
            vec![AddClientImageEvent::for_entity(10_002, 30_002)]
        );

        // Now removing AtomB via retain_atoms must detach 30_002 via reverse index
        scene.retain_atoms(|id| id != 10_002);
        let d7 = scene.build_tick_diff(7, 0, false, schema);
        assert_eq!(
            d7.client_image_removes,
            vec![RemoveClientImageEvent::for_entity(10_002, 30_002)]
        );
        let dels7 = d7.game_state.entity_deletions.unwrap();
        assert!(dels7.contains(&10_002));
        assert!(dels7.contains(&30_002));
    }
}
