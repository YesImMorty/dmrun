//! Per-connection DreamSeeker 516 map, screen, visual membership and animation updates.

mod animation;
#[cfg(test)]
mod audit;
#[cfg(test)]
mod filter_tests;
mod grid_window;
mod hud;
mod images;
mod known;
#[cfg(test)]
mod lifecycle_tests;
pub(super) mod mirror;
mod particles;
mod streams;
mod visual;
mod wire_ids;

use std::hash::{BuildHasher as _, Hash as _, Hasher as _};
use std::rc::Rc;
use std::sync::LazyLock;
use std::time::Instant;

use crate::fast::HashMap;
use crate::interp::*;
use crate::value::*;
pub(crate) use mirror::Mirror;

/// How an animation names the client itself.
const CLIENT_TARGET: (u8, u32) = (5, 0);
const T_MOB_POSITION: u16 = 7;
const T_OBJ_POSITION: u16 = 8;
const T_APPEARANCE: u16 = 38;
const T_VIEW_RESIZE: u16 = 62;
const T_TURF_GRID: u16 = 97;
const T_SINGLE_ID: u16 = 113;

/// Width sentinel for the turf-grid RLE token stream.
pub const TURF_GRID_SENTINEL: u32 = u32::MAX;

/// `FLOAT_PLANE` from appearance.rs, as an i16 bit pattern (`0x8001`).
const FLOAT_PLANE: f32 = -32767.0;
const DEFAULT_LAYER: f32 = 2.0;
#[cfg_attr(not(test), allow(dead_code))]
const DEFAULT_MAPTEXT: u16 = 32;
static VIEW_STATS: LazyLock<bool> = LazyLock::new(|| crate::settings::env_var_os("DMRUN_NATIVE_VIEW_STATS").is_some());

// Report unrepresentable fields once per connection.
const TRUNCATED_LAYERS: u32 = 1;
pub const OMIT_FILTERS: u32 = 1 << 2;
pub const OMIT_PARTICLES: u32 = 1 << 6;
pub const OMIT_ANIMATIONS: u32 = 1 << 7;
pub const OMIT_COLOR_MATRIX: u32 = 1 << 9;
pub const OMIT_IMAGES: u32 = 1 << 10;
pub const OMIT_SCREEN: u32 = 1 << 11;
pub const OMIT_RESOURCES: u32 = 1 << 12;
pub const OMIT_PARSE: u32 = 1 << 14;

/// The cursor byte followed by an appearance id.
const CURSOR_PICTURE: u8 = 2;

const REPORT_TEXT: &[(u32, &str)] = &[
    (TRUNCATED_LAYERS, "an overlay, underlay or visual contents list exceeded the native 16-bit count"),
    (OMIT_FILTERS, "some appearance filters could not be encoded"),
    (OMIT_PARTICLES, "some particle properties could not be encoded"),
    (OMIT_ANIMATIONS, "animation exceeds the native step count"),
    (OMIT_COLOR_MATRIX, "a color matrix with an unsupported length was dropped"),
    (OMIT_IMAGES, "some client.images placements could not be encoded"),
    (OMIT_SCREEN, "some client.screen objects could not be encoded"),
    (OMIT_RESOURCES, "an icon could not be resolved in the native resource catalog"),
    (OMIT_PARSE, "an appearance could not be parsed and was skipped"),
];

#[derive(Clone, PartialEq, Eq)]
pub(super) struct NativeHover {
    pub obj: Option<ObjId>,
    pub loc: Option<ObjId>,
    pub loc_text: Option<String>,
    pub control: String,
    pub params: String,
}

/// Each native client caches only its own visible cells and appearances.
#[derive(Default)]
pub struct NativeView {
    perspective: u8,
    /// None until a view resends the settings record, so the login record's value stands.
    popup_menus_hidden: Option<bool>,
    senses: Senses,
    /// None until initialized or resent; holds the validated package URL last sent to the client.
    resource_package: Option<String>,
    /// Raw `client.preload_rsc` text cached to avoid re-validating & allocating on every tick.
    resource_package_raw: Option<String>,
    geometry: Option<(u16, u16, u16, u16)>,
    pub(super) mob: Option<ObjId>,
    mob_bound: bool,
    camera: Option<Camera>,
    viewer: Option<Viewer>,
    turfs: Option<grid_window::Cells>,
    /// Reusable ping-pong buffer for `turfs` so grid updates avoid reallocating `Vec<u32>`.
    turfs_scratch: Option<grid_window::Cells>,
    palette: AppearanceTable,
    looks: HashMap<u64, Rc<known::Look>>,
    /// Looks in use outside of `known` (client, visible areas, private images).
    held_client: Option<Rc<known::Look>>,
    held_areas: HashMap<ObjId, Rc<known::Look>>,
    held_images: HashMap<ObjId, Rc<known::Look>>,
    known: known::Known,
    /// Atoms that count as drawn because a private image hangs on them.
    hosts: crate::fast::HashSet<ObjId>,
    hosts_scratch: crate::fast::HashSet<ObjId>,
    /// What the camera hangs on, with or without a look of its own.
    anchor: Option<ObjId>,
    /// Worked out when an input asks for it after a view.
    reach: std::cell::OnceCell<Rc<crate::fast::HashSet<ObjId>>>,
    screen: Vec<hud::Member>,
    screen_valid: bool,
    screen_sig: u64,
    screen_wire_rev: u64,
    images: images::Membership,
    images_cache: images::ImagesCache,
    screen_cache: hud::ScreenCache,
    /// Cached `(image_idx, image_id, key)` for images with active animations on this client.
    animated_images_cache: Vec<(usize, ObjId, u64)>,
    /// Cached visible areas keyed by `known.turf_area_rev()` + `window`.
    cached_areas: Vec<ObjId>,
    cached_areas_rev: u64,
    cached_areas_valid: bool,
    /// Per-client cache of announced generated icon slots (avoids locking `Mutex<Catalog>` on hits).
    gen_icon_slots: HashMap<Rc<str>, u32>,
    /// Reusable scratch buffer for zero-alloc type-38 encoding on palette hits.
    encode_scratch: Vec<u8>,
    /// Reusable per-tick buffers to avoid heap churn on active views.
    moves_scratch: Vec<known::Move>,
    image_bindings_scratch: Vec<(ObjId, images::Binding)>,
    image_edits_scratch: Vec<(u16, Vec<u8>)>,
    sent_anims_scratch: animation::Sent,
    anim_bodies_scratch: Vec<Vec<u8>>,
    reported: u32,
    pub(super) verbs: Vec<NativeVerb>,
    verb_ids: HashMap<NativeVerb, u16>,
    /// Verb id and argument behind each number a list argument is advertised with.
    lists: Vec<(u16, usize)>,
    pub(super) answers: super::native_questions::Answers,
    type_verbs: HashMap<dm::objtree::NodeIndex, Rc<[u16]>>,
    /// Per-atom dynamic verb ID cache keyed by `(ObjId -> (verbs_hash, verb_ids))`.
    own_verbs: HashMap<ObjId, (u64, Rc<[u16]>)>,
    mob_verbs: Option<(ObjId, u64)>,
    client_verbs: Option<u64>,
    pub(super) mob_verb_ids: Vec<u16>,
    pub(super) client_verb_ids: Vec<u16>,
    client_app_id: Option<u32>,
    /// None until the first view, the world may have changed its tick since the login record was made.
    tick_ms: Option<[u32; 2]>,
    pub(super) hover: Option<NativeHover>,
    pub(crate) last_native_stat: Vec<u8>,
    sent_anims: animation::Sent,
    visual: visual::Membership,
    visual_cache: VisualCache,
    particles: particles::Attachments,
    wire: wire_ids::WireIds,
    waited: u8,
    acted: u8,
    quiet: bool,
    #[cfg(test)]
    model: audit::Model,
}

impl NativeView {
    pub(crate) fn for_compiled_package(package: String) -> Self {
        Self { resource_package: Some(package), ..Self::default() }
    }
    /// The next few views show what the player has just done.
    pub(super) fn note_action(&mut self) {
        self.acted = 4;
    }

    pub(super) fn acted(&self) -> bool {
        self.acted > 0
    }

    pub(super) fn left(&self, center: Option<(i32, i32, i32)>) -> bool {
        center.map(|(x, y, z)| [x, y, z].map(word)) != self.camera.map(|c| c.center)
    }

    /// Whether the last view turned out unchanged.
    pub(super) fn quiet(&self) -> bool {
        self.quiet
    }

    pub(super) fn wait_turn(&mut self) -> u8 {
        self.waited = self.waited.saturating_add(1);
        self.waited
    }

    pub(super) fn take_turn(&mut self) {
        self.waited = 0;
        self.acted = self.acted.saturating_sub(1);
    }

    pub(crate) fn has_view(&self) -> bool {
        self.geometry.is_some()
    }

    /// Kind, id, serial and appearance of a movable in the current view.
    pub(crate) fn movable_stat_info(&self, id: ObjId) -> Option<(u8, u32, u16, u32)> {
        let placed = self.known.get(id)?.placed?;
        let kind = if placed.kind == T_MOB_POSITION { 3 } else { 2 };
        let wire = self.wire.get(id)?;
        Some((kind, wire, self.wire.serial(wire), placed.appearance))
    }

    /// The client has it, though its eye may not see it.
    pub(crate) fn shows(&self, id: ObjId) -> bool {
        self.known.is_drawn(id) || self.turfs.as_ref().is_some_and(|turfs| turfs.area_apps.contains_key(&id.0))
    }

    /// Nothing can be named until the next view.
    pub(crate) fn forget_reach(&mut self) {
        self.reach = std::cell::OnceCell::from(Rc::default());
    }

    pub(crate) fn wire_id(&self, id: ObjId) -> Option<u32> {
        self.wire.get(id)
    }

    pub(crate) fn wire_ref(&self, id: ObjId) -> Option<(u32, u16)> {
        self.wire.get(id).map(|wire| (wire, self.wire.serial(wire)))
    }

    pub(crate) fn wire_object(&self, wire: u32) -> Option<ObjId> {
        self.wire.obj(wire)
    }

    pub(super) fn has_movable(&self, id: ObjId) -> bool {
        self.known.on_map(id)
    }

    /// The coordinates of a turf the client has.
    pub(super) fn turf_place(&self, x: i64, y: i64) -> Option<(i32, i32, i32)> {
        let (x, y) = (i32::try_from(x).ok()?, i32::try_from(y).ok()?);
        self.known.has_turf(x, y).then_some((x, y, i32::from(self.known.window()?.origin[2]) + 1))
    }

    pub(super) fn pin_wire_id(&mut self, id: ObjId) -> u32 {
        self.wire.pin(id)
    }

    pub(super) fn unpin_wire_id(&mut self, wire: u32) {
        self.wire.unpin(wire);
    }

    pub(super) fn verb(&self, id: u16) -> Option<&NativeVerb> {
        self.verbs.get(usize::from(id.checked_sub(FIRST_VERB)?))
    }

    pub(super) fn listed_argument(&self, list: usize) -> Option<(u16, usize)> {
        self.lists.get(list).copied()
    }

    pub(super) fn list_index(&self, verb: u16, arg: usize) -> Option<u16> {
        self.lists.iter().position(|&l| l == (verb, arg)).map(|list| list as u16)
    }

    #[cfg(test)]
    fn held_looks(&self) -> impl Iterator<Item = &Rc<known::Look>> {
        self.held_client
            .iter()
            .chain(self.held_areas.values())
            .chain(self.held_images.values())
    }
}

/// Appearance IDs are local to the connection. Keep both the preceding and the
/// current view pinned until the client has received every changed binding.
#[derive(Default)]
struct AppearanceTable {
    entries: HashMap<Rc<[u8]>, u32>,
    /// Reverse index from active appearance ID to its `entries` key for O(1) `retire()`.
    by_id: Vec<Option<Rc<[u8]>>>,
    /// Superseded `(id, body)` entries kept until `finish_view` frees them after
    /// DreamSeeker finishes processing the current view's removals and updates.
    superseded: Vec<(u32, Rc<[u8]>)>,
    /// True when `retire()` ran during the current view so `finish()` sweeps even if `frames` is empty.
    retired_this_view: bool,
    used: Vec<bool>,
    recording: Option<smallvec::SmallVec<[u32; 2]>>,
    free: Vec<u32>,
    next: u32,
}

impl AppearanceTable {
    #[cfg(test)]
    fn intern(&mut self, body: Vec<u8>, frames: &mut Vec<(u16, Vec<u8>)>) -> u32 {
        self.intern_slice(&body, frames)
    }

    fn intern_slice(&mut self, body: &[u8], frames: &mut Vec<(u16, Vec<u8>)>) -> u32 {
        let id = if let Some(&id) = self.entries.get(body) {
            id
        } else {
            let id = self.free.pop().unwrap_or_else(|| {
                self.next += 1;
                if self.next == 0xffff { self.next += 1; }
                let len = self.next as usize + 1;
                self.used.resize(len, false);
                self.by_id.resize(len, None);
                self.next
            });
            let key: Rc<[u8]> = Rc::from(body);
            self.entries.insert(Rc::clone(&key), id);
            self.by_id[id as usize] = Some(key);
            let mut frame = Vec::with_capacity(body.len());
            frame.extend_from_slice(&id.to_le_bytes());
            frame.extend_from_slice(&body[4..]);
            frames.push((T_APPEARANCE, frame));
            id
        };
        self.used[id as usize] = true;
        if let Some(ids) = &mut self.recording { ids.push(id); }
        id
    }

    /// O(1) retirement of `id` from `entries` without immediately recycling it so an
    /// intra-view handoff allocates and emits a fresh `T_APPEARANCE` ID while DreamSeeker
    /// may still drop `id` when its previous holder unbinds in the same view.
    #[cold]
    fn retire(&mut self, id: u32) {
        let Some(key) = self.by_id.get_mut(id as usize).and_then(Option::take) else {
            return;
        };
        self.entries.remove(&key);
        self.superseded.push((id, key));
        self.retired_this_view = true;
    }

    fn sweep_live(&mut self, live_ids: impl Iterator<Item = u32>) {
        self.used.fill(false);
        for id in live_ids {
            if let Some(slot) = self.used.get_mut(id as usize) {
                *slot = true;
            }
        }
        self.sweep_marked();
    }

    fn sweep_marked(&mut self) {
        self.entries.retain(|_, id| {
            let keep = self.used[*id as usize];
            if !keep {
                self.by_id[*id as usize] = None;
                self.free.push(*id);
            }
            keep
        });
        if !self.superseded.is_empty() {
            let Self { entries, by_id, superseded, used, free, .. } = self;
            superseded.retain(|(id, body)| {
                let id = *id;
                if !used[id as usize] {
                    free.push(id);
                    false
                } else if !entries.contains_key(body) {
                    entries.insert(Rc::clone(body), id);
                    by_id[id as usize] = Some(Rc::clone(body));
                    false
                } else {
                    true
                }
            });
        }
    }

    #[cfg(test)]
    fn finish_view(&mut self) {
        self.sweep_marked();
        self.used.fill(false);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct NativeVerb {
    pub owner: dm::objtree::NodeIndex,
    pub proc: String,
    pub name: String,
    pub desc: String,
    pub category: String,
    pub hidden: bool,
    pub instant: bool,
    pub popup_menu: bool,
    pub src: [u8; 2],
    pub args: Vec<(u32, [u8; 2])>,
}

impl NativeVerb {
    fn list_arguments(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.args.len()).filter(|&arg| self.args[arg].1 == LIST_ARGUMENT)
    }

    /// DreamSeeker names a list argument by the number in its tail, counted over the connection from `lists`.
    fn definition(&self, id: u16, lists: usize) -> Vec<u8> {
        let mut out = id.to_le_bytes().to_vec();
        push_str(&mut out, &self.name);
        push_str(&mut out, &self.desc);
        push_str(&mut out, &self.category);
        out.extend(self.src);
        let base = 0x04u8 | u8::from(self.hidden) | (u8::from(!self.popup_menu) << 6);
        if self.instant {
            out.push(0x80);
            push_u32(&mut out, u32::from(base) | 0x0280);
            out.push(0);
        } else {
            out.push(base);
        }
        let argc = self.args.len().min(16);
        out.push(argc as u8);
        let mut lists = lists;
        for &(mask, tail) in self.args.iter().take(argc) {
            push_u32(&mut out, mask);
            if tail == LIST_ARGUMENT {
                push_u16(&mut out, 0x4000 | lists.min(0x0fff) as u16);
                lists += 1;
            } else {
                out.extend(tail);
            }
        }
        out
    }
}

pub(super) const FIRST_VERB: u16 = 5;
const LIST_ARGUMENT: [u8; 2] = [0, 0x40];

#[derive(Debug, Clone, Default)]
pub struct NativeFilter {
    pub kind: String,
    pub name: String,
    pub number: u8,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub offset: f32,
    pub flags: u16,
    pub space: u16,
    pub color_rgba: [u8; 4],
    pub color_matrix: [f32; 20],
    pub threshold_rgb: [u8; 3],
    pub alpha: u8,
    pub density: f32,
    pub factor: f32,
    pub repeat: f32,
    pub radius: f32,
    pub falloff: f32,
    pub threshold_num: f32,
    pub render_source: String,
    pub icon: String,
    pub icon_slot: Option<u32>,
    pub blend_mode: u8,
    pub transform: Option<[f32; 6]>,
}

impl NativeFilter {
    fn is(&self, key: &crate::natives::FilterKey) -> bool {
        self.kind == key.kind && self.name == key.name && (!key.name.is_empty() || self.number == key.number)
    }
}

/// Scalar appearance fields the native wire can carry. Parsed from the VM's
/// appearance JSON, including the resolved icon of a text overlay.
#[derive(Debug, Default, Clone)]
pub struct NativeAppearance {
    pub icon: String,
    pub icon_state: String,
    pub maptext: String,
    pub maptext_width: u16,
    pub maptext_height: u16,
    pub maptext_x: i16,
    pub maptext_y: i16,
    pub layer: f32,
    pub plane: f32,
    pub rgba: [u8; 4],
    pub color_matrix: Option<[f32; 20]>,
    pub mouse_opacity: Option<f32>,
    pub pixel_x: f32,
    pub pixel_y: f32,
    pub pixel_w: f32,
    pub pixel_z: f32,
    pub transform: Option<[f32; 6]>,
    pub blend_mode: Option<f32>,
    pub appearance_flags: u32,
    pub filters: Vec<NativeFilter>,
    pub render_source: String,
    pub render_target: String,
    pub dir: u8,
    explicit_layer_dir: bool,
    in_screen: bool,
    pub image_override: bool,
    vis_flags: u16,
    invisibility: u8,
    particles: Option<serde_json::Value>,
    luminosity: u8,
    pub mouse_track: bool,
    pub mouse_flags: u8,
    cursors: Cursors,
    pub glide_size: f32,
    pub movement_flags: u8,
    pub unsupported: u32,
    screen_loc: String,
    overlays: Vec<NativeAppearance>,
    underlays: Vec<NativeAppearance>,
}

#[derive(Debug, Clone, Hash)]
enum Cursor {
    Shape(u8),
    /// Without an icon the state belongs to the atom's own icon.
    Picture { icon: Option<String>, state: String },
    /// A picture's appearance in the client's table.
    Known(u32),
}

/// Cursors over an atom, dragging it and dropping on it.
#[derive(Debug, Clone, Hash)]
struct Cursors {
    pointers: [Cursor; 3],
    drop_zone: bool,
}

impl Default for Cursors {
    fn default() -> Self {
        Self { pointers: [Cursor::Shape(0), Cursor::Shape(0), Cursor::Shape(1)], drop_zone: false }
    }
}

#[derive(Default, serde::Deserialize)]
struct RawFilter {
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)] name: Option<String>,
    #[serde(default)] x: Option<f32>,
    #[serde(default)] y: Option<f32>,
    #[serde(default)] flags: Option<f32>,
    #[serde(default)] size: Option<f32>,
    #[serde(default)] offset: Option<f32>,
    #[serde(default)] render_source: Option<String>,
    #[serde(default)] color: Option<serde_json::Value>,
    #[serde(default)] space: Option<f32>,
    #[serde(default)] threshold: Option<serde_json::Value>,
    #[serde(default)] alpha: Option<f32>,
    #[serde(default)] density: Option<f32>,
    #[serde(default)] factor: Option<f32>,
    #[serde(default)] repeat: Option<f32>,
    #[serde(default)] radius: Option<f32>,
    #[serde(default)] falloff: Option<f32>,
    #[serde(default)] blend_mode: Option<f32>,
    #[serde(default)] icon: Option<String>,
    #[serde(default)] transform: Option<Vec<f32>>,
}

#[derive(Default, serde::Deserialize)]
struct RawAppearance {
    #[serde(default)] i: Option<String>,
    #[serde(default)] s: Option<String>,
    #[serde(default)] d: Option<f32>,
    #[serde(default)] l: Option<f32>,
    #[serde(default)] p: Option<f32>,
    #[serde(default)] x: Option<f32>,
    #[serde(default)] y: Option<f32>,
    #[serde(default)] w: Option<f32>,
    #[serde(default)] z: Option<f32>,
    #[serde(default)] step: Option<[f32; 2]>,
    #[serde(default)] m: Option<f32>,
    #[serde(default)] a: Option<f32>,
    #[serde(default)] c: Option<serde_json::Value>,
    #[serde(default)] f: Option<f32>,
    #[serde(default)] b: Option<f32>,
    #[serde(default)] tr: Option<Vec<f32>>,
    #[serde(default)] rs: Option<String>,
    #[serde(default)] rt: Option<String>,
    #[serde(default)] mt: Option<String>,
    #[serde(default)] mw: Option<f32>,
    #[serde(default)] mh: Option<f32>,
    #[serde(default)] mx: Option<f32>,
    #[serde(default)] my: Option<f32>,
    #[serde(default)] o: Vec<RawAppearance>,
    #[serde(default)] u: Vec<RawAppearance>,
    #[serde(default)] filters: Option<serde_json::Value>,
    #[serde(default)] particles: Option<serde_json::Value>,
}

