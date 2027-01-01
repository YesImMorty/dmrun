use crate::fast::HashMap;
use crate::interp::*;
use crate::value::*;
use crate::world::view::QueryBox;
use super::rand::rand_below;
use super::state::Walk;
use super::util::{arg, num};

const COMPASS: [i32; 8] = [1, 5, 4, 6, 2, 10, 8, 9];

type PixelBox = (i32, i32, i32, i32, i32);
type PixelBoxF64 = (f64, f64, f64, f64, i32);

fn overlap(a: PixelBox, b: PixelBox) -> bool {
    a.4 == b.4 && a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

/// First and last tile under the pixels from `a` to `b`. The last one comes before the first for a point
/// between two tiles, and a box off the map counts for the nearest tile, as in BYOND.
fn bounds_tiles(a: f64, b: f64, size: u16, max: i32) -> (i32, i32) {
    let size = f64::from(size);
    let last = if b < 0.0 { 1 } else { (b / size).ceil() as i32 };
    (((a / size).floor() as i32 + 1).clamp(1, max.max(1)), last.min(max))
}

struct RandomStep {
    destination: ObjId,
    dir: i32,
    pixels: Option<(ObjId, i32, i32)>,
}

struct CarrierSpatialInfo {
    step_x: f64,
    step_y: f64,
    needs_pixel: bool,
    oversized: bool,
}

/// Positive angles turn counterclockwise in whole 45-degree steps.
pub fn turn_dir(dir: i32, angle: f32) -> i32 {
    match COMPASS.iter().position(|d| *d == dir) {
        Some(i) => {
            let steps = ((angle % 360.0) / 45.0) as i32;
            COMPASS[(i as i32 - steps).rem_euclid(8) as usize]
        }
        None => 0,
    }
}

/// Stack-allocated small set for spatial query area deduplication (<= 4 areas
/// covers almost every range/view query without heap or HashSet overhead, and
/// overflows into a reusable thread-local HashSet with zero heap allocation).
struct SmallObjSet<'a> {
    inline: [ObjId; 4],
    len: u8,
    overflowed: bool,
    overflow: &'a mut crate::fast::HashSet<ObjId>,
}

impl<'a> SmallObjSet<'a> {
    #[inline]
    fn new(overflow: &'a mut crate::fast::HashSet<ObjId>) -> Self {
        overflow.clear();
        Self { inline: [ObjId(0); 4], len: 0, overflowed: false, overflow }
    }

    #[inline]
    fn insert(&mut self, id: ObjId) -> bool {
        if self.overflowed {
            return self.overflow.insert(id);
        }
        let n = self.len as usize;
        if self.inline[..n].contains(&id) {
            return false;
        }
        if n < 4 {
            self.inline[n] = id;
            self.len = (n + 1) as u8;
            return true;
        }
        self.overflow.reserve(8);
        for &x in &self.inline {
            self.overflow.insert(x);
        }
        self.overflowed = true;
        self.overflow.insert(id)
    }
}

#[derive(Default)]
struct SpatialScratch {
    areas_overflow: crate::fast::HashSet<ObjId>,
    seen_multi: crate::fast::HashSet<ObjId>,
    oversized_seen_multi: crate::fast::HashSet<ObjId>,
    oversized_existing: crate::fast::HashSet<ObjId>,
}

impl SpatialScratch {
    fn clear(&mut self) {
        const MAX_CAP: usize = 4096;
        let reset = |set: &mut crate::fast::HashSet<ObjId>| {
            if set.capacity() > MAX_CAP {
                *set = crate::fast::HashSet::default();
            } else {
                set.clear();
            }
        };
        reset(&mut self.areas_overflow);
        reset(&mut self.seen_multi);
        reset(&mut self.oversized_seen_multi);
        reset(&mut self.oversized_existing);
    }
}

#[derive(Default)]
struct PathScratch {
    dist: HashMap<(i32, i32, i32), i32>,
    prev: HashMap<(i32, i32, i32), ((i32, i32, i32), i32)>,
    queue_dist: std::collections::VecDeque<((i32, i32, i32), i32)>,
    queue_pos: std::collections::VecDeque<(i32, i32, i32)>,
}

impl PathScratch {
    fn clear(&mut self) {
        const MAX_CAP: usize = 4096;
        if self.dist.capacity() > MAX_CAP {
            self.dist = HashMap::default();
        } else {
            self.dist.clear();
        }
        if self.prev.capacity() > MAX_CAP {
            self.prev = HashMap::default();
        } else {
            self.prev.clear();
        }
        if self.queue_dist.capacity() > MAX_CAP {
            self.queue_dist = std::collections::VecDeque::new();
        } else {
            self.queue_dist.clear();
        }
        if self.queue_pos.capacity() > MAX_CAP {
            self.queue_pos = std::collections::VecDeque::new();
        } else {
            self.queue_pos.clear();
        }
    }
}

thread_local! {
    static SPATIAL_SCRATCH: std::cell::RefCell<SpatialScratch> = std::cell::RefCell::new(SpatialScratch::default());
    static PATH_SCRATCH: std::cell::RefCell<PathScratch> = std::cell::RefCell::new(PathScratch::default());
}

#[inline]
fn with_spatial_scratch<R>(f: impl FnOnce(&mut SpatialScratch) -> R) -> R {
    struct Guard<'a>(&'a mut SpatialScratch);
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            self.0.clear();
        }
    }
    SPATIAL_SCRATCH.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            let scoped = Guard(&mut guard);
            f(scoped.0)
        } else {
            let mut local = SpatialScratch::default();
            f(&mut local)
        }
    })
}

#[inline]
fn with_path_scratch<R>(f: impl FnOnce(&mut PathScratch) -> R) -> R {
    struct Guard<'a>(&'a mut PathScratch);
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            self.0.clear();
        }
    }
    PATH_SCRATCH.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            let scoped = Guard(&mut guard);
            f(scoped.0)
        } else {
            let mut local = PathScratch::default();
            f(&mut local)
        }
    })
}

const SIGHT_BLIND: i32 = 1;
const SIGHT_SEE_MOBS: i32 = 4;
const SIGHT_SEE_OBJS: i32 = 8;
const SIGHT_SEE_TURFS: i32 = 16;
const SIGHT_SEE_SELF: i32 = 32;
const SIGHT_SEE_THRU: i32 = 512;
const SIGHT_SEE_ALL_MATTER: i32 = SIGHT_SEE_MOBS | SIGHT_SEE_OBJS | SIGHT_SEE_TURFS;

impl Vm {
    #[inline]
    pub(crate) fn atom_invisibility(&self, id: ObjId) -> f32 {
        self.obj(id)
            .and_then(|o| o.vars.get_sym(sym::INVISIBILITY))
            .and_then(Value::as_num)
            .unwrap_or(0.0)
    }

    #[inline]
    fn mob_sight_flags(&self, id: ObjId) -> i32 {
        self.obj(id)
            .filter(|o| o.kind == Kind::Mob)
            .and_then(|o| o.vars.get_sym(sym::SIGHT))
            .and_then(Value::as_num)
            .unwrap_or(0.0) as i32
    }

    #[inline]
    fn mob_see_invisible(&self, id: ObjId) -> f32 {
        self.obj(id)
            .filter(|o| o.kind == Kind::Mob)
            .and_then(|o| o.vars.get_sym(sym::SEE_INVISIBLE))
            .and_then(Value::as_num)
            .unwrap_or(0.0)
    }

    #[inline]
    fn obj_sight_bit(kind: Kind) -> i32 {
        match kind {
            Kind::Mob => SIGHT_SEE_MOBS,
            Kind::Obj | Kind::Movable => SIGHT_SEE_OBJS,
            Kind::Turf | Kind::Area => SIGHT_SEE_TURFS,
            _ => 0,
        }
    }

