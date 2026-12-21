//! Server-side adapter translating DMRun `ViewPass` / `WireRow` / `ChunkPayload`
//! directly into `DMRB` v1 binary view packets (`dmrun_protocol::binary_view`).
//!
//! Ready for `?view=bin` over WebSocket binary frames and `view-quic` datagrams/streams.
//! Uses lazy per-`WireRow` `OnceLock<Box<CachedWireBinary>>` + zero-copy `BorrowedViewFrame`
//! so viewers share parsed appearances and only slot collisions require private layer copies.
#[cfg(test)]
use dmrun_protocol::binary_view::{encode_chunk_rows, AppRef, BinaryAtomRow};

use std::sync::{atomic::{AtomicU64, Ordering}, LazyLock, OnceLock};

mod appearance;

static EMPTY_BINARY_APP: LazyLock<BinaryApp> = LazyLock::new(BinaryApp::default);
static DMRB_WARN_COUNT: AtomicU64 = AtomicU64::new(0);

#[inline]
fn dmrb_warn(kind: &str, id: ObjId, detail: &str) {
    let n = DMRB_WARN_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
    if n <= 32 || n.is_power_of_two() {
        eprintln!("[dmrb-warn] #{n} {kind} id={} {detail}", id.0);
    }
}

use dmrun_protocol::binary_view::{
    self, encode_view_frame_borrowed, BinaryApp,
    BinaryMoveTrace, BinaryPoseDelta, BitMask, BorrowedAppRef, BorrowedAppTableDef, BorrowedAtomRow,
    BorrowedScreenRow, BorrowedViewFrame, EncodeOptions, ImageAttachment, LayerRef, OrderOp, OrderUpdate,
    ViewExtras, ViewHeader, APP_SLOTS, LAYER_SLOTS,
};

use super::rows::{Handle, PoseDelta, WireRef, WireRow, WireSeq};
use super::*;

/// Lazily parsed immutable binary envelope & appearance cached on `WireRow`.
/// Never allocated for JSON-only clients; initialized at most once across all 400+ viewers.
pub(super) struct CachedWireBinary {
    kind: CachedRowKind,
    app: OnceLock<Option<BinaryApp>>,
    layers: OnceLock<Option<Box<LayerTemplate>>>,
}

enum CachedRowKind {
    World {
        x: i32,
        y: i32,
        rank: u8,
        name: Box<str>,
        glide: Option<f32>,
        image: Option<ImageAttachment>,
    },
    Screen {
        screen_loc: Box<str>,
        name: Box<str>,
    },
    Invalid,
}

impl CachedWireBinary {
    fn from_world_row(row: &WireRow) -> Self {
        let kind = match parse_world_row_envelope(row) {
            Some((x, y, rank, name, glide, image)) => CachedRowKind::World {
                x,
                y,
                rank,
                name: name.into_boxed_str(),
                glide,
                image,
            },
            None => CachedRowKind::Invalid,
        };
        Self { kind, app: OnceLock::new(), layers: OnceLock::new() }
    }

    fn from_screen_row(row: &WireRow) -> Self {
        let kind = match parse_screen_row_envelope(row) {
            Some((screen_loc, name)) => CachedRowKind::Screen {
                screen_loc: screen_loc.into_boxed_str(),
                name: name.into_boxed_str(),
            },
            None => CachedRowKind::Invalid,
        };
        Self { kind, app: OnceLock::new(), layers: OnceLock::new() }
    }

    #[inline]
    fn parsed_app(&self, row: &WireRow) -> Option<&BinaryApp> {
        self.app
            .get_or_init(|| {
                let appearance = row.json.get(row.appearance.clone())?;
                appearance::parse(appearance)
            })
            .as_ref()
    }
}

/// Per-client persistent dictionary & sequence state for streaming `DMRB` v1 packets.
#[derive(Default)]
pub(super) struct BinaryClientState {
    pub seq: u32,
    pub known_appearances: dictionary::SlotTable,
    pub known_layers: dictionary::SlotTable,
}

impl BinaryClientState {
    #[inline]
    pub fn reset(&mut self) {
        self.known_appearances.reset();
        self.known_layers.reset();
    }
}

/// Per-eye and fog-of-war metadata attached to a binary view frame.
pub(super) struct BinaryViewExtras<'a> {
    pub ext2: Option<&'a ViewExtras>,
    pub eye: Eye,
    pub time: Option<f32>,
    pub edge_guard: &'a crate::fast::HashSet<ObjId>,
    pub edge_forget: &'a [(i32, i32)],
    pub sight_shade: Option<&'a [bool]>,
    pub sight_opaque: Option<&'a [bool]>,
    pub sight_turf_opaque: Option<&'a [bool]>,
    pub sight_flags: i32,
    pub trace_move: Option<&'a crate::world::move_trace::TraceMove>,
    pub compact_dict: bool,
}

/// Build bit-tagged RLE order runs directly from `Handle` slices without JSON string formatting.
pub(super) fn build_order_runs(old: &[Handle], index: &HashMap<ObjId, usize>, new: &[Handle]) -> OrderUpdate {
    if old.len() == new.len() && old.iter().zip(new.iter()).all(|(a, b)| a.id == b.id) {
        return OrderUpdate::Unchanged;
    }
    let mut ops = Vec::with_capacity(new.len().min(64));
    let mut i = 0;
    while i < new.len() {
        let id = new[i].id;
        if let Some(&start) = index.get(&id) {
            let len = new[i..]
                .iter()
                .zip(&old[start..])
                .take_while(|(a, b)| a.id == b.id)
                .count();
            if len >= 3 {
                ops.push(OrderOp::CopyRun { start: start as u32, len: len as u32 });
                i += len;
                continue;
            }
        }
        ops.push(OrderOp::Literal(id.0));
        i += 1;
    }
    OrderUpdate::Runs(ops)
}

/// Parallel-safe equivalent of `build_order_runs` over read-only `HandleSlice`s.
pub(super) unsafe fn build_order_runs_wire(
    old: rows::HandleSlice,
    index: &HashMap<ObjId, usize>,
    new: rows::HandleSlice,
) -> OrderUpdate {
    let old_len = old.len();
    let new_len = new.len();
    let mut same = old_len == new_len;
    if same {
        for i in 0..new_len {
            if old.wire_at(i).id != new.wire_at(i).id {
                same = false;
                break;
            }
        }
    }
    if same {
        return OrderUpdate::Unchanged;
    }
    let mut ops = Vec::with_capacity(new_len.min(64));
    let mut i = 0;
    while i < new_len {
        let id = new.wire_at(i).id;
        if let Some(&start) = index.get(&id) {
            let mut len = 0;
            while i + len < new_len
                && start + len < old_len
                && new.wire_at(i + len).id == old.wire_at(start + len).id
            {
                len += 1;
            }
            if len >= 3 {
                ops.push(OrderOp::CopyRun { start: start as u32, len: len as u32 });
                i += len;
                continue;
            }
        }
        ops.push(OrderOp::Literal(id.0));
        i += 1;
    }
    OrderUpdate::Runs(ops)
}

#[inline]
fn parse_json_str_token(s: &str) -> Option<(String, &str)> {
    let bytes = s.as_bytes();
    if *bytes.first()? != b'"' {
        return None;
    }
    let mut i = 1;
    let mut has_escape = false;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                has_escape = true;
                i += 2;
            }
            b'"' => {
                let text = if !has_escape {
                    s[1..i].to_owned()
                } else {
                    serde_json::from_str::<String>(&s[..=i]).ok()?
                };
                return Some((text, &s[i + 1..]));
            }
            _ => i += 1,
        }
    }
    None
}

fn parse_opt_f32_token(tok: &str) -> Option<Option<f32>> {
    if tok == "null" {
        return Some(None);
    }
    tok.parse::<f32>().ok().map(Some)
}