const IDENTITY_CM: [f32; 20] = [
    1.0, 0.0, 0.0, 0.0,
    0.0, 1.0, 0.0, 0.0,
    0.0, 0.0, 1.0, 0.0,
    0.0, 0.0, 0.0, 1.0,
    0.0, 0.0, 0.0, 0.0,
];

fn expand_color_matrix(nums: &[f32]) -> Option<[f32; 20]> {
    match nums.len() {
        9 => Some([
            nums[0], nums[1], nums[2], 0.0,
            nums[3], nums[4], nums[5], 0.0,
            nums[6], nums[7], nums[8], 0.0,
            0.0, 0.0, 0.0, 1.0,
            0.0, 0.0, 0.0, 0.0,
        ]),
        12 => Some([
            nums[0], nums[1], nums[2], 0.0,
            nums[3], nums[4], nums[5], 0.0,
            nums[6], nums[7], nums[8], 0.0,
            0.0, 0.0, 0.0, 1.0,
            nums[9], nums[10], nums[11], 0.0,
        ]),
        16 => {
            let mut m = [0.0; 20];
            m[..16].copy_from_slice(nums);
            Some(m)
        }
        20 => Some(nums.try_into().unwrap()),
        _ => None,
    }
}

fn json_to_color_matrix(v: &serde_json::Value) -> Option<[f32; 20]> {
    match v {
        serde_json::Value::String(s) => {
            let c = crate::icons::parse_color(s)?;
            Some([
                f32::from(c.r) / 255.0, 0.0, 0.0, 0.0,
                0.0, f32::from(c.g) / 255.0, 0.0, 0.0,
                0.0, 0.0, f32::from(c.b) / 255.0, 0.0,
                0.0, 0.0, 0.0, f32::from(c.a) / 255.0,
                0.0, 0.0, 0.0, 0.0,
            ])
        }
        serde_json::Value::Array(items) => {
            let nums: Option<Vec<f32>> = items.iter().map(|n| n.as_f64().map(|x| x as f32)).collect();
            nums.as_deref().and_then(expand_color_matrix)
        }
        _ => None,
    }
}

fn diagonal_rgba(m: &[f32; 20]) -> Option<[u8; 4]> {
    for (i, &v) in m.iter().enumerate() {
        let diag = matches!(i, 0 | 5 | 10 | 15);
        if diag {
            if !(0.0..=1.0).contains(&v) { return None; }
        } else if v != 0.0 {
            return None;
        }
    }
    Some([0, 5, 10, 15].map(|i| (m[i] * 255.0).round().clamp(0.0, 255.0) as u8))
}

fn parse_filter(raw: RawFilter) -> Option<NativeFilter> {
    let (color_rgba, color_matrix) = raw.color.as_ref().and_then(filter_color).unwrap_or_else(|| {
        let rgba = match raw.kind.as_str() {
            "drop_shadow" => [0, 0, 0, 128],
            "outline" => [0, 0, 0, 255],
            _ => [255; 4],
        };
        (rgba, IDENTITY_CM)
    });
    let is_rays = raw.kind == "rays";
    let (threshold_rgb, threshold_num) = raw.threshold.as_ref().and_then(|v| filter_threshold(&raw.kind, v))
        .unwrap_or(([0; 3], if is_rays { 0.5 } else { 0.0 }));
    let default_size = match raw.kind.as_str() {
        "blur" | "outline" | "radial_blur" | "ripple" | "wave" => 1.0,
        "angular_blur" => 0.01,
        "rays" => 16.0,
        _ => 0.0,
    };
    let transform = raw.transform.and_then(|tr| (tr.len() == 6).then(|| tr.try_into().unwrap()));
    Some(NativeFilter {
        kind: raw.kind,
        name: raw.name.unwrap_or_default(),
        number: 1,
        x: raw.x.unwrap_or(0.0),
        y: raw.y.unwrap_or(0.0),
        size: raw.size.unwrap_or(default_size),
        offset: raw.offset.unwrap_or(0.0),
        flags: raw.flags.unwrap_or(if is_rays { 3.0 } else { 0.0 }).clamp(0.0, u16::MAX as f32) as u16,
        space: raw.space.unwrap_or(0.0).clamp(0.0, u16::MAX as f32) as u16,
        color_rgba,
        color_matrix,
        threshold_rgb,
        alpha: raw.alpha.unwrap_or(255.0).clamp(0.0, 255.0) as u8,
        density: raw.density.unwrap_or(if is_rays { 20.0 } else { 10.0 }),
        factor: raw.factor.unwrap_or(if is_rays { 0.5 } else { 0.0 }),
        repeat: raw.repeat.unwrap_or(2.0),
        radius: raw.radius.unwrap_or(0.0),
        falloff: raw.falloff.unwrap_or(1.0),
        threshold_num,
        render_source: raw.render_source.unwrap_or_default(),
        icon: raw.icon.unwrap_or_default(),
        icon_slot: None,
        blend_mode: raw.blend_mode.unwrap_or(0.0).clamp(0.0, 255.0) as u8,
        transform,
    })
}

fn filter_color(v: &serde_json::Value) -> Option<([u8; 4], [f32; 20])> {
    let matrix = json_to_color_matrix(v).unwrap_or(IDENTITY_CM);
    let rgba = match v {
        serde_json::Value::String(s) => crate::icons::parse_color(s).map(|c| [c.r, c.g, c.b, c.a]),
        serde_json::Value::Array(_) => diagonal_rgba(&matrix),
        _ => return None,
    };
    Some((rgba.unwrap_or([255; 4]), matrix))
}

fn filter_threshold(kind: &str, v: &serde_json::Value) -> Option<([u8; 3], f32)> {
    match v {
        serde_json::Value::String(s) => {
            let c = crate::icons::parse_color(s).unwrap_or(crate::icons::RGBA::new(0, 0, 0, 255));
            Some(([c.r, c.g, c.b], 0.0))
        }
        serde_json::Value::Number(n) => {
            let f = n.as_f64().unwrap_or(0.0) as f32;
            if kind == "bloom" && f.fract() == 0.0 {
                let [_, r, g, b] = (f.clamp(0.0, 16777215.0) as u32).to_be_bytes();
                Some(([r, g, b], f))
            } else {
                Some(([(f.clamp(0.0, 1.0) * 255.0).round() as u8; 3], f))
            }
        }
        _ => None,
    }
}

/// Parse the VM's compact appearance JSON into native wire fields.
#[cfg_attr(not(test), allow(dead_code))]
pub fn parse_appearance(json: &str) -> NativeAppearance {
    parse_appearance_with_defaults(json, false, (DEFAULT_MAPTEXT, DEFAULT_MAPTEXT))
}

fn parse_appearance_with_defaults(json: &str, child: bool, default_maptext: (u16, u16)) -> NativeAppearance {
    let Ok(raw) = serde_json::from_str::<RawAppearance>(json) else {
        return NativeAppearance {
            unsupported: OMIT_PARSE,
            dir: 2,
            layer: if child { -1.0 } else { DEFAULT_LAYER },
            plane: FLOAT_PLANE,
            maptext_width: default_maptext.0,
            maptext_height: default_maptext.1,
            rgba: [255; 4],
            ..Default::default()
        };
    };
    resolve_appearance(raw, child, default_maptext)
}

fn resolve_appearance(raw: RawAppearance, child: bool, default_maptext: (u16, u16)) -> NativeAppearance {
    let mut out = NativeAppearance {
        icon: raw.i.unwrap_or_default(),
        icon_state: raw.s.unwrap_or_default(),
        maptext: raw.mt.unwrap_or_default(),
        maptext_width: raw.mw.unwrap_or(f32::from(default_maptext.0)).clamp(0.0, u16::MAX as f32) as u16,
        maptext_height: raw.mh.unwrap_or(f32::from(default_maptext.1)).clamp(0.0, u16::MAX as f32) as u16,
        maptext_x: raw.mx.unwrap_or(0.0).clamp(i16::MIN as f32, i16::MAX as f32) as i16,
        maptext_y: raw.my.unwrap_or(0.0).clamp(i16::MIN as f32, i16::MAX as f32) as i16,
        layer: raw.l.unwrap_or(if child { -1.0 } else { DEFAULT_LAYER }),
        plane: raw.p.unwrap_or(if child { FLOAT_PLANE } else { 0.0 }),
        rgba: [255, 255, 255, raw.a.unwrap_or(255.0) as u8],
        color_matrix: None,
        mouse_opacity: raw.m,
        pixel_x: raw.x.unwrap_or(0.0) - if child { 0.0 } else { raw.step.map_or(0.0, |s| s[0]) },
        pixel_y: raw.y.unwrap_or(0.0) - if child { 0.0 } else { raw.step.map_or(0.0, |s| s[1]) },
        pixel_w: raw.w.unwrap_or(0.0),
        pixel_z: raw.z.unwrap_or(0.0),
        transform: None,
        blend_mode: raw.b,
        appearance_flags: raw.f.unwrap_or(0.0).max(0.0) as u32,
        filters: Vec::new(),
        render_source: raw.rs.unwrap_or_default(),
        render_target: raw.rt.unwrap_or_default(),
        dir: raw.d.map(|d| d.clamp(0.0, 255.0) as u8).unwrap_or(2),
        explicit_layer_dir: child && raw.d.is_some(),
        in_screen: false,
        image_override: false,
        vis_flags: 0,
        invisibility: 0,
        particles: raw.particles,
        luminosity: 0,
        mouse_track: false,
        mouse_flags: 0,
        cursors: Default::default(),
        glide_size: 0.0,
        movement_flags: 0,
        unsupported: 0,
        screen_loc: String::new(),
        overlays: raw.o.into_iter().map(|item| resolve_appearance(item, true, default_maptext)).collect(),
        underlays: raw.u.into_iter().map(|item| resolve_appearance(item, true, default_maptext)).collect(),
    };
    if let Some(filters) = raw.filters {
        if let Ok(items) = serde_json::from_value::<Vec<RawFilter>>(filters) {
            for item in items {
                if let Some(ftype) = filter_type_id(&item.kind) {
                    let _ = ftype;
                    if let Some(mut f) = parse_filter(item) {
                        f.number = 1 + out.filters.iter().filter(|other| other.kind == f.kind).count().min(254) as u8;
                        out.filters.push(f);
                    }
                } else {
                    out.unsupported |= OMIT_FILTERS;
                }
            }
        } else {
            out.unsupported |= OMIT_FILTERS;
        }
    }
    if let Some(tr) = raw.tr {
        if tr.len() == 6 {
            let mut m = [0.0f32; 6];
            m.copy_from_slice(&tr);
            out.transform = Some(m);
        }
    }
    match raw.c {
        Some(v) => apply_native_color(&mut out, &v),
        None => {}
    }
    out
}

fn apply_native_color(out: &mut NativeAppearance, v: &serde_json::Value) {
    match v {
        serde_json::Value::String(s) => {
            if let Some(c) = crate::icons::parse_color(s) {
                out.rgba[..3].copy_from_slice(&[c.r, c.g, c.b]);
                out.color_matrix = None;
            }
        }
        serde_json::Value::Array(items) => {
            let nums: Option<Vec<f32>> = items.iter().map(|x| x.as_f64().map(|n| n as f32)).collect();
            if let Some(m) = nums.as_deref().and_then(expand_color_matrix) {
                if let Some(packed) = diagonal_rgba(&m) {
                    out.rgba = packed;
                    out.color_matrix = None;
                } else {
                    out.color_matrix = Some(m);
                }
            } else {
                out.unsupported |= OMIT_COLOR_MATRIX;
            }
        }
        serde_json::Value::Null => {
            out.rgba[..3].copy_from_slice(&[255, 255, 255]);
            out.color_matrix = None;
        }
        _ => {}
    }
}

fn patch_native_app_var(app: &mut NativeAppearance, key: &str, v: &serde_json::Value) {
    let f = || v.as_f64().map(|n| n as f32);
    match key {
        "a" => {
            if let Some(a) = f() {
                app.rgba[3] = a.clamp(0.0, 255.0) as u8;
            }
        }
        "x" => {
            if let Some(x) = f() {
                app.pixel_x = x;
            }
        }
        "y" => {
            if let Some(y) = f() {
                app.pixel_y = y;
            }
        }
        "w" => {
            if let Some(w) = f() {
                app.pixel_w = w;
            }
        }
        "z" => {
            if let Some(z) = f() {
                app.pixel_z = z;
            }
        }
        "mx" => {
            if let Some(mx) = f() {
                app.maptext_x = mx.round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
            }
        }
        "my" => {
            if let Some(my) = f() {
                app.maptext_y = my.round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
            }
        }
        "c" => apply_native_color(app, v),
        "tr" => {
            if let Some(items) = v.as_array() {
                if items.len() == 6 {
                    if let Some(nums) = items
                        .iter()
                        .map(|x| x.as_f64().map(|n| n as f32))
                        .collect::<Option<Vec<f32>>>()
                    {
                        let mut m = [0.0f32; 6];
                        m.copy_from_slice(&nums);
                        app.transform = Some(m);
                    }
                }
            } else if v.is_null() {
                app.transform = None;
            }
        }
        _ => {}
    }
}

fn color_has_explicit_alpha(s: &str) -> bool {
    s.trim()
        .strip_prefix('#')
        .is_some_and(|h| h.is_ascii() && matches!(h.len(), 4 | 8))
}

fn patch_filter_var(filter: &mut NativeFilter, key: &str, v: &serde_json::Value) {
    let number = v.as_f64().map(|n| n as f32);
    let field = match key {
        "x" => &mut filter.x,
        "y" => &mut filter.y,
        "size" => &mut filter.size,
        "offset" => &mut filter.offset,
        "radius" => &mut filter.radius,
        "falloff" => &mut filter.falloff,
        "factor" => &mut filter.factor,
        "density" => &mut filter.density,
        "repeat" => &mut filter.repeat,
        "a" => {
            match (filter.kind.as_str(), number) {
                ("color" | "layer" | "rays", Some(alpha)) => filter.color_matrix[15] = alpha,
                (_, Some(alpha)) => {
                    filter.alpha = alpha.clamp(0.0, 255.0).round() as u8;
                    filter.color_rgba[3] = filter.alpha;
                }
                _ => {}
            }
            return;
        }
        "c" => {
            if let Some((mut rgba, mut matrix)) = filter_color(v) {
                if let Some(s) = v.as_str() {
                    if color_has_explicit_alpha(s) {
                        if !matches!(filter.kind.as_str(), "color" | "layer" | "rays") {
                            filter.alpha = rgba[3];
                        }
                    } else if matches!(filter.kind.as_str(), "color" | "layer" | "rays") {
                        matrix[15] = filter.color_matrix[15];
                    } else if filter.alpha != 255 {
                        rgba[3] = filter.alpha;
                    }
                }
                (filter.color_rgba, filter.color_matrix) = (rgba, matrix);
            }
            return;
        }
        "threshold" => {
            if let Some((rgb, number)) = filter_threshold(&filter.kind, v) {
                (filter.threshold_rgb, filter.threshold_num) = (rgb, number);
                if let Some(s) = v.as_str().filter(|s| color_has_explicit_alpha(s)) {
                    if let Some(color) = crate::icons::parse_color(s) {
                        filter.alpha = color.a;
                    }
                }
            }
            return;
        }
        "tr" => {
            if let Ok(matrix) = serde_json::from_value(v.clone()) {
                filter.transform = Some(matrix).filter(|m| *m != [1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
            }
            return;
        }
        _ => return,
    };
    if let Some(number) = number { *field = number; }
}

fn set_filter_numbers(app: &mut NativeAppearance, numbers: &[u8]) {
    if numbers.len() == app.filters.len() {
        for (filter, &number) in app.filters.iter_mut().zip(numbers) { filter.number = number; }
    }
}

fn filter_type_id(kind: &str) -> Option<u8> {
    Some(match kind {
        "blur" => 1,
        "outline" => 2,
        "drop_shadow" => 3,
        "motion_blur" => 4,
        "wave" => 5,
        "ripple" => 6,
        "alpha" => 7,
        "displace" => 8,
        "color" => 9,
        "radial_blur" => 10,
        "angular_blur" => 11,
        "rays" => 12,
        "layer" => 13,
        "bloom" => 14,
        _ => return None,
    })
}

fn filter_name_id(name: &str) -> u32 {
    if name.is_empty() { return 0; }
    let mut h: u32 = 0x811c9dc5;
    for &b in name.as_bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x01000193);
    }
    if h == 0 { 1 } else { h }
}

fn push_var_mask(b: &mut Vec<u8>, mask: u32) {
    if mask >= 0x80 {
        push_u32(b, mask | 0x80);
    } else {
        b.push(mask as u8);
    }
}

fn encode_filter(b: &mut Vec<u8>, f: &NativeFilter, slot_override: Option<Option<u32>>) {
    let Some(ftype) = filter_type_id(&f.kind) else { return };
    let mask: u32 = match ftype {
        1 => 0x0001,
        2 => 0x0023,
        3 => 0x001f,
        4 => 0x000c,
        5 => 0x003d,
        6 => 0x087d,
        7 => 0x032c,
        8 => 0x032d,
        9 => 0x0420,
        10 | 11 => 0x001d,
        12 => 0x1c7d,
        13 => 0x672c,
        14 => 0x0013,
        _ => return,
    };
    b.push(ftype);
    b.push(f.number);
    push_u32(b, filter_name_id(&f.name));
    push_var_mask(b, mask);
    if mask & 0x0001 != 0 {
        b.extend(f.size.to_le_bytes());
    }
    if mask & 0x0002 != 0 {
        if ftype == 14 {
            b.extend([f.threshold_rgb[0], f.threshold_rgb[1], f.threshold_rgb[2], f.alpha]);
        } else {
            b.extend(f.color_rgba);
        }
    }
    if mask & 0x0004 != 0 {
        b.extend(f.x.to_le_bytes());
    }
    if mask & 0x0008 != 0 {
        b.extend(f.y.to_le_bytes());
    }
    if mask & 0x0010 != 0 {
        let v = if ftype == 6 { f.radius } else { f.offset };
        b.extend(v.to_le_bytes());
    }
    if mask & 0x0020 != 0 {
        let v = if ftype == 9 { f.space } else { f.flags };
        push_u16(b, v);
    }
    if mask & 0x0040 != 0 {
        let v = if ftype == 6 { f.repeat } else { f.density };
        b.extend(v.to_le_bytes());
    }
    if mask & 0x0100 != 0 {
        let unset = if ftype == 8 { 0 } else { 0xffff };
        let resolved_slot = slot_override.unwrap_or(f.icon_slot);
        push_u32(b, resolved_slot.unwrap_or(unset));
    }
    if mask & 0x0200 != 0 {
        push_str(b, &f.render_source);
    }
    if mask & 0x0400 != 0 {
        for &v in &f.color_matrix {
            b.extend(v.to_le_bytes());
        }
    }
    if mask & 0x0800 != 0 {
        let v = if ftype == 6 { f.falloff } else { f.threshold_num };
        b.extend(v.to_le_bytes());
    }
    if mask & 0x1000 != 0 {
        b.extend(f.factor.to_le_bytes());
    }
    if mask & 0x2000 != 0 {
        b.push(f.blend_mode);
    }
    if mask & 0x4000 != 0 {
        if let Some(tr) = f.transform {
            b.push(1);
            for &v in &tr { b.extend(v.to_le_bytes()); }
        } else {
            b.push(0);
        }
    }
}

/// Lightweight per-encode overrides avoiding deep `NativeAppearance::clone()`.
#[derive(Default)]
struct EncodeOverrides<'a> {
    screen_loc: Option<&'a str>,
    in_screen: bool,
    zero_pixels: bool,
    invisibility: Option<u8>,
    image_override: Option<bool>,
    explicit_layer_dir: Option<bool>,
    maptext: Option<&'a str>,
    cursors: Option<&'a [Cursor; 3]>,
    filter_slots: &'a [Option<Option<u32>>],
}

/// Complete 516.1689 type-38 appearance definition body.
fn encode_appearance(name: &str, slot: Option<u32>, flags: u8, app: &NativeAppearance, verb_ids: &[u16], layers: &[Vec<u32>; 2]) -> Vec<u8> {
    let mut b = Vec::with_capacity(96);
    encode_appearance_into(&mut b, name, slot, flags, app, &EncodeOverrides::default(), verb_ids, &[&layers[0], &layers[1]]);
    b
}