    #[inline]
    fn obj_invisibility(o: &Obj) -> f32 {
        o.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).unwrap_or(0.0)
    }

    #[inline]
    fn mob_can_see_obj(viewer: ObjId, target: ObjId, obj: &Obj, sight: i32, see_invis: f32) -> bool {
        if sight & SIGHT_BLIND != 0 {
            return false;
        }
        let inv = Self::obj_invisibility(obj);
        if target == viewer {
            return inv <= see_invis || (sight & SIGHT_SEE_SELF != 0);
        }
        if inv <= see_invis {
            return true;
        }
        if inv > 100.0 {
            return false;
        }
        match obj.kind {
            Kind::Mob => sight & SIGHT_SEE_MOBS != 0,
            Kind::Obj | Kind::Movable => sight & SIGHT_SEE_OBJS != 0,
            Kind::Turf | Kind::Area => sight & SIGHT_SEE_TURFS != 0,
            _ => false,
        }
    }

    /// Visibility parameters for fused `for(var/turf/T in view/oview(...))` loops,
    /// matching `spatial_query("view" | "oview", ...)`.
    /// Returns `None` if `center` is a `BLIND` mob; otherwise returns
    /// `Some((bypass_los, see_invis, see_turfs))` where a turf `obj` is visible iff
    /// `inv <= see_invis || (see_turfs && inv <= 100.0)`.
    #[inline]
    pub(crate) fn view_turf_sight(&self, center: ObjId) -> Option<(bool, f32, bool)> {
        if self.obj(center).is_some_and(|o| o.kind == Kind::Mob) {
            let sight = self.mob_sight_flags(center);
            if sight & SIGHT_BLIND != 0 {
                return None;
            }
            let see_invis = self.mob_see_invisible(center);
            let bypass_los = (sight & SIGHT_SEE_THRU != 0)
                || (sight & SIGHT_SEE_ALL_MATTER == SIGHT_SEE_ALL_MATTER);
            Some((bypass_los, see_invis, (sight & SIGHT_SEE_TURFS) != 0))
        } else {
            Some((false, 100.0, false))
        }
    }

    /// Single-pass spatial collector: filters inline while each `&Obj` is loaded
    /// and emits `Value::Ref` directly into one pre-sized `Vec<Value>`, avoiding
    /// per-call `HashSet` heap allocations (reusable TLS scratch buffers + stack
    /// `SmallObjSet`), redundant `self.obj(area_id)` lookups, and secondary copies.
    #[allow(clippy::too_many_arguments)]
    fn collect_spatial_values(
        &self,
        center: ObjId,
        area: QueryBox,
        by_column: bool,
        exclude_center: bool,
        use_los: bool,
        include_contents: bool,
        need_areas: bool,
        scratch: &mut SpatialScratch,
        mut pred: impl FnMut(ObjId, &Obj) -> bool,
    ) -> (Vec<Value>, Option<std::rc::Rc<[bool]>>) {
        let Some(origin) = self.obj(center) else { return (Vec::new(), None) };
        if origin.kind == Kind::Area {
            if !include_contents {
                return (Vec::new(), None);
            }
            let mut out = Vec::with_capacity(origin.contents.len() + 1);
            if pred(center, origin) {
                out.push(Value::Ref(center));
            }
            for t in origin.contents.iter() {
                if let Some(turf) = self.obj(t) {
                    if pred(t, turf) {
                        out.push(Value::Ref(t));
                    }
                    for c in turf.contents.iter() {
                        if let Some(co) = self.obj(c) {
                            if pred(c, co) {
                                out.push(Value::Ref(c));
                            }
                        }
                    }
                }
            }
            return (out, None);
        }
        let mut out = Vec::new();
        if include_contents && !exclude_center && origin.kind != Kind::Turf {
            out.reserve(origin.contents.len());
            for id in origin.contents.iter() {
                if let Some(o) = self.obj(id) {
                    if pred(id, o) {
                        out.push(Value::Ref(id));
                    }
                }
            }
        }
        let loc = origin.loc;
        if origin.kind != Kind::Turf && loc.and_then(|id| self.obj(id)).is_some_and(|obj| obj.kind != Kind::Turf) {
            let parent = loc.unwrap();
            if let Some(obj) = self.obj(parent) {
                if pred(parent, obj) {
                    out.push(Value::Ref(parent));
                }
                for id in obj.contents.iter() {
                    if exclude_center && id == center {
                        continue;
                    }
                    if let Some(co) = self.obj(id) {
                        if pred(id, co) {
                            out.push(Value::Ref(id));
                        }
                    }
                }
            }
            return (out, None);
        }
        let Some((cx, cy, cz)) = self.coords(center) else {
            if include_contents && !exclude_center && pred(center, origin) {
                out.push(Value::Ref(center));
            }
            return (out, None);
        };
        let (rx, ry) = (area.west, area.south);
        let width = 2 * rx + 1;
        let seen = use_los.then(|| self.line_of_sight(cx, cy, cz, area));
        let tiles = area.clipped((cx, cy), self.maxx, self.maxy);
        if need_areas {
            let w = (tiles.west + tiles.east + 1).max(0) as usize;
            let h = (tiles.south + tiles.north + 1).max(0) as usize;
            out.reserve((w.saturating_mul(h) + 16).min(4096));
        }
        let has_multi = !self.ext.bound_locs.is_empty();
        let SpatialScratch { areas_overflow, seen_multi, .. } = scratch;
        seen_multi.clear();
        let mut areas = SmallObjSet::new(areas_overflow);
        let mut last_area: Option<ObjId> = None;
        let mut add_turf = |x: i32, y: i32| {
            if let Some(ref s) = seen {
                if !s[((y - cy + ry) * width + (x - cx + rx)) as usize] {
                    return;
                }
            }
            let Some(&turf) = self.grid.get(&(x, y, cz)) else { return };
            if exclude_center && turf == center {
                return;
            }
            let Some(obj) = self.obj(turf) else { return };
            if need_areas {
                if pred(turf, obj) {
                    out.push(Value::Ref(turf));
                }
                if let Some(area_id) = obj.loc {
                    if last_area != Some(area_id) {
                        last_area = Some(area_id);
                        if areas.insert(area_id) {
                            if let Some(ao) = self.obj(area_id) {
                                if ao.kind == Kind::Area && pred(area_id, ao) {
                                    out.push(Value::Ref(area_id));
                                }
                            }
                        }
                    }
                }
            }
            if !has_multi {
                for id in obj.contents.iter() {
                    if exclude_center && id == center {
                        continue;
                    }
                    if let Some(co) = self.obj(id) {
                        if pred(id, co) {
                            out.push(Value::Ref(id));
                        }
                    }
                }
            } else {
                for id in obj.contents.iter() {
                    if exclude_center && id == center {
                        continue;
                    }
                    if self.ext.bound_locs.contains_key(&id) && !seen_multi.insert(id) {
                        continue;
                    }
                    if let Some(co) = self.obj(id) {
                        if pred(id, co) {
                            out.push(Value::Ref(id));
                        }
                    }
                }
            }
        };
        if by_column {
            tiles.for_each_column(|x, y| add_turf(cx + x, cy + y));
        } else {
            tiles.for_each_ring(|x, y| add_turf(cx + x, cy + y));
        }
        (out, seen)
    }

    #[inline]
    fn tile_size_f64(&self) -> (f64, f64) {
        let tw = if self.icon_size.0 > 0 { f64::from(self.icon_size.0) } else { 32.0 };
        let th = if self.icon_size.1 > 0 { f64::from(self.icon_size.1) } else { 32.0 };
        (tw, th)
    }

    fn carrier_spatial_info(&self, id: ObjId, tw: f64, th: f64) -> CarrierSpatialInfo {
        let Some(obj) = self.obj(id) else {
            return CarrierSpatialInfo {
                step_x: 0.0,
                step_y: 0.0,
                needs_pixel: false,
                oversized: false,
            };
        };
        if !obj.kind.is_movable() {
            return CarrierSpatialInfo {
                step_x: 0.0,
                step_y: 0.0,
                needs_pixel: false,
                oversized: false,
            };
        }
        let step_x = super::pixel_ops::obj_num(obj, sym::STEP_X);
        let step_y = super::pixel_ops::obj_num(obj, sym::STEP_Y);
        let has_step = step_x != 0.0 || step_y != 0.0;

        let bw = obj
            .vars
            .get_sym(sym::BOUND_WIDTH)
            .and_then(Value::as_num)
            .filter(|v| v.is_finite())
            .map_or(tw, f64::from);
        let bh = obj
            .vars
            .get_sym(sym::BOUND_HEIGHT)
            .and_then(Value::as_num)
            .filter(|v| v.is_finite())
            .map_or(th, f64::from);
        let multi_bounds = bw > tw || bh > th;

        let mut mat_oversized = false;
        if let Some(v) = obj.vars.get_sym(sym::TRANSFORM) {
            if self.is_matrix(v) {
                let m = self.mat_of(v.as_ref().unwrap());
                let sx = f64::from(m[0]).hypot(f64::from(m[3]));
                let sy = f64::from(m[1]).hypot(f64::from(m[4]));
                if sx > 1.01 || sy > 1.01 || f64::from(m[2]).abs() > 16.0 || f64::from(m[5]).abs() > 16.0 {
                    mat_oversized = true;
                }
            }
        }

        let icon_oversized = !self.ext.oversized_entries.is_empty()
            && self.ext.oversized_entries.contains_key(&id)
            && obj
                .vars
                .get_sym(sym::ICON)
                .and_then(|v| self.icon_val_size_fast(v))
                .is_some_and(|(w, h)| f64::from(w) > tw || f64::from(h) >= th * 2.0);

        let oversized = mat_oversized || multi_bounds || icon_oversized;
        let needs_pixel = has_step || oversized;
        CarrierSpatialInfo {
            step_x,
            step_y,
            needs_pixel,
            oversized,
        }
    }

    /// Explicit grid-only escape hatch: classic tile Chebyshev distance even for pixel-shifted movables.
    pub(crate) fn native_grid_dist(&self, a: &[Value]) -> Value {
        let (a, b) = (arg(a, 0), arg(a, 1));
        match (
            a.as_ref().and_then(|x| self.coords(x)),
            b.as_ref().and_then(|x| self.coords(x)),
        ) {
            (Some(p), Some(q)) if a.as_ref() != b.as_ref() => {
                Value::Num(((p.0 - q.0).abs()).max((p.1 - q.1).abs()) as f32)
            }
            _ => no_dist(&a, &b),
        }
    }

    /// Explicit grid-only escape hatch: classic tile `dir_between` even for pixel-shifted movables.
    pub(crate) fn native_grid_dir(&self, a: &[Value]) -> Value {
        match (
            arg(a, 0).as_ref().and_then(|x| self.coords(x)),
            arg(a, 1).as_ref().and_then(|x| self.coords(x)),
        ) {
            (Some(p), Some(q)) => Value::Num(crate::world::dir_between(p, q) as f32),
            _ => Value::Num(0.0),
        }
    }

    /// Pixel- & oversized-aware `get_dist(A, B)` with strict turf-vs-turf and zero-offset fast paths.
    pub(crate) fn native_get_dist(&self, a: &[Value]) -> Value {
        let (va, vb) = (arg(a, 0), arg(a, 1));
        let (Some(id_a), Some(id_b)) = (va.as_ref(), vb.as_ref()) else {
            return no_dist(&va, &vb);
        };
        let (Some(oa), Some(ob)) = (self.obj(id_a), self.obj(id_b)) else {
            return no_dist(&va, &vb);
        };
        if id_a == id_b {
            return Value::Num(-1.0);
        }
        if oa.kind == Kind::Turf && ob.kind == Kind::Turf {
            let (p, q) = (oa.xyz, ob.xyz);
            return Value::Num((p.0 - q.0).abs().max((p.1 - q.1).abs()) as f32);
        }
        if !crate::world::player_pixel_movement_enabled() {
            return self.native_grid_dist(a);
        }
        let (Some((ca, p)), Some((cb, q))) = (
            self.atom_carrier_and_turf(id_a),
            self.atom_carrier_and_turf(id_b),
        ) else {
            return no_dist(&va, &vb);
        };
        if ca == cb {
            return Value::Num(0.0);
        }
        let grid_dist = (p.0 - q.0).abs().max((p.1 - q.1).abs()) as f32;
        if p.2 != q.2 {
            return Value::Num(grid_dist);
        }

        let (tw, th) = self.tile_size_f64();
        let info_a = self.carrier_spatial_info(ca, tw, th);
        let info_b = self.carrier_spatial_info(cb, tw, th);
        if !info_a.needs_pixel && !info_b.needs_pixel {
            return Value::Num(grid_dist);
        }

        let ax = f64::from(p.0 - 1) * tw + info_a.step_x;
        let ay = f64::from(p.1 - 1) * th + info_a.step_y;
        let bx = f64::from(q.0 - 1) * tw + info_b.step_x;
        let by = f64::from(q.1 - 1) * th + info_b.step_y;

        let center_cheb = (ax - bx).abs().max((ay - by).abs());
        let mut eff_px = center_cheb;

        if info_a.oversized || info_b.oversized {
            let core_a = if info_a.oversized {
                super::pixel_ops::shrunk_core_aabb(self.atom_fast_bounds_aabb(ca, ax, ay, tw, th), tw, th)
            } else {
                [ax, ay, ax, ay]
            };
            let core_b = if info_b.oversized {
                super::pixel_ops::shrunk_core_aabb(self.atom_fast_bounds_aabb(cb, bx, by, tw, th), tw, th)
            } else {
                [bx, by, bx, by]
            };
            let edge_cheb = super::pixel_ops::aabb_cheb_dist(core_a, core_b);
            eff_px = edge_cheb.min(center_cheb);
        }

        let tiles = if eff_px <= 0.0 {
            0.0
        } else {
            ((eff_px + (tw * 0.5 - 0.001)) / tw).floor()
        };
        Value::Num(tiles as f32)
    }

    /// Pixel-aware `get_dir(A, B)` with strict turf-vs-turf and zero-offset fast paths.
    pub(crate) fn native_get_dir(&self, a: &[Value]) -> Value {
        let (Some(id_a), Some(id_b)) = (arg(a, 0).as_ref(), arg(a, 1).as_ref()) else {
            return Value::Num(0.0);
        };
        let (Some(oa), Some(ob)) = (self.obj(id_a), self.obj(id_b)) else {
            return Value::Num(0.0);
        };
        if oa.kind == Kind::Turf && ob.kind == Kind::Turf {
            return Value::Num(crate::world::dir_between(oa.xyz, ob.xyz) as f32);
        }
        if !crate::world::player_pixel_movement_enabled() {
            return self.native_grid_dir(a);
        }
        let (Some((ca, p)), Some((cb, q))) = (
            self.atom_carrier_and_turf(id_a),
            self.atom_carrier_and_turf(id_b),
        ) else {
            return Value::Num(0.0);
        };
        if p.2 != q.2 {
            return Value::Num(crate::world::dir_between(p, q) as f32);
        }
        let (sa_x, sa_y) = self
            .obj(ca)
            .filter(|o| o.kind.is_movable())
            .map_or((0.0, 0.0), |o| {
                (
                    super::pixel_ops::obj_num(o, sym::STEP_X),
                    super::pixel_ops::obj_num(o, sym::STEP_Y),
                )
            });
        let (sb_x, sb_y) = self
            .obj(cb)
            .filter(|o| o.kind.is_movable())
            .map_or((0.0, 0.0), |o| {
                (
                    super::pixel_ops::obj_num(o, sym::STEP_X),
                    super::pixel_ops::obj_num(o, sym::STEP_Y),
                )
            });
        if sa_x == 0.0 && sa_y == 0.0 && sb_x == 0.0 && sb_y == 0.0 {
            return Value::Num(crate::world::dir_between(p, q) as f32);
        }
        let (tw, th) = self.tile_size_f64();
        let dx = f64::from(q.0 - p.0) * tw + sb_x - sa_x;
        let dy = f64::from(q.1 - p.1) * th + sb_y - sa_y;
        if dx == 0.0 && dy == 0.0 {
            return Value::Num(0.0);
        }
        const OCTANT_RATIO: f64 = 2.4142135;
        let adx = dx.abs();
        let ady = dy.abs();
        let dir = if adx > ady * OCTANT_RATIO {
            if dx > 0.0 { 4 } else { 8 }
        } else if ady > adx * OCTANT_RATIO {
            if dy > 0.0 { 1 } else { 2 }
        } else {
            (if dx > 0.0 { 4 } else { 8 }) | (if dy > 0.0 { 1 } else { 2 })
        };
        Value::Num(dir as f32)
    }

    /// Append any oversized atoms on `center`'s Z-level whose transformed AABB overlaps
    /// the query pixel rectangle `[center_px - rx*tw - tw/2 .. center_px + rx*tw + tw/2]`
    /// and were NOT already added when scanning their center turf.
    /// Zero allocations when no qualifying out-of-box/occluded-center oversized atoms exist.
    #[allow(clippy::too_many_arguments)]
    fn append_oversized_spatial(
        &self,
        name: &str,
        center: ObjId,
        area: QueryBox,
        exclude_center: bool,
        existing_los: Option<&[bool]>,
        scratch: &mut SpatialScratch,
        atoms: &mut Vec<Value>,
    ) {
        if self.ext.oversized_entries.is_empty()
            || area.is_empty()
            || !crate::world::player_pixel_movement_enabled()
        {
            return;
        }
        let (rx, ry) = (area.west, area.south);
        let Some(origin) = self.obj(center) else { return };
        let (cx, cy, cz) = if origin.kind == Kind::Turf {
            origin.xyz
        } else {
            let Some(loc_id) = origin.loc else { return };
            let Some(loc) = self.obj(loc_id) else { return };
            if loc.kind != Kind::Turf {
                return;
            }
            loc.xyz
        };
        let Some(z_chunks) = self.ext.oversized_chunks.get(&cz) else { return };
        if z_chunks.is_empty() {
            return;
        }

        let (tw, th) = self.tile_size_f64();
        let (sa_x, sa_y) = if origin.kind.is_movable() {
            (
                super::pixel_ops::obj_num(origin, sym::STEP_X),
                super::pixel_ops::obj_num(origin, sym::STEP_Y),
            )
        } else {
            (0.0, 0.0)
        };
        let center_px = f64::from(cx - 1) * tw + sa_x;
        let center_py = f64::from(cy - 1) * th + sa_y;
        let qx1 = center_px - f64::from(rx) * tw - tw * 0.5;
        let qy1 = center_py - f64::from(ry) * th - th * 0.5;
        let qx2 = center_px + f64::from(area.east) * tw + tw * 0.5;
        let qy2 = center_py + f64::from(area.north) * th + th * 0.5;
        let query_rect = [qx1, qy1, qx2, qy2];

        let min_tx = (qx1 / tw + 0.5).floor().clamp(-100_000_000.0, 100_000_000.0) as i32;
        let min_ty = (qy1 / th + 0.5).floor().clamp(-100_000_000.0, 100_000_000.0) as i32;
        let max_tx = (qx2 / tw + 1.5).ceil().clamp(-100_000_000.0, 100_000_000.0) as i32;
        let max_ty = (qy2 / th + 1.5).ceil().clamp(-100_000_000.0, 100_000_000.0) as i32;

        let is_hearers = matches!(name, "hearers" | "ohearers");
        let is_view = matches!(name, "view" | "oview");
        let center_is_mob = origin.kind == Kind::Mob;
        let (sight, see_invis, need_los) = if is_view {
            if center_is_mob {
                let sight = self.mob_sight_flags(center);
                let see_invis = self.mob_see_invisible(center);
                let bypass_los = (sight & SIGHT_SEE_THRU != 0)
                    || (sight & SIGHT_SEE_ALL_MATTER == SIGHT_SEE_ALL_MATTER);
                (sight, see_invis, !bypass_los)
            } else {
                (0, 0.0, true)
            }
        } else if is_hearers {
            (0, 0.0, true)
        } else {
            (0, 0.0, false)
        };

        let width = 2 * rx + 1;
        let has_bound_locs = !self.ext.bound_locs.is_empty();
        let mut computed_los: Option<std::rc::Rc<[bool]>> = None;
        let SpatialScratch { seen_multi, oversized_seen_multi, oversized_existing, .. } = scratch;
        oversized_seen_multi.clear();
        oversized_existing.clear();
        let mut existing_populated = false;

        let mut visit = |id: ObjId| {
            if exclude_center && id == center {
                return;
            }
            let Some(&entry) = self.ext.oversized_entries.get(&id) else { return };
            if !entry.overlaps_tile_aabb(min_tx, min_ty, max_tx, max_ty) {
                return;
            }
            // Fast-skip: if the atom's center turf was ALREADY visited by the grid scan,
            // it is already present in `atoms` (or intentionally filtered out by visibility/kind).
            let center_in_grid = entry.x >= cx - area.west
                && entry.x <= cx + area.east
                && entry.y >= cy - area.south
                && entry.y <= cy + area.north;
            if center_in_grid {
                if !need_los {
                    return;
                }
                if let Some(los) = existing_los.or_else(|| computed_los.as_deref()) {
                    let idx = ((entry.y - cy + ry) * width + (entry.x - cx + rx)) as usize;
                    if los[idx] {
                        return;
                    }
                }
            }

            let Some(obj) = self.obj(id) else { return };
            if !obj.kind.is_movable() {
                return;
            }
            let Some(loc_id) = obj.loc else { return };
            let Some(loc_obj) = self.obj(loc_id) else { return };
            if loc_obj.kind != Kind::Turf || loc_obj.xyz.2 != cz {
                return;
            }
            if is_hearers {
                if obj.kind != Kind::Mob {
                    return;
                }
            } else if is_view && center_is_mob {
                if !Self::mob_can_see_obj(center, id, obj, sight, see_invis) {
                    return;
                }
            } else if Self::obj_invisibility(obj) > 100.0 {
                return;
            }

            let ax = f64::from(entry.x - 1) * tw + super::pixel_ops::obj_num(obj, sym::STEP_X);
            let ay = f64::from(entry.y - 1) * th + super::pixel_ops::obj_num(obj, sym::STEP_Y);
            let aabb = self.atom_fast_bounds_aabb(id, ax, ay, tw, th);
            if !super::pixel_ops::boxes_overlap(query_rect, aabb) {
                return;
            }

            if need_los {
                let los: &[bool] = match existing_los {
                    Some(l) => l,
                    None => computed_los.get_or_insert_with(|| self.line_of_sight(cx, cy, cz, area)),
                };
                if center_in_grid {
                    let idx = ((entry.y - cy + ry) * width + (entry.x - cx + rx)) as usize;
                    if los[idx] {
                        return;
                    }
                }
                let ox1 = aabb[0].max(qx1);
                let oy1 = aabb[1].max(qy1);
                let ox2 = aabb[2].min(qx2);
                let oy2 = aabb[3].min(qy2);
                let mut tx_lo = ((ox1 / tw + 0.5).floor() as i32 + 1).clamp(cx - area.west, cx + area.east);
                let mut tx_hi = ((ox2 / tw + 1.5).ceil() as i32 - 1).clamp(cx - area.west, cx + area.east);
                if tx_lo > tx_hi {
                    std::mem::swap(&mut tx_lo, &mut tx_hi);
                }
                let mut ty_lo = ((oy1 / th + 0.5).floor() as i32 + 1).clamp(cy - area.south, cy + area.north);
                let mut ty_hi = ((oy2 / th + 1.5).ceil() as i32 - 1).clamp(cy - area.south, cy + area.north);
                if ty_lo > ty_hi {
                    std::mem::swap(&mut ty_lo, &mut ty_hi);
                }
                let mut any_visible = false;
                'los: for ty in ty_lo..=ty_hi {
                    let row = (ty - cy + ry) * width;
                    for tx in tx_lo..=tx_hi {
                        if los[(row + (tx - cx + rx)) as usize] {
                            any_visible = true;
                            break 'los;
                        }
                    }
                }
                if !any_visible {
                    return;
                }
            }

            // O(1) dedup without scanning/hashing the entire `atoms` output:
            // when `loc_obj.xyz` matches `entry`'s coords (non-stale), `id` was not
            // visited on its anchor turf (skipped above), so it can only already be
            // in `atoms` if it is a multi-tile `bound_locs` atom recorded in `seen_multi`.
            let already_present = if loc_obj.xyz.0 == entry.x && loc_obj.xyz.1 == entry.y {
                if has_bound_locs && self.ext.bound_locs.contains_key(&id) {
                    !seen_multi.insert(id)
                } else {
                    false
                }
            } else {
                if !existing_populated {
                    oversized_existing.extend(atoms.iter().filter_map(Value::as_ref));
                    existing_populated = true;
                }
                !oversized_existing.insert(id)
            };
            if !already_present {
                if existing_populated {
                    oversized_existing.insert(id);
                }
                atoms.push(Value::Ref(id));
            }
        };

        let q_min_cx = min_tx >> 4;
        let q_max_cx = max_tx >> 4;
        let q_min_cy = min_ty >> 4;
        let q_max_cy = max_ty >> 4;
        let span_cx = i64::from(q_max_cx) - i64::from(q_min_cx) + 1;
        let span_cy = i64::from(q_max_cy) - i64::from(q_min_cy) + 1;
        let query_chunk_count = span_cx.saturating_mul(span_cy);

        if query_chunk_count > (z_chunks.len() as i64).saturating_mul(2).max(16) {
            if let Some(z_set) = self.ext.oversized_by_z.get(&cz) {
                for &id in z_set {
                    visit(id);
                }
            }
        } else {
            let multi_chunk_query = q_min_cx != q_max_cx || q_min_cy != q_max_cy;
            for cy_chunk in q_min_cy..=q_max_cy {
                for cx_chunk in q_min_cx..=q_max_cx {
                    let Some(bucket) = z_chunks.get(&(cx_chunk, cy_chunk)) else { continue };
                    for &id in bucket {
                        if multi_chunk_query
                            && self.ext.oversized_entries.get(&id).is_some_and(|e| e.spans_multiple_chunks())
                            && !oversized_seen_multi.insert(id)
                        {
                            continue;
                        }
                        visit(id);
                    }
                }
            }
        }
    }

    fn spatial_query(&self, name: &str, center: ObjId, area: QueryBox) -> Vec<Value> {
        let exclude_center = name.starts_with('o');
        with_spatial_scratch(|scratch| match name {
            "range" | "orange" => {
                let (mut atoms, _) = self.collect_spatial_values(
                    center, area, false, exclude_center, false, true, true, scratch,
                    |_, obj| Self::obj_invisibility(obj) <= 100.0,
                );
                self.append_oversized_spatial(name, center, area, exclude_center, None, scratch, &mut atoms);
                atoms
            }
            "view" | "oview" => {
                if self.obj(center).is_some_and(|o| o.kind == Kind::Mob) {
                    let sight = self.mob_sight_flags(center);
                    if sight & SIGHT_BLIND != 0 {
                        return Vec::new();
                    }
                    let see_invis = self.mob_see_invisible(center);
                    let bypass_los = (sight & SIGHT_SEE_THRU != 0)
                        || (sight & SIGHT_SEE_ALL_MATTER == SIGHT_SEE_ALL_MATTER);
                    let (mut atoms, los) = self.collect_spatial_values(
                        center, area, false, exclude_center, !bypass_los, true, true, scratch,
                        |id, obj| Self::mob_can_see_obj(center, id, obj, sight, see_invis),
                    );
                    self.append_oversized_spatial(name, center, area, exclude_center, los.as_deref(), scratch, &mut atoms);
                    atoms
                } else {
                    let (mut atoms, los) = self.collect_spatial_values(
                        center, area, false, exclude_center, true, true, true, scratch,
                        |_, obj| Self::obj_invisibility(obj) <= 100.0,
                    );
                    self.append_oversized_spatial(name, center, area, exclude_center, los.as_deref(), scratch, &mut atoms);
                    atoms
                }
            }
            "hearers" | "ohearers" => {
                if area.is_empty() {
                    return Vec::new();
                }
                let (mut atoms, los) = self.collect_spatial_values(
                    center, area, true, exclude_center, true, false, false, scratch,
                    |_, obj| obj.kind == Kind::Mob,
                );
                self.append_oversized_spatial(name, center, area, exclude_center, los.as_deref(), scratch, &mut atoms);
                atoms
            }
            "viewers" | "oviewers" => {
                if area.is_empty() {
                    return Vec::new();
                }
                let Some(center_obj) = self.obj(center) else { return Vec::new() };
                let center_sight_bit = Self::obj_sight_bit(center_obj.kind);
                let (rx, ry) = (area.west, area.south);
                let width = 2 * rx + 1;
                let height = 2 * ry + 1;
                let origin_turf_los = {
                    let in_container = center_obj.kind != Kind::Turf
                        && center_obj.loc.and_then(|id| self.obj(id)).is_some_and(|obj| obj.kind != Kind::Turf);
                    if in_container {
                        None
                    } else {
                        self.coords(center).map(|(cx, cy, cz)| (cx, cy, self.line_of_sight(cx, cy, cz, area)))
                    }
                };
                let (atoms, _) = self.collect_spatial_values(
                    center, area, true, exclude_center, false, false, false, scratch,
                    |mob, mob_obj| {
                        if mob_obj.kind != Kind::Mob {
                            return false;
                        }
                        let m_sight = mob_obj.vars.get_sym(sym::SIGHT).and_then(Value::as_num).unwrap_or(0.0) as i32;
                        let m_si = mob_obj.vars.get_sym(sym::SEE_INVISIBLE).and_then(Value::as_num).unwrap_or(0.0);
                        if !Self::mob_can_see_obj(mob, center, center_obj, m_sight, m_si) {
                            return false;
                        }
                        if let Some((cx, cy, ref seen)) = origin_turf_los {
                            let mob_xy = mob_obj
                                .loc
                                .and_then(|loc_id| self.obj(loc_id))
                                .filter(|loc| loc.kind == Kind::Turf)
                                .map(|loc| (loc.xyz.0, loc.xyz.1))
                                .or_else(|| self.coords(mob).map(|(mx, my, _)| (mx, my)));
                            if let Some((mx, my)) = mob_xy {
                                let dx = mx - cx + rx;
                                let dy = my - cy + ry;
                                let visible_los = dx >= 0 && dy >= 0 && dx < width && dy < height
                                    && seen[(dy * width + dx) as usize];
                                if !visible_los && (m_sight & center_sight_bit) == 0 {
                                    return false;
                                }
                            }
                        }
                        true
                    },
                );
                atoms
            }
            _ => Vec::new(),
        })
    }

    /// Steps every walk*() that is due (once per tick, in start order).
    pub fn run_walks(&mut self) {
        let now = self.time;
        let due: Vec<ObjId> = self.ext.walks.iter().filter(|w| w.due <= now + 1e-4).map(|w| w.mover).collect();
        for mover in due {
            let Some(i) = self.ext.walks.iter().position(|w| w.mover == mover) else { continue };
            if self.obj(mover).is_none() {
                let removed = self.ext.walks.remove(i);
                self.gc_release_id(removed.mover);
                self.gc_release(&removed.target);
                continue;
            }
            let tick_lag = self.tick_lag();
            let w = &mut self.ext.walks[i];
            w.due = now + w.lag * tick_lag;
            let (kind, dir, target, range) = (w.kind, w.dir, w.target.clone(), w.range);
            // walk_to does nothing when the target is over twice world.view away.
            if kind == "walk_to" {
                let far = 2 * { let (w, h) = self.world_view_extent(); w.max(h) };
                let (a, b) = (self.coords(mover), target.as_ref().and_then(|t| self.coords(t)));
                if let (Some(a), Some(b)) = (a, b) {
                    if (a.0 - b.0).abs().max((a.1 - b.1).abs()) > far {
                        continue;
                    }
                }
            }
            self.top_level(move |vm| {
                let mut f = crate::interp::Frame::new(Value::Null, Value::Null);
                let mover = Value::Ref(mover);
                match kind {
                    "walk" => vm.native_global_pos(&mut f, "step", &[mover, Value::Num(dir as f32)]),
                    "walk_to" => vm.native_global_pos(&mut f, "step_to", &[mover, target, Value::Num(range)]),
                    "walk_towards" => vm.native_global_pos(&mut f, "step_towards", &[mover, target]),
                    "walk_away" => vm.native_global_pos(&mut f, "step_away", &[mover, target, Value::Num(range)]),
                    _ => vm.native_global_pos(&mut f, "step_rand", &[mover]),
                }
            });
        }
    }

    /// The first step of a shortest path from p to within `min` of q, as
    /// BYOND's step_to() picks it: of the neighbors on a shortest path, the
    /// one nearest q in a straight line (BYOND breaks exact ties at random).
    /// When q cannot be reached, a step toward the reachable tile nearest it.
    pub fn step_dir_to(&self, p: (i32, i32, i32), q: (i32, i32, i32), min: i32, blocks: &dyn Fn(&Vm, ObjId) -> bool) -> Option<i32> {
        type C = (i32, i32, i32);
        let cheb = |a: C, b: C| (a.0 - b.0).abs().max((a.1 - b.1).abs());
        let euclid = |a: C| (a.0 - q.0).pow(2) + (a.1 - q.1).pow(2);
        let neighbors = |c: C| [1, 2, 4, 8, 5, 6, 9, 10].map(|d| (d, crate::world::dir_offset(d))).map(move |(d, (dx, dy))| (d, (c.0 + dx, c.1 + dy, c.2)));
        let adjacent = neighbors(p).map(|(dir, n)| {
            (dir, n, self.grid.get(&n).map(|t| blocks(self, *t)))
        });

        // O(1) fast path: one step directly enters the goal area (cheb(n, q) <= min).
        if cheb(p, q) <= min + 1 {
            if let Some((_, _, d)) = adjacent
                .iter()
                .filter(|(_, n, blocked)| cheb(*n, q) <= min && blocked.is_some_and(|b| !b || *n == q))
                .map(|(d, n, _)| (0i32, euclid(*n), *d))
                .min()
            {
                return Some(d);
            }
        }

        // Distances to the goal area, searched backward from it.
        // Stop as soon as BFS reaches depth >= best_adj_dist (no later neighbor can ever
        // tie the shortest path), and bound search nodes so unreachable targets cannot flood
        // the entire Z-level every tick.
        const MAX_STEP_DIR_NODES: usize = 2048;
        let best = with_path_scratch(|scratch| {
            let dist = &mut scratch.dist;
            let queue = &mut scratch.queue_dist;
            dist.clear();
            queue.clear();
            let mut best_adj_dist: Option<i32> = None;
            let is_valid_adj = |c: C| {
                adjacent.iter().any(|(_, n, blocked)| *n == c && blocked.is_some_and(|b| !b || c == q))
            };
            for dx in -min..=min {
                for dy in -min..=min {
                    let c = (q.0 + dx, q.1 + dy, q.2);
                    let Some(&t) = self.grid.get(&c) else { continue };
                    if c == q || !blocks(self, t) {
                        dist.insert(c, 0);
                        if is_valid_adj(c) {
                            best_adj_dist = Some(0);
                        }
                        queue.push_back((c, 0));
                    }
                }
            }
            let limit = (cheb(p, q) + 24).min(64);
            while let Some((c, d)) = queue.pop_front() {
                if let Some(bd) = best_adj_dist {
                    if d >= bd {
                        break;
                    }
                }
                if dist.len() >= MAX_STEP_DIR_NODES {
                    break;
                }
                for (_, n) in neighbors(c) {
                    if cheb(n, q) > limit || cheb(n, p) > limit || dist.contains_key(&n) {
                        continue;
                    }
                    let Some(&t) = self.grid.get(&n) else { continue };
                    if n != p && blocks(self, t) {
                        continue;
                    }
                    let nd = d + 1;
                    dist.insert(n, nd);
                    if is_valid_adj(n) {
                        best_adj_dist = Some(best_adj_dist.map_or(nd, |b| b.min(nd)));
                    }
                    queue.push_back((n, nd));
                }
            }
            adjacent.into_iter()
                .filter(|(_, n, blocked)| blocked.is_some_and(|blocked| !blocked || *n == q))
                .filter_map(|(d, n, _)| dist.get(&n).map(|k| (*k, euclid(n), d)))
                .min()
        });
        match best {
            Some((_, _, d)) => Some(d),
            None => self.path_search(p, q, min, blocks, true).and_then(|d| d.first().copied()),
        }
    }

    /// Breadth-first 8-way search from p to within `min` of q (at most 64
    /// tiles away). `partial`: when q cannot be reached, the path to the
    /// reachable tile closest to it. None: no path.
    pub fn path_search(&self, p: (i32, i32, i32), q: (i32, i32, i32), min: i32, blocks: &dyn Fn(&Vm, ObjId) -> bool, partial: bool) -> Option<Vec<i32>> {
        type C = (i32, i32, i32);
        let cheb = |a: C, b: C| (a.0 - b.0).abs().max((a.1 - b.1).abs());
        let near = |c: C| cheb(c, q) <= min;
        let max_nodes = if partial { 1024 } else { 20000 };
        let max_radius = if partial { 24 } else { 64 };
        with_path_scratch(|scratch| {
            let prev = &mut scratch.prev;
            let queue = &mut scratch.queue_pos;
            prev.clear();
            queue.clear();
            queue.push_back(p);
            prev.insert(p, (p, 0));
            let mut found = near(p).then_some(p);
            let mut closest = (cheb(p, q), p);
            'search: while let Some(c) = queue.pop_front() {
                if found.is_some() || prev.len() >= max_nodes {
                    break;
                }
                for dir in [1, 2, 4, 8, 5, 6, 9, 10] {
                    let (dx, dy) = crate::world::dir_offset(dir);
                    let n = (c.0 + dx, c.1 + dy, c.2);
                    if cheb(n, p) > max_radius || prev.contains_key(&n) {
                        continue;
                    }
                    let Some(&t) = self.grid.get(&n) else { continue };
                    if blocks(self, t) && n != q {
                        continue;
                    }
                    prev.insert(n, (c, dir));
                    if near(n) {
                        found = Some(n);
                        break 'search;
                    }
                    let cq = cheb(n, q);
                    if cq < closest.0 {
                        closest = (cq, n);
                    }
                    queue.push_back(n);
                }
            }
            let end = match found {
                Some(end) => end,
                None if partial && closest.1 != p => closest.1,
                None => return None,
            };
            let mut dirs = Vec::new();
            let mut c = end;
            while c != p {
                let (back, dir) = prev[&c];
                dirs.push(dir);
                c = back;
            }
            dirs.reverse();
            Some(dirs)
        })
    }

    /// An atom's bounding box in world pixels: (x0, y0, x1, y1, z), x1/y1
    /// exclusive; tiles use `world.icon_size` pixels from (0, 0) at turf 1,1.
    pub fn pixel_box(&self, id: ObjId) -> Option<PixelBox> {
        let (x, y, z) = self.coords(id)?;
        let o = self.obj(id)?;
        let (tw, th) = (i32::from(self.icon_size.0), i32::from(self.icon_size.1));
        let n = |k, d: f32| o.vars.get_sym(k).and_then(|v| v.as_num()).unwrap_or(d) as i32;
        let movable = o.kind.is_movable();
        let (sx, sy) = if movable { (n(sym::STEP_X, 0.0), n(sym::STEP_Y, 0.0)) } else { (0, 0) };
        let (bx, by, bw, bh) = if movable { (n(sym::BOUND_X, 0.0), n(sym::BOUND_Y, 0.0), n(sym::BOUND_WIDTH, tw as f32), n(sym::BOUND_HEIGHT, th as f32)) } else { (0, 0, tw, th) };
        let (px, py) = ((x - 1) * tw + sx + bx, (y - 1) * th + sy + by);
        Some((px, py, px + bw, py + bh, z))
    }

    #[inline]
    fn pixel_box_f64_with_coords(&self, o: &Obj, (x, y, z): (i32, i32, i32)) -> PixelBoxF64 {
        let (tw, th) = (f64::from(self.icon_size.0), f64::from(self.icon_size.1));
        let n_i32 = |k, d: f32| o.vars.get_sym(k).and_then(|v| v.as_num()).unwrap_or(d) as i32;
        let n_f64 = |k| o.vars.get_sym(k).and_then(|v| v.as_num()).map_or(0.0, f64::from);
        let movable = o.kind.is_movable();
        let (sx, sy) = if movable { (n_f64(sym::STEP_X), n_f64(sym::STEP_Y)) } else { (0.0, 0.0) };
        let (bx, by, bw, bh) = if movable {
            (
                f64::from(n_i32(sym::BOUND_X, 0.0)),
                f64::from(n_i32(sym::BOUND_Y, 0.0)),
                f64::from(n_i32(sym::BOUND_WIDTH, tw as f32)),
                f64::from(n_i32(sym::BOUND_HEIGHT, th as f32)),
            )
        } else {
            (0.0, 0.0, tw, th)
        };
        let (px, py) = (f64::from(x - 1) * tw + sx + bx, f64::from(y - 1) * th + sy + by);
        (px, py, px + bw, py + bh, z)
    }

    /// An atom's bounding box in world pixels preserving fractional `step_x`/`step_y`
    /// while truncating `bound_x`/`bound_y`/`bound_width`/`bound_height` as BYOND does.
    pub fn pixel_box_f64(&self, id: ObjId) -> Option<PixelBoxF64> {
        let coords = self.coords(id)?;
        let o = self.obj(id)?;
        Some(self.pixel_box_f64_with_coords(o, coords))
    }

    /// Parse 0, 1, or 2 positional arguments to `range`/`view`/`viewers`/`hearers`
    /// (and their `o*` variants), matching BYOND 516.1689's exact argument rules.
    pub(crate) fn parse_spatial_args(
        &self,
        args: &[Value],
        usr: &Value,
    ) -> RtResult<(Option<QueryBox>, Option<Value>)> {
        let is_null = |v: &Value| {
            matches!(v, Value::Null | Value::DeletedSrc(_))
                || matches!(v, Value::Ref(id) if self.obj(*id).is_none())
        };
        let usr_center = || (!is_null(usr)).then(|| usr.clone());
        match args {
            [] => Ok((None, usr_center())),
            [a] => {
                if is_null(a) {
                    Ok((None, usr_center()))
                } else if matches!(a, Value::Num(_) | Value::Text(_)) {
                    Ok((Some(self.query_box(a)?), usr_center()))
                } else {
                    Ok((None, Some(a.clone())))
                }
            }
            [a, b, ..] => {
                if is_null(a) {
                    if is_null(b) {
                        Ok((None, usr_center()))
                    } else if matches!(b, Value::Num(_) | Value::Text(_)) {
                        Ok((Some(self.query_box(b)?), usr_center()))
                    } else {
                        Ok((None, Some(b.clone())))
                    }
                } else if matches!(a, Value::Num(_) | Value::Text(_)) {
                    let dist = self.query_box(a)?;
                    let center = if is_null(b) { usr_center() } else { Some(b.clone()) };
                    Ok((Some(dist), center))
                } else {
                    let dist = if is_null(b) { None } else { Some(self.query_box(b)?) };
                    Ok((dist, Some(a.clone())))
                }
            }
        }
    }

    fn clear_random_step(&self, id: ObjId, before: PixelBox, after: PixelBox, pixels: bool) -> bool {
        let (tw, th) = (i32::from(self.icon_size.0), i32::from(self.icon_size.1));
        let (x0, y0, x1, y1, z) = after;
        for y in (y0.div_euclid(th) + 1).max(1)..=(y1.saturating_sub(1).div_euclid(th) + 1).min(self.maxy) {
            for x in (x0.div_euclid(tw) + 1).max(1)..=(x1.saturating_sub(1).div_euclid(tw) + 1).min(self.maxx) {
                let Some(&turf) = self.grid.get(&(x, y, z)) else { continue };
                let tile = ((x - 1) * tw, (y - 1) * th, x * tw, y * th, z);
                if self.is_dense(turf) && !(pixels && overlap(tile, before)) {
                    return false;
                }
                if self.obj(turf).is_some_and(|tile| tile.contents.iter().any(|obstacle| {
                    obstacle != id && self.is_dense(obstacle)
                        && self.pixel_box(obstacle).is_some_and(|bounds| overlap(bounds, after) && !(pixels && overlap(bounds, before)))
                })) {
                    return false;
                }
            }
        }
        true
    }

    fn random_step(&self, id: ObjId, speed: f32) -> Option<RandomStep> {
        let obj = self.obj(id)?;
        let coords = self.coords(id)?;
        let movable = obj.kind.is_movable();
        if !movable && obj.kind != Kind::Turf {
            return None;
        }

        let (tw, th) = (i32::from(self.icon_size.0), i32::from(self.icon_size.1));
        let (sx, sy, ..) = self.atom_bounds_i32(obj);
        let step_size = obj.vars.get(&self.syms, "step_size").and_then(Value::as_num).map_or(tw, |n| n as i32);
        let pixels = movable && (sx != 0 || sy != 0 || (1..tw).contains(&step_size));
        let speed = speed.abs() as i32;
        let stride = if speed != 0 { speed } else if step_size > 0 { step_size } else { tw };
        let dir = obj.vars.get_sym(sym::DIR).and_then(Value::as_num).unwrap_or(0.0) as i32;
        let facing = COMPASS.iter().position(|&d| movable && d == dir).unwrap_or_else(|| rand_below(8) as usize);
        let origin = *self.grid.get(&coords)?;
        let before = self.pixel_box(id)?;
        let dense = movable && self.is_dense(id);

        let candidate = |dir| {
            let turf = self.step_turf(coords, dir)?;
            let (dx, dy) = crate::world::dir_offset(dir);
            let (mx, my) = if pixels {
                (dx.saturating_mul(stride), dy.saturating_mul(stride))
            } else {
                (dx * tw, dy * th)
            };
            let after = (
                before.0.saturating_add(mx), before.1.saturating_add(my),
                before.2.saturating_add(mx), before.3.saturating_add(my), before.4,
            );
            if (!movable && self.is_dense(turf)) || (dense && !self.clear_random_step(id, before, after, pixels)) {
                return None;
            }
            Some(RandomStep {
                destination: turf,
                dir,
                pixels: pixels.then_some((origin, sx.saturating_add(mx), sy.saturating_add(my))),
            })
        };

        // Tile movement favors the current bearing, then alternates between
        // either side at increasing angles. Most trials reject a U-turn.
        // Pixel movement continues straight whenever the current bearing fits.
        if pixels {
            if let Some(step) = candidate(COMPASS[facing]) {
                return Some(step);
            }
        }
        let side = if rand_below(2) == 0 { 1 } else { -1 };
        [0, side, -side, side * 2, -side * 2, side * 3, -side * 3, 4]
            .into_iter()
            .filter(|&angle| !pixels || angle != 0)
            .find_map(|angle| {
                let dir = COMPASS[(facing as i32 + angle).rem_euclid(8) as usize];
                if !pixels && (rand_below(8) == 0) != (angle == 4) {
                    return None;
                }
                candidate(dir)
            })
    }

    pub(crate) fn native_get_step(&self, args: &[Value]) -> Value {
        args.first().and_then(Value::as_ref).and_then(|id| self.coords(id))
            .and_then(|p| self.step_turf(p, num(args, 1, 0.0) as i32))
            .map(Value::Ref).unwrap_or(Value::Null)
    }

    pub(crate) fn global_movement(&mut self, f: &mut Frame, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "get_dist" => self.native_get_dist(a),
            "get_dir" => self.native_get_dir(a),
            "get_step" => self.native_get_step(a),
            "step_rand" => {
                let Some(id) = a.first().and_then(Value::as_ref) else {
                    return Ok(Some(Value::bool(false)));
                };
                let Some(step) = self.random_step(id, num(a, 1, 0.0)) else { return Ok(Some(Value::bool(false))) };
                if let Some(obj) = self.obj(id).filter(|o| o.kind == Kind::Turf) {
                    if self.find_proc(obj.ty, "Move").is_none() {
                        return err(format!("undefined proc or verb {}/Move().\n", self.type_path(obj.ty)));
                    }
                }
                let (location, sx, sy) = step.pixels.map_or(
                    (step.destination, Value::Null, Value::Null),
                    |(origin, x, y)| (origin, Value::Num(x as f32), Value::Num(y as f32)),
                );
                let args = [Value::Ref(location), Value::Num(step.dir as f32), sx, sy]
                    .into_iter().map(|v| (None, v)).collect();
                self.step_to_move(id, args, f.usr.clone())?
            }
            "step" => {
                let Some(id) = arg(&a, 0).as_ref() else { return Ok(Some(Value::bool(false))) };
                let dir = num(a, 1, 0.0) as i32;
                if crate::world::dir_offset(dir) == (0, 0) && matches!(dir & 48, 0 | 48) {
                    return Ok(Some(Value::bool(false)));
                }
                let Some(p) = self.coords(id) else { return Ok(Some(Value::bool(false))) };
                let Some(t) = self.step_turf(p, dir) else { return Ok(Some(Value::bool(false))) };
                self.step_to_move(id, vec![(None, Value::Ref(t)), (None, Value::Num(dir as f32))], f.usr.clone())?
            }
            "view" | "oview" | "range" | "orange" | "viewers" | "oviewers" | "hearers" | "ohearers" => {
                let (mut dist, center_val) = self.parse_spatial_args(a, &f.usr)?;
                let Some(center_val) = center_val else {
                    return Ok(Some(Value::list(Vec::new())));
                };
                let mut center = match center_val {
                    Value::Ref(id) if self.obj(id).is_some_and(|o| o.kind.is_atom() || o.kind == Kind::Client) => id,
                    other => {
                        let out = match name {
                            "range" | "orange" | "view" | "oview" => vec![other],
                            _ => Vec::new(),
                        };
                        return Ok(Some(Value::list(out)));
                    }
                };
                // view(client): what that player sees, from their mob.
                if self.obj(center).is_some_and(|o| o.kind == Kind::Client) {
                    if dist.is_none() {
                        dist = Some(self.default_query_box(Some(center)));
                    }
                    match self.obj(center).and_then(|c| c.vars.get_sym(sym::MOB)).and_then(|m| m.as_ref()) {
                        Some(m) => center = m,
                        None => return Ok(Some(Value::list(Vec::new()))),
                    }
                }
                let area = dist.unwrap_or_else(|| self.default_query_box(None));
                let atoms = self.spatial_query(name, center, area);
                let list = Value::list(atoms);
                if crate::replay_visual::recording() {
                    if let Some(pos) = self.coords(center) {
                        crate::replay_visual::spatial(&list, pos);
                    }
                }
                list
            }
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_block(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "block" => {
                let coords = |i: usize| match a.get(i) {
                    Some(Value::Num(n)) => Some(*n as i32),
                    _ => None,
                };
                let bounds = match (coords(0), coords(1), coords(2)) {
                    (Some(x), Some(y), Some(z)) => Some(((x, y, z), (coords(3).unwrap_or(x), coords(4).unwrap_or(y), coords(5).unwrap_or(z)))),
                    _ => arg(a, 0).as_ref().and_then(|x| self.coords(x)).zip(arg(a, 1).as_ref().and_then(|x| self.coords(x))),
                };
                let Some((p, q)) = bounds else { return Ok(Some(Value::list(Vec::new()))) };
                let (z0, z1) = (p.2.min(q.2).max(1), p.2.max(q.2).min(self.maxz));
                let (y0, y1) = (p.1.min(q.1).max(1), p.1.max(q.1).min(self.maxy));
                let (x0, x1) = (p.0.min(q.0).max(1), p.0.max(q.0).min(self.maxx));
                if z0 > z1 || y0 > y1 || x0 > x1 {
                    return Ok(Some(Value::list(Vec::new())));
                }
                let cap = ((z1 - z0 + 1) as usize)
                    .saturating_mul((y1 - y0 + 1) as usize)
                    .saturating_mul((x1 - x0 + 1) as usize)
                    .min(65_536);
                let mut out = Vec::with_capacity(cap);
                for z in z0..=z1 {
                    for y in y0..=y1 {
                        let row = self.grid.row_slice(y, z);
                        for x in x0..=x1 {
                            if let Some(t) = self.grid.get_in_row(row, x, y, z) {
                                out.push(Value::Ref(t));
                            }
                        }
                    }
                }
                Value::list(out)
            }
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_turn(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "turn" => {
                let dir = num(a, 0, 0.0) as i32;
                let angle = num(a, 1, 0.0);
                Value::Num(turn_dir(dir, angle) as f32)
            }
            _ => return Ok(None),
        }))
    }

    /// Dense turfs and dense structures/doors block pathfinding even for non-dense
    /// movers (such as station bots and critters with `density = 0`), matching `get_steps_to`.
    fn path_blocks(&self, turf: ObjId, mover: ObjId) -> bool {
        self.is_dense(turf)
            || self
                .obj(turf)
                .is_some_and(|o| o.contents.iter().any(|c| c != mover && self.is_dense(c)))
    }

    pub(crate) fn ext_steps(&mut self, f: &mut Frame, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "get_step_towards" | "step_towards" | "get_step_to" | "step_to" | "get_step_away" | "step_away" => {
                let (Some(id), Some(p), Some(q)) =
                    (arg(a, 0).as_ref(), arg(a, 0).as_ref().and_then(|x| self.coords(x)), arg(a, 1).as_ref().and_then(|x| self.coords(x)))
                else {
                    return Ok(Some(Value::Null));
                };
                let dist = (p.0 - q.0).abs().max((p.1 - q.1).abs());
                let dir = match name {
                    // Straight at the target, obstacles or not.
                    "get_step_towards" | "step_towards" => Some(crate::world::dir_between(p, q)),
                    // A path around obstacles; nothing within Min of the target.
                    "get_step_to" | "step_to" => {
                        let min = num(a, 2, 0.0).max(0.0) as i32;
                        if p.2 != q.2 || dist <= min {
                            None
                        } else {
                            let blocks = |vm: &Vm, t: ObjId| vm.path_blocks(t, id);
                            self.step_dir_to(p, q, min, &blocks)
                        }
                    }
                    // Away from the target, turning aside around obstacles;
                    // nothing beyond Max (0 defaults to 5 as in BYOND).
                    _ => {
                        let raw_max = num(a, 2, 5.0) as i32;
                        let max = if raw_max <= 0 { 5 } else { raw_max };
                        if dist > max {
                            None
                        } else {
                            let away = crate::world::dir_between(q, p);
                            if away == 0 {
                                const DIRS: [i32; 8] = [1, 5, 4, 6, 2, 10, 8, 9];
                                let start = rand_below(8) as usize;
                                (0..8)
                                    .map(|i| DIRS[(start + i) % 8])
                                    .find(|d| self.step_turf(p, *d).is_some_and(|t| !self.path_blocks(t, id)))
                            } else {
                                [0.0, -45.0, 45.0, -90.0, 90.0].iter()
                                    .map(|turn| turn_dir(away, *turn))
                                    .find(|d| self.step_turf(p, *d).is_some_and(|t| !self.path_blocks(t, id)))
                            }
                        }
                    }
                };
                if name == "get_step_towards" {
                    let turf = dir.and_then(|d| self.step_turf(p, d));
                    return Ok(Some(turf.map(Value::Ref).unwrap_or(Value::Null)));
                }
                let turf = dir.filter(|d| *d != 0).and_then(|d| self.step_turf(p, d));
                if name.starts_with("get_") {
                    turf.map(Value::Ref).unwrap_or(Value::Null)
                } else {
                    let Some(t) = turf else { return Ok(Some(Value::bool(false))) };
                    self.step_to_move(id, vec![(None, Value::Ref(t)), (None, Value::Num(dir.unwrap() as f32))], f.usr.clone())?
                }
            }
            // get_steps_to(Ref, Trg, Min=0): the directions of a shortest open
            // path (8-way, at most 64 steps) to within Min of Trg; empty if none.
            // Dense turfs and dense objects are obstacles (the goal itself is not).
            "get_steps_to" => {
                let (Some(mover), Some(p), Some(q)) =
                    (arg(a, 0).as_ref(), arg(a, 0).as_ref().and_then(|x| self.coords(x)), arg(a, 1).as_ref().and_then(|x| self.coords(x)))
                else {
                    return Ok(Some(Value::Null));
                };
                let min = num(a, 2, 0.0).max(0.0) as i32;
                if p.2 != q.2 {
                    return Ok(Some(Value::Null));
                }
                let blocks = |vm: &Vm, t: ObjId| vm.path_blocks(t, mover);
                let dirs = self.path_search(p, q, min, &blocks, false).unwrap_or_default();
                Value::list(dirs.into_iter().map(|d| Value::Num(d as f32)).collect())
            }
            _ => return Ok(None),
        }))
    }

    fn step_to_move(&mut self, id: ObjId, args: Vec<(Option<String>, Value)>, usr: Value) -> RtResult<Value> {
        let moved = self.outside_try(|vm| vm.call_proc(Value::Ref(id), "Move", args, usr))?;
        Ok(Value::bool(moved.truthy()))
    }

    pub(crate) fn ext_bounds(&mut self, f: &Frame, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            // Pixel bounding boxes: a tile plus step_x/y and bound_x/y/width/height.
            "bounds_dist" => match (arg(a, 0).as_ref().and_then(|x| self.pixel_box_f64(x)), arg(a, 1).as_ref().and_then(|x| self.pixel_box_f64(x))) {
                (Some(p), Some(q)) if p.4 == q.4 => {
                    let gx = (q.0 - p.2).max(p.0 - q.2);
                    let gy = (q.1 - p.3).max(p.1 - q.3);
                    Value::Num(gx.max(gy) as f32)
                }
                _ => Value::Num(f32::INFINITY),
            },
            "bounds" | "obounds" => {
                // bounds(Ref = src, Dist = 0) in any order | bounds(Ref, dx, dy, dw, dh)
                // | bounds(pixloc1, pixloc2) | bounds(x, y, w, h, z)
                let (x0, y0, x1, y1, z, center) = if name == "bounds"
                    && a.len() == 2
                    && self.is_pixloc(&a[0])
                    && self.is_pixloc(&a[1])
                {
                    let (px1, py1, z1) = self.pixloc_parts(a[0].as_ref().unwrap());
                    let (px2, py2, z2) = self.pixloc_parts(a[1].as_ref().unwrap());
                    if z1 != z2 {
                        return err("invalid bounds");
                    }
                    if z1 < 1 || z1 > self.maxz {
                        return Ok(Some(Value::list(Vec::new())));
                    }
                    (
                        f64::from(px1.min(px2)) - 1.0,
                        f64::from(py1.min(py2)) - 1.0,
                        f64::from(px1.max(px2)) - 1.0,
                        f64::from(py1.max(py2)) - 1.0,
                        z1,
                        None,
                    )
                } else {
                    let from_src;
                    let a: &[Value] = match a {
                        [] => { from_src = [f.src.clone(), Value::Num(0.0)]; &from_src }
                        [d @ Value::Num(_)] if name == "bounds" => { from_src = [f.src.clone(), d.clone()]; &from_src }
                        [d @ Value::Num(_), of @ Value::Ref(_)] => { from_src = [of.clone(), d.clone()]; &from_src }
                        _ => a,
                    };
                    let mut n = [0.0f64; 5];
                    for (n, v) in n.iter_mut().zip(a).skip(usize::from(matches!(a.first(), Some(Value::Ref(_))))) {
                        let Value::Num(v) = v else { return err("invalid bounds") };
                        *n = f64::from(*v).clamp(-1e9, 1e9);
                    }
                    match a.first() {
                        Some(&Value::Ref(id)) => {
                            let (b, center) = if name == "bounds" && self.is_pixloc(&Value::Ref(id)) {
                                let (px, py, z) = self.pixloc_parts(id);
                                if z < 1 || z > self.maxz {
                                    return Ok(Some(Value::list(Vec::new())));
                                }
                                let (x, y) = (f64::from(px) - 1.0, f64::from(py) - 1.0);
                                ((x, y, x, y, z), None)
                            } else {
                                let on_map = self.obj(id).is_some_and(|o| {
                                    o.kind == Kind::Turf || o.loc.and_then(|l| self.obj(l)).is_some_and(|l| l.kind == Kind::Turf)
                                });
                                let Some(b) = self.pixel_box_f64(id).filter(|_| on_map) else { return err("invalid bounds") };
                                (b, Some(id))
                            };
                            let [_, dx, dy, dw, dh] = if a.len() >= 3 { n } else { [0.0, -n[1], -n[1], 2.0 * n[1], 2.0 * n[1]] };
                            let (x, y) = (b.0 + dx, b.1 + dy);
                            (x, y, b.2 + dx + dw, b.3 + dy + dh, b.4, center)
                        }
                        // x, y are 1-based pixel coordinates of the world.
                        Some(_) if name == "bounds" && a.len() >= 4 => {
                            let z = if a.len() > 4 { n[4] } else { 1.0 };
                            if z.fract() != 0.0 || z < 1.0 || z > f64::from(self.maxz) {
                                return err("invalid bounds");
                            }
                            let (x, y) = (n[0] - 1.0, n[1] - 1.0);
                            (x, y, x + n[2], y + n[3], z as i32, None)
                        }
                        _ => return err("invalid bounds"),
                    }
                };
                // A negative width or height clamps that axis to zero.
                let (x1, y1) = (x1.max(x0), y1.max(y0));
                let (tx0, tx1) = bounds_tiles(x0, x1, self.icon_size.0, self.maxx);
                let (ty0, ty1) = bounds_tiles(y0, y1, self.icon_size.1, self.maxy);
                let skip = center.filter(|_| name == "obounds");
                let has_multi = !self.ext.bound_locs.is_empty();
                let cap = ((tx1 - tx0 + 1).max(0) as usize).saturating_mul((ty1 - ty0 + 1).max(0) as usize);
                let out = with_spatial_scratch(|scratch| {
                    let seen_multi = &mut scratch.seen_multi;
                    seen_multi.clear();
                    let mut out = Vec::with_capacity(cap);
                    for ty in ty0..=ty1.max(ty0) {
                        let row = self.grid.row_slice(ty, z);
                        for tx in tx0..=tx1.max(tx0) {
                            let Some(turf) = self.grid.get_in_row(row, tx, ty, z) else { continue };
                            if tx <= tx1 && ty <= ty1 && Some(turf) != skip {
                                out.push(Value::Ref(turf));
                            }
                            let Some(turf_obj) = self.obj(turf) else { continue };
                            for c in turf_obj.contents.iter() {
                                if Some(c) == skip {
                                    continue;
                                }
                                let Some(co) = self.obj(c) else { continue };
                                let Some(coords) = (if co.loc == Some(turf) {
                                    Some((tx, ty, z))
                                } else {
                                    self.coords(c)
                                }) else {
                                    continue;
                                };
                                let b = self.pixel_box_f64_with_coords(co, coords);
                                let overlaps = b.0 < x1 && x0 < b.2 && b.1 < y1 && y0 < b.3;
                                if overlaps
                                    && (!has_multi
                                        || !self.ext.bound_locs.contains_key(&c)
                                        || seen_multi.insert(c))
                                {
                                    out.push(Value::Ref(c));
                                }
                            }
                        }
                    }
                    out
                });
                Value::list(out)
            }
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_rand(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "get_step_rand" => {
                a.first().and_then(Value::as_ref).and_then(|id| self.random_step(id, 0.0))
                    .map_or(Value::Null, |step| Value::Ref(step.destination))
            }
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_walk(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "walk" | "walk_to" | "walk_towards" | "walk_away" | "walk_rand" => {
                let Some(mover) = arg(a, 0).as_ref() else { return Ok(Some(Value::Null)) };
                if let Some(index) = self.ext.walks.iter().position(|w| w.mover == mover) {
                    let removed = self.ext.walks.remove(index);
                    self.gc_release_id(removed.mover);
                    self.gc_release(&removed.target);
                }
                let (dir, target, range, lag) = match name {
                    "walk" => (num(a, 1, 0.0) as i32, Value::Null, 0.0, num(a, 2, 0.0)),
                    "walk_to" => (0, arg(a, 1), num(a, 2, 0.0), num(a, 3, 0.0)),
                    "walk_towards" => (0, arg(a, 1), 0.0, num(a, 2, 0.0)),
                    "walk_away" => (0, arg(a, 1), num(a, 2, 5.0), num(a, 3, 0.0)),
                    _ => (0, Value::Null, 0.0, num(a, 1, 0.0)),
                };
                // walk(Ref, 0) and walks without a target only stop the old one.
                let stop = match name { "walk" => dir == 0, "walk_rand" => false, _ => matches!(target, Value::Null) };
                if !stop {
                    let lag = lag.max(1.0);
                    let due = self.time + lag * self.tick_lag();
                    let kind = match name { "walk" => "walk", "walk_to" => "walk_to", "walk_towards" => "walk_towards", "walk_away" => "walk_away", _ => "walk_rand" };
                    self.gc_retain_id(mover);
                    self.gc_retain(&target);
                    self.ext.walks.push(Walk { mover, kind, dir, target, range, lag, due });
                }
                Value::Null
            }
            _ => return Ok(None),
        }))
    }

}