fn parse_world_row_envelope_fast(row: &WireRow) -> Option<(i32, i32, u8, String, Option<f32>, Option<ImageAttachment>)> {
    let json = &row.json;
    if row.appearance.start < 2 || row.appearance.end >= json.len() {
        return None;
    }
    let prefix = &json[1..row.appearance.start - 1];
    let (_, rest) = prefix.split_once(',')?;
    let (xs, rest) = rest.split_once(',')?;
    let (ys, rest) = rest.split_once(',')?;
    let (rs, name_tok) = rest.split_once(',')?;
    let x: i32 = xs.parse().ok()?;
    let y: i32 = ys.parse().ok()?;
    let rank: u8 = rs.parse().ok()?;
    let (name, _) = parse_json_str_token(name_tok)?;

    let suffix = &json[row.appearance.end..json.len() - 1];
    let (glide, image) = if suffix.is_empty() {
        (None, None)
    } else if let Some(tail) = suffix.strip_prefix(',') {
        let mut parts = tail.split(',');
        let g = parse_opt_f32_token(parts.next()?)?;
        if let Some(loc_s) = parts.next() {
            let loc: u32 = loc_s.parse().ok()?;
            let anchor_x: f32 = parse_opt_f32_token(parts.next()?)?.unwrap_or(0.0);
            let anchor_y: f32 = parse_opt_f32_token(parts.next()?)?.unwrap_or(0.0);
            let loc_mouse: u8 = parts.next()?.parse().ok()?;
            let loc_plane = parts.next().and_then(|s| parse_opt_f32_token(s).flatten());
            (
                g.or(Some(0.0)),
                Some(ImageAttachment { loc, anchor_x, anchor_y, loc_mouse, loc_plane }),
            )
        } else {
            (g, None)
        }
    } else {
        (None, None)
    };
    Some((x, y, rank, name, glide, image))
}

fn parse_world_row_envelope_fallback(row: &WireRow) -> Option<(i32, i32, u8, String, Option<f32>, Option<ImageAttachment>)> {
    let val: serde_json::Value = serde_json::from_str(&row.json).ok()?;
    let arr = val.as_array()?;
    let x = arr.get(1)?.as_i64()? as i32;
    let y = arr.get(2)?.as_i64()? as i32;
    let rank = u8::try_from(arr.get(3)?.as_u64()?).ok()?;
    let name = arr.get(4)?.as_str()?.to_owned();
    let glide = arr.get(6).and_then(serde_json::Value::as_f64).map(|v| v as f32).filter(|v| v.is_finite());
    let image = if let Some(loc) = arr.get(7).and_then(serde_json::Value::as_u64).and_then(|v| u32::try_from(v).ok()) {
        let anchor_x = arr.get(8).and_then(serde_json::Value::as_f64).map_or(0.0, |v| v as f32);
        let anchor_y = arr.get(9).and_then(serde_json::Value::as_f64).map_or(0.0, |v| v as f32);
        let loc_mouse = arr.get(10).and_then(serde_json::Value::as_u64).and_then(|v| u8::try_from(v).ok()).unwrap_or(0);
        let loc_plane = arr.get(11).and_then(serde_json::Value::as_f64).map(|v| v as f32).filter(|v| v.is_finite());
        Some(ImageAttachment { loc, anchor_x, anchor_y, loc_mouse, loc_plane })
    } else {
        None
    };
    let glide = if image.is_some() { glide.or(Some(0.0)) } else { glide };
    Some((x, y, rank, name, glide, image))
}

fn parse_world_row_envelope(row: &WireRow) -> Option<(i32, i32, u8, String, Option<f32>, Option<ImageAttachment>)> {
    parse_world_row_envelope_fast(row).or_else(|| parse_world_row_envelope_fallback(row))
}

fn parse_screen_row_envelope_fast(row: &WireRow) -> Option<(String, String)> {
    let json = &row.json;
    if row.appearance.start < 2 || row.appearance.end >= json.len() {
        return None;
    }
    let prefix = &json[1..row.appearance.start - 1];
    let (_, rest) = prefix.split_once(',')?;
    let (screen_loc, rest) = parse_json_str_token(rest)?;
    let rest = rest.strip_prefix(',')?;
    let (name, _) = parse_json_str_token(rest)?;
    Some((screen_loc, name))
}

fn parse_screen_row_envelope_fallback(row: &WireRow) -> Option<(String, String)> {
    let val: serde_json::Value = serde_json::from_str(&row.json).ok()?;
    let arr = val.as_array()?;
    let screen_loc = arr.get(1)?.as_str()?.to_owned();
    let name = arr.get(2)?.as_str()?.to_owned();
    Some((screen_loc, name))
}

fn parse_screen_row_envelope(row: &WireRow) -> Option<(String, String)> {
    parse_screen_row_envelope_fast(row).or_else(|| parse_screen_row_envelope_fallback(row))
}

/// The typical viewer either knows a layer or can receive its definition
/// before any rows. In both cases the same slot-only template can be borrowed.
struct LayerTemplate {
    app: BinaryApp,
    bindings: Vec<(bool, usize, dictionary::SlotTag)>,
}

impl LayerTemplate {
    fn build(base: &BinaryApp, dict: &dictionary::Dictionary) -> Option<Box<Self>> {
        let mut bindings = Vec::new();
        let mut lists = [(false, &base.overlays), (true, &base.underlays)];
        if base.underlays_before_overlays { lists.reverse(); }
        for (underlay, list) in lists {
            for (index, layer) in list.iter().flatten().enumerate() {
                let LayerRef::Inline(inner) = layer else { continue };
                // Hash the parsed BinaryApp directly (zero JSON DOM / string allocation).
                if let Some(st) = dict.binary_layer_slot_tag(inner) {
                    bindings.push((underlay, index, st));
                }
            }
        }
        if bindings.is_empty() { return None; }
        let mut app = base.clone();
        for &(underlay, index, tag) in &bindings {
            // Pre-bake way 0 (`tag.slot` is already aligned to set base) so the
            // common no-collision path borrows `&template.app` with zero cloning.
            Self::list(&mut app, underlay)[index] = LayerRef::Slot(tag.slot);
        }
        Some(Box::new(Self { app, bindings }))
    }

    fn list(app: &mut BinaryApp, underlay: bool) -> &mut [LayerRef] {
        if underlay { app.underlays.as_mut().unwrap() } else { app.overlays.as_mut().unwrap() }
    }
}

/// Pre-encode a 16×16 spatial chunk's immutable `Handle`s into compact standalone `DMRB` chunk bytes
/// (relative to chunk origin `(origin_x, origin_y)`, referencing deterministic `u16` appearance slots).
#[cfg(test)]
fn encode_chunk_handles(
    origin_x: i32,
    origin_y: i32,
    handles: &[Handle],
    dict: &dictionary::Dictionary,
) -> Vec<u8> {
    let mut rows = Vec::with_capacity(handles.len());
    for h in handles {
        let row = &h.wire;
        let cached = row.binary_cache.get_or_init(|| Box::new(CachedWireBinary::from_world_row(row)));
        let CachedRowKind::World { x, y, rank, name, glide, image } = &cached.kind else {
            continue;
        };
        let appearance = &row.json[row.appearance.clone()];
        let app = if (8..=32 * 1024).contains(&appearance.len()) {
            let st = *row.slot_tag.get_or_init(|| dict.slot_tag(appearance));
            AppRef::Slot(st.slot)
        } else if let Some(parsed) = cached.parsed_app(row) {
            AppRef::Inline(Box::new(parsed.clone()))
        } else {
            dmrb_warn("chunk_app_parse_failed", row.id, "falling back to empty inline BinaryApp");
            AppRef::Inline(Box::new(BinaryApp::default()))
        };
        rows.push(BinaryAtomRow {
            id: row.id.0,
            x: *x,
            y: *y,
            rank: *rank,
            name: name.to_string(),
            app,
            glide: *glide,
            image: image.clone(),
        });
    }
    encode_chunk_rows(origin_x, origin_y, &rows)
}