#[allow(clippy::too_many_arguments)]
fn encode_appearance_into(
    b: &mut Vec<u8>,
    name: &str,
    slot: Option<u32>,
    flags: u8,
    app: &NativeAppearance,
    ov: &EncodeOverrides<'_>,
    verb_ids: &[u16],
    layers: &[&[u32]; 2],
) {
    b.clear();
    push_u32(b, 0); // filled by the per-client appearance table
    push_str(b, name);
    b.push(0);
    push_u32(b, slot.unwrap_or(0xffff));
    push_str(b, &app.icon_state);
    if let Some(first) = name.bytes().next() {
        b.push(if first.is_ascii_graphic() { first } else { b'?' });
    }
    b.push(0);
    let maptext = ov.maptext.unwrap_or(app.maptext.as_str());
    push_str(b, maptext);
    push_u16(b, app.maptext_width);
    push_u16(b, app.maptext_height);
    b.extend(app.maptext_x.to_le_bytes());
    b.extend(app.maptext_y.to_le_bytes());
    b.extend([app.dir, flags]);
    let mouse = match app.mouse_opacity {
        Some(0.0) => 0x30,
        Some(2.0) => 0x10,
        _ => 0,
    };
    let explicit_layer_dir = ov.explicit_layer_dir.unwrap_or(app.explicit_layer_dir);
    let image_override = ov.image_override.unwrap_or(app.image_override);
    let invisibility = ov.invisibility.unwrap_or(app.invisibility);
    let screen_loc = ov.screen_loc.unwrap_or(app.screen_loc.as_str());
    let in_screen = ov.in_screen || app.in_screen;
    let dir_flag = if explicit_layer_dir { 0x02 } else { 0 };
    let screen_flag = if in_screen || !screen_loc.is_empty() { 0x02 } else { 0 };
    let mouse_track_flag = if app.mouse_track || app.mouse_flags != 0 { 0x08 } else { 0 };
    let fixed0 = mouse | screen_flag | dir_flag | mouse_track_flag | app.movement_flags | u8::from(app.cursors.drop_zone);
    let fixed12 = (((app.appearance_flags & 0x07ff) << 5) as u16)
        | if explicit_layer_dir { 0x0002 } else { 0 }
        | if image_override { 0x0004 } else { 0 }
        | u16::from(app.mouse_flags);
    b.push(fixed0);
    b.extend(fixed12.to_le_bytes());
    let pointers = ov.cursors.unwrap_or(&app.cursors.pointers);
    for cursor in pointers {
        match cursor {
            Cursor::Shape(shape) => b.push(*shape),
            Cursor::Known(id) => {
                b.push(CURSOR_PICTURE);
                push_u32(b, *id);
            }
            Cursor::Picture { .. } => b.push(0),
        }
    }
    b.extend([255, 255, 0, 0]);
    push_u16(b, verb_ids.len() as u16);
    for &id in verb_ids { push_u16(b, id); }
    for ids in layers {
        push_u16(b, ids.len() as u16);
        for &id in *ids { push_u32(b, id); }
    }
    // DreamDaemon has already sorted by the exact layer, all floating ones go out as FLOAT_LAYER.
    b.extend(if app.layer < 0.0 { -1f32 } else { app.layer }.to_le_bytes());
    push_str(b, screen_loc);
    let offsets = if ov.zero_pixels { [0; 4] } else { pixel_offsets(app) };
    let mut ext = if offsets != [0; 4] { 8u32 } else { 0 };
    if app.luminosity != 0 { ext |= 2; }
    if invisibility != 0 { ext |= 4; }
    if app.vis_flags != 0 { ext |= 0x2000; }
    if app.glide_size != 0.0 { ext |= 0x10; }
    if app.transform.is_some() { ext |= 0x20; }
    if app.rgba != [255; 4] { ext |= 0x40; }
    if app.blend_mode.is_some_and(|m| m as i32 != 0) { ext |= 0x100; }
    if app.plane != 0.0 { ext |= 0x200; }
    if app.color_matrix.is_some() { ext |= 0x400; }
    if !app.filters.is_empty() { ext |= 0x800; }
    if !app.render_source.is_empty() || !app.render_target.is_empty() { ext |= 0x1000; }
    let af_ext = app.appearance_flags >> 11;
    if af_ext != 0 { ext |= 0x4000; }
    push_var_mask(b, ext);
    if ext & 2 != 0 { b.push(app.luminosity); }
    if ext & 4 != 0 { b.push(invisibility); }
    if ext & 8 != 0 {
        for n in offsets { b.extend(n.to_le_bytes()); }
    }
    if ext & 0x10 != 0 { b.extend(app.glide_size.to_le_bytes()); }
    if ext & 0x20 != 0 {
        for &v in app.transform.as_ref().unwrap() { b.extend(v.to_le_bytes()); }
    }
    if ext & 0x40 != 0 { b.extend(app.rgba); }
    if ext & 0x100 != 0 { b.push(app.blend_mode.unwrap().clamp(0.0, 255.0) as u8); }
    if ext & 0x200 != 0 { b.extend((app.plane as i16).to_le_bytes()); }
    if ext & 0x400 != 0 {
        for &v in app.color_matrix.as_ref().unwrap() { b.extend(v.to_le_bytes()); }
    }
    if ext & 0x800 != 0 {
        let count = app.filters.len().min(u8::MAX as usize);
        b.push(count as u8);
        for (idx, f) in app.filters.iter().take(count).enumerate() {
            let slot_ov = ov.filter_slots.get(idx).copied().flatten();
            encode_filter(b, f, slot_ov);
        }
    }
    if ext & 0x1000 != 0 {
        push_str(b, &app.render_source);
        push_str(b, &app.render_target);
    }
    if ext & 0x2000 != 0 { push_u16(b, app.vis_flags); }
    if ext & 0x4000 != 0 {
        push_u32(b, af_ext);
    }
}

/// Resolve an icon against this client's preload and late resource tables.
/// Generated slots belong to the recipient and are announced before use.
pub(crate) fn native_flick_icon_slot(
    resources: Option<&crate::byond_resources::Resources>,
    out: &crate::net::WsOut,
    root: &std::path::Path,
    path: &str,
) -> Option<u32> {
    use crate::byond_resources::{resource_kind_for_path, RESOURCE_ICON};
    if resource_kind_for_path(path) != Some(RESOURCE_ICON) && !crate::byond_native::browser_resource::is_png(path) {
        return None;
    }
    let slot = resources.and_then(|r| r.slot(path)).or_else(|| out.generated_icon_slot(root, path));
    if slot.is_none() { report_missing_icon(path); }
    slot
}

/// DreamSeeker finds a picture inside text by its resource, not by a URL.
pub(crate) fn native_inline_icons(text: &str, mut slot: impl FnMut(&str) -> Option<u32>) -> std::borrow::Cow<'_, str> {
    const MAX_INLINE_ICONS: usize = 64;
    use crate::icons::{INLINE_ICON_HEAD, INLINE_ICON_TAIL};
    let mut parts = text.split(INLINE_ICON_HEAD);
    let start = parts.next().unwrap_or_default();
    if start.len() == text.len() { return text.into(); }
    let mut out = start.to_owned();
    let mut seen: HashMap<&str, Option<u32>> = HashMap::default();
    let mut icons = 0usize;
    for part in parts {
        let Some((path, rest)) = part.split_once(INLINE_ICON_TAIL) else {
            out.push_str(INLINE_ICON_HEAD);
            out.push_str(part);
            continue;
        };
        if icons < MAX_INLINE_ICONS
            && crate::icons::generated_resource_name(path)
                .filter(|name| dmrun_core::media_path::generated_icon(name))
                .is_some()
        {
            icons += 1;
            if let Some(slot) = *seen.entry(path).or_insert_with(|| slot(path)) {
                out.push_str(&format!("<IMG CLASS=icon SRC=[{:#x}]>", 0x0c00_0000 | slot));
            }
        }
        out.push_str(rest);
    }
    out.into()
}

fn report_missing_icon(path: &str) {
    const REPORTED: usize = 64;
    const MAX_KEY_LEN: usize = 256;
    thread_local! {
        static MISSING: std::cell::RefCell<crate::fast::HashSet<String>> = Default::default();
    }
    let mut end = path.len().min(MAX_KEY_LEN);
    while !path.is_char_boundary(end) {
        end -= 1;
    }
    let key = &path[..end];
    MISSING.with_borrow_mut(|missing| {
        if missing.len() < REPORTED && !missing.contains(key) {
            eprintln!("[byond] native map: no icon resource for {key:?}");
            missing.insert(key.to_owned());
        }
    });
}

struct LayerEncoder<'a> {
    resources: Option<&'a crate::byond_resources::Resources>,
    out: &'a crate::net::WsOut,
    root: &'a std::path::Path,
    palette: &'a mut AppearanceTable,
    frames: &'a mut Vec<(u16, Vec<u8>)>,
    gen_slots: &'a mut HashMap<Rc<str>, u32>,
    scratch: &'a mut Vec<u8>,
    unsupported: u32,
}

impl LayerEncoder<'_> {
    fn slot(&mut self, path: &str) -> Option<u32> {
        if path.is_empty() {
            return None;
        }
        use crate::byond_resources::{resource_kind_for_path, RESOURCE_ICON};
        if resource_kind_for_path(path) != Some(RESOURCE_ICON)
            && !crate::byond_native::browser_resource::is_png(path)
        {
            return None;
        }
        if let Some(slot) = self.resources.and_then(|r| r.slot(path)) {
            return Some(slot);
        }
        if let Some(&slot) = self.gen_slots.get(path) {
            return Some(slot);
        }
        let slot = self.out.generated_icon_slot(self.root, path);
        if let Some(slot) = slot {
            self.gen_slots.insert(Rc::from(path), slot);
        } else {
            report_missing_icon(path);
        }
        slot
    }

    fn appearance(&mut self, app: &NativeAppearance, name: &str, flags: u8, verb_ids: &[u16]) -> u32 {
        self.appearance_with_overrides(app, name, flags, verb_ids, EncodeOverrides::default())
    }

    fn appearance_with_overrides(
        &mut self,
        app: &NativeAppearance,
        name: &str,
        flags: u8,
        verb_ids: &[u16],
        ov: EncodeOverrides<'_>,
    ) -> u32 {
        let slot = self.slot(&app.icon);
        self.encode_with_overrides(app, name, flags, verb_ids, slot, ov)
    }

    fn encode(&mut self, app: &NativeAppearance, name: &str, flags: u8, verb_ids: &[u16], slot: Option<u32>) -> u32 {
        self.encode_with_overrides(app, name, flags, verb_ids, slot, EncodeOverrides::default())
    }

    fn encode_with_overrides(
        &mut self,
        app: &NativeAppearance,
        name: &str,
        flags: u8,
        verb_ids: &[u16],
        slot: Option<u32>,
        ov: EncodeOverrides<'_>,
    ) -> u32 {
        self.unsupported |= app.unsupported;
        let mut layers = [smallvec::SmallVec::<[u32; 4]>::new(), smallvec::SmallVec::<[u32; 4]>::new()];
        for (ids, children) in layers.iter_mut().zip([&app.overlays, &app.underlays]) {
            if children.is_empty() { continue; }
            // DreamSeeker draws them in the order sent, whatever their layers are.
            let mut children: smallvec::SmallVec<[&NativeAppearance; 8]> = children.iter().collect();
            if children.len() > 1 {
                children.sort_by(|a, b| a.layer.total_cmp(&b.layer));
            }
            for child in children {
                if ids.len() == usize::from(u16::MAX) {
                    self.unsupported |= TRUNCATED_LAYERS;
                    break;
                }
                let child_slot = self.slot(&child.icon);
                if !child.icon.is_empty() && child_slot.is_none() {
                    self.unsupported |= OMIT_RESOURCES;
                    continue;
                }
                ids.push(self.encode(child, "", 0, &[], child_slot));
            }
        }
        if slot.is_none() && !app.icon.is_empty() { self.unsupported |= OMIT_RESOURCES; }
        let mut filter_slots: smallvec::SmallVec<[Option<Option<u32>>; 4]> = Default::default();
        if app.filters.iter().any(|f| !f.icon.is_empty()) {
            filter_slots.reserve(app.filters.len());
            for f in &app.filters {
                if !f.icon.is_empty() {
                    let s = self.slot(&f.icon);
                    if s.is_none() {
                        self.unsupported |= OMIT_RESOURCES;
                    }
                    filter_slots.push(Some(s));
                } else {
                    filter_slots.push(None);
                }
            }
        }
        let resolved_cursors = if app.cursors.pointers.iter().any(|c| matches!(c, Cursor::Picture { .. })) {
            Some(app.cursors.pointers.clone().map(|c| self.cursor(c, app)))
        } else {
            None
        };
        let resolved_maptext = if app.maptext.contains(crate::icons::INLINE_ICON_HEAD) {
            match native_inline_icons(&app.maptext, |path| self.slot(path)) {
                std::borrow::Cow::Owned(text) => Some(text),
                std::borrow::Cow::Borrowed(_) => None,
            }
        } else {
            None
        };
        let ov = EncodeOverrides {
            filter_slots: if filter_slots.is_empty() { ov.filter_slots } else { &filter_slots },
            cursors: resolved_cursors.as_ref().or(ov.cursors),
            maptext: resolved_maptext.as_deref().or(ov.maptext),
            ..ov
        };
        encode_appearance_into(
            self.scratch,
            name,
            slot,
            flags,
            app,
            &ov,
            verb_ids,
            &[&layers[0], &layers[1]],
        );
        self.palette.intern_slice(self.scratch, self.frames)
    }

    fn cursor(&mut self, cursor: Cursor, owner: &NativeAppearance) -> Cursor {
        let Cursor::Picture { icon, state } = cursor else { return cursor };
        // DreamDaemon marks a picture from a file as drawn, a bare state it does not.
        let flags = if icon.is_some() { 4 } else { 0 };
        let icon = icon.unwrap_or_else(|| owner.icon.clone());
        let Some(slot) = self.slot(&icon) else {
            self.unsupported |= OMIT_RESOURCES;
            return Cursor::Shape(0);
        };
        let mut picture = parse_appearance_with_defaults("{}", true, (owner.maptext_width, owner.maptext_height));
        picture.icon_state = state;
        picture.cursors.pointers = [0; 3].map(Cursor::Shape);
        Cursor::Known(self.encode(&picture, "", flags, &[], Some(slot)))
    }
}

/// Hidden cells use the reserved empty appearance. DreamDaemon writes even a pair as a sentinel run.
#[cfg_attr(not(test), allow(dead_code))]
fn encode_runs(cells: &[u32]) -> Vec<u8> {
    let mut out = Vec::new();
    encode_runs_into(&mut out, cells.iter().copied());
    out
}

fn encode_runs_into(out: &mut Vec<u8>, mut cells: impl Iterator<Item = u32>) {
    let Some(mut cur) = cells.next() else { return };
    let mut run_len = 1usize;
    let push_run = |out: &mut Vec<u8>, value: u32, len: usize| {
        push_u32(out, value);
        let mut left = len - 1;
        while left > 0 {
            let n = left.min(256);
            push_u32(out, TURF_GRID_SENTINEL);
            out.push((n - 1) as u8);
            left -= n;
        }
    };
    for v in cells {
        if v == cur {
            run_len += 1;
        } else {
            push_run(out, cur, run_len);
            cur = v;
            run_len = 1;
        }
    }
    push_run(out, cur, run_len);
}

pub(crate) fn validate_preload_rsc_url(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    crate::bridge::http_preload::parse_url(raw)
        .map(String::from)
        .unwrap_or_default()
}

/// Type 113: the client's mob id (a single dereferenced id, `[capture]` purpose).
pub fn encode_single_id(id: u32) -> Vec<u8> {
    id.to_le_bytes().to_vec()
}

/// 516 inner and outer buffers surround the visible rectangle. `margins` are left, bottom, right and top.
pub(crate) fn encode_view_resize(max_x: u16, max_y: u16, rx: u16, ry: u16, margins: [u16; 4]) -> Vec<u8> {
    let w = rx.saturating_mul(2).saturating_add(1);
    let h = ry.saturating_mul(2).saturating_add(1);
    let mut b = Vec::new();
    let [left, bottom, right, top] = margins;
    for v in [max_x, max_y, grid_window::outer_size(rx, [left, right]), grid_window::outer_size(ry, [bottom, top]),
              w.saturating_add(left.saturating_add(right)), h.saturating_add(bottom.saturating_add(top)), w, h, left, bottom, right, top] {
        push_u16(&mut b, v);
    }
    b
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Camera {
    body: [u16; 2],
    center: [u16; 3],
    // None follows the player. A remote eye and whatever holds the player have their own typed wire reference.
    reference: Option<(u8, u32)>,
    // The client's own pixel_x, pixel_y, pixel_w and pixel_z.
    pixel: [i16; 4],
    // Tiles sent past the view to the left, bottom, right and top.
    margins: [u16; 4],
    // The view glides with the eye, so it needs the eye's glide_size (as bits).
    glide: u32,
    look: Look,
}

/// How the client follows the eye. Stock DreamDaemon copies the eye atom's `flags` and `fixed0`
/// appearance bytes into the type-7 eye record (`[mode, flags, movement, 0, 0]`); `flags` and
/// `movement` changes alone do not trigger a camera update while stationary, whereas `mode` does.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Look {
    mode: u8,
    flags: u8,
    movement: u8,
}

/// What the mob can see. DreamSeeker hides tiles and objects by these.
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
struct Senses {
    sight: u16,
    infrared: u8,
    see_in_dark: u8,
    see_invisible: u8,
}

impl Senses {
    fn of(vm: &Vm, mob: ObjId) -> Self {
        let byte = |key, default: f32| {
            vm.obj(mob).and_then(|o| o.vars.get_sym(key)).and_then(Value::as_num).unwrap_or(default) as u8
        };
        Self {
            sight: vm.sight_flags(mob) as u16,
            infrared: byte(sym::SEE_INFRARED, 0.),
            see_in_dark: byte(sym::SEE_IN_DARK, 2.),
            see_invisible: byte(sym::SEE_INVISIBLE, 0.),
        }
    }

    /// Type 7 flags for what changed, the plain sight byte (0x20) and the masked record (0x80).
    /// Sight above one byte and infrared travel in the masked record instead of the plain byte.
    fn encode(self, previous: Option<Self>) -> (u8, Vec<u8>, Vec<u8>) {
        let changed = |field: fn(Self) -> u8| previous.is_none_or(|p| field(p) != field(self));
        let (mut sight, mut extended) = (Vec::new(), vec![0]);
        if changed(|s| s.see_in_dark) {
            extended[0] |= 1;
            extended.push(self.see_in_dark);
        }
        if changed(|s| s.see_invisible) {
            extended[0] |= 2;
            extended.push(self.see_invisible);
        }
        if previous.is_none_or(|p| (p.sight, p.infrared) != (self.sight, self.infrared)) {
            let [low, high] = self.sight.to_le_bytes();
            if high != 0 || self.infrared != 0 {
                extended[0] |= 4;
                extended.extend([low, high, self.infrared, 0]);
            } else {
                sight.push(low);
            }
        }
        if extended[0] == 0 { extended.clear(); }
        let flags = if sight.is_empty() { 0 } else { 0x20 } | if extended.is_empty() { 0 } else { 0x80 };
        (flags, sight, extended)
    }
}

/// Two tiles all around and what a pixel offset uncovers. A margin one tile too wide stays, as with DreamDaemon.
fn view_margins(previous: Option<[u16; 4]>, reach: [u16; 4]) -> [u16; 4] {
    std::array::from_fn(|side| {
        let needed = 2 + reach[side];
        previous.map(|old| old[side]).filter(|&old| old == needed + 1).unwrap_or(needed)
    })
}

// The object stream (type 8, bits 1/2) and the mob stream (type 7, bits
// 3/4) have separate scroll origins. Both start at the inner margin.
fn scroll_delta(camera: Camera, previous: Option<Camera>, radius: [u16; 2], rebind: bool) -> [Option<u16>; 2] {
    [0, 1].map(|axis| {
        let origin = |c: Camera| c.center[axis].saturating_sub(1).saturating_sub(radius[axis].saturating_add(c.margins[axis]));
        let value = origin(camera);
        (rebind || value != previous.map_or(0, origin)).then_some(value)
    })
}

fn encode_object_scroll(offsets: [Option<u16>; 2]) -> Option<Vec<u8>> {
    if offsets == [None, None] { return None; }
    let mut b = vec![1];
    for (axis, value) in offsets.into_iter().enumerate() {
        if let Some(value) = value {
            b[0] |= 2 << axis;
            push_u16(&mut b, value);
        }
    }
    Some(b)
}

/// DreamDaemon sends pixel_x and pixel_y twice, the second time with pixel_w and pixel_z.
fn encode_eye_pixel([x, y, w, z]: [i16; 4]) -> Vec<u8> {
    [x, y, x, y, w, z].into_iter().flat_map(i16::to_le_bytes).collect()
}