/// BYOND's distance without two separate positions on the map: -1 for the
/// same value twice, otherwise infinity.
fn no_dist(a: &Value, b: &Value) -> Value {
    Value::Num(if a.dm_eq(b) { -1.0 } else { f32::INFINITY })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup_vm(root: &std::path::Path, code: &str) -> Vm {
        let dme = root.join("movement_test.dme");
        std::fs::write(&dme, code).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, root.to_path_buf(), Default::default());
        vm.boot(&[]).unwrap();
        vm
    }

    fn call_global(vm: &mut Vm, name: &str, args: &[Value]) -> Value {
        let mut f = Frame::new(Value::Null, Value::Null);
        vm.native_global_pos(&mut f, name, args).unwrap()
    }

    #[test]
    fn moving_to_the_current_turf_is_silent_and_to_the_current_container_is_not() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 2
    maxy = 1
    maxz = 1
/var/calls = ""
/atom/Enter()
    calls += " enter"
    return ..()
/atom/Exit()
    calls += " exit"
    return ..()
/obj/thing/density = 1
/world/New()
    var/obj/thing/T = new(locate(1, 1, 1))
    var/obj/thing/held = new(T)
    calls = ""
    calls += "[T.Move(T.loc, 4)] [T.dir],"
    calls += "[held.Move(T, 8)] [held.dir]"