enum DeferredRef<'a> {
    Slot(u16),
    DefineCached(u16, &'a BinaryApp),
    DefineOwned(u16, usize),
    InlineCached(&'a BinaryApp),
}

#[allow(clippy::too_many_arguments)]
fn resolve_deferred<'a>(
    row: &'a WireRow,
    cached: &'a CachedWireBinary,
    dict: &dictionary::Dictionary,
    state: &mut BinaryClientState,
    slot_touched: &mut [bool; APP_SLOTS],
    layer_slot_touched: &mut [bool; LAYER_SLOTS],
    inline_layer_dirty: &mut [bool; LAYER_SLOTS],
    layer_defs: &mut Vec<BorrowedAppTableDef<'a>>,
    app_defs: &mut Vec<BorrowedAppTableDef<'a>>,
    owned_apps: &mut Vec<BinaryApp>,
    use_dict: bool,
) -> Option<DeferredRef<'a>> {
    let appearance = &row.json[row.appearance.clone()];
    if !use_dict || !(8..=32 * 1024).contains(&appearance.len()) {
        let app = cached.parsed_app(row)?;
        return Some(DeferredRef::InlineCached(app));
    }
    let st = *row.slot_tag.get_or_init(|| dict.slot_tag(appearance));
    if let Some(hit_slot) = state.known_appearances.lookup(st) {
        slot_touched[usize::from(hit_slot)] = true;
        return Some(DeferredRef::Slot(hit_slot));
    }
    let base_app = cached.parsed_app(row)?;
    let app_slot = state.known_appearances.insert(st);
    let slot = usize::from(app_slot);
    let mut app = base_app;
    let mut inline = std::mem::replace(&mut slot_touched[slot], true);
    let mut private = None;
    if appearance.len() >= 256 && (base_app.overlays.is_some() || base_app.underlays.is_some()) {
        if let Some(template) = cached.layers.get_or_init(|| LayerTemplate::build(base_app, dict)) {
            app = &template.app;
            state.known_layers.ensure_len(LAYER_SLOTS);
            for &(underlay, index, tag) in &template.bindings {
                let (assigned_slot, hit) = state.known_layers.lookup_or_insert(tag);
                let i = usize::from(assigned_slot);
                inline |= inline_layer_dirty[i];
                let touched = std::mem::replace(&mut layer_slot_touched[i], true);
                if hit {
                    if assigned_slot != tag.slot {
                        let copy = private.get_or_insert_with(|| app.clone());
                        LayerTemplate::list(copy, underlay)[index] = LayerRef::Slot(assigned_slot);
                    }
                    continue;
                }
                let list = if underlay { &base_app.underlays } else { &base_app.overlays };
                let LayerRef::Inline(inner) = &list.as_ref().unwrap()[index] else { unreachable!() };
                if !touched {
                    layer_defs.push(BorrowedAppTableDef { slot: assigned_slot, app: inner });
                    if assigned_slot != tag.slot {
                        let copy = private.get_or_insert_with(|| app.clone());
                        LayerTemplate::list(copy, underlay)[index] = LayerRef::Slot(assigned_slot);
                    }
                } else {
                    // All 4 ways in this layer set were already touched in this frame:
                    // keep the definition in wire order and pin subsequent users inline.
                    inline_layer_dirty[i] = true;
                    let copy = private.get_or_insert_with(|| app.clone());
                    LayerTemplate::list(copy, underlay)[index] = LayerRef::Define(assigned_slot, inner.clone());
                }
            }
        }
    }
    if let Some(copy) = private {
        let idx = owned_apps.len();
        owned_apps.push(copy);
        Some(DeferredRef::DefineOwned(app_slot, idx))
    } else if inline {
        Some(DeferredRef::DefineCached(app_slot, app))
    } else {
        app_defs.push(BorrowedAppTableDef { slot: app_slot, app });
        Some(DeferredRef::Slot(app_slot))
    }
}

#[inline]
fn to_app_ref<'a>(d: DeferredRef<'a>, owned: &'a [BinaryApp]) -> BorrowedAppRef<'a> {
    match d {
        DeferredRef::Slot(s) => BorrowedAppRef::Slot(s),
        DeferredRef::DefineCached(s, a) => BorrowedAppRef::Define(s, a),
        DeferredRef::DefineOwned(s, i) => BorrowedAppRef::Define(s, &owned[i]),
        DeferredRef::InlineCached(a) => BorrowedAppRef::Inline(a),
    }
}

type RawRow<'a> = (&'a WireRow, &'a CachedWireBinary, DeferredRef<'a>);

#[derive(Default)]
struct WireScratch<'a> {
    owned: Vec<BinaryApp>,
    worlds: Vec<RawRow<'a>>,
    screens: Vec<RawRow<'a>>,
    layer_defs: Vec<BorrowedAppTableDef<'a>>,
    app_defs: Vec<BorrowedAppTableDef<'a>>,
    atoms: Vec<BorrowedAtomRow<'a>>,
    screen: Vec<BorrowedScreenRow<'a>>,
    poses: Vec<BinaryPoseDelta>,
    guard: Vec<u32>,
}

thread_local! {
    static WIRE_SCRATCH: std::cell::RefCell<WireScratch<'static>> = Default::default();
}

