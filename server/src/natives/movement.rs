use crate::fast::HashMap;
use crate::interp::*;
use crate::value::*;
use super::rand::rand_below;
use super::state::Walk;
use super::util::{arg, num};

const COMPASS: [i32; 8] = [1, 5, 4, 6, 2, 10, 8, 9];

type PixelBox = (i32, i32, i32, i32, i32);

fn overlap(a: PixelBox, b: PixelBox) -> bool {
    a.4 == b.4 && a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

struct RandomStep {
    destination: ObjId,
    dir: i32,
    pixels: Option<(ObjId, i32, i32)>,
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

const SIGHT_BLIND: i32 = 1;
const SIGHT_SEE_MOBS: i32 = 4;
const SIGHT_SEE_OBJS: i32 = 8;
const SIGHT_SEE_TURFS: i32 = 16;
const SIGHT_SEE_SELF: i32 = 32;
const SIGHT_SEE_THRU: i32 = 512;
const SIGHT_SEE_ALL_MATTER: i32 = SIGHT_SEE_MOBS | SIGHT_SEE_OBJS | SIGHT_SEE_TURFS;

impl Vm {
    #[inline]
    fn atom_invisibility(&self, id: ObjId) -> f32 {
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
    fn sight_matches_kind(&self, sight: i32, target: ObjId) -> bool {
        match self.obj(target).map(|o| o.kind) {
            Some(Kind::Mob) => sight & SIGHT_SEE_MOBS != 0,
            Some(Kind::Obj | Kind::Movable) => sight & SIGHT_SEE_OBJS != 0,
            Some(Kind::Turf | Kind::Area) => sight & SIGHT_SEE_TURFS != 0,
            _ => false,
        }
    }

    #[inline]
    fn mob_can_see_atom(&self, viewer: ObjId, target: ObjId, sight: i32, see_invis: f32) -> bool {
        if sight & SIGHT_BLIND != 0 {
            return false;
        }
        let inv = self.atom_invisibility(target);
        if target == viewer {
            return inv <= see_invis || (sight & SIGHT_SEE_SELF != 0);
        }
        if inv <= see_invis {
            return true;
        }
        if inv > 100.0 {
            return false;
        }
        self.sight_matches_kind(sight, target)
    }

    /// Collect atoms within `(rx, ry)` of `center` using pure line-of-sight
    /// (without the individual `SEE_MOBS`/`SEE_OBJS`/`SEE_TURFS` wall bypass).
    fn atoms_in_pure_los(&self, center: ObjId, rx: i32, ry: i32, exclude_center: bool) -> Vec<ObjId> {
        let Some(origin) = self.obj(center) else { return Vec::new() };
        let mut out = Vec::new();
        if !exclude_center && origin.kind != Kind::Turf {
            origin.contents.extend_into(&mut out);
        }
        let loc = origin.loc;
        if origin.kind != Kind::Turf && loc.and_then(|id| self.obj(id)).is_some_and(|obj| obj.kind != Kind::Turf) {
            let parent = loc.unwrap();
            out.push(parent);
            if let Some(obj) = self.obj(parent) {
                out.extend(obj.contents.iter().filter(|id| !exclude_center || *id != center));
            }
            return out;
        }
        let Some((cx, cy, cz)) = self.coords(center) else {
            if !exclude_center { out.push(center); }
            return out;
        };
        let seen = self.line_of_sight(cx, cy, cz, rx, ry);
        let in_sight = |x: i32, y: i32| seen[((y - cy + ry) * (2 * rx + 1) + (x - cx + rx)) as usize];
        let has_multi = !self.ext.bound_locs.is_empty();
        let mut seen_multi = crate::fast::HashSet::default();
        let mut areas = crate::fast::HashSet::default();
        let mut add_turf = |x: i32, y: i32| {
            if !in_sight(x, y) {
                return;
            }
            if let Some(turf) = self.grid.get(&(x, y, cz)).copied() {
                if exclude_center && turf == center { return; }
                out.push(turf);
                if let Some(obj) = self.obj(turf) {
                    if let Some(area) = obj.loc.filter(|id| self.obj(*id).is_some_and(|o| o.kind == Kind::Area)) {
                        if areas.insert(area) { out.push(area); }
                    }
                    if !has_multi {
                        out.extend(obj.contents.iter().filter(|id| !exclude_center || *id != center));
                    } else {
                        out.extend(obj.contents.iter().filter(|id| {
                            (!exclude_center || *id != center)
                                && (!self.ext.bound_locs.contains_key(id) || seen_multi.insert(*id))
                        }));
                    }
                }
            }
        };
        add_turf(cx, cy);
        for x in cx - rx..=cx + rx {
            for y in cy - ry..=cy + ry {
                if x != cx || y != cy { add_turf(x, y); }
            }
        }
        out
    }

    fn spatial_query(&self, name: &str, center: ObjId, rx: i32, ry: i32) -> Vec<ObjId> {
        let exclude_center = name.starts_with('o');
        match name {
            "range" | "orange" => {
                let mut atoms = self.atoms_in_view(center, rx, ry, exclude_center, false);
                atoms.retain(|&x| self.atom_invisibility(x) <= 100.0);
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
                    let mut atoms = if bypass_los {
                        self.atoms_in_view(center, rx, ry, exclude_center, false)
                    } else {
                        self.atoms_in_pure_los(center, rx, ry, exclude_center)
                    };
                    atoms.retain(|&x| self.mob_can_see_atom(center, x, sight, see_invis));
                    atoms
                } else {
                    let mut atoms = self.atoms_in_pure_los(center, rx, ry, exclude_center);
                    atoms.retain(|&x| self.atom_invisibility(x) <= 100.0);
                    atoms
                }
            }
            "hearers" | "ohearers" => {
                let mut atoms = self.atoms_in_pure_los(center, rx, ry, exclude_center);
                atoms.retain(|&x| self.obj(x).is_some_and(|o| o.kind == Kind::Mob));
                atoms
            }
            "viewers" | "oviewers" => {
                let mut atoms = self.atoms_in_view(center, rx, ry, exclude_center, false);
                atoms.retain(|&x| self.obj(x).is_some_and(|o| o.kind == Kind::Mob));
                let origin_turf_los = self.obj(center).and_then(|origin| {
                    let in_container = origin.kind != Kind::Turf
                        && origin.loc.and_then(|id| self.obj(id)).is_some_and(|obj| obj.kind != Kind::Turf);
                    if in_container {
                        return None;
                    }
                    let (cx, cy, cz) = self.coords(center)?;
                    Some((cx, cy, self.line_of_sight(cx, cy, cz, rx, ry)))
                });
                atoms.retain(|&mob| {
                    let m_sight = self.mob_sight_flags(mob);
                    let m_si = self.mob_see_invisible(mob);
                    if !self.mob_can_see_atom(mob, center, m_sight, m_si) {
                        return false;
                    }
                    if let Some((cx, cy, ref seen)) = origin_turf_los {
                        if let Some((mx, my, _)) = self.coords(mob) {
                            let dx = mx - cx + rx;
                            let dy = my - cy + ry;
                            let width = 2 * rx + 1;
                            let visible_los = dx >= 0 && dy >= 0 && dx < width && dy < 2 * ry + 1
                                && seen[(dy * width + dx) as usize];
                            if !visible_los && !self.sight_matches_kind(m_sight, center) {
                                return false;
                            }
                        }
                    }
                    true
                });
                atoms
            }
            _ => Vec::new(),
        }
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
        // Distances to the goal area, searched backward from it.
        let mut dist: HashMap<C, i32> = HashMap::default();
        let mut queue = std::collections::VecDeque::new();
        for dx in -min..=min {
            for dy in -min..=min {
                let c = (q.0 + dx, q.1 + dy, q.2);
                let Some(&t) = self.grid.get(&c) else { continue };
                if c == q || !blocks(self, t) {
                    dist.insert(c, 0);
                    queue.push_back(c);
                }
            }
        }
        let neighbors = |c: C| [1, 2, 4, 8, 5, 6, 9, 10].map(|d| (d, crate::world::dir_offset(d))).map(move |(d, (dx, dy))| (d, (c.0 + dx, c.1 + dy, c.2)));
        let adjacent = neighbors(p).map(|(dir, n)| {
            (dir, n, self.grid.get(&n).map(|t| blocks(self, *t)))
        });
        let limit = cheb(p, q) + 64;
        while let Some(c) = queue.pop_front() {
            let d = dist[&c];
            if adjacent.iter().all(|(_, n, blocked)| *blocked != Some(false) || dist.contains_key(n)) {
                break;
            }
            for (_, n) in neighbors(c) {
                if dist.contains_key(&n) || cheb(n, q) > limit || cheb(n, p) > limit {
                    continue;
                }
                let Some(&t) = self.grid.get(&n) else { continue };
                if n != p && blocks(self, t) {
                    continue;
                }
                dist.insert(n, d + 1);
                queue.push_back(n);
            }
        }
        let euclid = |a: C| (a.0 - q.0).pow(2) + (a.1 - q.1).pow(2);
        let best = adjacent.into_iter()
            .filter(|(_, n, blocked)| blocked.is_some_and(|blocked| !blocked || *n == q))
            .filter_map(|(d, n, _)| dist.get(&n).map(|k| (*k, euclid(n), d)))
            .min();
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
        let mut prev: HashMap<C, (C, i32)> = HashMap::default();
        let mut queue = std::collections::VecDeque::from([p]);
        prev.insert(p, (p, 0));
        let mut found = near(p).then_some(p);
        let mut closest = (cheb(p, q), p);
        'search: while let Some(c) = queue.pop_front() {
            if found.is_some() || prev.len() > 20000 {
                break;
            }
            for dir in [1, 2, 4, 8, 5, 6, 9, 10] {
                let Some(t) = self.step_turf(c, dir) else { continue };
                let Some(n) = self.coords(t) else { continue };
                if prev.contains_key(&n) || cheb(n, p) > 64 {
                    continue;
                }
                if blocks(self, t) && n != q {
                    continue;
                }
                prev.insert(n, (c, dir));
                if near(n) {
                    found = Some(n);
                    break 'search;
                }
                if cheb(n, q) < closest.0 {
                    closest = (cheb(n, q), n);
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
            "get_dist" => match (arg(&a, 0).as_ref().and_then(|x| self.coords(x)), arg(&a, 1).as_ref().and_then(|x| self.coords(x))) {
                (Some(p), Some(q)) => Value::Num(((p.0 - q.0).abs()).max((p.1 - q.1).abs()) as f32),
                _ => Value::Num(-1.0),
            },
            "get_dir" => match (arg(&a, 0).as_ref().and_then(|x| self.coords(x)), arg(&a, 1).as_ref().and_then(|x| self.coords(x))) {
                (Some(p), Some(q)) => Value::Num(crate::world::dir_between(p, q) as f32),
                _ => Value::Num(0.0),
            },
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
                Value::bool(self.call_proc(Value::Ref(id), "Move", args, f.usr.clone())?.truthy())
            }
            "step" => {
                let Some(id) = arg(&a, 0).as_ref() else { return Ok(Some(Value::bool(false))) };
                let dir = num(a, 1, 0.0) as i32;
                if crate::world::dir_offset(dir) == (0, 0) && matches!(dir & 48, 0 | 48) {
                    return Ok(Some(Value::bool(false)));
                }
                let Some(p) = self.coords(id) else { return Ok(Some(Value::bool(false))) };
                let Some(t) = self.step_turf(p, dir) else { return Ok(Some(Value::bool(false))) };
                Value::bool(self.call_proc(Value::Ref(id), "Move", vec![(None, Value::Ref(t)), (None, Value::Num(dir as f32))], f.usr.clone())?.truthy())
            }
            "view" | "oview" | "range" | "orange" | "viewers" | "oviewers" | "hearers" | "ohearers" => {
                let mut dist = None;
                let mut center = None;
                for v in a {
                    match v {
                        Value::Num(_) | Value::Text(_) => dist = self.view_extent(v),
                        Value::Ref(id) => center = Some(*id),
                        _ => {}
                    }
                }
                let center = center.or_else(|| f.usr.as_ref());
                let Some(mut center) = center else { return Ok(Some(Value::list(Vec::new()))) };
                // view(client): what that player sees, from their mob.
                if self.obj(center).is_some_and(|o| o.kind == Kind::Client) {
                    if dist.is_none() {
                        dist = Some(self.client_view_extent(center));
                    }
                    match self.obj(center).and_then(|c| c.vars.get_sym(sym::MOB)).and_then(|m| m.as_ref()) {
                        Some(m) => center = m,
                        None => return Ok(Some(Value::list(Vec::new()))),
                    }
                }
                let (rx, ry) = dist.unwrap_or_else(|| self.world_view_extent());
                let atoms = self.spatial_query(name, center, rx, ry);
                let list = Value::list(atoms.into_iter().map(Value::Ref).collect());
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
                let mut out = Vec::new();
                for z in p.2.min(q.2).max(1)..=p.2.max(q.2).min(self.maxz) {
                    for y in p.1.min(q.1).max(1)..=p.1.max(q.1).min(self.maxy) {
                        for x in p.0.min(q.0).max(1)..=p.0.max(q.0).min(self.maxx) {
                            if let Some(t) = self.grid.get(&(x, y, z)) {
                                out.push(Value::Ref(*t));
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
                    Value::bool(self.call_proc(Value::Ref(id), "Move", vec![(None, Value::Ref(t)), (None, Value::Num(dir.unwrap() as f32))], f.usr.clone())?.truthy())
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

    pub(crate) fn ext_bounds(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            // Pixel bounding boxes: a tile plus step_x/y and bound_x/y/width/height.
            "bounds_dist" => match (arg(a, 0).as_ref().and_then(|x| self.pixel_box(x)), arg(a, 1).as_ref().and_then(|x| self.pixel_box(x))) {
                (Some(p), Some(q)) if p.4 == q.4 => {
                    let gx = (q.0 - p.2).max(p.0 - q.2);
                    let gy = (q.1 - p.3).max(p.1 - q.3);
                    Value::Num(gx.max(gy) as f32)
                }
                _ => Value::Num(f32::INFINITY),
            },
            "bounds" | "obounds" => {
                // bounds(Ref, Dist) | bounds(Ref, dx, dy, dw, dh) | bounds(x, y, w, h, z)
                let (bx, center) = match arg(a, 0) {
                    v @ Value::Ref(_) => {
                        let Some(b) = self.pixel_box(v.as_ref().unwrap()) else { return Ok(Some(Value::list(Vec::new()))) };
                        let b = if a.len() >= 3 {
                            let (dx, dy, dw, dh) = (num(a, 1, 0.0) as i32, num(a, 2, 0.0) as i32, num(a, 3, 0.0) as i32, num(a, 4, 0.0) as i32);
                            (b.0 + dx, b.1 + dy, b.2 + dx + dw, b.3 + dy + dh, b.4)
                        } else {
                            let d = num(a, 1, 0.0) as i32;
                            (b.0 - d, b.1 - d, b.2 + d, b.3 + d, b.4)
                        };
                        (b, v.as_ref())
                    }
                    _ => {
                        // x, y are 1-based pixel coordinates of the world.
                        let (x, y, w, h, z) = (num(a, 0, 1.0) as i32 - 1, num(a, 1, 1.0) as i32 - 1, num(a, 2, 1.0) as i32, num(a, 3, 1.0) as i32, num(a, 4, 1.0) as i32);
                        ((x, y, x + w, y + h, z), None)
                    }
                };
                let tile = 32;
                let mut out = Vec::new();
                let (tx0, ty0, tx1, ty1) = (bx.0.div_euclid(tile) + 1, bx.1.div_euclid(tile) + 1, (bx.2 - 1).div_euclid(tile) + 1, (bx.3 - 1).div_euclid(tile) + 1);
                for ty in ty0.max(1)..=ty1.min(self.maxy) {
                    for tx in tx0.max(1)..=tx1.min(self.maxx) {
                        let Some(&turf) = self.grid.get(&(tx, ty, bx.4)) else { continue };
                        let contents = self.obj(turf).into_iter().flat_map(|o| o.contents.iter());
                        for c in std::iter::once(turf).chain(contents) {
                            if name == "obounds" && Some(c) == center {
                                continue;
                            }
                            let Some(b) = self.pixel_box(c) else { continue };
                            if b.0 < bx.2 && bx.0 < b.2 && b.1 < bx.3 && bx.1 < b.3 && !out.iter().any(|v: &Value| v.as_ref() == Some(c)) {
                                out.push(Value::Ref(c));
                            }
                        }
                    }
                }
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
}