"#,
        );
        let sym = vm.syms.get("calls").unwrap();
        let calls = vm.get_global_sym(sym).unwrap().unwrap();
        assert_eq!(&*vm.flat(&calls), "1 4, exit enter1 8");
    }

    #[test]
    fn range_goes_ring_by_ring_and_bounds_counts_edge_tiles() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
"#,
        );
        let tile = |vm: &Vm, x, y| Value::Ref(*vm.grid.get(&(x, y, 1)).unwrap());
        let coords = |vm: &mut Vm, name: &str, args: &[Value]| -> Vec<(i32, i32)> {
            let Value::List(list) = call_global(vm, name, args) else { panic!("{name} must return a list") };
            let ids: Vec<_> = list.borrow().items.iter().filter_map(Value::as_ref).collect();
            ids.into_iter()
                .filter(|&id| vm.obj(id).is_some_and(|o| o.kind == Kind::Turf))
                .map(|id| vm.coords(id).map(|(x, y, _)| (x, y)).unwrap())
                .collect()
        };
        let center = tile(&vm, 3, 3);
        let corner = tile(&vm, 1, 1);

        let ring = [(2, 2), (2, 3), (2, 4), (3, 2), (3, 4), (4, 2), (4, 3), (4, 4)];
        let all = coords(&mut vm, "range", &[Value::Num(2.0), center.clone()]);
        assert_eq!(all[0], (3, 3));
        assert_eq!(all[1..9], ring);
        assert_eq!(all[9..12], [(1, 1), (1, 2), (1, 3)]);
        assert_eq!(all.len(), 25);
        assert_eq!(coords(&mut vm, "orange", &[Value::Num(1.0), center.clone()]), ring);
        assert_eq!(coords(&mut vm, "view", &[Value::Num(1.0), corner.clone()]), [(1, 1), (1, 2), (2, 1), (2, 2)]);
        assert_eq!(coords(&mut vm, "range", &[Value::str("2x3"), center.clone()]), [(3, 3), (2, 2), (2, 3), (2, 4), (3, 2), (3, 4)]);
        assert!(coords(&mut vm, "range", &[Value::Num(-1.0), center.clone()]).is_empty());
        let mut f = Frame::new(Value::Null, Value::Null);
        assert!(vm.native_global_pos(&mut f, "range", &[Value::str("2X3"), center]).is_err());

        assert_eq!(coords(&mut vm, "bounds", &[corner.clone(), Value::Num(0.5)]), [(1, 1), (2, 1), (1, 2), (2, 2)]);
        assert_eq!(coords(&mut vm, "bounds", &[corner.clone(), Value::Num(-1000.0)]), [(5, 5)]);
        assert_eq!(coords(&mut vm, "bounds", &[corner.clone(), Value::Num(1e10)]).len(), 25);
        assert!(vm.native_global_pos(&mut f, "bounds", &[corner.clone(), Value::Null]).is_err());
        assert_eq!(coords(&mut vm, "bounds", &[Value::Num(5.0), corner.clone()]).len(), 4);

        assert!(vm.native_global_pos(&mut f, "bounds", &[]).is_err());
        let mut f = Frame::new(corner, Value::Null);
        for args in [&[][..], &[Value::Num(0.0)]] {
            let Value::List(list) = vm.native_global_pos(&mut f, "bounds", args).unwrap() else { panic!() };
            assert_eq!(list.borrow().items.len(), 1);
        }
        assert!(vm.native_global_pos(&mut f, "obounds", &[Value::Num(5.0)]).is_err());
    }

    #[test]
    fn non_dense_mob_get_step_to_and_away_route_around_walls_and_dense_doors() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 7
    maxy = 7
    maxz = 1