impl WireScratch<'_> {
    fn into_empty(mut self) -> WireScratch<'static> {
        self.poses.clear();
        self.guard.clear();
        // Only the allocation crosses frames. Empty each borrowed vector
        // before widening its lifetime. A panic simply drops the local buffers.
        macro_rules! empty {
            ($field:ident, $ty:ident) => {{
                self.$field.clear();
                // SAFETY: identical element type and layout, no live references.
                unsafe { std::mem::transmute::<Vec<$ty<'_>>, Vec<$ty<'static>>>(self.$field) }
            }};
        }
        WireScratch {
            poses: self.poses,
            guard: self.guard,
            worlds: empty!(worlds, RawRow),
            screens: empty!(screens, RawRow),
            layer_defs: empty!(layer_defs, BorrowedAppTableDef),
            app_defs: empty!(app_defs, BorrowedAppTableDef),
            atoms: empty!(atoms, BorrowedAtomRow),
            screen: empty!(screen, BorrowedScreenRow),
            ..Default::default()
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn encode_wire_binary_with_anim(
    header: Header,
    icon_size: (u16, u16),
    atoms: WireSeq,
    screen: WireSeq,
    delta: Option<(&[WireRef], &[WireRef])>,
    atom_order: OrderUpdate,
    screen_order: OrderUpdate,
    poses: &[PoseDelta],
    extras_in: BinaryViewExtras<'_>,
    client_anim: Option<&str>,
    dict: &dictionary::Dictionary,
    state: &mut BinaryClientState,
    opts: EncodeOptions,
) -> Vec<u8> {
    let is_delta = delta.is_some();
    if !is_delta {
        state.reset();
    } else {
        state.known_appearances.begin_frame();
        state.known_layers.begin_frame();
    }
    state.seq = state.seq.wrapping_add(1);

    let mut slot_touched = [false; APP_SLOTS];
    let mut layer_slot_touched = [false; LAYER_SLOTS];
    let mut inline_layer_dirty = [false; LAYER_SLOTS];
    let use_dict = extras_in.compact_dict;
    if use_dict {
        state.known_appearances.ensure_len(APP_SLOTS);
    }

    let WireScratch {
        owned: mut owned_apps,
        worlds: mut raw_atoms, screens: mut raw_screen, mut layer_defs, mut app_defs,
        atoms: mut bin_atoms, screen: mut bin_screen, poses: mut bin_poses, guard: mut edge_guard,
    } = WIRE_SCRATCH.with(std::cell::RefCell::take);

    for (seq, changed, is_screen, raw) in [
        (atoms, delta.map(|p| p.0), false, &mut raw_atoms),
        (screen, delta.map(|p| p.1), true, &mut raw_screen),
    ] {
        raw.reserve(changed.map_or_else(|| seq.len(), <[WireRef]>::len));
        let mut visit = |r: WireRef| {
            let row = r.get();
            let cached = row.binary_cache.get_or_init(|| Box::new(if is_screen {
                CachedWireBinary::from_screen_row(row)
            } else {
                CachedWireBinary::from_world_row(row)
            }));
            let valid = matches!((&cached.kind, is_screen),
                (CachedRowKind::World { .. }, false) | (CachedRowKind::Screen { .. }, true));
            let dref = valid.then(|| resolve_deferred(row, cached, dict, state, &mut slot_touched,
                &mut layer_slot_touched, &mut inline_layer_dirty, &mut layer_defs,
                &mut app_defs, &mut owned_apps, use_dict)).flatten().unwrap_or_else(|| {
                dmrb_warn("row_fallback", row.id, "invalid envelope or appearance");
                DeferredRef::InlineCached(&EMPTY_BINARY_APP)
            });
            raw.push((row, &**cached, dref));
        };
        if let Some(changed) = changed {
            changed.iter().copied().for_each(visit);
        } else {
            seq.for_each(|_, row| visit(WireRef::from_row(row)));
        }
    }

    bin_atoms.extend(raw_atoms
        .drain(..)
        .map(|(row, cached, dref)| match &cached.kind {
            CachedRowKind::World { x, y, rank, name, glide, image } => BorrowedAtomRow {
                id: row.id.0,
                x: *x,
                y: *y,
                rank: *rank,
                name,
                app: to_app_ref(dref, &owned_apps),
                glide: *glide,
                image: image.as_ref(),
            },
            _ => BorrowedAtomRow {
                id: row.id.0,
                x: header.cx,
                y: header.cy,
                rank: 1,
                name: "",
                app: BorrowedAppRef::Inline(&EMPTY_BINARY_APP),
                glide: None,
                image: None,
            },
        }));

    bin_screen.extend(raw_screen
        .drain(..)
        .map(|(row, cached, dref)| match &cached.kind {
            CachedRowKind::Screen { screen_loc, name } => BorrowedScreenRow {
                id: row.id.0,
                screen_loc,
                name,
                app: to_app_ref(dref, &owned_apps),
            },
            _ => BorrowedScreenRow {
                id: row.id.0,
                screen_loc: "",
                name: "",
                app: BorrowedAppRef::Inline(&EMPTY_BINARY_APP),
            },
        }));

    bin_poses.extend(poses
        .iter()
        .map(|p| BinaryPoseDelta {
            id: p.id.0,
            x: p.x,
            y: p.y,
            sx: p.sx.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
            sy: p.sy.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
            dir: p.dir,
            glide: f32::from_bits(p.glide),
        }));

    edge_guard.extend(extras_in.edge_guard.iter().map(|id| id.0));
    edge_guard.sort_unstable();
    let eye_glide = {
        let g = f32::from_bits(extras_in.eye.glide);
        (g.is_finite() && g != 0.0).then_some(g)
    };
    let eye_pixel = {
        let px = f32::from_bits(extras_in.eye.pixel[0]);
        let py = f32::from_bits(extras_in.eye.pixel[1]);
        (px.is_finite() && py.is_finite() && (px != 0.0 || py != 0.0)).then_some([px, py])
    };
    let extras = ViewExtras {
        ack_seq:extras_in.ext2.and_then(|x|x.ack_seq),
        eye_step_frac:extras_in.ext2.and_then(|x|x.eye_step_frac),
        visible_lights:extras_in.ext2.map(|x|x.visible_lights.clone()).unwrap_or_default(),
        sight_solid_opaque:extras_in.ext2.and_then(|x|x.sight_solid_opaque.clone()),
        mob_id: Some(extras_in.eye.mob.0),
        eye_id: Some(extras_in.eye.id.0),
        eye_mount: extras_in.eye.mount.map(|m| m.0),
        eye_step: (extras_in.eye.step != [0, 0]).then_some(extras_in.eye.step),
        eye_glide,
        sight_flags: extras_in.sight_flags,
        sight_shade: extras_in.sight_shade.map(|bits| BitMask::from_bools(bits, true)),
        sight_opaque: extras_in.sight_opaque.map(|bits| BitMask::from_bools(bits, false)),
        sight_turf_opaque: extras_in.sight_turf_opaque.map(|bits| BitMask::from_bools(bits, false)),
        edge_guard,
        edge_forget: extras_in.edge_forget.to_vec(),
        move_trace: extras_in.trace_move.map(|m| BinaryMoveTrace {
            seq: m.seq, path: m.path.to_owned(), dx: m.dx, dy: m.dy,
        }),
        cz_present: true,
        ac_present: use_dict,
        eye_pixel,
        client_anim: client_anim.map(str::to_owned),
    };

    let empty_order = OrderUpdate::Unchanged;
    let frame = BorrowedViewFrame {
        header: ViewHeader::from_extents(
            state.seq,
            is_delta,
            header.pipeline,
            header.cx,
            header.cy,
            extras_in.eye.z,
            header.rx,
            header.ry,
            icon_size,
            extras_in.time,
            f32::from_bits(header.tl),
        ),
        layer_defs: &layer_defs,
        app_defs: &app_defs,
        atoms: &bin_atoms,
        poses: &bin_poses,
        atom_order: if is_delta { &atom_order } else { &empty_order },
        screen: &bin_screen,
        screen_order: if is_delta { &screen_order } else { &empty_order },
        extras: &extras,
    };
    let packet = encode_view_frame_borrowed(&frame, opts);
    // Recycle borrowed buffers before moving their backing appearance vectors.
    let mut scratch = WireScratch {
        worlds: raw_atoms, screens: raw_screen, layer_defs, app_defs,
        atoms: bin_atoms, screen: bin_screen, poses: bin_poses, guard: extras.edge_guard,
        ..Default::default()
    }.into_empty();
    if scratch.atoms.capacity() <= 65536 && scratch.screen.capacity() <= 16384
        && owned_apps.capacity() <= 16384 && scratch.layer_defs.capacity() <= 16384
    {
        owned_apps.clear();
        scratch.owned = owned_apps;
        WIRE_SCRATCH.with(|slot| slot.replace(scratch));
    }
    packet
}

/// Safe single-threaded convenience wrapper over `encode_wire_binary`.
#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub(super) fn encode_view_binary(
    header: Header,
    icon_size: (u16, u16),
    atoms: &[Handle],
    screen: &[Handle],
    delta: Option<(&[Handle], &[Handle])>,
    atom_order: OrderUpdate,
    screen_order: OrderUpdate,
    poses: &[PoseDelta],
    extras: BinaryViewExtras<'_>,
    dict: &dictionary::Dictionary,
    state: &mut BinaryClientState,
    opts: EncodeOptions,
) -> Vec<u8> {
    encode_view_binary_with_anim(
        header,
        icon_size,
        atoms,
        screen,
        delta,
        atom_order,
        screen_order,
        poses,
        extras,
        None,
        dict,
        state,
        opts,
    )
}