// Type 7 carries the two X coordinates, then the two Y coordinates. Moving
// the body can change the first member of each pair while the eye stays put.
fn encode_camera(
    camera: Camera, previous: Option<Camera>, world: [u16; 2], offsets: [Option<u16>; 2],
    senses: Senses, previous_senses: Option<Senses>,
) -> Option<Vec<u8>> {
    let (sense_flags, sight, mut extended) = senses.encode(previous_senses);
    let same_camera = previous.is_some_and(|old| {
        (old.body, old.center, old.reference, old.pixel, old.margins, old.glide, old.look.mode)
            == (camera.body, camera.center, camera.reference, camera.pixel, camera.margins, camera.glide, camera.look.mode)
    });
    if same_camera {
        return (sense_flags != 0).then(|| [vec![1 | sense_flags], sight, extended].concat());
    }
    let [x, y, _] = camera.center.map(|n| n.saturating_sub(1));
    let [mx, my] = camera.body.map(|n| n.saturating_sub(1));
    // A fresh 516 cache starts with zero scroll offsets. DD omits both
    // offset words (0xe7) when the first eye is near the lower-left corner.
    let mut flags = 0xc7 | sense_flags;
    if let Some(old) = previous {
        flags = 1 | sense_flags;
        if camera.pixel != old.pixel {
            flags |= 0x86;
            if extended.is_empty() { extended.push(0); }
            extended[0] |= 0x30;
        }
        let new_eye = camera.reference != old.reference || camera.center[2] != old.center[2];
        for axis in 0..2 {
            if new_eye || camera.body[axis] != old.body[axis] || camera.center[axis] != old.center[axis] {
                flags |= 2 << axis;
            }
        }
        // The eye record needs a coordinate to follow, DD repeats x.
        if flags & 6 == 0 { flags |= 2; }
    }
    for axis in 0..2 {
        if offsets[axis].is_some() {
            flags |= 8 << axis;
        }
    }
    let mut b = vec![flags];
    if flags & 2 != 0 {
        push_u16(&mut b, mx);
        push_u16(&mut b, x);
    }
    if flags & 4 != 0 {
        push_u16(&mut b, my);
        push_u16(&mut b, y);
    }
    if let Some((kind, id)) = camera.reference {
        b.extend([0, kind]);
        push_u32(&mut b, id);
    } else {
        b.push(1);
    }
    b.extend([camera.look.mode, camera.look.flags, camera.look.movement, 0, 0]);
    for v in [0, camera.glide, 32f32.to_bits()] { push_u32(&mut b, v); }
    push_u16(&mut b, x);
    push_u16(&mut b, y);
    // Scroll origins for the visible rectangle plus its margin.
    for value in offsets.into_iter().flatten() {
        push_u16(&mut b, value);
    }
    b.extend(sight);
    if previous.is_none() {
        b.push(4);
        push_u32(&mut b, 0);
        push_u32(&mut b, 1);
        if let Some((&mask, rest)) = extended.split_first() {
            b.push(0x70 | mask);
            b.extend_from_slice(rest);
        } else {
            b.push(0x70);
        }
        b.extend(encode_eye_pixel(camera.pixel));
        for word in [0, 0, world[0].saturating_sub(1), world[1].saturating_sub(1)] {
            push_u16(&mut b, word);
        }
    } else {
        let slid = extended.first().is_some_and(|mask| mask & 0x30 != 0);
        b.extend(extended);
        if slid { b.extend(encode_eye_pixel(camera.pixel)); }
    }
    Some(b)
}

fn push_u16(b: &mut Vec<u8>, v: u16) {
    b.extend_from_slice(&v.to_le_bytes());
}

fn push_u32(b: &mut Vec<u8>, v: u32) {
    b.extend_from_slice(&v.to_le_bytes());
}

fn push_str(b: &mut Vec<u8>, text: &str) {
    b.extend(text.as_bytes().iter().copied().filter(|&c| c != 0));
    b.push(0);
}

fn pixel_offsets(app: &NativeAppearance) -> [i16; 4] {
    [app.pixel_x, app.pixel_y, app.pixel_w, app.pixel_z]
        .map(|v| v.clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16)
}

fn native_raw_pixel_offsets(vm: &Vm, id: ObjId) -> Option<[f32; 4]> {
    let obj = vm.obj(id)?;
    let num = |key| obj.vars.get_sym(key).and_then(Value::as_num).filter(|n| n.is_finite()).unwrap_or(0.0);
    Some([num(sym::PIXEL_X), num(sym::PIXEL_Y), num(sym::PIXEL_W), num(sym::PIXEL_Z)])
}

fn native_step(vm: &Vm, id: ObjId, default_size: f32) -> ([i16; 2], u32) {
    let Some(obj) = vm.obj(id).filter(|o| o.kind.is_movable()) else {
        return ([0, 0], default_size.to_bits());
    };
    let num = |key| obj.vars.get_sym(key).and_then(Value::as_num).filter(|n| n.is_finite());
    let coord = |key| num(key).unwrap_or(0.0).clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
    let size = num(sym::STEP_SIZE_PROC).filter(|&s| s > 0.0).unwrap_or(default_size);
    ([coord(sym::STEP_X), coord(sym::STEP_Y)], size.to_bits())
}