/turf/wall
    density = 1
/obj/door
    density = 1
/mob/bot
    density = 0
"#,
        );

        // Build a wall column at x=4, y=1..=5 leaving a gap at (4, 6).
        for y in 1..=5 {
            let t = *vm.grid.get(&(4, y, 1)).unwrap();
            vm.set_var(&Value::Ref(t), "density", Value::Num(1.0)).unwrap();
        }
        let bot_ty = vm.find_type("/mob/bot").unwrap();
        let bot = vm.instantiate(bot_ty).unwrap();
        let start = *vm.grid.get(&(3, 3, 1)).unwrap();
        let goal = *vm.grid.get(&(6, 3, 1)).unwrap();
        vm.relocate(bot, Some(start));
        assert!(!vm.is_dense(bot), "bot must be non-dense (density = 0)");

        // 1. get_step_to routes around the solid wall instead of stepping into (4, 3).
        let step1 = call_global(&mut vm, "get_step_to", &[Value::Ref(bot), Value::Ref(goal)])
            .as_ref()
            .expect("expected turf step");
        let step1_xyz = vm.coords(step1).unwrap();
        assert!(
            !vm.is_dense(step1),
            "non-dense bot must not step into dense wall turf at {step1_xyz:?}"
        );
        assert_eq!(step1_xyz.1, 4, "bot should route north toward the gap at (4, 6), got {step1_xyz:?}");

        // 2. Dense structure/door on an open turf also blocks non-dense bots.
        let door_turf = *vm.grid.get(&(4, 6, 1)).unwrap();
        let door_ty = vm.find_type("/obj/door").unwrap();
        let door = vm.instantiate(door_ty).unwrap();
        vm.relocate(door, Some(door_turf));
        // Now only (4, 7) is open; move bot right next to the closed door at (3, 6).
        let by_door = *vm.grid.get(&(3, 6, 1)).unwrap();
        let beyond_door = *vm.grid.get(&(5, 6, 1)).unwrap();
        vm.relocate(bot, Some(by_door));
        let door_step = call_global(&mut vm, "get_step_to", &[Value::Ref(bot), Value::Ref(beyond_door)])
            .as_ref()
            .expect("expected route around closed dense door");
        assert_ne!(
            door_step, door_turf,
            "non-dense bot must route around dense door instead of stepping onto it"
        );
        assert_eq!(vm.coords(door_step), Some((4, 7, 1)));

        // 3. get_step_away also avoids dense walls when fleeing for a non-dense bot.
        // Bot at (3, 3), threat at (2, 3) -> directly away is EAST (4, 3) which is a wall,
        // so it must turn aside to an open turf instead of (4, 3).
        vm.relocate(bot, Some(start));
        let threat = *vm.grid.get(&(2, 3, 1)).unwrap();
        let away = call_global(&mut vm, "get_step_away", &[Value::Ref(bot), Value::Ref(threat)])
            .as_ref()
            .expect("expected flee step");
        assert!(
            !vm.is_dense(away),
            "non-dense bot fleeing with get_step_away must not step into dense wall {:?}",
            vm.coords(away)
        );
    }

    fn list_refs(v: &Value) -> Vec<ObjId> {
        let Value::List(l) = v else { panic!("expected list, got {v:?}") };
        l.borrow().items.iter().map(|x| x.as_ref().expect("expected ref")).collect()
    }

    #[test]
    fn pixel_aware_get_dist_boundaries_turf_parity_scaling_wall_mount_and_escape_hatch() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 12
    maxy = 12
    maxz = 2