/// Safe single-threaded convenience wrapper over `encode_wire_binary_with_anim`.
#[allow(clippy::too_many_arguments)]
pub(super) fn encode_view_binary_with_anim(
    header: Header,
    icon_size: (u16, u16),
    atoms: &[Handle],
    screen: &[Handle],
    delta: Option<(&[Handle], &[Handle])>,
    atom_order: OrderUpdate,
    screen_order: OrderUpdate,
    poses: &[PoseDelta],
    extras: BinaryViewExtras<'_>,
    client_anim: Option<&str>,
    dict: &dictionary::Dictionary,
    state: &mut BinaryClientState,
    opts: EncodeOptions,
) -> Vec<u8> {
    let changed_a: Vec<WireRef>;
    let changed_s: Vec<WireRef>;
    let delta_refs = match delta {
        Some((ca, cs)) => {
            changed_a = ca.iter().map(WireRef::from_handle).collect();
            changed_s = cs.iter().map(WireRef::from_handle).collect();
            Some((changed_a.as_slice(), changed_s.as_slice()))
        }
        None => None,
    };
    // SAFETY: All `Handle` slices stay live and immutable for the duration of `encode_wire_binary_with_anim`.
    unsafe {
        encode_wire_binary_with_anim(
            header,
            icon_size,
            WireSeq::Slice(rows::HandleSlice::from_slice(atoms)),
            WireSeq::Slice(rows::HandleSlice::from_slice(screen)),
            delta_refs,
            atom_order,
            screen_order,
            poses,
            extras,
            client_anim,
            dict,
            state,
            opts,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dmrun_protocol::binary_view::{
        app_to_json, decode_chunk_rows, decode_view_frame, frame_from_json, frame_to_json, BinaryViewStreamDecoder,
        EncodeOptions,
    };

    fn json_numerically_eq(a: &serde_json::Value, b: &serde_json::Value) -> bool {
        match (a, b) {
            (serde_json::Value::Number(x), serde_json::Value::Number(y)) => {
                if x == y {
                    true
                } else {
                    match (x.as_f64(), y.as_f64()) {
                        (Some(fx), Some(fy)) => (fx - fy).abs() <= 1e-5,
                        _ => false,
                    }
                }
            }
            (serde_json::Value::Array(xs), serde_json::Value::Array(ys)) => {
                xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| json_numerically_eq(x, y))
            }
            (serde_json::Value::Object(xs), serde_json::Value::Object(ys)) => {
                xs.len() == ys.len()
                    && xs.iter().all(|(k, xv)| ys.get(k).is_some_and(|yv| json_numerically_eq(xv, yv)))
            }
            _ => a == b,
        }
    }

    #[test]
    fn server_binary_wire_adapter_matches_json_view_stream_field_for_field() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("bin_parity.dme");
        std::fs::write(
            &dme,
            r#"
/world
    maxx = 16
    maxy = 16
    maxz = 1
    view = "11x9"
    turf = /turf/floor
    mob = /mob/crew
/turf/floor
    name = "floor"
    icon = 'floor.dmi'
    icon_state = "tile"
/turf/wall
    name = "wall"
    icon = 'wall.dmi'
    icon_state = "wall"
    opacity = 1
/obj/crate
    name = "crate"
    icon = 'crate.dmi'
    icon_state = "closed"
/obj/hud_btn
    name = "HUD"
    icon = 'hud.dmi'
    icon_state = "btn"
    screen_loc = "1,1"
/mob/crew
    name = "Crew"
    icon = 'mob.dmi'
    icon_state = "stand"
    glide_size = 8
/world/New()
    ..()
    for(var/x in 1 to 16)
        new /turf/wall(locate(x, 1, 1))
        new /turf/wall(locate(x, 16, 1))
    new /obj/crate(locate(7, 8, 1))
/mob/crew/Login()
    ..()
    loc = locate(6, 8, 1)
"#,
        )
        .unwrap();

        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let (tx, rx) = std::sync::mpsc::channel();
        let login = crate::net::Login {
            key: "BinTest".into(),
            locale: "en".into(),
            address: "127.0.0.1".into(),
            token: String::new(),
            cid: String::new(),
            view_delta: false,
        };
        let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));
        let mob = vm.client_mob(client).unwrap();
        let hud = vm.instantiate(vm.find_type("/obj/hud_btn").unwrap()).unwrap();
        vm.set_var(&Value::Ref(client), "screen", Value::list(vec![Value::Ref(hud)])).unwrap();

        let dict = dictionary::Dictionary::default();
        let mut bin_state = BinaryClientState::default();
        let mut stream_dec = BinaryViewStreamDecoder::default();
        let mut prev_atoms = Rows::default();
        let mut prev_screen = Rows::default();

        for step in 0..3 {
            if step == 1 {
                let next_turf = *vm.grid.get(&(7, 8, 1)).unwrap();
                vm.relocate(mob, Some(next_turf));
                vm.set_var(&Value::Ref(mob), "dir", Value::Num(4.0)).unwrap();
            } else if step == 2 {
                let crate_id = vm
                    .obj(*vm.grid.get(&(7, 8, 1)).unwrap())
                    .unwrap()
                    .contents
                    .iter()
                    .find(|&id| vm.obj(id).is_some_and(|o| o.kind == Kind::Obj))
                    .unwrap();
                vm.set_var(&Value::Ref(crate_id), "icon_state", Value::str("open")).unwrap();
            }
            vm.send_views();
            let json_str = rx
                .try_iter()
                .filter(|s| s.contains("\"t\":\"view\""))
                .last()
                .expect("expected full JSON view");
            let json_val: serde_json::Value = serde_json::from_str(&json_str).unwrap();

            let from_j = frame_from_json(&json_val, step + 1, vm.world_icon_size()).unwrap();
            let bytes_j = dmrun_protocol::binary_view::encode_view_frame(&from_j, EncodeOptions::auto_deflate(128));
            let dec_j = decode_view_frame(&bytes_j).unwrap();
            let back_j = frame_to_json(&dec_j);
            assert!(json_numerically_eq(&back_j, &json_val), "step {step}: JSON->DMRB->JSON mismatch");

            let snap = vm.clients[&client].last_snapshot.as_ref().unwrap();
            let cur_atoms = &snap.atoms.order;
            let cur_screen = &snap.screen.order;
            let is_delta = step > 0;

            let mut changed_a = Vec::new();
            let mut changed_s = Vec::new();
            let mut poses = Vec::new();
            let mut atom_order = OrderUpdate::Unchanged;
            let mut screen_order = OrderUpdate::Unchanged;

            if is_delta {
                atom_order = build_order_runs(&prev_atoms.order, &prev_atoms.index, cur_atoms);
                screen_order = build_order_runs(&prev_screen.order, &prev_screen.index, cur_screen);
                let mut incoming_a = cur_atoms.clone();
                let mut patches_a = Vec::new();
                prev_atoms.update(&mut incoming_a, &mut patches_a, &mut changed_a, None, Some(&mut poses));
                let mut incoming_s = cur_screen.clone();
                let mut patches_s = Vec::new();
                prev_screen.update(&mut incoming_s, &mut patches_s, &mut changed_s, None, None);
            } else {
                let mut incoming_a = cur_atoms.clone();
                let mut patches_a = Vec::new();
                prev_atoms.update(&mut incoming_a, &mut patches_a, &mut changed_a, None, None);
                let mut incoming_s = cur_screen.clone();
                let mut patches_s = Vec::new();
                prev_screen.update(&mut incoming_s, &mut patches_s, &mut changed_s, None, None);
            }

            let bin_pkt = encode_view_binary(
                snap.header,
                vm.world_icon_size(),
                cur_atoms,
                cur_screen,
                is_delta.then_some((changed_a.as_slice(), changed_s.as_slice())),
                atom_order,
                screen_order,
                &poses,
                BinaryViewExtras {
                    ext2:None,
                    eye: snap.eye.unwrap(),
                    time: None,
                    edge_guard: &snap.edge_guard,
                    edge_forget: &[],
                    sight_shade: snap.sight_shade.as_deref(),
                    sight_opaque: snap.sight_opaque.as_deref(),
                    sight_turf_opaque: snap.sight_turf_opaque.as_deref(),
                    sight_flags: snap.sight_flags,
                    trace_move: None,
                    compact_dict: true,
                },
                &dict,
                &mut bin_state,
                EncodeOptions::raw(),
            );
            assert!(
                bin_pkt.len() < json_str.len(),
                "DMRB ({} B) should be smaller than full JSON ({} B) on step {step}",
                bin_pkt.len(),
                json_str.len()
            );

            let resolved = stream_dec.decode_and_apply(&bin_pkt).expect("decode DMRB stream");
            let expected_atoms = json_val["atoms"].as_array().unwrap();
            assert_eq!(resolved.atoms.len(), expected_atoms.len(), "atom count mismatch on step {step}");
            for (ra, ea) in resolved.atoms.iter().zip(expected_atoms.iter()) {
                assert_eq!(ra.id, ea[0].as_u64().unwrap() as u32);
                assert_eq!(ra.x, ea[1].as_i64().unwrap() as i32);
                assert_eq!(ra.y, ea[2].as_i64().unwrap() as i32);
                assert_eq!(ra.rank, ea[3].as_u64().unwrap() as u8);
                assert_eq!(ra.name, ea[4].as_str().unwrap());
                let ra_app = app_to_json(&ra.app);
                assert!(
                    json_numerically_eq(&ra_app, &ea[5]),
                    "step {step} atom {}: app mismatch\nbin={ra_app}\njson={}",
                    ra.id,
                    ea[5]
                );
            }
            let expected_screen = json_val["screen"].as_array().unwrap();
            assert_eq!(resolved.screen.len(), expected_screen.len(), "screen count mismatch on step {step}");
            for (rs, es) in resolved.screen.iter().zip(expected_screen.iter()) {
                assert_eq!(rs.id, es[0].as_u64().unwrap() as u32);
                assert_eq!(rs.screen_loc, es[1].as_str().unwrap());
                assert_eq!(rs.name, es[2].as_str().unwrap());
                assert!(json_numerically_eq(&app_to_json(&rs.app), &es[3]));
            }

            let chunk_bytes = encode_chunk_handles(1, 1, cur_atoms, &dict);
            let decoded_chunk = decode_chunk_rows(1, 1, &chunk_bytes).expect("decode chunk handles");
            assert_eq!(decoded_chunk.len(), cur_atoms.len());
        }
    }

    #[test]
    fn screen_layer_collision_does_not_hoist_into_app_defs_over_inline_atom() {
        let dict = dictionary::Dictionary::default();

        // Verify layer_slot_tag uses the full LAYER_SLOTS (2048) range, not APP_SLOTS (1024).
        let saw_upper_half = (0..256u32).any(|k| {
            let s = format!(r#"{{"i":"icons/probe.dmi","s":"probe_{k}","l":-1,"p":-32767}}"#);
            usize::from(dict.layer_slot_tag(&s).slot) >= APP_SLOTS
        });
        assert!(saw_upper_half, "layer_slot_tag must utilize slots >= APP_SLOTS ({APP_SLOTS})");

        let make_overlay_app = |icon: &str, state: &str| BinaryApp {
            icon: Some(icon.to_string()),
            icon_state: Some(state.to_string()),
            layer: Some(-1.0),
            plane: Some(-32767.0),
            ..Default::default()
        };
        let target_lslot = dict
            .binary_layer_slot_tag(&make_overlay_app("icons/mob/actions/backgrounds.dmi", "ab_goldborder"))
            .expect("ab_goldborder within layer size bounds")
            .slot;

        // Find a distinct human overlay state that hashes to the exact same 4-way layer set as `ab_goldborder`.
        let mob_ov_state = (0..100_000u32)
            .find_map(|k| {
                let st = format!("armor_plate_{k}");
                let candidate = make_overlay_app("icons/mob/human.dmi", &st);
                (dict.binary_layer_slot_tag(&candidate).map(|t| t.slot) == Some(target_lslot)).then_some(st)
            })
            .expect("expected colliding human overlay state for target layer slot");

        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("layer_hoist_collision.dme");
        std::fs::write(
            &dme,
            format!(
                r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
    view = "5x5"
    turf = /turf/floor
    mob = /mob/admin
/turf/floor
    icon = 'floor.dmi'
    icon_state = "tile"
/obj/seed
    name = "seed"
    icon = 'icons/mob/human.dmi'
    icon_state = "seed"
/obj/decoy
    name = "decoy"
    icon = 'decoy.dmi'
    icon_state = "decoy_0"
/obj/hud_btn
    name = "Toggle Internals"
    icon = 'icons/mob/actions/actions_items.dmi'
    icon_state = "internals"
    screen_loc = "1,1"
/obj/hud_btn_copy
    name = "Toggle Internals Copy"
    icon = 'icons/mob/actions/actions_items.dmi'
    icon_state = "internals_alt"
    screen_loc = "2,1"
/mob/admin
    name = "Admin"
    icon = 'icons/mob/human.dmi'
    icon_state = "human"
/mob/admin/Login()
    ..()
    loc = locate(3, 3, 1)
    var/image/mob_ov = image('icons/mob/human.dmi', "{mob_ov_state}")
    var/image/pad1 = image('icons/mob/human.dmi', "uniform_bluespace_tech_pad_a")
    var/image/pad2 = image('icons/mob/human.dmi', "uniform_bluespace_tech_pad_b")
    var/image/pad3 = image('icons/mob/human.dmi', "uniform_bluespace_tech_pad_c")
    var/obj/seed/S = new(locate(2, 3, 1))
    S.overlays = list(mob_ov, pad1, pad2, pad3)
    new /obj/decoy(locate(2, 3, 1))
    overlays = list(mob_ov, pad1, pad2, pad3)
    var/image/gold = image('icons/mob/actions/backgrounds.dmi', "ab_goldborder")
    var/image/bg1 = image('icons/mob/actions/backgrounds.dmi', "bg_default_border_pad_a")
    var/image/bg2 = image('icons/mob/actions/backgrounds.dmi', "bg_default_border_pad_b")
    var/image/bg3 = image('icons/mob/actions/backgrounds.dmi', "bg_default_border_pad_c")
    var/obj/hud_btn/B1 = new
    B1.overlays = list(gold, bg1, bg2, bg3)
    var/obj/hud_btn_copy/B2 = new
    B2.overlays = list(gold, bg1, bg2, bg3)
    client.screen = list(B1, B2)
"#
            ),
        )
        .unwrap();

        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let (tx, rx) = std::sync::mpsc::channel();
        let login = crate::net::Login {
            key: "AdminTest".into(),
            locale: "en".into(),
            address: "127.0.0.1".into(),
            token: String::new(),
            cid: String::new(),
            view_delta: false,
        };
        let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));
        let mob = vm.client_mob(client).unwrap();
        let decoy = vm
            .obj(*vm.grid.get(&(2, 3, 1)).unwrap())
            .unwrap()
            .contents
            .iter()
            .find(|&id| vm.obj(id).is_some_and(|o| vm.type_path(o.ty) == "/obj/decoy"))
            .unwrap();

        // First view discovers the admin mob's exact appearance slot and the decoy's base JSON template.
        vm.send_views();
        let _ = rx.try_iter().count();
        let (admin_slot, decoy_template) = {
            let snap = vm.clients[&client].last_snapshot.as_ref().unwrap();
            let admin_row = snap.atoms.order.iter().find(|r| r.id == mob).expect("admin row");
            let admin_app = &admin_row.json[admin_row.appearance.clone()];
            assert!(admin_app.len() >= 256, "admin appearance must trigger layer compression");
            let decoy_row = snap.atoms.order.iter().find(|r| r.id == decoy).expect("decoy row");
            let decoy_app = decoy_row.json[decoy_row.appearance.clone()].to_string();
            (dict.slot_tag(admin_app).slot, decoy_app)
        };

        // Pick a decoy icon_state whose appearance JSON hashes to the exact same APP_SLOT as `admin`,
        // forcing `admin` to be emitted inline in Section 4 (`AppRef::Define`) after `decoy` touches that slot.
        let decoy_state = (0..100_000u32)
            .find_map(|k| {
                let st = format!("decoy_{k}");
                let candidate = decoy_template.replace("decoy_0", &st);
                (dict.slot_tag(&candidate).slot == admin_slot).then_some(st)
            })
            .expect("expected colliding decoy appearance state");
        vm.set_var(&Value::Ref(decoy), "icon_state", Value::str(&decoy_state)).unwrap();

        vm.send_views();
        let json_str = rx
            .try_iter()
            .filter(|s| s.contains("\"t\":\"view\""))
            .last()
            .expect("expected JSON view");
        let json_val: serde_json::Value = serde_json::from_str(&json_str).unwrap();

        let snap = vm.clients[&client].last_snapshot.as_ref().unwrap();
        let decoy_pos = snap.atoms.order.iter().position(|r| r.id == decoy).unwrap();
        let admin_pos = snap.atoms.order.iter().position(|r| r.id == mob).unwrap();
        assert!(decoy_pos < admin_pos, "decoy must precede admin so admin is emitted inline");

        let mut bin_state = BinaryClientState::default();
        let bin_pkt = encode_view_binary(
            snap.header,
            vm.world_icon_size(),
            &snap.atoms.order,
            &snap.screen.order,
            None,
            OrderUpdate::Unchanged,
            OrderUpdate::Unchanged,
            &[],
            BinaryViewExtras {
                ext2:None,
                eye: snap.eye.unwrap(),
                time: None,
                edge_guard: &snap.edge_guard,
                edge_forget: &[],
                sight_shade: snap.sight_shade.as_deref(),
                sight_opaque: snap.sight_opaque.as_deref(),
                sight_turf_opaque: snap.sight_turf_opaque.as_deref(),
                sight_flags: snap.sight_flags,
                trace_move: None,
                compact_dict: true,
            },
            &dict,
            &mut bin_state,
            EncodeOptions::raw(),
        );

        let mut stream_dec = BinaryViewStreamDecoder::default();
        let resolved = stream_dec.decode_and_apply(&bin_pkt).expect("decode DMRB frame");

        // Admin mob MUST keep its own human overlay and NEVER receive `ab_goldborder` from Section 6.
        let resolved_admin = resolved.atoms.iter().find(|a| a.id == mob.0).expect("resolved admin");
        let admin_json = app_to_json(&resolved_admin.app);
        let admin_states: Vec<&str> = admin_json["o"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|o| o["s"].as_str())
            .collect();
        assert!(
            admin_states.contains(&mob_ov_state.as_str()),
            "admin lost its own overlay: {admin_states:?}"
        );
        assert!(
            !admin_states.contains(&"ab_goldborder"),
            "screen overlay ab_goldborder leaked onto world atom via hoisted app_def: {admin_states:?}"
        );

        // Both screen buttons MUST retain `ab_goldborder` (proving `inline_layer_dirty` kept B2 in order too).
        for row in &resolved.screen {
            let s_json = app_to_json(&row.app);
            let states: Vec<&str> = s_json["o"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|o| o["s"].as_str())
                .collect();
            assert!(
                states.contains(&"ab_goldborder"),
                "screen object {} lost ab_goldborder: {states:?}",
                row.name
            );
            assert!(
                !states.contains(&mob_ov_state.as_str()),
                "world overlay leaked onto screen object {}: {states:?}",
                row.name
            );
        }

        // Full parity check against JSON view.
        let expected_atoms = json_val["atoms"].as_array().unwrap();
        for (ra, ea) in resolved.atoms.iter().zip(expected_atoms.iter()) {
            assert!(
                json_numerically_eq(&app_to_json(&ra.app), &ea[5]),
                "atom {} mismatch:\nbin={}\njson={}",
                ra.id,
                app_to_json(&ra.app),
                ea[5]
            );
        }
        let expected_screen = json_val["screen"].as_array().unwrap();
        for (rs, es) in resolved.screen.iter().zip(expected_screen.iter()) {
            assert!(
                json_numerically_eq(&app_to_json(&rs.app), &es[3]),
                "screen {} mismatch:\nbin={}\njson={}",
                rs.id,
                app_to_json(&rs.app),
                es[3]
            );
        }
    }

    #[test]
    fn dmrb_resilient_to_hex_color_list_null_glide_and_never_drops_order_rows() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("color_list_dmrb.dme");
        std::fs::write(
            &dme,
            r##"
/world
    maxx = 5
    maxy = 5
    maxz = 1
/turf/floor
    icon = 'floor.dmi'
    icon_state = "floor"
/obj/colored
    icon = 'item.dmi'
    icon_state = "box"
/mob/viewer
    icon = 'mob.dmi'
    icon_state = "body"
/world/New()
    for(var/x = 1 to maxx)
        for(var/y = 1 to maxy)
            new /turf/floor(locate(x, y, 1))
    var/obj/colored/C = new(locate(3, 3, 1))
    C.color = list("#A7A19E", "#756F6D", "#4F4948", null, "#100808")
/client/New()
    mob = new /mob/viewer(locate(3, 3, 1))
"##,
        )
        .unwrap();

        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        let login = crate::net::Login {
            key: "Tester".into(),
            locale: "en".into(),
            address: "127.0.0.1".into(),
            token: String::new(),
            cid: String::new(),
            view_delta: false,
        };
        let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));
        vm.send_views();
        let snap = vm.clients[&client].last_snapshot.as_ref().expect("snapshot");
        let dict = dictionary::Dictionary::default();
        let mut bin_state = BinaryClientState::default();
        let pkt = encode_view_binary(
            snap.header,
            vm.world_icon_size(),
            &snap.atoms.order,
            &snap.screen.order,
            None,
            OrderUpdate::Unchanged,
            OrderUpdate::Unchanged,
            &[],
            BinaryViewExtras {
                ext2:None,
                eye: snap.eye.unwrap(),
                time: None,
                edge_guard: &snap.edge_guard,
                edge_forget: &[],
                sight_shade: snap.sight_shade.as_deref(),
                sight_opaque: snap.sight_opaque.as_deref(),
                sight_turf_opaque: snap.sight_turf_opaque.as_deref(),
                sight_flags: snap.sight_flags,
                trace_move: None,
                compact_dict: true,
            },
            &dict,
            &mut bin_state,
            EncodeOptions::raw(),
        );

        let mut dec = BinaryViewStreamDecoder::default();
        let resolved = dec.decode_and_apply(&pkt).expect("decode color-list DMRB frame");
        assert_eq!(resolved.atoms.len(), snap.atoms.order.len());
        let colored = resolved
            .atoms
            .iter()
            .find(|a| a.app.icon_state.as_deref() == Some("box"))
            .expect("hex-color-list atom must be present");
        let Some(binary_view::ColorSpec::Matrix(m)) = &colored.app.color else {
            panic!("expected 20-float ColorSpec::Matrix, got {:?}", colored.app.color);
        };
        assert_eq!(m.len(), 20);
        assert!((m[0] - 0xa7 as f32 / 255.0).abs() < 1e-6);
        assert_eq!(&m[12..16], &[0.0, 0.0, 0.0, 1.0]);

        // Verify parse_world_row_envelope handles `null` glide without failing.
        let null_glide_json = r#"[99,3,3,1,"box",{"i":"item.dmi","s":"box"},null]"#;
        let app_start = null_glide_json.find('{').unwrap();
        let app_end = null_glide_json.rfind('}').unwrap() + 1;
        let row = WireRow::test_stub(ObjId(99), null_glide_json, app_start..app_end);
        let parsed = parse_world_row_envelope(&row).expect("null glide envelope must parse");
        assert_eq!(parsed.0, 3);
        assert_eq!(parsed.1, 3);
        assert_eq!(parsed.4, None);

        // Verify a broken appearance JSON never poisons `known_appearances` and never drops a row.
        let bad_json = r#"[777,3,3,1,"broken",{invalid_json_app}]"#;
        let bad_start = bad_json.find('{').unwrap();
        let bad_end = bad_json.rfind('}').unwrap() + 1;
        let bad_row = WireRow::test_stub(ObjId(777), bad_json, bad_start..bad_end);
        let bad_handle = std::rc::Rc::new(super::rows::Row::test_from_wire(bad_row));
        let mut bad_state = BinaryClientState::default();
        let bad_pkt = encode_view_binary(
            snap.header,
            vm.world_icon_size(),
            std::slice::from_ref(&bad_handle),
            &[],
            None,
            OrderUpdate::Unchanged,
            OrderUpdate::Unchanged,
            &[],
            BinaryViewExtras {
                ext2:None,
                eye: snap.eye.unwrap(),
                time: None,
                edge_guard: &snap.edge_guard,
                edge_forget: &[],
                sight_shade: None,
                sight_opaque: None,
                sight_turf_opaque: None,
                sight_flags: 0,
                trace_move: None,
                compact_dict: true,
            },
            &dict,
            &mut bad_state,
            EncodeOptions::raw(),
        );
        // Slot table must not have been poisoned with an un-emitted tag.
        assert!(
            bad_state.known_appearances.is_all_empty(),
            "failed parsed_app must never poison state.known_appearances"
        );
        let mut bad_dec = BinaryViewStreamDecoder::default();
        let bad_resolved = bad_dec.decode_and_apply(&bad_pkt).expect("fallback frame must decode");
        assert_eq!(bad_resolved.atoms.len(), 1);
        assert_eq!(bad_resolved.atoms[0].id, 777);
    }

    #[test]
    fn binary_seq_stays_monotonic_across_client_mob_transfer() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("transfer_seq.dme");
        std::fs::write(
            &dme,
            r#"
/turf/floor
    icon = 'floor.dmi'
    icon_state = "tile"
/mob/observer
    icon = 'mob.dmi'
    icon_state = "ghost"
/mob/human
    icon = 'mob.dmi'
    icon_state = "human"
/world
    maxx = 5
    maxy = 5
    maxz = 1
    turf = /turf/floor
    mob = /mob/observer
/client/proc/respawn()
    mob = new /mob/human(locate(3, 3, 1))
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        let out = crate::net::WsOut::from_channel(tx);
        let login = crate::net::Login {
            key: "Spawner".into(),
            locale: "en".into(),
            token: String::new(),
            cid: "1".into(),
            address: "127.0.0.1".into(),
            view_delta: true,
        };
        let client = vm.connect(&login, out);
        vm.send_views();
        // Simulate binary_seq advancing to 42 on the connection before mob transfer (admin spawn / leave body).
        vm.clients.get_mut(&client).unwrap().binary_seq = 42;
        vm.call_proc(Value::Ref(client), "respawn", Vec::new(), Value::Null).unwrap();
        // transfer_client clears last_snapshot for a clean full resync, but must NEVER reset binary_seq!
        assert!(vm.clients[&client].last_snapshot.is_none());
        assert_eq!(vm.clients[&client].binary_seq, 42);
    }

    #[test]
    fn four_way_lru_eliminates_set_collisions_and_five_way_overflow_stays_ordered() {
        let dict = dictionary::Dictionary::default();
        let make_row = |id: u32, state: &str, forced_slot: u16| -> Handle {
            let app = format!(r#"{{"i":"turf.dmi","s":"{state}"}}"#);
            let json = format!(r#"[{id},2,2,0,"floor",{app}]"#);
            let app_start = json.find('{').unwrap();
            let app_end = json.rfind('}').unwrap() + 1;
            let row = WireRow::test_stub(ObjId(id), &json, app_start..app_end);
            let _ = row.slot_tag.set(dictionary::SlotTag {
                slot: forced_slot,
                tag: dict.tag(&app),
            });
            std::rc::Rc::new(super::rows::Row::test_from_wire(row))
        };

        // 4 distinct appearances forced into the same 4-way set (set 10 -> slots 40..44).
        let rows4: Vec<Handle> = (0..4)
            .map(|i| make_row(10 + i, &format!("lit_turf_{i}"), 41))
            .collect();
        let header = Header { cx: 2, cy: 2, rx: 3, ry: 3, tl: 0.5_f32.to_bits(), pipeline: true };
        let eye = Eye { id: ObjId(1), mob: ObjId(1), z: 1, step: [0, 0], glide: 0, mount: None, pixel: [0, 0] };
        let empty_guard = crate::fast::HashSet::default();
        let extras = || BinaryViewExtras {
            ext2: None,
            eye,
            time: Some(1.0),
            edge_guard: &empty_guard,
            edge_forget: &[],
            sight_shade: None,
            sight_opaque: None,
            sight_turf_opaque: None,
            sight_flags: 0,
            trace_move: None,
            compact_dict: true,
        };

        let mut state = BinaryClientState::default();
        let mut dec = BinaryViewStreamDecoder::default();

        // Frame 1 (Full): all 4 colliding appearances fit into the 4 ways (40..44) with 0 inline overwrites.
        let pkt1 = encode_view_binary(
            header, (32, 32), &rows4, &[], None,
            OrderUpdate::Unchanged, OrderUpdate::Unchanged, &[],
            extras(), &dict, &mut state, EncodeOptions::raw(),
        );
        let f1 = decode_view_frame(&pkt1).unwrap();
        assert_eq!(f1.app_defs.len(), 4, "all 4 colliding apps should be hoisted into distinct ways");
        assert!(f1.app_defs.iter().all(|d| (40..44).contains(&d.slot)));
        let r1 = dec.apply(&f1).unwrap();
        assert_eq!(r1.atoms.len(), 4);

        // Frame 2 (Delta re-emitting all 4 rows): 100% cache hits -> 0 app_defs and all AppRef::Slot!
        let pkt2 = encode_view_binary(
            header, (32, 32), &rows4, &[], Some((&rows4, &[])),
            OrderUpdate::Unchanged, OrderUpdate::Unchanged, &[],
            extras(), &dict, &mut state, EncodeOptions::raw(),
        );
        let f2 = decode_view_frame(&pkt2).unwrap();
        assert!(f2.app_defs.is_empty(), "all 4 ways must hit with 0 evictions");
        assert!(f2.atoms.iter().all(|a| matches!(a.app, AppRef::Slot(s) if (40..44).contains(&s))));
        let r2 = dec.apply(&f2).unwrap();
        for i in 0..4 {
            assert_eq!(r2.atoms[i].app.icon_state.as_deref(), Some(format!("lit_turf_{i}").as_str()));
        }

        // Frame 3 (Delta with a 5th colliding appearance in the same frame): stays inline in wire order!
        let mut rows5 = rows4.clone();
        rows5.push(make_row(14, "lit_turf_4", 41));
        let pkt3 = encode_view_binary(
            header, (32, 32), &rows5, &[], Some((&rows5, &[])),
            OrderUpdate::Full(vec![10, 11, 12, 13, 14]), OrderUpdate::Unchanged, &[],
            extras(), &dict, &mut state, EncodeOptions::raw(),
        );
        let f3 = decode_view_frame(&pkt3).unwrap();
        assert!(matches!(f3.atoms[4].app, AppRef::Define(s, _) if (40..44).contains(&s)));
        let r3 = dec.apply(&f3).unwrap();
        for i in 0..5 {
            assert_eq!(r3.atoms[i].app.icon_state.as_deref(), Some(format!("lit_turf_{i}").as_str()));
        }
    }
}