fn parse_native_strict_los(value: Option<&str>) -> bool {
    value.is_some_and(|raw| matches!(raw.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
}

pub(super) fn native_strict_los() -> bool {
    static STRICT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *STRICT.get_or_init(|| {
        parse_native_strict_los(crate::settings::env_var("DMRUN_NATIVE_STRICT_LOS").ok().as_deref())
    })
}

fn native_luminosity(vm: &Vm, id: ObjId) -> u8 {
    let Some(obj) = vm.obj(id) else { return 0 };
    let default = if obj.kind == Kind::Area { 1. } else { 0. };
    obj.vars
        .get_sym(sym::LUMINOSITY)
        .and_then(Value::as_num)
        .unwrap_or(default)
        .clamp(0., 255.) as u8
}

/// The appearance flag byte: opacity, density, drawn, then 3-bit compact luminosity (0..=7).
fn native_flags(vm: &Vm, id: ObjId) -> u8 {
    let Some(obj) = vm.obj(id) else { return 4 };
    let var = |key| obj.vars.get_sym(key);
    let luminosity = native_luminosity(vm, id).min(7);
    u8::from(var(sym::OPACITY).is_some_and(Value::truthy))
        | u8::from(vm.is_dense(id)) << 1
        | 4
        | luminosity << 3
}

fn raw_invisibility(vm: &Vm, id: ObjId) -> f32 {
    vm.obj(id).and_then(|o| o.vars.get_sym(sym::INVISIBILITY)).and_then(Value::as_num).unwrap_or(0.)
}

fn native_visibility(vm: &Vm, id: ObjId, key: crate::interp::Sym) -> u8 {
    vm.obj(id).and_then(|o| o.vars.get_sym(key)).and_then(Value::as_num).unwrap_or(0.) as u8
}

impl Vm {
    pub(crate) fn native_map_layout(&self) -> crate::byond_native::MapLayout {
        let format = u16::try_from(self.world_map_format())
            .ok()
            .filter(|&f| (f & !0x8003) == 0 && (f & 3) <= 2)
            .unwrap_or(0);
        crate::byond_native::MapLayout { icon_size: self.world_icon_size(), format }
    }

    pub(crate) fn native_client_caps(&self) -> crate::byond_native::ClientCapabilities {
        self.native_client_caps_cached(&self.caches.native_mirror)
    }

    fn native_client_caps_cached(&self, mirror: &Mirror) -> crate::byond_native::ClientCapabilities {
        let gen = (self.hot_types.len(), self.hot_procs.len(), self.hot_proc_chains.len());
        if let Some((cached_gen, caps)) = mirror.client_caps.get() {
            if cached_gen == gen {
                return caps;
            }
        }
        let mut caps = crate::byond_native::ClientCapabilities::default();
        let Some(client_root) = self.find_type("/client") else {
            mirror.client_caps.set(Some((gen, caps)));
            return caps;
        };
        let atom_root = self.find_type("/atom");
        for ty in self.all_type_indices() {
            let client = self.is_subtype(ty, client_root);
            let atom = atom_root.is_some_and(|root| self.is_subtype(ty, root));
            if !client && !atom {
                continue;
            }
            // DD counts an empty-bodied override too.
            let defined = |name: &str| {
                if let Some(chain) = self.hot_proc_chain(ty, name) {
                    chain
                        .iter()
                        .any(|v| v.code.is_some() || !v.location.is_builtins())
                } else {
                    self.ty(ty).procs.get(name).is_some_and(|p| {
                        p.value
                            .iter()
                            .map(|v| self.active_proc(v))
                            .any(|v| v.code.is_some() || !v.location.is_builtins())
                    })
                }
            };
            caps.click |= defined("Click");
            caps.dbl_click |= defined("DblClick");
            caps.mouse_up |= defined("MouseUp");
            caps.mouse_down |= defined("MouseDown");
            caps.mouse_drop |= defined("MouseDrop");
            caps.mouse_drag |= defined("MouseDrag");
            // Atoms report hover, move and wheel through their appearance mouse flags instead.
            if client {
                caps.command |= defined("Command");
                caps.mouse_over |= defined("MouseEntered") || defined("MouseExited") || defined("MouseMove");
                caps.mouse_move |= defined("MouseMove");
                caps.mouse_wheel |= defined("MouseWheel");
            }
        }
        caps.hide_popup_menus = self.tree.find("/client").and_then(|t| t.get_value("show_popup_menus"))
            .and_then(|v| v.constant.as_ref())
            .is_some_and(|c| matches!(c, dm::constants::Constant::Float(n) if *n == 0.0) || matches!(c, dm::constants::Constant::Null(_)));
        use crate::byond_native::ResourceLoading;
        caps.resources = match self.tree.find("/client").and_then(|t| t.get_value("preload_rsc")).and_then(|v| v.constant.as_ref()) {
            Some(dm::constants::Constant::Float(n)) if *n == 0.0 => ResourceLoading::OnDemand,
            Some(dm::constants::Constant::Null(_)) => ResourceLoading::OnDemand,
            Some(dm::constants::Constant::Float(n)) if *n == 2.0 => ResourceLoading::PreloadAll,
            Some(dm::constants::Constant::String(_)) => ResourceLoading::OnDemand,
            _ => ResourceLoading::Preload,
        };
        mirror.client_caps.set(Some((gen, caps)));
        caps
    }

    pub(crate) fn native_compiled_resource_package(&self) -> String {
        match self
            .tree
            .find("/client")
            .and_then(|t| t.get_value("preload_rsc"))
            .and_then(|v| v.constant.as_ref())
        {
            Some(dm::constants::Constant::String(url)) => {
                validate_preload_rsc_url(&crate::text::parse_plain(url))
            }
            _ => String::new(),
        }
    }

    fn type_mouse_tracking(&self, ty: dm::objtree::NodeIndex, cache: &mut HashMap<dm::objtree::NodeIndex, (bool, u8)>) -> (bool, u8) {
        if let Some(&cached) = cache.get(&ty) {
            return cached;
        }
        let mut enter_or_exit = false;
        let mut has_move = false;
        let mut has_wheel = false;
        let mut cur = Some(ty);
        while let Some(t) = cur {
            enter_or_exit |= self.type_has_code_proc(t, "MouseEntered")
                || self.type_has_code_proc(t, "MouseExited");
            has_move |= self.type_has_code_proc(t, "MouseMove");
            has_wheel |= self.type_has_code_proc(t, "MouseWheel");
            cur = self.parent_type_of(t);
        }
        let res = (
            enter_or_exit || has_move || has_wheel,
            if has_move { 0x18 } else if has_wheel { 0x10 } else { 0 },
        );
        cache.insert(ty, res);
        res
    }

    fn build_native_verbs(&self, holder: ObjId) -> Vec<NativeVerb> {
        let Some(obj) = self.obj(holder) else { return Vec::new() };
        self.object_verbs(holder).into_iter().filter_map(|(proc, declared)| {
            let owner = self.resolve_verb_owner(holder, &proc, declared)?;
            self.native_verb(proc, owner, obj.kind)
        }).collect()
    }

    fn native_verb(&self, proc: String, owner: dm::objtree::NodeIndex, kind: Kind) -> Option<NativeVerb> {
        let settings = self.verb_settings(owner, &proc);
        let len = self.active_proc_chain_len(owner, proc.as_str());
        let parameters = &self.active_proc_at(owner, len.checked_sub(1)?, proc.as_str())?.parameters;
        if parameters.len() > 16 {
            return None;
        }
        let source = settings.source.unwrap_or_else(|| super::context_menu::Scope::default_for(kind));
        Some(NativeVerb {
            owner,
            name: settings.display.clone().unwrap_or_else(|| proc.replace('_', " ")),
            desc: settings.desc.clone().unwrap_or_default(),
            category: settings.category.clone().unwrap_or_default(),
            hidden: settings.hidden,
            instant: settings.instant,
            popup_menu: settings.popup_menu,
            src: verb_source_range(source),
            args: parameters.iter().map(native_argument).collect(),
            proc,
        })
    }

    /// What stands on the map for `id`: itself, or the movable it is inside of.
    fn outermost(&self, id: ObjId) -> ObjId {
        let mut at = id;
        for _ in 0..64 {
            let Some(holder) = self.obj(at).and_then(|o| o.loc).filter(|&l| self.obj(l).is_some_and(|o| o.kind.is_movable())) else {
                break;
            };
            at = holder;
        }
        at
    }

    /// Native counterpart of `send_view`. Produces appearance, grid, camera and
    /// object-update bodies for the client's current view.
    pub(super) fn send_native_view(&mut self, client: ObjId) {
        self.send_native_view_with_strict_los(client, native_strict_los());
    }

    pub(super) fn send_native_view_with_strict_los(&mut self, client: ObjId, strict_los: bool) {
        let mut laps = Laps::new((*VIEW_STATS).then(Instant::now));
        let Some(view) = self.clients.get_mut(&client).and_then(|c| c.native.as_mut()) else { return };
        let mut view = std::mem::take(view);
        let mut mirror = std::mem::take(&mut self.caches.native_mirror);
        let alone = !mirror.is_open();
        if alone { mirror.open(self); }
        let frames = self.native_frames(client, &mut view, &mut mirror, strict_los, &mut laps).unwrap_or_default();
        #[cfg(test)]
        {
            let mut wrong = mirror.audit(self);
            wrong.extend(view.audit(self, client, &mut mirror, strict_los, &frames));
            assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        }
        if alone { mirror.close(); }
        self.caches.native_mirror = mirror;
        view.quiet = frames.is_empty();
        view.reach.take();
        if let Some(total) = laps.total() {
            let definitions = frames.iter().filter(|f| f.0 == T_APPEARANCE).count();
            let bytes: usize = frames.iter().map(|f| f.1.len()).sum();
            let line = format!("[native-view] rows={} layers=0 definitions={definitions} frames={} bytes={bytes} us={total}{laps}\n", view.known.len(), frames.len());
            let _ = std::io::Write::write_all(&mut std::io::stderr(), line.as_bytes());
        }
        let Some(c) = self.clients.get_mut(&client) else { return };
        c.native = Some(view);
        if !frames.is_empty() { c.out.send_native_frames(frames); }
    }

    fn native_frames(&mut self, client: ObjId, view: &mut NativeView, mirror: &mut Mirror, strict_los: bool, laps: &mut Laps) -> Option<Vec<(u16, Vec<u8>)>> {
        // A lobby mob or remote eye can be in nullspace. Screen controls,
        // private images, and revocations still belong to this connection.
        let (mob, eye, (cx, cy, cz), (rx, ry)) = self.view_window(client).or_else(|| {
            let mob = self.client_mob(client)?;
            let [x, y, z] = view.camera.map_or([1; 3], |c| c.center);
            Some((mob, mob, (x.into(), y.into(), z.into()), self.client_view_extent(client)))
        })?;
        let geometry = (word(self.maxx), word(self.maxy), rx.max(0) as u16, ry.max(0) as u16);
        let center = [word(cx), word(cy), word(cz)];
        let kept = view.known.window().filter(|_| view.geometry == Some(geometry));
        let margins = view_margins(view.camera.map(|c| c.margins), self.client_pixel_reach(client));
        let window = grid_window::GridWindow::follow(kept, [geometry.0, geometry.1], [geometry.2, geometry.3], center, margins);
        let [left, bottom, right, top] = margins.map(i32::from);
        let scope = self.native_scope(client, (rx + left.max(right), ry + bottom.max(top)), window.bounds(), strict_los);
        let sweep = view.sweep_due(client);
        if sweep { view.wire.forget_use(); }

        // What this client is shown and why.
        let sight = self.obj(mob).and_then(|m| m.vars.get_sym(sym::SEE_INVISIBLE)).and_then(Value::as_num).unwrap_or(0.0);
        view.known.begin();
        let viewer = Viewer { mob, sight: sight.to_bits(), catalog: self.catalog_for(client).map(crate::i18n::Catalog::id), epoch: mirror.epoch };
        if view.viewer != Some(viewer) {
            if view.viewer.is_none_or(|old| old.epoch != viewer.epoch) { view.forget_types(); }
            view.type_verbs.clear();
            view.own_verbs.clear();
            if let Some(old) = view.viewer.replace(viewer).filter(|old| old.mob != mob) {
                view.known.leave(old.mob);
                view.known.note(old.mob);
                view.known.note(mob);
            }
            view.known.note_all();
        }
        let mut frames: Vec<(u16, Vec<u8>)> = Vec::new();
        if view.refresh_own_verbs(self, mob, client, &mut frames) { view.known.note(mob); }
        view.known.follow(self, mirror, &scope, &window, mob);
        laps.mark("map");
        let mut images_cache = std::mem::take(&mut view.images_cache);
        let mut visual_cache = std::mem::take(&mut view.visual_cache);
        let images_hit = images_cache.refresh(self, client, mirror);
        let mut unsupported = images_cache.omitted;
        if !images_hit && (!images_cache.images.is_empty() || !view.hosts.is_empty()) {
            let mut hosts = std::mem::take(&mut view.hosts_scratch);
            hosts.clear();
            hosts.extend(
                images_cache
                    .images
                    .iter()
                    .filter(|i| matches!(i.host_kind, 1 | 2))
                    .map(|i| ObjId(i.host)),
            );
            for &host in hosts.symmetric_difference(&view.hosts) {
                if view.known.get(host).is_some() { view.known.note(host); }
            }
            view.hosts_scratch = std::mem::replace(&mut view.hosts, hosts);
            view.hosts_scratch.clear();
        }
        view.known.settle(self, mirror, mob, sight, &view.hosts);
        laps.mark("atoms");
        let mut screen_cache = std::mem::take(&mut view.screen_cache);
        screen_cache.refresh(self, client, mirror);
        let (screen_entries, screen_sig) = (&screen_cache.entries, screen_cache.sig);
        unsupported |= screen_cache.omitted;
        laps.mark("hud");
        let image_owners_sig = if images_cache.images.is_empty() {
            0
        } else if images_hit && visual_cache.initialized && visual_cache.vis_contents_rev == self.vis_contents_rev {
            visual_cache.image_owners_sig
        } else {
            let mut h = foldhash::fast::FixedState::default().build_hasher();
            let mut count = 0usize;
            for image in &images_cache.images {
                if visual::has_contents(self, image.id) {
                    image.id.hash(&mut h);
                    count += 1;
                }
            }
            count.hash(&mut h);
            h.finish()
        };
        let scene_empty = visual_cache.scene.is_empty()
            && screen_entries.iter().all(|&(.., has_visuals)| !has_visuals);
        let mut visual_hit = visual_cache.initialized
            && visual_cache.mirror_epoch == mirror.epoch
            && visual_cache.mirror_sweep_rev == mirror.sweep_rev
            && visual_cache.world_dims == (self.maxx, self.maxy)
            && visual_cache.owners_rev == view.known.owners_rev()
            && (scene_empty || visual_cache.on_map_rev == view.known.on_map_rev())
            && visual_cache.screen_sig == screen_sig
            && visual_cache.image_owners_sig == image_owners_sig;
        if visual_hit {
            let need_holds = visual_cache.vis_contents_rev != self.vis_contents_rev
                || (visual_cache.atom_del_epoch != self.atom_del_epoch
                    && !self
                        .deleted_atoms_since(visual_cache.atom_del_epoch)
                        .is_some_and(|mut ids| {
                            !ids.any(|id| visual_cache.watched_ids.contains(&id))
                        }));
            if need_holds {
                visual_hit = visual_cache.scene.holds(self);
            }
        }
        if visual_hit && !visual_cache.referenced_turfs.is_empty() {
            visual_hit = visual_cache.referenced_turfs.iter().all(|(turf, expected)| {
                let mut actual = visual::standing_on(self, *turf);
                expected.iter().all(|&(id, coords)| {
                    actual.next() == Some(id) && self.atom_var_coords(id) == coords
                }) && actual.next().is_none()
            });
        }
        let mut dirty_visual_extras: smallvec::SmallVec<[ObjId; 8]> = Default::default();
        if visual_hit && visual_cache.mirror_stale_rev != mirror.stale_rev {
            let mut candidate_extras: smallvec::SmallVec<[ObjId; 8]> = Default::default();
            {
                if let Some(dirty_iter) = mirror.dirty_ids_since(visual_cache.mirror_pass) {
                    for id in dirty_iter {
                        if (visual_cache.scene.children.contains_key(&id) || view.known.extra(id).is_some())
                            && !self.vis_contents_lists.contains_key(&id)
                            && self.obj(id).is_some_and(|o| matches!(o.vars.get_sym(sym::VIS_CONTENTS), Some(Value::List(_))))
                        {
                            visual_hit = false;
                            break;
                        }
                        if view.known.extra(id).is_some() {
                            candidate_extras.push(id);
                        }
                    }
                } else {
                    visual_hit = false;
                }
            }
            if visual_hit {
                for id in candidate_extras {
                    let had_children = visual_cache.scene.children.contains_key(&id);
                    match mirror.record(self, id) {
                        Some(record) if record.has_visuals == had_children => {
                            if view.known.get(id).is_none_or(|atom| atom.stamp != record.stamp) {
                                dirty_visual_extras.push(id);
                            }
                        }
                        _ => {
                            visual_hit = false;
                            break;
                        }
                    }
                }
            }
        }
        if visual_hit {
            if visual_cache.scene.truncated { unsupported |= TRUNCATED_LAYERS; }
            if !screen_cache.settled {
                let mut settled = true;
                for &(id, ..) in screen_entries {
                    if view.known.get(id).is_none_or(|atom| mirror.known(id).is_none_or(|r| r.stamp != atom.stamp)) {
                        view.known.note(id);
                        settled = false;
                    }
                }
                screen_cache.settled = settled;
            }
            if !dirty_visual_extras.is_empty() {
                dirty_visual_extras.sort_unstable_by_key(|id| id.0);
                dirty_visual_extras.dedup();
                for id in dirty_visual_extras {
                    view.known.note(id);
                }
            }
            visual_cache.on_map_rev = view.known.on_map_rev();
            visual_cache.mirror_stale_rev = mirror.stale_rev;
            visual_cache.mirror_pass = mirror.pass();
            visual_cache.vis_contents_rev = self.vis_contents_rev;
            visual_cache.atom_del_epoch = self.atom_del_epoch;
            visual_cache.image_owners_sig = image_owners_sig;
        } else {
            let mut extras = HashMap::with_capacity_and_hasher(
                screen_entries.len() + visual_cache.scene.children.len(),
                Default::default(),
            );
            let mut screen_order = Vec::with_capacity(screen_entries.len());
            for (id, screen_loc, _) in screen_entries {
                extras.insert(*id, known::Extra { screen_loc: Some(screen_loc.clone()), at: (0, 0, 0) });
                screen_order.push(*id);
            }
            let scene = visual::collect(self, &images_cache.images, mirror, &view.known, &mut extras);
            if scene.truncated { unsupported |= TRUNCATED_LAYERS; }
            view.known.replace_extras(mirror, extras, &screen_order);
            let referenced_turfs: Vec<(ObjId, Vec<(ObjId, (i32, i32, i32))>)> = if scene.referenced_turfs().is_empty() {
                Vec::new()
            } else {
                scene.referenced_turfs().iter().map(|&turf| {
                    let standing = visual::standing_on(self, turf).map(|id| (id, self.atom_var_coords(id))).collect();
                    (turf, standing)
                }).collect()
            };
            let mut watched_ids = crate::fast::HashSet::default();
            for (&owner, members) in &scene.children {
                watched_ids.insert(owner);
                for &(kind, raw_id) in members {
                    if matches!(kind, 2 | 3) {
                        watched_ids.insert(ObjId(raw_id));
                    }
                }
            }
            for (turf, standing) in &referenced_turfs {
                watched_ids.insert(*turf);
                for &(id, _) in standing {
                    watched_ids.insert(id);
                }
            }
            visual_cache = VisualCache {
                initialized: true,
                scene,
                mirror_epoch: mirror.epoch,
                mirror_sweep_rev: mirror.sweep_rev,
                mirror_stale_rev: mirror.stale_rev,
                mirror_pass: mirror.pass(),
                vis_contents_rev: self.vis_contents_rev,
                atom_del_epoch: self.atom_del_epoch,
                watched_ids,
                world_dims: (self.maxx, self.maxy),
                owners_rev: view.known.owners_rev(),
                on_map_rev: view.known.on_map_rev(),
                screen_sig,
                image_owners_sig,
                referenced_turfs,
                membership_valid: false,
                membership_wire_rev: 0,
                #[cfg(test)]
                collected: visual_cache.collected + 1,
            };
        }
        laps.mark("visual");
        let changed = view.known.take_changed(mob);
        if screen_cache.settled && changed.iter().any(|&id| screen_cache.has(id)) { screen_cache.settled = false; }
        let turf_area_rev = view.known.turf_area_rev();
        let areas_hit = view.cached_areas_valid
            && view.cached_areas_rev == turf_area_rev
            && view.turfs.as_ref().is_some_and(|t| t.window == window);
        let areas: smallvec::SmallVec<[ObjId; 8]> = if areas_hit {
            view.cached_areas.iter().copied().filter(|&area| mirror.record(self, area).is_some()).collect()
        } else {
            let mut fresh = view.known.active_areas(mob);
            fresh.retain(|&area| mirror.record(self, area).is_some());
            view.cached_areas.clear();
            view.cached_areas.extend_from_slice(&fresh);
            view.cached_areas_rev = turf_area_rev;
            view.cached_areas_valid = true;
            fresh.into_iter().collect()
        };
        for &id in changed.iter().chain(areas.iter()).filter(|&&id| id != mob) {
            if let Some(record) = mirror.known(id) { view.learn_verbs(self, id, record, sight, &mut frames); }
        }
        laps.mark("verbs");

        let mob_wire = view.wire.wire(mob);
        let seat = self.outermost(eye);
        let reference = if seat == mob { None } else {
            match self.obj(seat).map(|o| o.kind) {
                Some(Kind::Turf) => {
                    let [x, y, z] = center.map(|v| u64::from(v.saturating_sub(1)));
                    let cell = (z * u64::from(geometry.1) + y) * u64::from(geometry.0) + x;
                    u32::try_from(cell).ok().map(|id| (1, id))
                }
                Some(Kind::Mob) => Some((3, view.wire.wire(seat))),
                Some(kind) if kind.is_movable() => Some((2, view.wire.wire(seat))),
                _ => None,
            }
        };
        let perspective = self.obj(client).and_then(|o| o.vars.get_sym(sym::PERSPECTIVE))
            .and_then(Value::as_num).unwrap_or(0.0) as i32 as u8;
        let pixel = [sym::PIXEL_X, sym::PIXEL_Y, sym::PIXEL_W, sym::PIXEL_Z].map(|key| {
            self.obj(client).and_then(|o| o.vars.get_sym(key)).and_then(Value::as_num).unwrap_or(0.0)
        });
        let camera = {
            let body = if eye == mob { [center[0], center[1]] } else {
                self.coords(mob).map_or([0, 0], |(x, y, _)| [word(x), word(y)])
            };
            let (glide, movement) = native_motion(self, eye);
            let mode = match reference {
                Some((1, _)) => 4,
                _ if perspective & 2 != 0 => 0x21,
                _ => 3,
            };
            let drawn = if native_visibility(self, eye, sym::INVISIBILITY) == 0 { 0xff } else { !4 };
            let look = Look { mode, flags: native_flags(self, eye) & drawn, movement };
            Camera { body, center, reference, pixel: pixel.map(|v| v as i16), margins, glide: glide.to_bits(), look }
        };
        let senses = Senses::of(self, mob);
        let popup_menus_hidden = !self.popup_menus_enabled(client);
        let raw_pkg_text = match self.obj(client).and_then(|c| c.vars.get(&self.syms, "preload_rsc")) {
            Some(Value::Text(url)) => Some(url.flat()),
            _ => None,
        };
        let raw_pkg = raw_pkg_text.as_deref().unwrap_or("");
        let package_update: Option<String> = if view.resource_package.is_some()
            && view.resource_package_raw.as_deref() == Some(raw_pkg)
        {
            None
        } else {
            let validated = if raw_pkg.is_empty() {
                String::new()
            } else {
                validate_preload_rsc_url(raw_pkg)
            };
            if view.resource_package_raw.as_deref() != Some(raw_pkg) {
                view.resource_package_raw = Some(raw_pkg.to_owned());
            }
            if view.resource_package.as_deref() == Some(validated.as_str()) {
                None
            } else {
                Some(validated)
            }
        };
        let tick_ms = self.tick_ms(client);
        let client_mouse = self.obj(client).map_or((false, 0), |o| mirror.mouse_tracking(self, o.ty));
        let client_cursor = self.obj(client).and_then(|o| o.vars.get_sym(sym::MOUSE_POINTER_ICON)).cloned()
            .map_or(Cursor::Shape(0), |v| native_cursor(&self.icon_var_value(v)));
        // From here on the world is only read.
        let mirror: &Mirror = mirror;
        let resized = view.geometry != Some(geometry) || view.camera.map(|c| c.margins) != Some(margins);

        let perspective_changed = perspective != view.perspective;
        if perspective_changed
            || view.popup_menus_hidden != Some(popup_menus_hidden)
            || package_update.is_some()
        {
            let current_package = package_update
                .as_deref()
                .or(view.resource_package.as_deref())
                .unwrap_or("");
            let mut caps = self.native_client_caps_cached(mirror);
            let package_changed = match &view.resource_package {
                Some(_) => package_update.is_some(),
                None => self.native_compiled_resource_package() != current_package,
            };
            if perspective_changed
                || package_changed
                || view.popup_menus_hidden.unwrap_or(caps.hide_popup_menus) != popup_menus_hidden
            {
                caps.hide_popup_menus = popup_menus_hidden;
                let resource_count = self.ext.native_resources.as_ref().map_or(0, |resources| resources.len());
                frames.push((crate::byond_native::T_CLIENT_SETTINGS,
                             crate::byond_native::client_settings(resource_count, perspective, caps, current_package)));
            }
        }
        if view.tick_ms != Some(tick_ms) {
            frames.push((55, tick_ms.map(u32::to_le_bytes).concat()));
        }
        if view.mob != Some(mob) {
            frames.push((T_SINGLE_ID, encode_single_id(mob_wire)));
        }
        let mut dresser = Dresser {
            vm: self, icon_size: self.world_icon_size(), catalog: self.catalog_for(client),
            looks: &mut view.looks,
            encoder: LayerEncoder {
                root: &self.rsc_root, out: &self.clients[&client].out,
                resources: self.ext.native_resources.as_deref(), palette: &mut view.palette,
                frames: &mut frames, gen_slots: &mut view.gen_icon_slots,
                scratch: &mut view.encode_scratch, unsupported: 0,
            },
        };
        let client_key = mirror::hash_of(("client", client_mouse, &client_cursor, &view.client_verb_ids, dresser.icon_size));
        let client_app = || {
            let mut app = parse_appearance_with_defaults("{}", false, self.world_icon_size());
            app.layer = 0.0;
            (app.mouse_track, app.mouse_flags) = client_mouse;
            app.cursors.pointers[0] = client_cursor.clone();
            app
        };

        // Precompute keys for visible areas and private images so leaving/changing
        // `view.held_*` looks are released and retired BEFORE any new looks are dressed.
        let mut area_entries: smallvec::SmallVec<[(ObjId, u64); 8]> = smallvec::SmallVec::with_capacity(areas.len());
        for &id in &areas {
            let Some(record) = mirror.known(id) else { continue };
            let verbs: &[u16] = record.verbs_hash
                .and_then(|_| view.own_verbs.get(&id).map(|(_, ids)| ids))
                .or_else(|| view.type_verbs.get(&record.ty))
                .map_or(&[], |ids: &Rc<[u16]>| ids);
            area_entries.push((id, dresser.key(id, record, None, verbs)));
        }
        let has_any_anims = !self.ext.animations.is_empty() || !self.ext.chains.is_empty();
        // Image bindings (51/52/53) only depend on image/visual membership and wire IDs;
        // animated images are handled separately via `view.animated_images_cache`.
        let images_bindings_skip = images_hit
            && visual_hit
            && images_cache.bindings_valid
            && images_cache.all_settled
            && images_cache.bindings_wire_rev == view.wire.alloc_rev();
        let mut image_entries: smallvec::SmallVec<[(usize, ObjId, u64); 8]> = smallvec::SmallVec::new();
        if !images_bindings_skip {
            image_entries.reserve(images_cache.images.len());
            for (idx, image) in images_cache.images.iter().enumerate() {
                let Some(record) = mirror.known(image.id) else { continue };
                let key = mirror::hash_of(("image", record.key, image.invisibility, image.image_override, image.explicit_dir));
                image_entries.push((idx, image.id, key));
            }
        }

        // Release looks owned by the client, atoms, areas, or images leaving or changing
        // appearance in this view BEFORE dressing replacements so intra-view handoffs see
        // `strong_count == 1` and retire parent + child overlay IDs regardless of order.
        // Only looks whose holder is *leaving* this view eagerly retire `pins` before
        // dressing (changing movables may only have shifted pixel/step offsets while
        // keeping the exact same encoded appearance ID on DreamSeeker).
        let mut palette_dirty = false;
        let mut departing: smallvec::SmallVec<[std::rc::Weak<known::Look>; 8]> = Default::default();
        let mut depart_look = |old: Rc<known::Look>, palette: &mut AppearanceTable| {
            if Rc::strong_count(&old) == 1 {
                for &pin in &old.pins {
                    palette.retire(pin);
                }
            } else {
                departing.push(Rc::downgrade(&old));
            }
        };
        if let Some(old) = view.held_client.as_ref() {
            let keep = dresser.looks.get(&client_key).is_some_and(|cur| Rc::ptr_eq(cur, old));
            if !keep {
                view.held_client = None;
                palette_dirty = true;
            }
        }
        let mut changed_keys: smallvec::SmallVec<[Option<u64>; 16]> = smallvec::SmallVec::with_capacity(changed.len());
        for &id in &changed {
            let extra = view.known.extra(id);
            let on_map = view.known.on_map(id);
            let Some(record) = mirror.known(id).filter(|_| on_map || extra.is_some()) else {
                if let Some(old) = view.known.get_mut(id).and_then(|atom| atom.look.take()) {
                    palette_dirty = true;
                    depart_look(old, dresser.encoder.palette);
                }
                changed_keys.push(None);
                continue;
            };
            let screen_loc = extra.and_then(|extra| extra.screen_loc.as_ref());
            let verbs: &[u16] = if id == mob { &view.mob_verb_ids } else {
                record.verbs_hash
                    .and_then(|_| view.own_verbs.get(&id).map(|(_, ids)| ids))
                    .or_else(|| view.type_verbs.get(&record.ty))
                    .map_or(&[], |ids: &Rc<[u16]>| ids)
            };
            let key = dresser.key(id, record, screen_loc, verbs);
            let keep = view.known.get(id).and_then(|atom| atom.look.as_ref())
                .is_some_and(|old| dresser.looks.get(&key).is_some_and(|cur| Rc::ptr_eq(cur, old)));
            if !keep {
                if let Some(atom) = view.known.get_mut(id) {
                    if atom.look.take().is_some() {
                        palette_dirty = true;
                    }
                }
            }
            changed_keys.push(Some(key));
        }
        if !view.held_areas.is_empty() {
            let area_key_map: Option<HashMap<ObjId, u64>> = (area_entries.len() > 16)
                .then(|| area_entries.iter().copied().collect());
            let mut drop_areas: smallvec::SmallVec<[(ObjId, bool); 8]> = Default::default();
            for (&aid, old) in &view.held_areas {
                let new_key = match &area_key_map {
                    Some(map) => map.get(&aid).copied(),
                    None => area_entries.iter().find(|&&(id, _)| id == aid).map(|&(_, k)| k),
                };
                let keep = new_key.is_some_and(|k| dresser.looks.get(&k).is_some_and(|cur| Rc::ptr_eq(cur, old)));
                if !keep { drop_areas.push((aid, new_key.is_none())); }
            }
            for (aid, left) in drop_areas {
                if let Some(old) = view.held_areas.remove(&aid) {
                    palette_dirty = true;
                    if left { depart_look(old, dresser.encoder.palette); }
                }
            }
        }
        if !images_bindings_skip && !view.held_images.is_empty() {
            let image_key_map: Option<HashMap<ObjId, u64>> = (image_entries.len() > 16)
                .then(|| image_entries.iter().map(|&(_, id, k)| (id, k)).collect());
            let mut drop_images: smallvec::SmallVec<[(ObjId, bool); 8]> = Default::default();
            for (&img_id, old) in &view.held_images {
                let new_key = match &image_key_map {
                    Some(map) => map.get(&img_id).copied(),
                    None => image_entries.iter().find(|&&(_, id, _)| id == img_id).map(|&(_, _, k)| k),
                };
                let keep = new_key.is_some_and(|k| dresser.looks.get(&k).is_some_and(|cur| Rc::ptr_eq(cur, old)));
                if !keep { drop_images.push((img_id, new_key.is_none())); }
            }
            for (img_id, left) in drop_images {
                if let Some(old) = view.held_images.remove(&img_id) {
                    palette_dirty = true;
                    if left { depart_look(old, dresser.encoder.palette); }
                }
            }
        }
        for weak in departing {
            if let Some(look) = weak.upgrade() {
                if Rc::strong_count(&look) == 2 {
                    for &pin in &look.pins {
                        dresser.encoder.palette.retire(pin);
                    }
                }
            }
        }

        let client_look = if let Some(kept) = view.held_client.clone() {
            kept
        } else {
            let look = dresser.look(client_key, |encoder| encoder.appearance(&client_app(), "client", 0, &view.client_verb_ids));
            view.held_client = Some(look.clone());
            look
        };
        if view.client_app_id != Some(client_look.appearance) {
            let mut body = client_look.appearance.to_le_bytes().to_vec();
            body.extend([0; 8]);
            dresser.encoder.frames.push((56, body));
        }
        if resized {
            dresser.encoder.frames.push((T_VIEW_RESIZE, encode_view_resize(geometry.0, geometry.1, geometry.2, geometry.3, margins)));
        }
        // Zero is an appearance id on BYOND, so define the blank we use to
        // erase hidden turf cells. Allocated appearance IDs start at one.
        if view.geometry.is_none() {
            let blank = parse_appearance_with_defaults("{}", false, dresser.icon_size);
            dresser.encoder.frames.push((T_APPEARANCE, encode_appearance("", None, 0, &blank, &[], &Default::default())));
        }

        // A remote eye is a wire reference even when the eye has no sprite
        // or the player's perspective excludes its turf. Keep its position
        // bound to the blank appearance without adding a visible/clickable row.
        let default_step = ([0, 0], f32::from(dresser.icon_size.0).to_bits());
        let anchor = camera.reference.filter(|r| r.0 != 1).map(|(kind, _)| {
            let kind = if kind == 3 { T_MOB_POSITION } else { T_OBJ_POSITION };
            (seat, streams::Placed { kind, on_map: true, position: center, dir: 2, offset: [0; 4], step: default_step, appearance: 0 })
        });
        let mut moves = std::mem::take(&mut view.moves_scratch);
        moves.clear();
        if moves.capacity() < changed.len() {
            moves.reserve(changed.len());
        }
        let mut attachments = None;
        for (&id, key_opt) in changed.iter().zip(changed_keys) {
            let known = &mut view.known;
            let Some(key) = key_opt else {
                known.animated.remove(&id);
                if let Some(turf) = self.obj(id).filter(|o| o.kind == Kind::Turf) { known.set_turf(turf.xyz, 0); }
                let old = known.get(id).and_then(|atom| atom.placed);
                if old.is_some() { moves.push((id, old, None)); }
                if !view.particles.is_empty()
                    && (view.particles.contains_key(&(T_OBJ_POSITION, id))
                        || view.particles.contains_key(&(T_MOB_POSITION, id)))
                {
                    let map = attachments.get_or_insert_with(|| view.particles.clone());
                    map.remove(&(T_OBJ_POSITION, id));
                    map.remove(&(T_MOB_POSITION, id));
                }
                known.remove(id);
                continue;
            };
            let on_map = known.on_map(id);
            let record = mirror.known(id).unwrap();
            let look = match known.get(id).and_then(|atom| atom.look.clone()) {
                Some(kept) => kept,
                None => {
                    let screen_loc = known.extra(id).and_then(|extra| extra.screen_loc.as_ref());
                    let verbs: &[u16] = if id == mob { &view.mob_verb_ids } else {
                        record.verbs_hash
                            .and_then(|_| view.own_verbs.get(&id).map(|(_, ids)| ids))
                            .or_else(|| view.type_verbs.get(&record.ty))
                            .map_or(&[], |ids: &Rc<[u16]>| ids)
                    };
                    dresser.dress_with_key(id, key, record, screen_loc, verbs)
                }
            };
            if look.unsupported & OMIT_RESOURCES != 0 { known.unsettled.insert(id); }
            known.set_look(id, record.stamp, Some(look.clone()));
            if record.animated { known.animated.insert(id); } else { known.animated.remove(&id); }
            if record.kind == Kind::Turf {
                if on_map {
                    known.set_turf(self.atom_var_coords(id), look.appearance);
                } else {
                    known.set_turf(self.atom_var_coords(id), 0);
                }
                continue;
            }
            let at = if on_map {
                self.coords(id).unwrap_or_default()
            } else {
                known.extra(id).map_or((0, 0, 0), |extra| extra.at)
            };
            let kind = if record.kind == Kind::Mob { T_MOB_POSITION } else { T_OBJ_POSITION };
            let new = streams::Placed {
                kind, on_map: at.0 != 0, position: if at.0 != 0 { [word(at.0), word(at.1), word(at.2)] } else { [0; 3] },
                dir: look.dir, offset: record.offset, step: record.step, appearance: look.appearance,
            };
            let old = known.get_mut(id).and_then(|atom| atom.placed.replace(new));
            view.wire.wire(id);
            if old != Some(new) { moves.push((id, old, Some(new))); }
            if record.has_particles || view.particles.contains_key(&(kind, id)) {
                let particles = if record.has_particles {
                    record.parsed(self, id).app.particles.as_ref()
                } else {
                    None
                };
                if particles.is_some() || view.particles.contains_key(&(kind, id)) {
                    let attachments = attachments.get_or_insert_with(|| view.particles.clone());
                    attachments.remove(&(kind, id));
                    if let Some(particles) = particles {
                        match particles::definition(particles, |path| dresser.encoder.slot(path)) {
                            Some((body, partial)) => {
                                if partial { dresser.encoder.unsupported |= OMIT_PARTICLES; known.unsettled.insert(id); }
                                attachments.insert((kind, id), body);
                            }
                            None => { dresser.encoder.unsupported |= OMIT_PARTICLES; known.unsettled.insert(id); }
                        }
                    }
                }
            }
        }
        // The camera's own binding changes hands with the seat and follows every step.
        let seats = [view.anchor.filter(|old| anchor.is_none_or(|(seat, _)| seat != *old)), anchor.map(|(seat, _)| seat)];
        for id in seats.into_iter().flatten() {
            if view.known.is_drawn(id) { continue; }
            let new = anchor.filter(|(seat, _)| *seat == id).map(|(_, placed)| placed);
            let old = match new {
                Some(new) => { view.known.note(id); view.known.get_mut(id).and_then(|atom| atom.placed.replace(new)) }
                None => { let old = view.known.get(id).and_then(|atom| atom.placed); if old.is_some() { view.known.remove(id); } old }
            };
            let old = moves.iter().position(|(moved, ..)| *moved == id).map_or(old, |at| moves.swap_remove(at).1);
            if old != new { moves.push((id, old, new)); }
        }
        view.anchor = anchor.map(|(seat, _)| seat);
        laps.mark("encode");

        let mut anim_current = std::mem::take(&mut view.sent_anims_scratch);
        anim_current.clear();
        let mut anim_bodies = std::mem::take(&mut view.anim_bodies_scratch);
        anim_bodies.clear();
        let mut animations = animation::Updates {
            previous: std::mem::take(&mut view.sent_anims),
            current: anim_current,
            bodies: anim_bodies,
            // At the next tick's time a one-tick animation would already be over.
            now: self.caches.view_time.unwrap_or(self.time),
        };
        if has_any_anims {
            if let Some(chains) = animation::chains(self, client) {
                let source = mirror::hash_of((animation::fingerprint_of(self, client), client_key, pixel.map(f32::to_bits)));
                let subject = animation::Subject { id: client, target: CLIENT_TARGET, serial: 0, source };
                if let Some(source) = animations.keep_if_unchanged(&subject, chains) {
                    let mut app = client_app();
                    [app.pixel_x, app.pixel_y, app.pixel_w, app.pixel_z] = pixel;
                    let subject = animation::Subject { source, ..subject };
                    animations.track_resolved(&mut dresser.encoder, subject, chains, &app, "client", 0, &view.client_verb_ids);
                }
            }
        }
        let mut area_apps: smallvec::SmallVec<[(u32, u32); 8]> = smallvec::SmallVec::with_capacity(area_entries.len());
        for &(id, key) in &area_entries {
            let look = if let Some(kept) = view.held_areas.get(&id) {
                kept.clone()
            } else {
                let Some(record) = mirror.known(id) else { continue };
                let verbs: &[u16] = record.verbs_hash
                    .and_then(|_| view.own_verbs.get(&id).map(|(_, ids)| ids))
                    .or_else(|| view.type_verbs.get(&record.ty))
                    .map_or(&[], |ids: &Rc<[u16]>| ids);
                let look = dresser.dress_with_key(id, key, record, None, verbs);
                view.held_areas.insert(id, look.clone());
                look
            };
            area_apps.push((id.0, look.appearance));
        }
        if has_any_anims {
            for id in view.known.animated.iter().copied().chain(area_entries.iter().map(|&(id, _)| id)) {
                let Some(chains) = animation::chains(self, id) else { continue };
                let source = animation::fingerprint_of(self, id);
                let Some(record) = mirror.known(id) else { continue };
                let extra = view.known.extra(id);
                let screen_loc = extra.and_then(|extra| extra.screen_loc.as_ref());
                let target = match record.kind {
                    Kind::Turf => visual::turf_reference(self, self.atom_var_coords(id)).map(|id| (1, id)),
                    Kind::Mob => Some((3, view.wire.wire(id))),
                    Kind::Area => Some((4, id.0)),
                    _ => Some((2, view.wire.wire(id))),
                };
                let Some(target) = target else { continue };
                let serial = if record.kind.is_movable() { view.wire.serial(target.1) } else { 0 };
                let verbs: &[u16] = if id == mob { &view.mob_verb_ids } else {
                    record.verbs_hash
                        .and_then(|_| view.own_verbs.get(&id).map(|(_, ids)| ids))
                        .or_else(|| view.type_verbs.get(&record.ty))
                        .map_or(&[], |ids: &Rc<[u16]>| ids)
                };
                let source = mirror::hash_of((source, dresser.key(id, record, screen_loc, verbs), record.offset));
                let subject = animation::Subject { id, target, serial, source };
                if let Some(source) = animations.keep_if_unchanged(&subject, chains) {
                    palette_dirty = true;
                    let parsed = record.parsed(self, id);
                    let name = dresser.catalog.map_or_else(|| std::borrow::Cow::Borrowed(parsed.name.as_str()), |catalog| self.view_name(id, Some(catalog)));
                    let mut app = on_screen(&parsed.app, screen_loc);
                    if record.kind.is_movable() {
                        if let Some([x, y, w, z]) = native_raw_pixel_offsets(self, id) {
                            if x != 0.0 || y != 0.0 || w != 0.0 || z != 0.0 {
                                let a = app.to_mut();
                                (a.pixel_x, a.pixel_y, a.pixel_w, a.pixel_z) = (x, y, w, z);
                            }
                        }
                    }
                    let subject = animation::Subject { source, ..subject };
                    animations.track_resolved(&mut dresser.encoder, subject, chains, &app, &name, parsed.flags, verbs);
                }
            }
        }
        laps.mark("anim");

        let mut image_edits = std::mem::take(&mut view.image_edits_scratch);
        image_edits.clear();
        if !images_bindings_skip {
            view.animated_images_cache.clear();
            let mut bindings = std::mem::take(&mut view.image_bindings_scratch);
            bindings.clear();
            if bindings.capacity() < image_entries.len() {
                bindings.reserve(image_entries.len());
            }
            let mut all_images_settled = true;
            for &(idx, img_id, key) in &image_entries {
                let image = &images_cache.images[idx];
                let Some(record) = mirror.known(img_id) else { continue };
                let look = if let Some(kept) = view.held_images.get(&img_id) {
                    kept.clone()
                } else {
                    let look = dresser.look(key, |encoder| {
                        let base_app = record.parsed_image(self, img_id);
                        encoder.appearance_with_overrides(
                            base_app,
                            "",
                            4,
                            &[],
                            EncodeOverrides {
                                invisibility: Some(image.invisibility),
                                image_override: Some(image.image_override),
                                explicit_layer_dir: Some(image.explicit_dir),
                                ..EncodeOverrides::default()
                            },
                        )
                    });
                    view.held_images.insert(img_id, look.clone());
                    look
                };
                if look.unsupported & OMIT_RESOURCES != 0 {
                    all_images_settled = false;
                }
                if has_any_anims && animation::chains(self, img_id).is_some() {
                    view.animated_images_cache.push((idx, img_id, key));
                }
                let host = match image.host_kind {
                    1 | 2 => view.wire.wire(ObjId(image.host)),
                    _ => image.host,
                };
                let members = visual_cache.scene.children.get(&img_id).map_or_else(Vec::new, |m| visual::wire_members(m, &mut view.wire));
                bindings.push((img_id, images::Binding { appearance: look.appearance, host_kind: image.host_kind, host, members }));
            }
            view.images.update(&bindings, &mut image_edits);
            bindings.clear();
            view.image_bindings_scratch = bindings;
            images_cache.all_settled = all_images_settled;
            images_cache.has_animated = !view.animated_images_cache.is_empty();
            images_cache.bindings_valid = all_images_settled;
            images_cache.bindings_wire_rev = view.wire.alloc_rev();
        }
        if has_any_anims && images_cache.has_animated {
            for &(idx, id, key) in &view.animated_images_cache {
                let (Some(handle), Some(chains)) = (view.images.handle(id), animation::chains(self, id)) else { continue };
                let subject = animation::Subject { id, target: (13, handle), serial: 0, source: mirror::hash_of((animation::fingerprint_of(self, id), key)) };
                if let Some(source) = animations.keep_if_unchanged(&subject, chains) {
                    palette_dirty = true;
                    let Some(record) = mirror.known(id) else { continue };
                    let image = &images_cache.images[idx];
                    let mut app = (**record.parsed_image(self, id)).clone();
                    app.invisibility = image.invisibility;
                    app.image_override = image.image_override;
                    app.explicit_layer_dir = image.explicit_dir;
                    let subject = animation::Subject { source, ..subject };
                    animations.track_resolved(&mut dresser.encoder, subject, chains, &app, "", 4, &[]);
                }
            }
        }
        unsupported |= dresser.encoder.unsupported;
        laps.mark("images");

        let screen_hit = view.screen_valid
            && view.screen_sig == screen_sig
            && view.screen_wire_rev == view.wire.alloc_rev()
            && changed.is_empty();
        let new_screen = if screen_hit {
            None
        } else {
            let screen_order: smallvec::SmallVec<[ObjId; 32]> = screen_entries.iter().map(|&(id, ..)| id).collect();
            let screen = hud::members(&screen_order, &view.known, &mut view.wire);
            hud::update(&view.screen, &screen, &mut frames);
            Some(screen)
        };
        let areas_changed = match view.turfs.as_ref() {
            Some(old) => {
                old.area_apps.len() != area_apps.len()
                    || area_apps.iter().any(|&(aid, app)| old.area_apps.get(&aid) != Some(&app))
            }
            None => true,
        };
        let need_cells = resized
            || view.known.grid_dirty()
            || areas_changed
            || view.turfs.as_ref().is_none_or(|t| t.window != window);
        let new_turfs = if need_cells {
            let len = window.len();
            let mut cells = match view.turfs_scratch.take() {
                Some(mut reused) => {
                    reused.window = window;
                    reused.turfs.resize(len, 0);
                    reused.areas.resize(len, 0);
                    reused.area_apps.clear();
                    reused
                }
                None => grid_window::Cells::new(window),
            };
            for (at, (turf, area)) in view.known.grid().enumerate() { (cells.turfs[at], cells.areas[at]) = (turf, area); }
            for &(aid, app) in &area_apps {
                cells.area_apps.insert(aid, app);
            }
            let sent_turfs = view.turfs.as_ref().filter(|_| !resized);
            grid_window::update(sent_turfs, &cells, [geometry.0, geometry.1], &mut frames);
            Some(cells)
        } else {
            None
        };
        let images_changed = !image_edits.is_empty();
        frames.append(&mut image_edits);
        view.image_edits_scratch = image_edits;
        let previous_camera = view.camera.filter(|_| view.geometry == Some(geometry) && view.mob == Some(mob));
        // A transferred mob or resized view may reuse an already scrolled client.
        let rebind = previous_camera.is_none() && view.geometry.is_some();
        let offsets = scroll_delta(camera, previous_camera, [geometry.2, geometry.3], rebind);
        let previous_senses = previous_camera.map(|_| view.senses);
        let mut objects = streams::Stream::new(T_OBJ_POSITION, encode_object_scroll(offsets))
            .with_default_step_size(default_step.1);
        let mut mobs = streams::Stream::new(T_MOB_POSITION,
            encode_camera(camera, previous_camera, [geometry.0, geometry.1], offsets, senses, previous_senses))
            .with_default_step_size(default_step.1);
        laps.mark("grid");
        let anims_dropped = !animations.previous.is_empty();
        animations.finish(|id, (kind, reference)| match kind {
            2 | 3 => view.known.is_placed(id),
            13 => view.images.handle(id) == Some(reference),
            _ => true,
        });
        for (id, old, new) in &moves {
            let Some(old) = old.filter(|old| new.is_none_or(|new| new.kind != old.kind)) else { continue };
            let wire = view.wire.wire(*id);
            let stream = if old.kind == T_MOB_POSITION { &mut mobs } else { &mut objects };
            stream.remove(wire, view.wire.serial(wire));
        }
        for (id, next) in view.known.relink(self, &moves, mob) {
            let Some(placed) = view.known.get(id).and_then(|atom| atom.placed) else { continue };
            let (wire, next) = (view.wire.wire(id), next.map(|next| view.wire.wire(next)));
            let stream = if placed.kind == T_MOB_POSITION { &mut mobs } else { &mut objects };
            stream.link(wire, view.wire.serial(wire), next);
        }
        for (id, old, new) in &moves {
            let Some(new) = new else { continue };
            let wire = view.wire.wire(*id);
            let stream = if new.kind == T_MOB_POSITION { &mut mobs } else { &mut objects };
            stream.place(wire, view.wire.serial(wire), old.as_ref().filter(|old| old.kind == new.kind), new);
        }
        view.mob_bound &= view.mob == Some(mob);
        if let Some(own) = view.known.get(mob).and_then(|atom| atom.placed).filter(|_| !view.mob_bound) {
            let mut binding = mob_wire.to_le_bytes().to_vec();
            push_u32(&mut binding, own.appearance);
            binding.push(0);
            frames.push((9, binding));
            view.mob_bound = true;
        }
        let placed = |id| view.known.is_placed(id);
        let membership_hit = visual_hit
            && visual_cache.membership_valid
            && visual_cache.membership_wire_rev == view.wire.alloc_rev()
            && !changed.iter().any(|&id| visual_cache.scene.has_owner(id));
        let mut turf_visuals = visual::TurfVisuals::default();
        let new_visual = if membership_hit {
            None
        } else {
            let visual = visual_cache.scene.membership(self, &view.known, &mut view.wire);
            visual::update(&view.visual, &visual, |wire| view.wire.obj(wire).is_some_and(placed), &mut objects, &mut mobs, &mut turf_visuals);
            Some(visual)
        };
        if let Some(attachments) = attachments {
            particles::update(&view.particles, &attachments, placed, &view.wire, &mut objects, &mut mobs);
            view.particles = attachments;
        }
        // DD completes private image changes with both messages, empty or not, and a resize with an object one.
        objects.finish(images_changed || resized, &mut frames);
        mobs.finish(images_changed, &mut frames);
        turf_visuals.finish(&mut frames);
        frames.extend(animations.bodies.drain(..).map(|body| (crate::byond_media::ANIMATE, body)));
        laps.mark("movables");

        moves.clear();
        view.moves_scratch = moves;
        animations.previous.clear();
        view.sent_anims_scratch = animations.previous;
        view.anim_bodies_scratch = animations.bodies;
        view.sent_anims = animations.current;
        if let Some(visual) = new_visual {
            view.visual = visual;
            visual_cache.membership_valid = true;
            visual_cache.membership_wire_rev = view.wire.alloc_rev();
        }
        view.perspective = perspective;
        view.popup_menus_hidden = Some(popup_menus_hidden);
        view.senses = senses;
        if let Some(pkg) = package_update {
            view.resource_package = Some(pkg);
        }
        view.geometry = Some(geometry);
        view.mob = Some(mob);
        view.camera = Some(camera);
        if let Some(cells) = new_turfs {
            view.turfs_scratch = view.turfs.replace(cells);
        }
        view.client_app_id = Some(client_look.appearance);
        view.tick_ms = Some(tick_ms);
        if let Some(screen) = new_screen {
            view.screen = screen;
            view.screen_valid = true;
            view.screen_sig = screen_sig;
            view.screen_wire_rev = view.wire.alloc_rev();
        }
        view.images_cache = images_cache;
        view.screen_cache = screen_cache;
        view.visual_cache = visual_cache;
        let palette_retired = std::mem::take(&mut view.palette.retired_this_view);
        if !frames.is_empty() || palette_retired {
            view.finish(sweep, palette_dirty || palette_retired || anims_dropped);
        }
        for &(bit, text) in REPORT_TEXT {
            if unsupported & bit != 0 && view.reported & bit == 0 {
                view.reported |= bit;
                crate::interp::emit_world_log_sink(&self.log_sink, &format!("native map: {text}"));
            }
        }
        laps.mark("store");
        Some(frames)
    }

    /// What input of this client may name: everything it was shown that its eye can also see.
    pub(super) fn native_view_ids(&self, client: ObjId) -> Rc<crate::fast::HashSet<ObjId>> {
        let Some(view) = self.clients.get(&client).and_then(|c| c.native.as_ref()) else { return Default::default() };
        view.reach.get_or_init(|| {
            let mut ids = crate::fast::HashSet::default();
            let Some(mob) = view.mob else { return Rc::new(ids) };
            for id in self.client_map(client).into_iter().flat_map(|map| map.atoms).filter(|&id| view.known.on_map(id)) {
                let area = self.obj(id).filter(|o| o.kind == Kind::Turf && self.visible_to(mob, id)).and_then(|o| o.loc);
                ids.extend(area);
                ids.insert(id);
            }
            ids.extend(view.known.extras().filter(|(_, extra)| extra.screen_loc.is_some()).map(|(id, _)| id));
            let mut owners: Vec<ObjId> = ids.iter().copied().chain(view.images.ids()).filter(|&id| visual::has_contents(self, id)).collect();
            while let Some(owner) = owners.pop() {
                for (id, _) in visual::children(self, owner) {
                    let turf = self.obj(id).filter(|o| o.kind == Kind::Turf).map(|_| id);
                    for id in std::iter::once(id).chain(turf.into_iter().flat_map(|turf| visual::standing_on(self, turf))) {
                        if view.known.is_drawn(id) && ids.insert(id) && visual::has_contents(self, id) { owners.push(id); }
                    }
                }
            }
            // Hidden HUD members keep their wire bindings, but cannot receive input.
            ids.retain(|&id| {
                let invisibility = native_visibility(self, id, sym::INVISIBILITY);
                invisibility < 101 && invisibility <= view.senses.see_invisible
            });
            Rc::new(ids)
        }).clone()
    }
}

/// Cached `vis_contents` scene and membership state so idle ticks skip
/// rebuilding and dropping `visual::Scene` and `visual::Membership`.
#[derive(Default)]
struct VisualCache {
    initialized: bool,
    scene: visual::Scene,
    mirror_epoch: u32,
    mirror_sweep_rev: u64,
    mirror_stale_rev: u64,
    mirror_pass: u32,
    vis_contents_rev: u64,
    atom_del_epoch: u64,
    watched_ids: crate::fast::HashSet<ObjId>,
    world_dims: (i32, i32),
    owners_rev: u64,
    on_map_rev: u64,
    screen_sig: u64,
    image_owners_sig: u64,
    referenced_turfs: Vec<(ObjId, Vec<(ObjId, (i32, i32, i32))>)>,
    membership_valid: bool,
    membership_wire_rev: u64,
    #[cfg(test)]
    collected: u32,
}

/// Whose eyes the rows are for. Any change means going over all of them again.
#[derive(Clone, Copy, PartialEq)]
struct Viewer {
    mob: ObjId,
    sight: u32,
    catalog: Option<std::num::NonZeroU64>,
    epoch: u32,
}

/// Views between two rounds of freeing ids nothing uses any more.
const SWEEP_EVERY: u32 = if cfg!(test) { 1 } else { 4 };

impl NativeView {
    fn sweep_due(&self, client: ObjId) -> bool {
        self.known.view().wrapping_add(client.0) % SWEEP_EVERY == 0
    }

    /// The world's types have changed.
    fn forget_types(&mut self) {
        self.looks.clear();
        self.own_verbs.clear();
        self.cached_areas_valid = false;
        self.animated_images_cache.clear();
        self.mob_verbs = None;
        self.client_verbs = None;
        self.visual_cache = VisualCache::default();
        self.images_cache = images::ImagesCache::default();
        self.screen_valid = false;
    }

    fn finish(&mut self, sweep: bool, sweep_palette: bool) {
        // DreamSeeker drops an appearance as soon as nothing it shows has it, so it has to be defined anew to come back.
        // When no Look or sent_anims entry was dropped/replaced and nothing retired, the live pin set is unchanged.
        if sweep_palette || sweep {
            self.looks.retain(|_, look| Rc::strong_count(look) > 1);
            let looks = self
                .looks
                .values()
                .chain(self.held_client.iter())
                .chain(self.held_areas.values())
                .chain(self.held_images.values())
                .chain(self.known.atoms().filter_map(|(_, atom)| atom.look.as_ref()));
            let pins = looks
                .flat_map(|look| look.pins.iter().copied())
                .chain(self.sent_anims.values().flat_map(|entry| entry.pins.iter().copied()));
            self.palette.sweep_live(pins);
        }
        if sweep {
            for (id, atom) in self.known.atoms() {
                if atom.placed.is_some() { self.wire.wire(id); }
            }
            for (owner, (_, members)) in &self.visual {
                if let visual::Owner::Entity(_, wire, _) = *owner {
                    self.wire.mark_used(wire);
                }
                for &(kind, wire) in members {
                    if matches!(kind, 2 | 3) {
                        self.wire.mark_used(wire);
                    }
                }
            }
            self.images.mark_wire_used(&mut self.wire);
            self.own_verbs.retain(|&id, _| {
                self.known.get(id).is_some() || self.held_areas.contains_key(&id)
            });
        }
        self.wire.finish_view(sweep);
    }

    fn intern_verb(&mut self, verb: NativeVerb, frames: &mut Vec<(u16, Vec<u8>)>) -> Option<u16> {
        if let Some(&id) = self.verb_ids.get(&verb) { return Some(id); }
        let id = FIRST_VERB.checked_add(u16::try_from(self.verbs.len()).ok()?)?;
        frames.push((17, verb.definition(id, self.lists.len())));
        self.lists.extend(verb.list_arguments().map(|arg| (id, arg)));
        self.verb_ids.insert(verb.clone(), id);
        self.verbs.push(verb);
        Some(id)
    }

    /// True when the verbs of the mob are not what they were.
    fn refresh_own_verbs(&mut self, vm: &Vm, mob: ObjId, client: ObjId, frames: &mut Vec<(u16, Vec<u8>)>) -> bool {
        let mob_verbs = Some((mob, mirror::verb_list_hash(vm, mob)));
        let changed = self.mob_verbs != mob_verbs;
        if changed {
            self.mob_verbs = mob_verbs;
            self.mob_verb_ids = vm.build_native_verbs(mob).into_iter().filter_map(|verb| self.intern_verb(verb, frames)).collect();
        }
        let client_verbs = Some(mirror::verb_list_hash(vm, client));
        if self.client_verbs != client_verbs {
            self.client_verbs = client_verbs;
            self.client_verb_ids = vm.build_native_verbs(client).into_iter().filter_map(|verb| self.intern_verb(verb, frames)).collect();
        }
        changed
    }

    /// Makes sure the client has the verbs `id` advertises, cached by type or `(id, verbs_hash)`.
    fn learn_verbs(
        &mut self, vm: &Vm, id: ObjId, record: &mirror::Record, sight: f32,
        frames: &mut Vec<(u16, Vec<u8>)>,
    ) {
        match record.verbs_hash {
            Some(hash) => {
                if self.own_verbs.get(&id).is_some_and(|&(prev, _)| prev == hash) {
                    return;
                }
                let ids: Rc<[u16]> = vm.advertised_verbs(id, sight).into_iter()
                    .filter_map(|(proc, owner)| self.intern_verb(vm.native_verb(proc, owner, record.kind)?, frames))
                    .collect();
                self.own_verbs.insert(id, (hash, ids));
            }
            None => {
                if self.type_verbs.contains_key(&record.ty) {
                    return;
                }
                let ids: Rc<[u16]> = vm.advertised_verbs(id, sight).into_iter()
                    .filter_map(|(proc, owner)| self.intern_verb(vm.native_verb(proc, owner, record.kind)?, frames))
                    .collect();
                self.type_verbs.insert(record.ty, ids);
            }
        }
    }
}

/// Turns looks everybody shares into appearances of one client.
struct Dresser<'a> {
    vm: &'a Vm,
    icon_size: (u16, u16),
    catalog: Option<&'a crate::i18n::Catalog>,
    looks: &'a mut HashMap<u64, Rc<known::Look>>,
    encoder: LayerEncoder<'a>,
}

impl Dresser<'_> {
    fn dress_with_key(&mut self, id: ObjId, key: u64, record: &mirror::Record, screen_loc: Option<&mirror::ScreenLoc>, verbs: &[u16]) -> Rc<known::Look> {
        let vm = self.vm;
        let catalog = self.catalog;
        self.look_with(key, |encoder| {
            let parsed = record.parsed(vm, id);
            let dir = parsed.app.dir;
            let (in_screen, loc_override) = match screen_loc {
                Some(mirror::ScreenLoc::At(loc)) => (true, Some(loc.as_ref())),
                Some(_) => (true, None),
                None => (false, None),
            };
            let ov = EncodeOverrides {
                screen_loc: loc_override,
                in_screen,
                // DreamSeeker ignores a movable's offsets in its appearance.
                zero_pixels: record.kind.is_movable(),
                ..EncodeOverrides::default()
            };
            let name = catalog.map_or_else(|| parsed.name.as_str().into(), |catalog| vm.view_name(id, Some(catalog)));
            (encoder.appearance_with_overrides(&parsed.app, &name, parsed.flags, verbs, ov), dir)
        })
    }

    fn key(&self, id: ObjId, record: &mirror::Record, screen_loc: Option<&mirror::ScreenLoc>, verbs: &[u16]) -> u64 {
        mirror::hash_of((record.key, verbs, screen_loc, self.catalog.map(|catalog| self.vm.view_name(id, Some(catalog)))))
    }

    fn look(&mut self, key: u64, encode: impl FnOnce(&mut LayerEncoder) -> u32) -> Rc<known::Look> {
        self.look_with(key, |encoder| (encode(encoder), 2))
    }

    fn look_with(&mut self, key: u64, encode: impl FnOnce(&mut LayerEncoder) -> (u32, u8)) -> Rc<known::Look> {
        if let Some(look) = self.looks.get(&key) {
            if Rc::strong_count(look) > 1 {
                return look.clone();
            }
            let old = self.looks.remove(&key).unwrap();
            for &pin in &old.pins {
                self.encoder.palette.retire(pin);
            }
        }
        let before = std::mem::take(&mut self.encoder.unsupported);
        self.encoder.palette.recording = Some(Default::default());
        let (appearance, dir) = encode(&mut self.encoder);
        let pins = self.encoder.palette.recording.take().unwrap();
        let unsupported = std::mem::replace(&mut self.encoder.unsupported, before);
        self.encoder.unsupported |= unsupported;
        let look = Rc::new(known::Look { appearance, dir, unsupported, pins });
        if unsupported & OMIT_RESOURCES == 0 { self.looks.insert(key, look.clone()); }
        look
    }
}