/mob/actor
/obj/prop
/obj/item
/obj/wide_door
    bound_width = 64
    bound_height = 32
"#,
        );
        let dist = |vm: &mut Vm, a: ObjId, b: ObjId| {
            call_global(vm, "get_dist", &[Value::Ref(a), Value::Ref(b)]).as_num().unwrap()
        };
        let gdist = |vm: &mut Vm, a: ObjId, b: ObjId| {
            call_global(vm, "dmrun_grid_dist", &[Value::Ref(a), Value::Ref(b)]).as_num().unwrap()
        };

        let t33 = *vm.grid.get(&(3, 3, 1)).unwrap();
        let t43 = *vm.grid.get(&(4, 3, 1)).unwrap();
        let t53 = *vm.grid.get(&(5, 3, 1)).unwrap();

        let mob_ty = vm.find_type("/mob/actor").unwrap();
        let prop_ty = vm.find_type("/obj/prop").unwrap();
        let item_ty = vm.find_type("/obj/item").unwrap();

        let a = vm.instantiate(mob_ty).unwrap();
        let b = vm.instantiate(mob_ty).unwrap();
        let unplaced = vm.instantiate(item_ty).unwrap();
        assert_eq!(dist(&mut vm, a, unplaced), f32::INFINITY);
        assert_eq!(gdist(&mut vm, a, unplaced), f32::INFINITY);
        assert_eq!(dist(&mut vm, unplaced, unplaced), -1.0);

        // 1. Turf-vs-turf strict grid parity even when movables on those turfs have large step_x/y.
        vm.relocate(a, Some(t33));
        vm.relocate(b, Some(t43));
        vm.set_var(&Value::Ref(a), "step_x", Value::Num(-15.0)).unwrap();
        vm.set_var(&Value::Ref(a), "step_y", Value::Num(-15.0)).unwrap();
        vm.set_var(&Value::Ref(b), "step_x", Value::Num(15.0)).unwrap();
        vm.set_var(&Value::Ref(b), "step_y", Value::Num(15.0)).unwrap();
        assert_eq!(dist(&mut vm, t33, t33), -1.0);
        assert_eq!(dist(&mut vm, t33, t43), 1.0);
        assert_eq!(dist(&mut vm, t33, t53), 2.0);

        // 2. Opposite far edges of adjacent tiles (62px apart) -> get_dist == 2, dmrun_grid_dist == 1!
        assert_eq!(dist(&mut vm, a, b), 2.0);
        assert_eq!(gdist(&mut vm, a, b), 1.0);

        // 3. Exact boundary tests (tw = 32):
        //    0..=16px -> 0, 17..=48px -> 1, 49..=80px -> 2, exact multiples k*32 -> k.
        vm.relocate(a, Some(t33));
        vm.relocate(b, Some(t33));
        vm.set_var(&Value::Ref(a), "step_y", Value::Num(0.0)).unwrap();
        vm.set_var(&Value::Ref(b), "step_y", Value::Num(0.0)).unwrap();
        // 16px on same turf -> 0
        vm.set_var(&Value::Ref(a), "step_x", Value::Num(-8.0)).unwrap();
        vm.set_var(&Value::Ref(b), "step_x", Value::Num(8.0)).unwrap();
        assert_eq!(dist(&mut vm, a, b), 0.0);
        assert_eq!(gdist(&mut vm, a, b), 0.0);
        // 17px on same turf -> 1 (grid_dist still 0!)
        vm.set_var(&Value::Ref(b), "step_x", Value::Num(9.0)).unwrap();
        assert_eq!(dist(&mut vm, a, b), 1.0);
        assert_eq!(gdist(&mut vm, a, b), 0.0);

        // Adjacent tiles (3,3) and (4,3):
        vm.relocate(b, Some(t43));
        // 48px seam-straddle melee reach -> 1!
        vm.set_var(&Value::Ref(a), "step_x", Value::Num(-8.0)).unwrap();
        vm.set_var(&Value::Ref(b), "step_x", Value::Num(8.0)).unwrap();
        assert_eq!(dist(&mut vm, a, b), 1.0);
        // 49px -> 2!
        vm.set_var(&Value::Ref(a), "step_x", Value::Num(-9.0)).unwrap();
        assert_eq!(dist(&mut vm, a, b), 2.0);
        assert_eq!(gdist(&mut vm, a, b), 1.0);

        // Exact multiples (0, 32, 64, 96) with equal non-zero step offsets -> 0, 1, 2, 3.
        for k in 0..=3 {
            let tk = *vm.grid.get(&(3 + k, 3, 1)).unwrap();
            vm.relocate(b, Some(tk));
            vm.set_var(&Value::Ref(a), "step_x", Value::Num(6.0)).unwrap();
            vm.set_var(&Value::Ref(b), "step_x", Value::Num(6.0)).unwrap();
            assert_eq!(dist(&mut vm, a, b), k as f32, "exact multiple k={k}");
        }

        // Contained item inherits its carrier's pixel position and has distance 0 to its carrier.
        let held = vm.instantiate(item_ty).unwrap();
        vm.relocate(held, Some(a));
        assert_eq!(dist(&mut vm, a, held), 0.0);
        vm.relocate(b, Some(t43));
        vm.set_var(&Value::Ref(a), "step_x", Value::Num(-15.0)).unwrap();
        vm.set_var(&Value::Ref(b), "step_x", Value::Num(15.0)).unwrap();
        assert_eq!(dist(&mut vm, held, b), 2.0);

        // Cross-Z preserves classic XY Chebyshev fallback cleanly.
        let t43_z2 = *vm.grid.get(&(4, 3, 2)).unwrap();
        vm.relocate(b, Some(t43_z2));
        assert_eq!(dist(&mut vm, a, b), 1.0);

        // The same atom twice is -1, anything off the map is infinitely far.
        for same in [a, held, unplaced] {
            assert_eq!([dist(&mut vm, same, same), gdist(&mut vm, same, same)], [-1.0; 2]);
        }
        for far in [Value::Ref(unplaced), Value::Null, Value::Num(1.0)] {
            for args in [[Value::Ref(a), far.clone()], [far.clone(), Value::Ref(t33)]] {
                for name in ["get_dist", "dmrun_grid_dist"] {
                    assert_eq!(call_global(&mut vm, name, &args).as_num(), Some(f32::INFINITY));
                }
            }
        }

        // 4. Oversized 4x transform AABB edge distance vs normal mob.
        let giant = vm.instantiate(prop_ty).unwrap();
        let t63 = *vm.grid.get(&(6, 3, 1)).unwrap();
        vm.relocate(giant, Some(t63));
        let scale4 = vm.new_matrix([4.0, 0.0, 0.0, 0.0, 4.0, 0.0]).unwrap();
        vm.set_var(&Value::Ref(giant), "transform", scale4).unwrap();
        vm.set_var(&Value::Ref(a), "step_x", Value::Num(0.0)).unwrap();
        vm.set_var(&Value::Ref(a), "step_y", Value::Num(0.0)).unwrap();
        // Giant at (6,3) with 4x scale has body [cx-64..cx+64], shrunk core [cx-48..cx+48]:
        //   x=5 (32px from center, inside body) -> 0
        //   x=4 (64px from center, touching edge, 16px core gap) -> 0
        //   x=3 (96px from center, 48px core gap) -> 1 (while grid_dist == 3!)
        //   x=2 (128px from center, 80px core gap) -> 2
        //   x=1 (160px from center, 112px core gap) -> 3
        let expected_giant = [(5, 0.0), (4, 0.0), (3, 1.0), (2, 2.0), (1, 3.0)];
        for (px, exp) in expected_giant {
            let t = *vm.grid.get(&(px, 3, 1)).unwrap();
            vm.relocate(a, Some(t));
            assert_eq!(dist(&mut vm, a, giant), exp, "4x giant from x={px}");
        }
        vm.relocate(a, Some(t33));
        assert_eq!(gdist(&mut vm, a, giant), 3.0);

        // 5. Scaled-down (0.5x) mob uses center distance so adjacent tile stays 1 (not 2).
        let tiny = vm.instantiate(mob_ty).unwrap();
        vm.relocate(tiny, Some(t43));
        let scale_half = vm.new_matrix([0.5, 0.0, 0.0, 0.0, 0.5, 0.0]).unwrap();
        vm.set_var(&Value::Ref(tiny), "transform", scale_half).unwrap();
        vm.relocate(a, Some(t33));
        assert_eq!(dist(&mut vm, a, tiny), 1.0);

        // 6. Multi-tile bound_width=64 door occupying (5,3) and (6,3).
        let door = vm.instantiate(vm.find_type("/obj/wide_door").unwrap()).unwrap();
        vm.relocate(door, Some(t53));
        vm.relocate(a, Some(t63));
        assert_eq!(dist(&mut vm, a, door), 0.0);
        let t73 = *vm.grid.get(&(7, 3, 1)).unwrap();
        vm.relocate(a, Some(t73));
        assert_eq!(dist(&mut vm, a, door), 1.0);
        let t83 = *vm.grid.get(&(8, 3, 1)).unwrap();
        vm.relocate(a, Some(t83));
        assert_eq!(dist(&mut vm, a, door), 2.0);

        // 7. Wall-mounted fixtures (|pixel_y| >= 20, e.g. APC on (5,5) mounted on north wall (5,6))
        //    must NOT leak get_dist <= 1 to players standing behind the wall at (5,7), while keeping
        //    normal 0/1 reach on the mounting room side.
        let apc = vm.instantiate(prop_ty).unwrap();
        let t55 = *vm.grid.get(&(5, 5, 1)).unwrap();
        let t54 = *vm.grid.get(&(5, 4, 1)).unwrap();
        let t56 = *vm.grid.get(&(5, 6, 1)).unwrap();
        let t57 = *vm.grid.get(&(5, 7, 1)).unwrap();
        vm.relocate(apc, Some(t55));
        vm.set_var(&Value::Ref(apc), "pixel_y", Value::Num(24.0)).unwrap();
        vm.relocate(a, Some(t55));
        assert_eq!(dist(&mut vm, a, apc), 0.0);
        vm.relocate(a, Some(t54));
        assert_eq!(dist(&mut vm, a, apc), 1.0);
        vm.relocate(a, Some(t56));
        assert_eq!(dist(&mut vm, a, apc), 1.0);
        vm.relocate(a, Some(t57));
        assert_eq!(dist(&mut vm, a, apc), 2.0);
        assert_eq!(gdist(&mut vm, a, apc), 2.0);
    }

    #[test]
    fn pixel_aware_get_dir_subtile_octants_turf_parity_and_escape_hatch() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 10
    maxy = 10
    maxz = 2
/mob/actor
"#,
        );
        let dir = |vm: &mut Vm, a: ObjId, b: ObjId| {
            call_global(vm, "get_dir", &[Value::Ref(a), Value::Ref(b)]).as_num().unwrap() as i32
        };
        let gdir = |vm: &mut Vm, a: ObjId, b: ObjId| {
            call_global(vm, "dmrun_grid_dir", &[Value::Ref(a), Value::Ref(b)]).as_num().unwrap() as i32
        };

        let mob_ty = vm.find_type("/mob/actor").unwrap();
        let a = vm.instantiate(mob_ty).unwrap();
        let b = vm.instantiate(mob_ty).unwrap();

        let t11 = *vm.grid.get(&(1, 1, 1)).unwrap();
        let t52 = *vm.grid.get(&(5, 2, 1)).unwrap();
        let t44 = *vm.grid.get(&(4, 4, 1)).unwrap();

        // 1. Turf-vs-turf and zero-offset movables preserve classic BYOND dir_between (NE=5 for (1,1)->(5,2)).
        vm.relocate(a, Some(t11));
        vm.relocate(b, Some(t52));
        assert_eq!(dir(&mut vm, t11, t52), 5);
        assert_eq!(dir(&mut vm, a, b), 5);
        assert_eq!(gdir(&mut vm, a, b), 5);

        // Even when movables on turfs have step offsets, turf-vs-turf stays strictly classic grid.
        vm.set_var(&Value::Ref(a), "step_x", Value::Num(2.0)).unwrap();
        assert_eq!(dir(&mut vm, t11, t52), 5);
        // Meanwhile pixel-shifted movables use octant boundaries (dx=126, dy=32 -> EAST=4),
        // while dmrun_grid_dir returns classic NORTHEAST=5.
        assert_eq!(dir(&mut vm, a, b), 4);
        assert_eq!(gdir(&mut vm, a, b), 5);

        // 2. Same-turf sub-tile direction returns true bearing instead of 0.
        vm.relocate(a, Some(t44));
        vm.relocate(b, Some(t44));
        let same_turf_cases = [
            ((-8.0, 0.0), (8.0, 0.0), 4),   // EAST
            ((8.0, 0.0), (-8.0, 0.0), 8),   // WEST
            ((0.0, -8.0), (0.0, 8.0), 1),   // NORTH
            ((0.0, 8.0), (0.0, -8.0), 2),   // SOUTH
            ((-6.0, -6.0), (6.0, 6.0), 5),  // NORTHEAST
            ((6.0, 6.0), (-6.0, -6.0), 10), // SOUTHWEST
            ((-6.0, 6.0), (6.0, -6.0), 6),  // SOUTHEAST
            ((6.0, -6.0), (-6.0, 6.0), 9),  // NORTHWEST
            ((5.0, 5.0), (5.0, 5.0), 0),    // exact same pixel -> 0
        ];
        for ((ax, ay), (bx, by), expected) in same_turf_cases {
            vm.set_var(&Value::Ref(a), "step_x", Value::Num(ax)).unwrap();
            vm.set_var(&Value::Ref(a), "step_y", Value::Num(ay)).unwrap();
            vm.set_var(&Value::Ref(b), "step_x", Value::Num(bx)).unwrap();
            vm.set_var(&Value::Ref(b), "step_y", Value::Num(by)).unwrap();
            assert_eq!(dir(&mut vm, a, b), expected, "same-turf ({ax},{ay})->({bx},{by})");
            assert_eq!(gdir(&mut vm, a, b), 0, "dmrun_grid_dir same-turf must be 0");
        }

        // 3. Octant boundaries (tan(22.5 deg) = 1 / 2.4142135):
        //    (dx=25, dy=10) -> EAST (4); (dx=24, dy=10) -> NORTHEAST (5)
        //    (dx=10, dy=25) -> NORTH (1); (dx=10, dy=24) -> NORTHEAST (5)
        let octant_cases = [
            ((-12.0, -5.0), (13.0, 5.0), 4),    // dx=25, dy=10 -> EAST
            ((-12.0, -5.0), (12.0, 5.0), 5),    // dx=24, dy=10 -> NORTHEAST
            ((-5.0, -12.0), (5.0, 13.0), 1),    // dx=10, dy=25 -> NORTH
            ((-5.0, -12.0), (5.0, 12.0), 5),    // dx=10, dy=24 -> NORTHEAST
            ((12.0, 5.0), (-13.0, -5.0), 8),    // dx=-25, dy=-10 -> WEST
            ((12.0, 5.0), (-12.0, -5.0), 10),   // dx=-24, dy=-10 -> SOUTHWEST
        ];
        for ((ax, ay), (bx, by), expected) in octant_cases {
            vm.set_var(&Value::Ref(a), "step_x", Value::Num(ax)).unwrap();
            vm.set_var(&Value::Ref(a), "step_y", Value::Num(ay)).unwrap();
            vm.set_var(&Value::Ref(b), "step_x", Value::Num(bx)).unwrap();
            vm.set_var(&Value::Ref(b), "step_y", Value::Num(by)).unwrap();
            assert_eq!(dir(&mut vm, a, b), expected, "octant ({ax},{ay})->({bx},{by})");
        }

        // 4. All 8 exact grid neighbor directions with equal non-zero step offsets match classic BYOND.
        vm.set_var(&Value::Ref(a), "step_x", Value::Num(4.0)).unwrap();
        vm.set_var(&Value::Ref(a), "step_y", Value::Num(-4.0)).unwrap();
        vm.set_var(&Value::Ref(b), "step_x", Value::Num(4.0)).unwrap();
        vm.set_var(&Value::Ref(b), "step_y", Value::Num(-4.0)).unwrap();
        for d in [1, 2, 4, 8, 5, 6, 9, 10] {
            let (ox, oy) = crate::world::dir_offset(d);
            let nt = *vm.grid.get(&(4 + ox, 4 + oy, 1)).unwrap();
            vm.relocate(b, Some(nt));
            assert_eq!(dir(&mut vm, a, b), d, "grid dir {d}");
        }

        // 5. Cross-Z falls back to classic dir_between.
        let t52_z2 = *vm.grid.get(&(5, 2, 2)).unwrap();
        vm.relocate(a, Some(t11));
        vm.relocate(b, Some(t52_z2));
        assert_eq!(dir(&mut vm, a, b), 5);
    }

    #[test]
    fn spatial_query_includes_oversized_atoms_with_dedup_los_invisibility_and_kinds() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 15
    maxy = 15
    maxz = 2
/mob/viewer
/mob/giant_mob
/obj/giant_obj
/obj/held_item
/obj/wide_door
    bound_width = 64
    bound_height = 32
"#,
        );
        let query = |vm: &mut Vm, name: &str, dist: f32, center: ObjId| {
            list_refs(&call_global(vm, name, &[Value::Num(dist), Value::Ref(center)]))
        };
        let count_of = |list: &[ObjId], target: ObjId| list.iter().filter(|&&id| id == target).count();

        let t55 = *vm.grid.get(&(5, 5, 1)).unwrap();
        let t85 = *vm.grid.get(&(8, 5, 1)).unwrap();
        let t58 = *vm.grid.get(&(5, 8, 1)).unwrap();
        let t13_5 = *vm.grid.get(&(13, 5, 1)).unwrap();
        let t85_z2 = *vm.grid.get(&(8, 5, 2)).unwrap();

        let viewer = vm.instantiate(vm.find_type("/mob/viewer").unwrap()).unwrap();
        let g_mob = vm.instantiate(vm.find_type("/mob/giant_mob").unwrap()).unwrap();
        let g_obj = vm.instantiate(vm.find_type("/obj/giant_obj").unwrap()).unwrap();
        let g_far = vm.instantiate(vm.find_type("/mob/giant_mob").unwrap()).unwrap();
        let g_z2 = vm.instantiate(vm.find_type("/mob/giant_mob").unwrap()).unwrap();
        let held = vm.instantiate(vm.find_type("/obj/held_item").unwrap()).unwrap();

        vm.relocate(viewer, Some(t55));
        vm.relocate(g_mob, Some(t85));
        vm.relocate(g_obj, Some(t58));
        vm.relocate(g_far, Some(t13_5));
        vm.relocate(g_z2, Some(t85_z2));
        vm.relocate(held, Some(viewer));

        // Before scaling: centers at (8,5) and (5,8) are 3 tiles away -> NOT in range(1).
        assert_eq!(count_of(&query(&mut vm, "range", 1.0, viewer), g_mob), 0);
        assert_eq!(count_of(&query(&mut vm, "range", 1.0, viewer), g_obj), 0);

        // Apply 4x transform (body half-extent = 64px = 2 tiles -> reaches from (8,5) into (6,5) inside range(1)!).
        let scale4 = vm.new_matrix([4.0, 0.0, 0.0, 0.0, 4.0, 0.0]).unwrap();
        for id in [g_mob, g_obj, g_far, g_z2] {
            vm.set_var(&Value::Ref(id), "transform", scale4.clone()).unwrap();
        }

        // 1. range(1) & orange(1) include overlapping 4x giants, exclude far and other-Z giants, with no duplicates.
        for qname in ["range", "orange", "view", "oview"] {
            let res = query(&mut vm, qname, 1.0, viewer);
            assert_eq!(count_of(&res, g_mob), 1, "{qname}(1) must include overlapping 4x mob once");
            assert_eq!(count_of(&res, g_obj), 1, "{qname}(1) must include overlapping 4x obj once");
            assert_eq!(count_of(&res, g_far), 0, "{qname}(1) must exclude non-overlapping far 4x mob");
            assert_eq!(count_of(&res, g_z2), 0, "{qname}(1) must exclude other-Z 4x mob");
        }

        // 2. hearers(1) & ohearers(1) include 4x mob only (never obj).
        for qname in ["hearers", "ohearers"] {
            let res = query(&mut vm, qname, 1.0, viewer);
            assert_eq!(count_of(&res, g_mob), 1, "{qname}(1) must include overlapping 4x mob");
            assert_eq!(count_of(&res, g_obj), 0, "{qname}(1) must exclude 4x obj");
        }

        // 3. exclude_center and deduplication when center IS the oversized atom or already within rx.
        assert_eq!(count_of(&query(&mut vm, "orange", 1.0, g_mob), g_mob), 0);
        assert_eq!(count_of(&query(&mut vm, "oview", 1.0, g_mob), g_mob), 0);
        assert_eq!(count_of(&query(&mut vm, "ohearers", 1.0, g_mob), g_mob), 0);
        assert_eq!(count_of(&query(&mut vm, "range", 1.0, g_mob), g_mob), 1);
        assert_eq!(count_of(&query(&mut vm, "range", 4.0, viewer), g_mob), 1, "already-in-grid giant must not duplicate");

        // 4. Invisibility rules: invisibility > 100 excluded from range/view; invisibility = 50 obeys see_invisible in view, still in hearers.
        vm.set_var(&Value::Ref(g_obj), "invisibility", Value::Num(101.0)).unwrap();
        assert_eq!(count_of(&query(&mut vm, "range", 1.0, viewer), g_obj), 0);
        assert_eq!(count_of(&query(&mut vm, "view", 1.0, viewer), g_obj), 0);

        vm.set_var(&Value::Ref(g_mob), "invisibility", Value::Num(50.0)).unwrap();
        assert_eq!(count_of(&query(&mut vm, "range", 1.0, viewer), g_mob), 1);
        assert_eq!(count_of(&query(&mut vm, "view", 1.0, viewer), g_mob), 0);
        assert_eq!(count_of(&query(&mut vm, "hearers", 1.0, viewer), g_mob), 1);
        vm.set_var(&Value::Ref(viewer), "see_invisible", Value::Num(50.0)).unwrap();
        assert_eq!(count_of(&query(&mut vm, "view", 1.0, viewer), g_mob), 1);
        vm.set_var(&Value::Ref(g_mob), "invisibility", Value::Num(0.0)).unwrap();

        // 5. Contained center must NOT pull in outside oversized atoms.
        assert_eq!(count_of(&query(&mut vm, "range", 1.0, held), g_mob), 0);
        assert_eq!(count_of(&query(&mut vm, "view", 1.0, held), g_mob), 0);

        // 6. LOS occlusion: opaque wall column at x=6 blocks view/hearers for a 3x giant at (8,5) (body on x=7..=9),
        //    while range() ignores LOS and SEE_THRU bypasses LOS in view().
        let scale3 = vm.new_matrix([3.0, 0.0, 0.0, 0.0, 3.0, 0.0]).unwrap();
        vm.set_var(&Value::Ref(g_mob), "transform", scale3).unwrap();
        for y in 1..=15 {
            let wall = *vm.grid.get(&(6, y, 1)).unwrap();
            vm.set_var(&Value::Ref(wall), "opacity", Value::Num(1.0)).unwrap();
        }
        assert_eq!(count_of(&query(&mut vm, "range", 2.0, viewer), g_mob), 1, "range ignores walls");
        assert_eq!(count_of(&query(&mut vm, "view", 2.0, viewer), g_mob), 0, "view respects opaque wall LOS");
        assert_eq!(count_of(&query(&mut vm, "hearers", 2.0, viewer), g_mob), 0, "hearers respects opaque wall LOS");
        vm.set_var(&Value::Ref(viewer), "sight", Value::Num(SIGHT_SEE_THRU as f32)).unwrap();
        assert_eq!(count_of(&query(&mut vm, "view", 2.0, viewer), g_mob), 1, "SEE_THRU bypasses wall LOS");

        // 7. Multi-tile bound_width=64 door stays deduplicated against bound_locs.
        let door = vm.instantiate(vm.find_type("/obj/wide_door").unwrap()).unwrap();
        vm.relocate(door, Some(*vm.grid.get(&(4, 5, 1)).unwrap()));
        assert_eq!(count_of(&query(&mut vm, "range", 3.0, viewer), door), 1);
    }

    #[test]
    fn v4_spatial_builtins_work_in_tree_walker_and_bytecode_vm() {
        for bytecode in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let dme = root.path().join("v4_spatial_vm.dme");
            std::fs::write(
                &dme,
                r#"
/world
    maxx = 12
    maxy = 12
    maxz = 1
/mob/actor
/obj/giant
/var/global/res_ver
/var/global/res_dist_px
/var/global/res_dist_grid
/var/global/res_dir_px
/var/global/res_dir_grid
/var/global/res_giant_in_range
/var/global/res_giant_in_orange
/var/global/res_giant_dist
/world/New()
    res_ver = dmrun_pixel_movement_enabled("pixel_ops_version")
    var/mob/actor/A = new(locate(3, 3, 1))
    var/mob/actor/B = new(locate(4, 3, 1))
    A.step_x = -15
    B.step_x = 15
    res_dist_px = get_dist(A, B)
    res_dist_grid = dmrun_grid_dist(A, B)
    B.loc = locate(3, 3, 1)
    A.step_x = -8
    B.step_x = 8
    res_dir_px = get_dir(A, B)
    res_dir_grid = dmrun_grid_dir(A, B)
    A.step_x = 0
    var/obj/giant/G = new(locate(6, 3, 1))
    var/matrix/M = matrix()
    M.Scale(4)
    G.transform = M
    res_giant_in_range = (G in range(1, A))
    res_giant_in_orange = (G in orange(1, A))
    res_giant_dist = get_dist(A, G)
"#,
            )
            .unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, root.path().to_path_buf(), Default::default());
            vm.vm_enabled = bytecode;
            vm.boot(&[]).unwrap();

            let mut num = |name: &str| {
                let sym = vm.syms.get(name).unwrap();
                vm.get_global_sym(sym).unwrap().unwrap().as_num().unwrap()
            };
            assert_eq!(num("res_ver"), 5.0, "bytecode={bytecode}");
            assert_eq!(num("res_dist_px"), 2.0, "bytecode={bytecode}");
            assert_eq!(num("res_dist_grid"), 1.0, "bytecode={bytecode}");
            assert_eq!(num("res_dir_px"), 4.0, "bytecode={bytecode}");
            assert_eq!(num("res_dir_grid"), 0.0, "bytecode={bytecode}");
            assert_eq!(num("res_giant_in_range"), 1.0, "bytecode={bytecode}");
            assert_eq!(num("res_giant_in_orange"), 1.0, "bytecode={bytecode}");
            assert_eq!(num("res_giant_dist"), 1.0, "bytecode={bytecode}");
        }
    }

    #[test]
    fn even_query_box_includes_oversized_atoms_on_east_and_north_edges() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 15
    maxy = 15
    maxz = 1