/// A member of `client.screen` carries its place in its appearance.
fn on_screen<'a>(app: &'a NativeAppearance, screen_loc: Option<&mirror::ScreenLoc>) -> std::borrow::Cow<'a, NativeAppearance> {
    let Some(screen_loc) = screen_loc else { return std::borrow::Cow::Borrowed(app) };
    let mut app = app.clone();
    if let mirror::ScreenLoc::At(loc) = screen_loc { app.screen_loc = loc.to_string(); }
    app.in_screen = true;
    std::borrow::Cow::Owned(app)
}

/// Where the time of one view went, for DMRUN_NATIVE_VIEW_STATS.
pub(super) struct Laps {
    last: Option<Instant>,
    spent: Vec<(&'static str, u128)>,
}

impl Laps {
    fn new(started: Option<Instant>) -> Self {
        Self { last: started, spent: Vec::new() }
    }

    fn mark(&mut self, name: &'static str) {
        let Some(last) = &mut self.last else { return };
        let now = Instant::now();
        self.spent.push((name, now.duration_since(*last).as_micros()));
        *last = now;
    }

    fn total(&self) -> Option<u128> {
        self.last.map(|_| self.spent.iter().map(|(_, us)| us).sum())
    }
}

impl std::fmt::Display for Laps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.spent.iter().try_for_each(|(name, us)| write!(f, " {name}={us}"))
    }
}

/// The movable's glide_size and its animate_movement as the appearance flag bits stock sends.
fn native_motion(vm: &Vm, id: ObjId) -> (f32, u8) {
    let Some(obj) = vm.obj(id).filter(|o| o.kind.is_movable()) else { return (0.0, 0) };
    let num = |key| obj.vars.get_sym(key).and_then(Value::as_num);
    let glide = num(sym::GLIDE_SIZE).filter(|g| g.is_finite() && *g > 0.0).unwrap_or(0.0);
    let movement = match num(sym::ANIMATE_MOVEMENT).filter(|n| n.is_finite()).map(|n| n as i32) {
        Some(0) => 0xc4,
        Some(2) => 0x40,
        Some(3) => 0x80,
        _ => 0,
    };
    (glide, movement)
}

fn native_cursors(vm: &Vm, id: ObjId) -> Cursors {
    let mut cursors = Cursors::default();
    let Some(obj) = vm.obj(id) else { return cursors };
    let keys = [sym::MOUSE_OVER_POINTER, sym::MOUSE_DRAG_POINTER, sym::MOUSE_DROP_POINTER];
    for (cursor, key) in cursors.pointers.iter_mut().zip(keys) {
        if let Some(value) = obj.vars.get_sym(key) {
            *cursor = native_cursor(value);
        }
    }
    cursors.drop_zone = obj.vars.get_sym(sym::MOUSE_DROP_ZONE).is_some_and(Value::truthy);
    cursors
}

fn native_cursor(value: &Value) -> Cursor {
    match value {
        Value::Num(n) => Cursor::Shape(Some(*n as u8).filter(|&n| n != CURSOR_PICTURE).unwrap_or(0)),
        Value::Resource(path) => Cursor::Picture { icon: Some(path.normalized().as_ref().to_owned()), state: String::new() },
        Value::Text(state) => Cursor::Picture { icon: None, state: state.flat().to_string() },
        _ => Cursor::Shape(0),
    }
}

fn word(v: i32) -> u16 {
    v.clamp(0, u16::MAX as i32) as u16
}

fn verb_source_range(scope: super::context_menu::Scope) -> [u8; 2] {
    use super::context_menu::Scope;
    match scope {
        Scope::World | Scope::Nearby { .. } => wire_range(scope),
        _ => [0xff, 0],
    }
}

/// DreamSeeker builds popup menus from the argument's type mask and range.
fn native_argument(param: &dm::ast::Parameter) -> (u32, [u8; 2]) {
    use super::context_menu::Scope;
    use dm::ast::InputType;
    let scope = param.in_list.as_deref().map(|e| Scope::parse(e, dm::ast::SettingMode::In));
    let tail = scope.map_or([0x7d, 1], wire_range);
    let mask = param.input_type.map(InputType::bits)
        .or_else(|| declared_atom_mask(&param.var_type.type_path))
        .unwrap_or(match scope {
            None => InputType::TEXT.bits(),
            Some(Scope::World | Scope::Nearby { .. }) => InputType::ATOM.bits(),
            Some(_) => 0,
        });
    (mask, tail)
}

fn wire_range(scope: super::context_menu::Scope) -> [u8; 2] {
    use super::context_menu::Scope;
    match scope {
        Scope::World => [0x7f, 0x10],
        Scope::Nearby { distance, others, sight } => {
            let range = distance.map_or(0x7d, |d| d.clamp(0, 0x7c) as u8);
            let kind = match (sight, others) {
                (true, false) => 1,
                (true, true) => 2,
                (false, false) => 5,
                (false, true) => 6,
            };
            [range, kind]
        }
        _ => LIST_ARGUMENT,
    }
}