/mob/viewer
/obj/giant_east
/obj/giant_north
"#,
        );
        let t55 = *vm.grid.get(&(5, 5, 1)).unwrap();
        // For "2x2" around (5,5): west=1, east=0, south=1, north=0 -> grid scans x=4..=5, y=4..=5.
        // Oversized atoms centered at (6,5) (cx + area.east + 1) and (5,6) (cy + area.north + 1)
        // are outside the grid scan, yet their 3x AABB reaches into (5,5).
        let t65 = *vm.grid.get(&(6, 5, 1)).unwrap();
        let t56 = *vm.grid.get(&(5, 6, 1)).unwrap();
        let viewer = vm.instantiate(vm.find_type("/mob/viewer").unwrap()).unwrap();
        let g_east = vm.instantiate(vm.find_type("/obj/giant_east").unwrap()).unwrap();
        let g_north = vm.instantiate(vm.find_type("/obj/giant_north").unwrap()).unwrap();
        vm.relocate(viewer, Some(t55));
        vm.relocate(g_east, Some(t65));
        vm.relocate(g_north, Some(t56));
        let scale3 = vm.new_matrix([3.0, 0.0, 0.0, 0.0, 3.0, 0.0]).unwrap();
        vm.set_var(&Value::Ref(g_east), "transform", scale3.clone()).unwrap();
        vm.set_var(&Value::Ref(g_north), "transform", scale3).unwrap();

        for qname in ["range", "orange", "view", "oview"] {
            let res = list_refs(&call_global(&mut vm, qname, &[Value::str("2x2"), Value::Ref(viewer)]));
            assert_eq!(
                res.iter().filter(|&&id| id == g_east).count(),
                1,
                "{qname}(2x2) must include oversized atom centered on east edge (cx + east + 1)"
            );
            assert_eq!(
                res.iter().filter(|&&id| id == g_north).count(),
                1,
                "{qname}(2x2) must include oversized atom centered on north edge (cy + north + 1)"
            );
        }
    }

    #[test]
    fn world_view_readback_collapses_only_odd_squares_and_bounds_dedups_large_queries() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 12
    maxy = 12
    maxz = 1
    view = "4x4"
/obj/wide
    bound_width = 64
    bound_height = 64
/mob/m
"#,
        );
        // Even square "4x4" stays text so range(world.view, C) matches range(C).
        let wv = vm.get_var(&Value::Ref(vm.world), "view").unwrap();
        assert!(matches!(&wv, Value::Text(t) if &*t.flat() == "4x4"), "got {wv:?}");
        let center = *vm.grid.get(&(6, 6, 1)).unwrap();
        let r_default = list_refs(&call_global(&mut vm, "range", &[Value::Ref(center)]));
        let r_explicit = list_refs(&call_global(&mut vm, "range", &[wv, Value::Ref(center)]));
        assert_eq!(r_default, r_explicit);

        // Odd square "15x15" collapses to numeric radius 7; "0x0" stays text.
        vm.set_var(&Value::Ref(vm.world), "view", Value::str("15x15")).unwrap();
        assert_eq!(vm.get_var(&Value::Ref(vm.world), "view").unwrap().as_num(), Some(7.0));
        vm.set_var(&Value::Ref(vm.world), "view", Value::str("0x0")).unwrap();
        let wv0 = vm.get_var(&Value::Ref(vm.world), "view").unwrap(); assert!(matches!(&wv0, Value::Text(t) if &*t.flat() == "0x0"), "got {wv0:?}");

        // Large bounds() with multi-tile objects deduplicates via HashSet without duplicating wide objects.
        let wide = vm.instantiate(vm.find_type("/obj/wide").unwrap()).unwrap();
        vm.relocate(wide, Some(*vm.grid.get(&(5, 5, 1)).unwrap()));
        let corner = *vm.grid.get(&(1, 1, 1)).unwrap();
        let all = list_refs(&call_global(&mut vm, "bounds", &[Value::Ref(corner), Value::Num(1e9)]));
        assert_eq!(all.iter().filter(|&&id| id == wide).count(), 1);
        assert_eq!(all.len(), 12 * 12 + 1);
    }

    #[test]
    fn spatial_queries_preserve_exact_order_and_dedup_on_dense_stacks_many_areas_and_oversized() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 15
    maxy = 15
    maxz = 1
/area/a1
/area/a2
/area/a3
/area/a4
/area/a5
/area/a6
/area/a7
/mob/viewer
/mob/bystander
/obj/stack_item
/obj/wide_multi
    bound_width = 64
    bound_height = 64
/obj/giant
"#,
        );

        // Assign 7 distinct areas across tiles within range(3) of (7, 7) to exercise SmallObjSet -> TLS HashSet overflow.
        let area_paths = ["/area/a1", "/area/a2", "/area/a3", "/area/a4", "/area/a5", "/area/a6", "/area/a7"];
        let mut distinct_areas = Vec::new();
        for (i, path) in area_paths.iter().enumerate() {
            let area = vm.instantiate(vm.find_type(path).unwrap()).unwrap();
            distinct_areas.push(area);
            let turf = *vm.grid.get(&(5 + (i as i32 % 5), 5 + (i as i32 / 5), 1)).unwrap();
            vm.relocate(turf, Some(area));
        }

        let center_turf = *vm.grid.get(&(7, 7, 1)).unwrap();
        let viewer = vm.instantiate(vm.find_type("/mob/viewer").unwrap()).unwrap();
        vm.relocate(viewer, Some(center_turf));

        // Dense stack of 120 items on a single turf (7, 7), preserving insertion order.
        let item_ty = vm.find_type("/obj/stack_item").unwrap();
        let mut stacked_items = Vec::with_capacity(120);
        for _ in 0..120 {
            let item = vm.instantiate(item_ty).unwrap();
            vm.relocate(item, Some(center_turf));
            stacked_items.push(item);
        }

        // Multi-tile 64x64 object overlapping 4 turfs around (6, 6).
        let wide = vm.instantiate(vm.find_type("/obj/wide_multi").unwrap()).unwrap();
        vm.relocate(wide, Some(*vm.grid.get(&(6, 6, 1)).unwrap()));

        // Oversized 4x giant centered at (11, 7) (outside range(2) grid scan, but reaches into (9, 7)).
        let giant_out = vm.instantiate(vm.find_type("/obj/giant").unwrap()).unwrap();
        vm.relocate(giant_out, Some(*vm.grid.get(&(11, 7, 1)).unwrap()));
        let scale4 = vm.new_matrix([4.0, 0.0, 0.0, 0.0, 4.0, 0.0]).unwrap();
        vm.set_var(&Value::Ref(giant_out), "transform", scale4.clone()).unwrap();

        // Oversized 4x giant centered inside range(2) at (8, 7) (must NOT be duplicated).
        let giant_in = vm.instantiate(vm.find_type("/obj/giant").unwrap()).unwrap();
        vm.relocate(giant_in, Some(*vm.grid.get(&(8, 7, 1)).unwrap()));
        vm.set_var(&Value::Ref(giant_in), "transform", scale4).unwrap();

        // Bystander mobs at (6, 7) and (9, 7) for viewers/hearers checks.
        let mob_ty = vm.find_type("/mob/bystander").unwrap();
        let b1 = vm.instantiate(mob_ty).unwrap();
        let b2 = vm.instantiate(mob_ty).unwrap();
        vm.relocate(b1, Some(*vm.grid.get(&(6, 7, 1)).unwrap()));
        vm.relocate(b2, Some(*vm.grid.get(&(9, 7, 1)).unwrap()));

        // Run each spatial query multiple times in a row to prove TLS scratch resets cleanly with zero leakage or duplicates.
        for name in ["range", "orange", "view", "oview"] {
            let first = list_refs(&call_global(&mut vm, name, &[Value::Num(2.0), Value::Ref(viewer)]));
            let second = list_refs(&call_global(&mut vm, name, &[Value::Num(2.0), Value::Ref(viewer)]));
            assert_eq!(first, second, "{name} must be deterministic across repeated calls");

            // Zero duplicates anywhere in the result!
            let mut uniq = crate::fast::HashSet::default();
            for &id in &first {
                assert!(uniq.insert(id), "{name} produced duplicate ObjId {id:?}");
            }

            // All 120 stacked items appear in exact insertion order right after center turf.
            let found_stack: Vec<ObjId> = first.iter().copied().filter(|id| stacked_items.contains(id)).collect();
            assert_eq!(found_stack, stacked_items, "{name} must preserve exact dense stack order");

            // Multi-tile and both oversized giants appear exactly once.
            assert_eq!(first.iter().filter(|&&id| id == wide).count(), 1, "{name} wide dedup");
            assert_eq!(first.iter().filter(|&&id| id == giant_in).count(), 1, "{name} in-grid giant dedup");
            assert_eq!(first.iter().filter(|&&id| id == giant_out).count(), 1, "{name} out-of-grid giant included once");

            // Viewer inclusion/exclusion matches range/view vs orange/oview.
            let expected_self = usize::from(!name.starts_with('o'));
            assert_eq!(first.iter().filter(|&&id| id == viewer).count(), expected_self, "{name} center self rule");
        }

        // Larger radius (3) covers all 7 distinct areas -> each appears once in deterministic order.
        let r3_a = list_refs(&call_global(&mut vm, "range", &[Value::Num(3.0), Value::Ref(viewer)]));
        let r3_b = list_refs(&call_global(&mut vm, "range", &[Value::Num(3.0), Value::Ref(viewer)]));
        assert_eq!(r3_a, r3_b);
        for &area in &distinct_areas {
            assert_eq!(r3_a.iter().filter(|&&id| id == area).count(), 1, "area {area:?} must appear once");
        }

        // viewers/oviewers and hearers/ohearers maintain column order and zero duplicates.
        for name in ["viewers", "oviewers", "hearers", "ohearers"] {
            let res_a = list_refs(&call_global(&mut vm, name, &[Value::Num(2.0), Value::Ref(viewer)]));
            let res_b = list_refs(&call_global(&mut vm, name, &[Value::Num(2.0), Value::Ref(viewer)]));
            assert_eq!(res_a, res_b);
            let expected = if name.starts_with('o') {
                vec![b1, b2]
            } else {
                vec![b1, viewer, b2]
            };
            assert_eq!(res_a, expected, "{name} column order & exclusion mismatch");
        }

        // bounds/obounds across dense stack + multi-tile object stays deduplicated across repeated calls.
        let b_a = list_refs(&call_global(&mut vm, "bounds", &[Value::Ref(viewer), Value::Num(64.0)]));
        let b_b = list_refs(&call_global(&mut vm, "bounds", &[Value::Ref(viewer), Value::Num(64.0)]));
        assert_eq!(b_a, b_b);
        assert_eq!(b_a.iter().filter(|&&id| id == wide).count(), 1);
        assert_eq!(b_a.iter().filter(|&&id| stacked_items.contains(&id)).count(), 120);
    }
}