fn declared_atom_mask(path: &[dm::ast::Ident]) -> Option<u32> {
    use dm::ast::InputType;
    let mask = match (path.first()?.as_str(), path.get(1).map(String::as_str)) {
        ("atom", Some("movable")) => InputType::MOVABLE,
        ("atom", _) => InputType::ATOM,
        ("mob", _) => InputType::MOB,
        ("obj", _) => InputType::OBJ,
        ("turf", _) => InputType::TURF,
        ("area", _) => InputType::AREA,
        _ => return None,
    };
    Some(mask.bits())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOLLOW: Camera = Camera {
        body: [1; 2], center: [1; 3], reference: None, pixel: [0; 4], margins: [2; 4], glide: 0, look: Look { mode: 3, flags: 6, movement: 0 },
    };

    // DreamDaemon 516.1689: stationary glide_size update, step, animate_movement bits, EDGE_PERSPECTIVE toggle, and turf eye.
    #[test]
    fn the_camera_glides_with_its_eye() {
        let still = Senses::default();
        let frame = |camera, old, offsets| encode_camera(camera, Some(old), [60, 40], offsets, still, Some(still));
        let hex = streams::tests::bytes;
        let old = Camera { body: [20, 20], center: [20, 20, 1], ..FOLLOW };
        let faster = Camera { glide: 8f32.to_bits(), ..old };
        assert_eq!(frame(faster, old, [None; 2]).unwrap(), hex("031300130001030600000000000000000000410000004213001300"));
        let step = Camera { body: [21, 20], center: [21, 20, 1], ..faster };
        assert_eq!(frame(step, faster, [Some(12), None]).unwrap(), hex("0b14001400010306000000000000000000004100000042140013000c00"));
        // Changing flags or movement alone while stationary does not emit a camera record.
        let thinner = Camera { look: Look { flags: 4, ..step.look }, ..step };
        assert_eq!(frame(thinner, step, [None; 2]), None);
        // Toggling look.mode (e.g., EDGE_PERSPECTIVE) while stationary DOES emit a camera record.
        let edge = Camera { look: Look { mode: 0x21, ..step.look }, ..step };
        assert_eq!(frame(edge, step, [None; 2]).unwrap(), hex("031400140001210600000000000000000000410000004214001300"));
        let turf = Camera { body: [33, 21], center: [30, 20, 1], reference: Some((1, 0x491)), look: Look { mode: 4, flags: 4, movement: 0 }, ..FOLLOW };
        assert_eq!(frame(turf, step, [Some(20), Some(10)]).unwrap(),
                   hex("1f20001d001400130000019104000004040000000000000000000000000000421d00130014000a00"));
    }

    #[test]
    fn stock_camera_room_scrolls_objects_even_without_position_updates() {
        let home = Camera { body: [5, 6], center: [5, 6, 1], ..FOLLOW };
        let away = Camera { center: [18, 6, 1], reference: Some((3, 1)), ..home };
        let step = Camera { center: [17, 7, 1], ..away };
        let scroll = |new, old| encode_object_scroll(scroll_delta(new, old, [4, 4], false));
        assert_eq!(encode_camera(home, None, [23, 11], [None, None], Senses::default(), None).unwrap()[0], 0xe7);
        assert_eq!(scroll_delta(home, None, [4, 4], true), [Some(0), Some(0)]);
        assert_eq!(scroll(home, None), None);
        assert_eq!(scroll(away, Some(home)).unwrap()[..3], [3, 11, 0]);
        // Type-8 header at CAM 4 on DreamDaemon 516.
        assert_eq!(scroll(step, Some(away)).unwrap(), [3, 10, 0]);
        assert_eq!(scroll(home, Some(step)).unwrap()[..3], [3, 0, 0]);
    }

    #[test]
    fn camera_update_separates_body_position_and_remote_eye() {
        let camera = Camera { body: [5, 6], center: [18, 6, 1], reference: Some((3, 41)), ..FOLLOW };
        let frame = |camera, prev| encode_camera(camera, prev, [23, 11], scroll_delta(camera, prev, [4, 4], false), Senses::default(), prev.map(|_| Senses::default()));
        let initial = frame(camera, None).unwrap();
        assert_eq!(&initial[..15], &[0xef, 4,0, 17,0, 5,0, 5,0, 0,3, 41,0,0,0]);
        assert_eq!(&initial[32..40], &[17,0, 5,0, 11,0, 0,4]);
        let moved = frame(Camera { body: [6, 6], ..camera }, Some(camera)).unwrap();
        assert_eq!(&moved[..11], &[3, 5,0, 17,0, 0,3, 41,0,0,0]);
        assert_eq!(frame(camera, Some(camera)), None);

        let same_tile = frame(Camera { reference: Some((2, 42)), ..camera }, Some(camera)).unwrap();
        assert_eq!(same_tile[0], 7);
        assert_eq!(&same_tile[9..15], &[0,2, 42,0,0,0]);
        let home = frame(Camera { center: [5, 6, 1], reference: None, ..camera }, Some(camera)).unwrap();
        assert_eq!(&home[..10], &[0x0f, 4,0, 4,0, 5,0, 5,0, 1]);
    }

    // DreamDaemon 516.1689, rooms s1, lum and first.
    #[test]
    fn senses_use_the_stock_flags() {
        let start = Senses { sight: 0, infrared: 0, see_in_dark: 2, see_invisible: 0 };
        let sent = |new: Senses, old: Senses| {
            let (flags, sight, extended) = new.encode(Some(old));
            [vec![1 | flags], sight, extended].concat()
        };
        assert_eq!(sent(start, start), [1]);
        assert_eq!(sent(Senses { sight: 60, ..start }, start), [0x21, 0x3c]);
        assert_eq!(sent(start, Senses { sight: 60, ..start }), [0x21, 0]);
        assert_eq!(sent(Senses { sight: 256, ..start }, start), [0x81, 4, 0, 1, 0, 0]);
        assert_eq!(sent(Senses { sight: 64, ..start }, Senses { sight: 512, ..start }), [0x21, 0x40]);
        assert_eq!(sent(Senses { infrared: 1, ..start }, start), [0x81, 4, 0, 0, 1, 0]);
        assert_eq!(sent(Senses { see_in_dark: 8, ..start }, start), [0x81, 1, 8]);
        assert_eq!(sent(Senses { see_invisible: 60, ..start }, start), [0x81, 2, 0x3c]);

        let camera = Camera { body: [20, 20], center: [20, 20, 1], ..FOLLOW };
        let first = Senses { sight: 1024 | 256 | 28, infrared: 1, see_in_dark: 0x40, see_invisible: 60 };
        let entry = encode_camera(camera, None, [40, 40], [Some(13); 2], first, None).unwrap();
        assert_eq!((entry[0], entry[1..].len()), (0xdf, 70));
        assert!(entry.ends_with(&streams::tests::bytes(concat!(
            "0d000d00", "040000000001000000", "77403c1c050100", "0000000000000000000000000000000027002700"))));
        let plain = encode_camera(camera, None, [40, 40], [Some(13); 2], start, None).unwrap();
        assert!(plain.ends_with(&streams::tests::bytes(concat!(
            "0d000d00", "00", "040000000001000000", "730200", "0000000000000000000000000000000027002700"))));
        assert_eq!(plain[0], 0xff);

        let next = Senses { sight: 512 | 4, infrared: 0, see_in_dark: 5, see_invisible: 10 };
        let step = Camera { body: [21, 20], center: [21, 20, 1], ..camera };
        let moved = encode_camera(step, Some(camera), [40, 40], [Some(14), None], next, Some(first)).unwrap();
        assert_eq!(moved[0], 0x8b);
        assert!(moved.ends_with(&streams::tests::bytes("0e0007050a04020000")));

        // Initial camera with unchanged senses must still emit the 0x70 bounds block without panicking.
        let unchanged = encode_camera(camera, None, [40, 40], [None; 2], start, Some(start)).unwrap();
        assert_eq!(unchanged[0] & 0x80, 0x80);
        assert!(unchanged.ends_with(&streams::tests::bytes(concat!(
            "040000000001000000", "70", "0000000000000000000000000000000027002700"))));
    }

    #[test]
    fn parse_native_strict_los_defaults_false_and_accepts_truthy_values() {
        assert!(!parse_native_strict_los(None));
        assert!(!parse_native_strict_los(Some("")));
        assert!(!parse_native_strict_los(Some("0")));
        assert!(!parse_native_strict_los(Some("false")));
        for v in ["1", "true", "TRUE", "yes", " on "] {
            assert!(parse_native_strict_los(Some(v)), "expected true for {v:?}");
        }
    }

    #[test]
    fn bloom_rgb_defaults_and_explicit_alpha() {
        let app = parse_appearance(r#"{"filters":[{"type":"bloom","threshold":1193046},{"type":"bloom","threshold":1,"alpha":0}]}"#);
        assert_eq!(app.filters[0].threshold_rgb, [0x12, 0x34, 0x56]);
        assert_eq!(app.filters[0].alpha, 255);
        assert_eq!(app.filters[1].threshold_rgb, [0, 0, 1]);
        assert_eq!(app.filters[1].alpha, 0);
    }

    #[test]
    fn stock_wall_appearance() {
        let app = parse_appearance(r#"{"i":"icons/walls.dmi","s":"riveted","l":2}"#);
        let body = encode_appearance("wall", Some(1), 7, &app, &[], &Default::default());
        assert_eq!(body, [0,0,0,0,119,97,108,108,0,0,1,0,0,0,114,105,118,101,116,101,100,0,
            119,0,0,32,0,32,0,0,0,0,0,2,7,0,0,0,0,0,1,255,255,0,0,0,0,0,0,0,0,0,0,0,64,0,0]);
    }

    #[test]
    fn glide_and_animate_movement_match_stock_type_38() {
        // DreamDaemon 516.1689: animate_movement 0/2/3 and glide_size 8 on plain objects.
        let cases: [(&str, u8, f32, &str); 5] = [
            ("a0", 0xc4, 0.0, "61300000000000000061000020002000000000000204c40000000001ffff0000000000000000000040400000"),
            ("a2", 0x40, 0.0, "61320000000000000061000020002000000000000204400000000001ffff0000000000000000000040400000"),
            ("a3", 0x80, 0.0, "61330000000000000061000020002000000000000204800000000001ffff0000000000000000000040400000"),
            ("a0g", 0xc4, 8.0, "6130670000000000000061000020002000000000000204c40000000001ffff000000000000000000004040001000000041"),
            ("g8", 0, 8.0, "67380000000000000067000020002000000000000204000000000001ffff000000000000000000004040001000000041"),
        ];
        for (name, movement, glide, stock) in cases {
            let mut app = parse_appearance(r#"{"l":3}"#);
            (app.glide_size, app.movement_flags) = (glide, movement);
            let body = encode_appearance(name, Some(0), 4, &app, &[], &Default::default());
            let stock: Vec<u8> = (0..stock.len()).step_by(2).map(|i| u8::from_str_radix(&stock[i..i + 2], 16).unwrap()).collect();
            assert_eq!(body[4..], stock, "{name}");
        }
    }

    #[test]
    fn stock_model_layers() {
        // DreamDaemon 516.1689, two overlays and one underlay on "Model".
        let body = encode_appearance("Model", Some(0), 6,
            &parse_appearance(r#"{"s":"body","l":4}"#), &[], &[vec![3, 5], vec![4]]);
        assert_eq!(&body[body.len() - 22..], &[
            2,0,3,0,0,0,5,0,0,0,1,0,4,0,0,0,0,0,128,64,0,0]);
    }

    #[test]
    fn stock_tinted_jacket() {
        let app = parse_appearance(r##"{"s":"jacket","p":-32767,"x":4,"c":"#80ffff","l":-1}"##);
        let body = encode_appearance("", Some(1), 4, &app, &[], &Default::default());
        assert_eq!(&body[body.len() - 18..], &[
            0xc8,2,0,0, 4,0,0,0,0,0,0,0, 128,255,255,255, 1,128]);
    }

    #[test]
    fn nested_directions_match_stock_type_38() {
        let root = parse_appearance(r#"{"o":[{"s":"f0"},{"s":"ds","d":2,"u":[{"s":"de","d":4}]}]}"#);
        let south = &root.overlays[1];
        let captures = include_str!("../../../tests/native/reverse-equipment/flags-516.1689.frames");
        for (id, layer) in [
            ("09000000", &root.overlays[0]),
            ("0c000000", south),
            ("10000000", &south.underlays[0]),
        ] {
            let expected = captures.lines().filter_map(|line| line.strip_prefix("38 "))
                .find_map(|body| body.strip_prefix(id)).unwrap();
            let body = encode_appearance("", Some(1), 4, layer, &[], &Default::default());
            // The appearance ID is assigned per connection after encoding.
            let actual: String = body[4..].iter().map(|byte| format!("{byte:02x}")).collect();
            assert_eq!(actual, expected, "{}", layer.icon_state);
        }
    }

    #[test]
    fn explicit_layer_dir_preserves_top_level_and_mouse_flags() {
        let named = |app| encode_appearance("Wearer", Some(1), 7, app, &[FIRST_VERB], &[vec![3], vec![5]]);
        let root = parse_appearance(r#"{"d":2}"#);
        let default_root = parse_appearance("{}");
        assert_eq!(named(&root), named(&default_root));

        let app = parse_appearance(r#"{"o":[{"d":2,"m":0},{"m":0}]}"#);
        let mut explicit = app.overlays[0].clone();
        let mut implicit = app.overlays[1].clone();
        explicit.screen_loc = "1,1".into();
        implicit.screen_loc.clone_from(&explicit.screen_loc);
        let before = named(&implicit);
        let after = named(&explicit);
        // Mouse transparency (0x30) and screen_loc (0x02) already occupy
        // the first flags byte. Only the second byte should change.
        let flags = before.windows(5).position(|b| b == [2, 7, 0x32, 0, 0]).unwrap();
        let mut expected = before;
        expected[flags + 3] = 0x02;
        assert_eq!(after, expected);
    }

    #[test]
    fn appearance_ids_stay_pinned_across_view_updates() {
        let mut palette = AppearanceTable::default();
        let mut frames = Vec::new();
        let body = |n| vec![0,0,0,0,n];
        let id = palette.intern(body(1), &mut frames);
        assert_eq!(palette.intern(body(1), &mut frames), id);
        assert_eq!(frames.len(), 1);
        palette.finish_view();
        let next = palette.intern(body(2), &mut frames);
        assert_ne!(next, id);
        palette.finish_view();
        assert_eq!(palette.intern(body(2), &mut frames), next);
        assert_eq!(palette.intern(body(3), &mut frames), id);
        assert_eq!(frames.len(), 3);
    }

    #[test]
    fn grid_spans_and_visible_cells() {
        let mut cells = [0; 165];
        (cells[15], cells[16]) = (5, 2);
        let b = encode_runs(&cells);
        assert_eq!(&b[..4], &0u32.to_le_bytes());
        assert_eq!(&b[4..9], &[255,255,255,255,13]);
        assert_eq!(&b[9..17], &[5,0,0,0,2,0,0,0]);
        assert_eq!(&b[17..], &[0,0,0,0,255,255,255,255,146]);
        assert_eq!(encode_runs(&[7, 7, 3]), [7,0,0,0,255,255,255,255,0,3,0,0,0]);
    }

    #[test]
    fn stock_hello_resize() {
        let b = encode_view_resize(15,11,6,6,[2; 4]);
        assert_eq!(b, [15,0,11,0,25,0,25,0,17,0,17,0,13,0,13,0,2,0,2,0,2,0,2,0]);
    }

    fn capture_a_hex(index: usize) -> Vec<u8> {
        let raw = include_str!("../../../tests/native/protocol-probe/captures/capture_a.jsonl");
        let line = raw.lines().nth(index).expect("capture_a line");
        let val: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(val["kind"].as_u64(), Some(38));
        let hx = val["hex"].as_str().unwrap();
        (0..hx.len()).step_by(2).map(|i| u8::from_str_radix(&hx[i..i+2], 16).unwrap()).collect()
    }

    #[test]
    fn extended_type_38_matches_stock_capture_a_bytes() {
        let cases: &[(usize, &str, Option<u32>, &str, bool, &str)] = &[
            (16, "af_1", Some(0), r#"{"s":"floor","l":3,"f":1}"#, false, ""),
            (17, "af_2", Some(0), r#"{"s":"floor","l":3,"f":2}"#, false, ""),
            (18, "af_4", Some(0), r#"{"s":"floor","l":3,"f":4}"#, false, ""),
            (19, "af_8", Some(0), r#"{"s":"floor","l":3,"f":8}"#, false, ""),
            (20, "af_16", Some(0), r#"{"s":"floor","l":3,"f":16}"#, false, ""),
            (21, "af_32", Some(0), r#"{"s":"floor","l":3,"f":32}"#, false, ""),
            (22, "af_64", Some(0), r#"{"s":"floor","l":3,"f":64}"#, false, ""),
            (23, "af_128", Some(0), r#"{"s":"floor","l":3,"f":128}"#, false, ""),
            (24, "af_256", Some(0), r#"{"s":"floor","l":3,"f":256}"#, false, ""),
            (25, "af_512", Some(0), r#"{"s":"floor","l":3,"f":512}"#, false, ""),
            (26, "af_1024", Some(0), r#"{"s":"floor","l":3,"f":1024}"#, false, ""),
            (27, "af_2048", Some(0), r#"{"s":"floor","l":3,"f":2048}"#, false, ""),
            (28, "bm_0", Some(0), r#"{"s":"floor","l":3,"b":0}"#, false, ""),
            (29, "bm_1", Some(0), r#"{"s":"floor","l":3,"b":1}"#, false, ""),
            (30, "bm_2", Some(0), r#"{"s":"floor","l":3,"b":2}"#, false, ""),
            (31, "bm_3", Some(0), r#"{"s":"floor","l":3,"b":3}"#, false, ""),
            (32, "bm_4", Some(0), r#"{"s":"floor","l":3,"b":4}"#, false, ""),
            (33, "bm_5", Some(0), r#"{"s":"floor","l":3,"b":5}"#, false, ""),
            (34, "tr_rot90", Some(0), r#"{"s":"floor","l":3,"tr":[0,1,0,-1,0,0]}"#, false, ""),
            (35, "tr_scale2", Some(0), r#"{"s":"floor","l":3,"tr":[2,0,0,0,2,0]}"#, false, ""),
            (36, "tr_nonint", Some(0), r#"{"s":"floor","l":3,"tr":[0.5,-0.25,3.5,0.25,0.5,-1.5]}"#, false, ""),
            (37, "cm_20", Some(0), r#"{"s":"floor","l":3,"c":[1,0,0,0, 0,0.5,0,0, 0,0,0.25,0, 0,0,0,1, 0.1,0.2,0.3,0]}"#, false, ""),
            (38, "cm_16", Some(0), r#"{"s":"floor","l":3,"c":[1,0,0,0, 0,0.5,0,0, 0,0,0.25,0, 0,0,0,1]}"#, false, ""),
            (39, "cm_12", Some(0), r#"{"s":"floor","l":3,"c":[1,0,0, 0,0.5,0, 0,0,0.25, 0.1,0.2,0.3]}"#, false, ""),
            (40, "cm_9", Some(0), r#"{"s":"floor","l":3,"c":[1,0,0, 0,0.5,0, 0,0,0.25]}"#, false, ""),
            (41, "rt_plain", Some(0), r#"{"s":"floor","l":3,"rt":"tgt1"}"#, false, ""),
            (42, "rt_star", Some(0), r#"{"s":"floor","l":3,"rt":"*tgt2"}"#, false, ""),
            (43, "rs_use", Some(0), r#"{"s":"floor","l":3,"rs":"*tgt2"}"#, false, ""),
            (44, "mt_basic", Some(0), r#"{"s":"floor","l":3,"mt":"Hello"}"#, false, ""),
            (45, "mt_sized", Some(0), r#"{"s":"floor","l":3,"mt":"<b>Hi!</b>","mw":64,"mh":48,"mx":-8,"my":12}"#, false, ""),
            (46, "mt_utf8", Some(0), r#"{"s":"floor","l":3,"mt":"测试"}"#, false, ""),
            (47, "flt_alpha_rs", Some(0), r#"{"s":"floor","l":3,"filters":[{"type":"alpha","render_source":"*tgt2","x":3,"y":-4,"flags":1}]}"#, false, ""),
            (48, "flt_alpha_icon", Some(0), r#"{"s":"floor","l":3,"filters":[{"type":"alpha","icon":"equipment.dmi","x":1,"y":2,"flags":2}]}"#, false, ""),
            (49, "flt_ang_blur", Some(0), r#"{"s":"floor","l":3,"filters":[{"type":"angular_blur","x":16,"y":-8,"size":10,"offset":2}]}"#, false, ""),
            (50, "flt_bloom", Some(0), r##"{"s":"floor","l":3,"filters":[{"type":"bloom","threshold":"#808080","size":3,"offset":1,"alpha":200}]}"##, false, ""),
            (51, "flt_blur", Some(0), r#"{"s":"floor","l":3,"filters":[{"type":"blur","size":2.5}]}"#, false, ""),
            (52, "flt_color_hsv", Some(0), r#"{"s":"floor","l":3,"filters":[{"type":"color","color":[1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1, 0.1,0,0,0],"space":1}]}"#, false, ""),
            (53, "flt_displace_rs", Some(0), r#"{"s":"floor","l":3,"filters":[{"type":"displace","x":4,"y":5,"size":6,"render_source":"*tgt2","flags":1}]}"#, false, ""),
            (54, "flt_displace_icon", Some(0), r#"{"s":"floor","l":3,"filters":[{"type":"displace","x":4,"y":5,"size":6,"icon":"equipment.dmi"}]}"#, false, ""),
            (55, "flt_shadow", Some(0), r##"{"s":"floor","l":3,"filters":[{"type":"drop_shadow","x":2,"y":-3,"size":4,"offset":1.5,"color":"#04080FAA"}]}"##, false, ""),
            (56, "flt_layer_icon", Some(0), r##"{"s":"floor","l":3,"filters":[{"type":"layer","x":1,"y":-2,"icon":"equipment.dmi","flags":2,"color":"#ff0000","transform":[2,0,0,0,2,0],"blend_mode":2}]}"##, false, ""),
            (57, "flt_layer_rs", Some(0), r#"{"s":"floor","l":3,"filters":[{"type":"layer","x":0,"y":0,"render_source":"*tgt2","flags":1}]}"#, false, ""),
            (58, "flt_motion_blur", Some(0), r#"{"s":"floor","l":3,"filters":[{"type":"motion_blur","x":3,"y":-4}]}"#, false, ""),
            (59, "flt_outline", Some(0), r##"{"s":"floor","l":3,"filters":[{"type":"outline","size":2,"color":"#ff000080","flags":2}]}"##, false, ""),
            (60, "flt_rad_blur", Some(0), r#"{"s":"floor","l":3,"filters":[{"type":"radial_blur","x":16,"y":16,"size":10,"offset":2}]}"#, false, ""),
            (61, "flt_rays", Some(0), r##"{"s":"floor","l":3,"filters":[{"type":"rays","x":16,"y":16,"size":8,"color":"#ffff00","offset":0.25,"density":12,"threshold":0.4,"factor":0.5,"flags":2}]}"##, false, ""),
            (62, "flt_ripple", Some(0), r#"{"s":"floor","l":3,"filters":[{"type":"ripple","x":16,"y":16,"size":5,"repeat":3,"radius":10,"falloff":2,"flags":2}]}"#, false, ""),
            (63, "flt_wave", Some(0), r#"{"s":"floor","l":3,"filters":[{"type":"wave","x":2,"y":3,"size":4,"offset":0.5,"flags":3}]}"#, false, ""),
            (64, "flt_multi", Some(0), r##"{"s":"floor","l":3,"filters":[{"type":"blur","size":1},{"type":"outline","size":1,"color":"#00ff00"}]}"##, false, ""),
            (73, "pm_noloc", None, r#"{"l":3,"f":128,"p":10,"b":4}"#, true, ""),
            (74, "pm_emptyloc", None, r#"{"l":3,"f":128,"p":11,"rt":"*pm11"}"#, true, ""),
            (75, "pm_center", None, r#"{"l":3,"f":128,"p":12,"filters":[{"type":"alpha","render_source":"*pm11"}]}"#, true, "CENTER"),
        ];
        // Normalize text-mode glyph (1 byte after state NUL, from initial type name) when name was set post-new.
        let norm = |mut v: Vec<u8>| -> Vec<u8> {
            let mut i = 4;
            i = v[i..].iter().position(|&b| b == 0).unwrap() + i + 1; // name
            i = v[i..].iter().position(|&b| b == 0).unwrap() + i + 1 + 4; // desc + slot
            i = v[i..].iter().position(|&b| b == 0).unwrap() + i + 1; // state
            v[i] = b'x'; // normalize 1-byte type glyph
            v
        };
        for &(idx, name, slot, json_str, in_screen, sloc) in cases {
            let expected = capture_a_hex(idx);
            let mut app = parse_appearance(json_str);
            assert_eq!(app.unsupported, 0, "unexpected unsupported flags on {name}");
            app.in_screen = in_screen;
            app.screen_loc = sloc.into();
            for f in &mut app.filters {
                if !f.icon.is_empty() { f.icon_slot = Some(0); }
            }
            let encoded = encode_appearance(name, slot, 4, &app, &[], &Default::default());
            assert_eq!(norm(encoded)[4..], norm(expected)[4..], "mismatch on {name} (A[{idx}])");
        }

        // Combined child overlay ("Ov") matches A[65] byte-for-byte.
        let root_json = r#"{"s":"floor","l":3,"p":5,"a":180,"c":[1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1, 0.1,0,0,0],"f":34,"b":2,"tr":[1,0,2,0,1,3],"rt":"*all_tgt","rs":"*tgt2","mt":"All!","mw":40,"mh":20,"mx":4,"my":-6,"filters":[{"type":"blur","size":1.5}],"o":[{"s":"body","tr":[0.70710677,0.70710677,0,-0.70710677,0.70710677,0],"b":4,"f":68,"mt":"Ov","rs":"*tgt2"}]}"#;
        let root = parse_appearance(root_json);
        assert_eq!(root.unsupported, 0);
        let ov_bytes = encode_appearance("", Some(0), 4, &root.overlays[0], &[], &Default::default());
        assert_eq!(&ov_bytes[4..], &capture_a_hex(65)[4..], "mismatch on Ov overlay (A[65])");
        let root_bytes = encode_appearance("all_ext", Some(0), 4, &root, &[], &[vec![0x3a], vec![]]);
        assert_eq!(norm(root_bytes)[4..], norm(capture_a_hex(66))[4..], "mismatch on all_ext (A[66])");
    }

    #[test]
    fn capture_b_verbs_client_and_mouse_tracking_match_stock_bytes() {
        let hex_at = |idx: usize, kind: u64| -> Vec<u8> {
            let raw = include_str!("../../../tests/native/protocol-probe/captures/capture_b.jsonl");
            let val: serde_json::Value = serde_json::from_str(raw.lines().nth(idx).unwrap()).unwrap();
            assert_eq!(val["kind"].as_u64(), Some(kind));
            let hx = val["hex"].as_str().unwrap();
            (0..hx.len()).step_by(2).map(|i| u8::from_str_radix(&hx[i..i + 2], 16).unwrap()).collect()
        };

        let dummy_owner = dm::objtree::NodeIndex::new(0);
        let ctx_atom = NativeVerb {
            owner: dummy_owner,
            proc: "ctx_atom".into(), name: "Ctx Atom".into(), desc: String::new(), category: String::new(),
            hidden: true, instant: false, popup_menu: true, src: [0xff, 0], args: vec![(0x0123, [0x7f, 0x10])],
        };
        assert_eq!(ctx_atom.definition(30, 0), hex_at(10, 17));

        let mob_action = NativeVerb {
            owner: dummy_owner,
            proc: "mob_action".into(), name: "Mob Action".into(), desc: "Mob test".into(), category: "IC".into(),
            hidden: false, instant: false, popup_menu: true, src: [0xff, 0], args: vec![(0x04, [125, 1]), (0x08, [125, 1])],
        };
        assert_eq!(mob_action.definition(26, 0), hex_at(14, 17));

        let no_popup = NativeVerb {
            owner: dummy_owner,
            proc: "no_popup".into(), name: "No Popup".into(), desc: String::new(), category: String::new(),
            hidden: false, instant: false, popup_menu: false, src: [0xff, 0], args: Vec::new(),
        };
        assert_eq!(no_popup.definition(19, 0), hex_at(21, 17));

        let hid_nopopup = NativeVerb { hidden: true, name: "Hid NoPopup".into(), ..no_popup.clone() };
        assert_eq!(hid_nopopup.definition(18, 0), hex_at(22, 17));

        let vis_inst = NativeVerb {
            owner: dummy_owner,
            proc: "vis_inst".into(), name: "Vis Inst".into(), desc: String::new(), category: String::new(),
            hidden: false, instant: true, popup_menu: true, src: [0xff, 0], args: Vec::new(),
        };
        assert_eq!(vis_inst.definition(17, 0), hex_at(23, 17));

        let key_down = NativeVerb {
            owner: dummy_owner,
            proc: "keyDown".into(), name: "keyDown".into(), desc: String::new(), category: String::new(),
            hidden: true, instant: true, popup_menu: true, src: [0xff, 0],
            args: vec![(0x04, [125, 1]), (0x08, [125, 1]), (0x08, [125, 1]), (0x08, [125, 1]), (0x08, [125, 1])],
        };
        assert_eq!(key_down.definition(12, 0), hex_at(28, 17));

        let mut client_app = parse_appearance("{}");
        client_app.layer = 0.0;
        client_app.mouse_track = true;
        client_app.mouse_flags = 0x18;
        let client_verbs: Vec<u16> = (12..=23).rev().collect();
        let client_body = encode_appearance("client", None, 0, &client_app, &client_verbs, &Default::default());
        assert_eq!(&client_body[4..], &hex_at(29, 38)[4..]);

        for (idx, name, slot, json_str, track, flags) in [
            (36, "plain", Some(2), r#"{"s":"floor","l":3}"#, false, 0x00u8),
            (37, "hover", Some(1), r#"{"s":"jacket","l":3}"#, true, 0x18u8),
            (39, "wheel", Some(1), r#"{"s":"pack","l":3}"#, true, 0x10u8),
            (43, "track_enter", Some(2), r#"{"s":"floor","l":3}"#, true, 0x00u8),
            (44, "track_exit", Some(2), r#"{"s":"floor","l":3}"#, true, 0x00u8),
            (45, "track_move", Some(2), r#"{"s":"floor","l":3}"#, true, 0x18u8),
            (46, "track_wheel_pm", Some(2), r#"{"s":"floor","l":3,"f":128}"#, true, 0x10u8),
            (47, "track_move_pm", Some(2), r#"{"s":"floor","l":3,"f":128}"#, true, 0x18u8),
        ] {
            let mut app = parse_appearance(json_str);
            app.mouse_track = track;
            app.mouse_flags = flags;
            let body = encode_appearance(name, slot, 4, &app, &[], &Default::default());
            assert_eq!(&body[4..], &hex_at(idx, 38)[4..], "mismatch on {name} (B[{idx}])");
        }
    }

    #[test]
    fn native_view_scratch_reuse_and_preload_rsc_cache_preserve_wire_audit_across_ticks() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("native_scratch.dme");
        std::fs::write(
            &dme,
            r#"
/world
    maxx = 20
    maxy = 20
    maxz = 1
/turf/floor
    icon_state = "floor"
/turf/wall
    icon_state = "wall"
    opacity = 1
/mob/player
    icon_state = "mob"
/obj/mover
    icon_state = "box"
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(
            &crate::net::Login {
                key: "NativeScratch".into(),
                locale: "en".into(),
                address: "127.0.0.1".into(),
                token: String::new(),
                cid: String::new(),
                view_delta: false,
            },
            crate::net::WsOut::from_channel(tx),
        );
        vm.clients.get_mut(&client).unwrap().native = Some(NativeView::default());

        let mob = vm.instantiate(vm.find_type("/mob/player").unwrap()).unwrap();
        vm.relocate(mob, Some(*vm.grid.get(&(10, 10, 1)).unwrap()));
        vm.gc_assign_own_sym(client, sym::MOB, Value::Ref(mob));

        let mover = vm.instantiate(vm.find_type("/obj/mover").unwrap()).unwrap();
        vm.relocate(mover, Some(*vm.grid.get(&(11, 10, 1)).unwrap()));

        // Tick 1: initial full native view + audit oracle.
        vm.send_native_view(client);
        assert!(vm.clients[&client].native.as_ref().unwrap().has_view());

        // Tick 2: quiet tick (preload_rsc cached, zero frames).
        vm.send_native_view(client);
        assert!(vm.clients[&client].native.as_ref().unwrap().quiet());

        // Tick 3: move object + mutate turf (exercises moves_scratch + turfs_scratch ping-pong + audit oracle).
        vm.relocate(mover, Some(*vm.grid.get(&(12, 10, 1)).unwrap()));
        let t11 = *vm.grid.get(&(11, 11, 1)).unwrap();
        vm.set_var_sym(&Value::Ref(t11), sym::ICON_STATE, Value::str("wall")).unwrap();
        vm.send_native_view(client);
        let nv = vm.clients[&client].native.as_ref().unwrap();
        assert!(!nv.quiet());
        assert!(nv.turfs_scratch.is_some(), "turf update should retain ping-pong turfs_scratch");

        // Tick 4: set preload_rsc URL, then keep same URL on Tick 5 (cache hit -> quiet).
        vm.set_var(&Value::Ref(client), "preload_rsc", Value::str("https://cdn.example.com/rsc.zip")).unwrap();
        vm.send_native_view(client);
        assert_eq!(
            vm.clients[&client].native.as_ref().unwrap().resource_package.as_deref(),
            Some("https://cdn.example.com/rsc.zip")
        );
        vm.send_native_view(client);
        assert!(vm.clients[&client].native.as_ref().unwrap().quiet());

        // Tick 6: move mob multiple tiles to trigger grid scroll + second turfs_scratch swap + audit oracle.
        vm.relocate(mob, Some(*vm.grid.get(&(15, 15, 1)).unwrap()));
        vm.send_native_view(client);
        assert!(!vm.clients[&client].native.as_ref().unwrap().quiet());
    }
}
