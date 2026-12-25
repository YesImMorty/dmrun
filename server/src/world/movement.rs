use crate::interp::*;
use crate::value::*;
use super::dirs::dir_offset;

pub(crate) fn player_pixel_movement_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("DMRUN_PIXEL_MOVEMENT").as_deref() != Ok("0"))
}

impl Vm {
    // -----------------------------------------------------------------------
    // Geometry

    /// Opt-in game bridge: the signed offsets locate the visible player and
    /// its pixel geometry. The game still owns collision and tile membership.
    pub(crate) fn set_player_step(&mut self, id: ObjId, x: f32, y: f32) -> bool {
        let Some(mob) = self.obj(id).filter(|mob| mob.kind == Kind::Mob) else { return false };
        if x != 0.0 || y != 0.0 {
            let owner = mob.vars.get_sym(sym::CLIENT).and_then(Value::as_ref);
            if !owner.is_some_and(|c| self.clients.contains_key(&c) && self.client_mob(c) == Some(id)) {
                return false;
            }
        }
        self.set_centered_step(id, x, y)
    }

    /// Trusted game code supplies motion for an atom after its own controls
    /// and collision checks. Tile ownership remains with its logical loc.
    pub(crate) fn set_cell_step(&mut self, id: ObjId, x: f32, y: f32) -> bool {
        let Some(atom) = self.obj(id).filter(|o| o.kind.is_movable()) else { return false };
        if x != 0.0 || y != 0.0 {
            let (_, _, bx, by, bw, bh) = self.atom_bounds_i32(atom);
            let (width, height) = (i32::from(self.icon_size.0), i32::from(self.icon_size.1));
            if atom.vars.get_sym(self.sym_anchored).is_some_and(Value::truthy)
                || bx < 0 || by < 0 || bx.saturating_add(bw) > width || by.saturating_add(bh) > height {
                return false;
            }
        }
        self.set_centered_step(id, x, y)
    }

    fn set_centered_step(&mut self, id: ObjId, x: f32, y: f32) -> bool {
        if x == 0.0 && y == 0.0 {
            self.clear_player_step(id);
            return true;
        }
        let valid = |offset: f32, size: u16| {
            let half = f32::from(size / 2);
            offset.fract() == 0.0 && offset >= -half && offset < f32::from(size) - half
        };
        if !player_pixel_movement_enabled() || !valid(x, self.icon_size.0) || !valid(y, self.icon_size.1)
            || !self.obj(id).and_then(|atom| atom.loc).is_some_and(|loc| self.obj(loc).is_some_and(|o| o.kind == Kind::Turf)) {
            return false;
        }
        self.write_player_step(id, true, x, y);
        true
    }

    pub(crate) fn clear_player_step(&mut self, id: ObjId) {
        if self.obj(id).is_some_and(|o| o.cell_step) {
            self.write_player_step(id, false, 0.0, 0.0);
        }
    }

    fn write_player_step(&mut self, id: ObjId, enabled: bool, x: f32, y: f32) {
        self.obj_mut(id).unwrap().cell_step = enabled;
        self.gc_assign_own_sym(id, sym::STEP_X, Value::Num(x));
        self.gc_assign_own_sym(id, sym::STEP_Y, Value::Num(y));
        self.invalidate_appearance_json_cache(id);
        self.sync_bounds_locs(id);
        self.note_early_view_atom_moved(id);
    }

    pub fn step_turf(&self, p: (i32, i32, i32), dir: i32) -> Option<ObjId> {
        let (dx, dy) = dir_offset(dir);
        let dz = i32::from(dir & 16 != 0) - i32::from(dir & 32 != 0);
        self.grid.get(&(p.0 + dx, p.1 + dy, p.2 + dz)).copied()
    }

    /// Resolve the requested stride only for mobs that opt into pixel movement.
    /// Ordinary tile games keep their existing client.Move arguments.
    pub(crate) fn player_pixel_step(&self, mob: ObjId, dir: i32) -> Option<(ObjId, i32, i32)> {
        if ![1, 2, 4, 8, 5, 6, 9, 10].contains(&dir) {
            return None;
        }
        let mob = self.obj(mob)?;
        let turf = self.obj(mob.loc?).filter(|o| o.kind == Kind::Turf)?;
        let (x, y, z) = turf.xyz;
        let (tw, th) = (i32::from(self.icon_size.0), i32::from(self.icon_size.1));
        let stride = mob.vars.get(&self.syms, "step_size")?.as_num()? as i32;
        if !(1..tw).contains(&stride) || !player_pixel_movement_enabled() {
            return None;
        }
        let flags = mob.vars.get_sym(sym::APPEARANCE_FLAGS).and_then(Value::as_num).unwrap_or(0.0) as u32;
        let tiled = self.obj(self.world).and_then(|o| o.vars.get(&self.syms, "movement_mode"))
            .and_then(Value::as_num) == Some(1.0);
        if tiled || flags & 2048 != 0 { // TILE_MOVER
            return None;
        }
        let (sx, sy, ..) = self.atom_bounds_i32(mob);
        let (dx, dy) = dir_offset(dir);
        let (sx, sy) = (sx.saturating_add(dx * stride), sy.saturating_add(dy * stride));
        let pos = (x.saturating_add(sx.div_euclid(tw)), y.saturating_add(sy.div_euclid(th)), z);
        Some((*self.grid.get(&pos)?, sx.rem_euclid(tw), sy.rem_euclid(th)))
    }

    pub(crate) fn player_step_target(&self, mob: ObjId, dir: i32) -> Value {
        self.player_pixel_step(mob, dir).map(|(t, ..)| t)
            .or_else(|| self.coords(mob).and_then(|p| self.step_turf(p, dir)))
            .map(Value::Ref).unwrap_or(Value::Null)
    }

    pub fn first_open_turf(&self) -> Option<ObjId> {
        self.grid.first_matching(|tile| !self.is_dense(tile))
    }

    pub fn is_dense(&self, id: ObjId) -> bool {
        self.obj(id).and_then(|o| o.vars.get_sym(crate::interp::sym::DENSITY)).is_some_and(|v| v.truthy())
    }

    pub fn blocker(&self, turf: ObjId, mover: ObjId) -> Option<ObjId> {
        if !self.is_dense(mover) {
            return None;
        }
        if self.is_dense(turf) {
            return Some(turf);
        }
        self.obj(turf)?.contents.iter().find(|&c| c != mover && self.is_dense(c))
    }

    fn blocker_loc_only(&self, turf: ObjId, mover: ObjId) -> Option<ObjId> {
        if !self.is_dense(mover) {
            return None;
        }
        if self.is_dense(turf) {
            return Some(turf);
        }
        self.obj(turf)?.contents.iter().find(|&c| c != mover && self.obj(c).is_some_and(|o| o.loc == Some(turf)) && self.is_dense(c))
    }

    fn push_bumped_unique(&mut self, list: &mut Vec<ObjId>, id: ObjId) {
        if !list.contains(&id) {
            self.gc_push_id_root(id);
            list.push(id);
        }
    }

    /// The default Move(), in BYOND's order: the old turf's (and area's) Exit(),
    /// the new turf's Enter() (whose default asks each object there Cross()),
    /// the area's Enter(), then Exited() on the turf, Uncrossed() on what the
    /// mover left, Exited() on the area, Entered() on the turf, Crossed() on
    /// what it now overlaps, and Entered() on the area. A refused Enter()
    /// bumps the obstacle, a refusing area comes first (and its turf last).
    /// tests/diff/move_events.dme, tests/diff/area_cross_order.dme.
    pub fn default_move(&mut self, id: ObjId, args: &[Value], usr: Value) -> RtResult<Value> {
        let newloc = args.first().and_then(|v| v.as_ref());
        if let Some(Value::Num(d)) = args.get(1) {
            if *d != 0.0 {
                self.set_var_sym(&Value::Ref(id), crate::interp::sym::DIR, Value::Num(*d))?;
            }
        }
        let Some(mut new) = newloc else { return Ok(Value::bool(false)) };
        let old = self.obj(id).and_then(|o| o.loc);
        let mut pixel_move = None;
        if let (Some(Value::Num(sx)), Some(Value::Num(sy))) = (args.get(2), args.get(3)) {
            if let Some(turf) = self.obj(new).filter(|o| o.kind == Kind::Turf) {
                let (x, y, z) = turf.xyz;
                let (tw, th) = (i32::from(self.icon_size.0), i32::from(self.icon_size.1));
                let (sx, sy) = (*sx as i32, *sy as i32);
                let (ix, iy) = (sx.div_euclid(tw), sy.div_euclid(th));
                let Some(&target) = self.grid.get(&(x.saturating_add(ix), y.saturating_add(iy), z)) else {
                    return Ok(Value::bool(false));
                };
                new = target;
                let (sx, sy) = (sx.rem_euclid(tw), sy.rem_euclid(th));
                let distance = self.coords(id).filter(|&(_, _, oz)| oz == z)
                    .and_then(|(ox, oy, _)| {
                        let obj = self.obj(id)?;
                        let (px, py, ..) = self.atom_bounds_i32(obj);
                        let dx = (i64::from(x) + i64::from(ix) - i64::from(ox)) * i64::from(tw) + i64::from(sx) - i64::from(px);
                        let dy = (i64::from(y) + i64::from(iy) - i64::from(oy)) * i64::from(th) + i64::from(sy) - i64::from(py);
                        Some(dx.abs().max(dy.abs()) as f32)
                    }).unwrap_or(1.0);
                pixel_move = Some(((sx, sy), distance.max(1.0)));
            }
        }
        let me = Value::Ref(id);
        let old_v = old.map(Value::Ref).unwrap_or(Value::Null);
        let is_turf = |vm: &Vm, t: ObjId| vm.obj(t).is_some_and(|o| o.kind == Kind::Turf);
        let area_of = |vm: &Vm, t: Option<ObjId>| t.and_then(|t| vm.obj(t)).filter(|o| o.kind == Kind::Turf).and_then(|o| o.loc);
        let (old_area, new_area) = (area_of(self, old), area_of(self, Some(new)));
        let area_change = old_area != new_area;
        let new_is_turf = is_turf(self, new);
        let old_is_turf = old.is_some_and(|o| is_turf(self, o));
        let custom_bounds = pixel_move.is_some() || !self.has_default_bounds_id(id);
        // Moving to its own turf succeeds without callbacks, unlike to its own container.
        if !custom_bounds && new_is_turf && old == Some(new) {
            self.relocate(id, Some(new));
            return Ok(Value::Num(1.0));
        }
        let old_locs = if custom_bounds && old_is_turf {
            self.bounds_turfs_at(id, old.unwrap())
        } else {
            Vec::new()
        };
        let dest_turfs = if custom_bounds && new_is_turf {
            self.bounds_turfs_at_offset(id, new, pixel_move.map(|(offset, _)| offset))
        } else {
            Vec::new()
        };
        let left_turfs: Vec<ObjId> = if custom_bounds && old_is_turf {
            old_locs.iter().copied().filter(|t| !dest_turfs.contains(t)).collect()
        } else {
            Vec::new()
        };
        let entered_turfs: Vec<ObjId> = if custom_bounds && new_is_turf {
            dest_turfs.iter().copied().filter(|t| !old_locs.contains(t)).collect()
        } else {
            Vec::new()
        };

        let uncross_overridden = self.overridden("Uncross");
        if !custom_bounds {
            if let Some(old) = old {
                if old_is_turf {
                    if !self.turf_exit_and_uncross(old, &me, new, &usr, uncross_overridden)? {
                        return Ok(Value::bool(false));
                    }
                } else if !self.call_proc_pos(Value::Ref(old), sym::EXIT_PROC, "Exit", &[me.clone(), Value::Ref(new)], usr.clone())?.truthy() {
                    return Ok(Value::bool(false));
                }
            }
        } else if let Some(old_id) = old.filter(|_| !old_is_turf) {
            if !self.call_proc_pos(Value::Ref(old_id), sym::EXIT_PROC, "Exit", &[me.clone(), Value::Ref(new)], usr.clone())?.truthy() {
                return Ok(Value::bool(false));
            }
        } else {
            for &t in &left_turfs {
                if !self.turf_exit_and_uncross(t, &me, new, &usr, uncross_overridden)? {
                    return Ok(Value::bool(false));
                }
            }
        }
        if let (true, Some(a)) = (area_change, old_area) {
            if !self.call_proc_pos(Value::Ref(a), sym::EXIT_PROC, "Exit", &[me.clone(), Value::Ref(new)], usr.clone())?.truthy() {
                return Ok(Value::bool(false));
            }
            if uncross_overridden && self.has_user_proc(a, sym::UNCROSS_PROC, "Uncross") {
                // BYOND 516 invokes area/Uncross inside area/Exit without vetoing Move().
                let _ = self.call_proc_pos(Value::Ref(a), sym::UNCROSS_PROC, "Uncross", std::slice::from_ref(&me), usr.clone())?;
            }
        }
        if let Some(old) = self.last_obstacle.take() {
            self.gc_release_id(old);
        }

        let _bump_roots = crate::gc::TemporaryRoots::new(self);
        let mut enter_ok = true;
        let mut refused_area = None;
        let mut obstacles: Vec<ObjId> = Vec::new();
        let mut fallback_obstacles: Vec<ObjId> = Vec::new();
        let mut checked_overlaps: Vec<ObjId> = Vec::new();
        if !new_is_turf {
            enter_ok = self.call_proc_pos(Value::Ref(new), sym::ENTER_PROC, "Enter", &[me.clone(), old_v.clone()], usr.clone())?.truthy();
            let prev = self.last_obstacle.take();
            if !enter_ok {
                if let Some(b) = prev {
                    self.push_bumped_unique(&mut obstacles, b);
                    self.gc_release_id(b);
                } else if let Some(b) = self.blocker(new, id) {
                    self.push_bumped_unique(&mut fallback_obstacles, b);
                }
            } else if let Some(b) = prev {
                self.gc_release_id(b);
            }
        } else {
            let has_multi = !self.ext.bound_locs.is_empty();
            let target_slice: &[ObjId] = if custom_bounds { &entered_turfs } else { std::slice::from_ref(&new) };
            let cross_overridden = self.overridden("Cross");
            let custom_cross = if has_multi { cross_overridden } else { false };
            for &t in target_slice {
                let turf_custom_cross = cross_overridden && self.has_user_proc(t, sym::CROSS_PROC, "Cross");
                if turf_custom_cross && !self.has_user_proc(t, sym::ENTER_PROC, "Enter") {
                    // Default turf/Enter() runs turf.Cross(mover) first, then owned movables' Cross(mover).
                    let tc_ok = self.call_proc_pos(Value::Ref(t), sym::CROSS_PROC, "Cross", std::slice::from_ref(&me), usr.clone())?.truthy();
                    if !tc_ok {
                        enter_ok = false;
                        self.push_bumped_unique(&mut obstacles, t);
                    } else {
                        for o in self.movables_in(t, id) {
                            if has_multi && self.obj(o).is_some_and(|obj| obj.loc != Some(t)) {
                                continue;
                            }
                            let already = if custom_bounds {
                                old_locs.iter().any(|&lt| self.obj(lt).is_some_and(|obj| obj.contents.contains(o)))
                            } else if has_multi {
                                old.filter(|&o_id| o_id != t && is_turf(self, o_id))
                                    .is_some_and(|o_id| self.obj(o_id).is_some_and(|obj| obj.contents.contains(o)))
                            } else {
                                false
                            };
                            if already {
                                continue;
                            }
                            let ok = self.call_proc_pos(Value::Ref(o), sym::CROSS_PROC, "Cross", std::slice::from_ref(&me), usr.clone())?.truthy();
                            if !ok {
                                enter_ok = false;
                                self.push_bumped_unique(&mut obstacles, o);
                                break;
                            }
                        }
                    }
                } else {
                    let mut t_ok = self.call_proc_pos(Value::Ref(t), sym::ENTER_PROC, "Enter", &[me.clone(), old_v.clone()], usr.clone())?.truthy();
                    let prev = self.last_obstacle.take();
                    if t_ok && turf_custom_cross {
                        if let Some(b) = prev {
                            self.gc_release_id(b);
                        }
                        t_ok = self.call_proc_pos(Value::Ref(t), sym::CROSS_PROC, "Cross", std::slice::from_ref(&me), usr.clone())?.truthy();
                        if !t_ok {
                            enter_ok = false;
                            self.push_bumped_unique(&mut obstacles, t);
                        }
                    } else if !t_ok {
                        enter_ok = false;
                        if let Some(b) = prev {
                            self.push_bumped_unique(&mut obstacles, b);
                            self.gc_release_id(b);
                        } else if let Some(b) = self.blocker_loc_only(t, id) {
                            self.push_bumped_unique(&mut fallback_obstacles, b);
                        } else {
                            self.push_bumped_unique(&mut fallback_obstacles, t);
                        }
                    } else if let Some(b) = prev {
                        self.gc_release_id(b);
                    }
                }
                if has_multi && (custom_bounds || old != Some(new)) {
                    let overlaps: Vec<ObjId> = self
                        .obj(t)
                        .map(|obj| {
                            obj.contents
                                .iter()
                                .filter(|&o| o != id && self.obj(o).is_some_and(|oo| oo.kind.is_movable() && oo.loc != Some(t)))
                                .collect()
                        })
                        .unwrap_or_default();
                    for o in overlaps {
                        if checked_overlaps.contains(&o) || obstacles.contains(&o) || fallback_obstacles.contains(&o) {
                            continue;
                        }
                        checked_overlaps.push(o);
                        let already = if custom_bounds {
                            old_locs.iter().any(|&lt| self.obj(lt).is_some_and(|obj| obj.contents.contains(o)))
                        } else {
                            old.filter(|&o_id| is_turf(self, o_id))
                                .is_some_and(|o_id| self.obj(o_id).is_some_and(|obj| obj.contents.contains(o)))
                        };
                        if already {
                            continue;
                        }
                        let ok = if custom_cross {
                            self.call_proc_pos(Value::Ref(o), sym::CROSS_PROC, "Cross", std::slice::from_ref(&me), usr.clone())?.truthy()
                        } else {
                            !(self.is_dense(o) && self.is_dense(id))
                        };
                        if !ok {
                            enter_ok = false;
                            self.push_bumped_unique(&mut obstacles, o);
                        }
                    }
                }
            }
            // The area is asked even when the turf refused.
            if let (true, Some(a)) = (area_change, new_area) {
                let mut a_ok = self.call_proc_pos(Value::Ref(a), sym::ENTER_PROC, "Enter", &[me.clone(), old_v.clone()], usr.clone())?.truthy();
                if let Some(prev) = self.last_obstacle.take() {
                    self.gc_release_id(prev);
                }
                if a_ok && cross_overridden && self.has_user_proc(a, sym::CROSS_PROC, "Cross") {
                    a_ok = self.call_proc_pos(Value::Ref(a), sym::CROSS_PROC, "Cross", std::slice::from_ref(&me), usr.clone())?.truthy();
                }
                if !a_ok {
                    enter_ok = false;
                    self.gc_push_id_root(a);
                    refused_area = Some(a);
                    if !custom_bounds && !obstacles.contains(&new) {
                        self.push_bumped_unique(&mut fallback_obstacles, new);
                    }
                }
            }
        }
        if !enter_ok {
            for b in refused_area.into_iter().chain(obstacles).chain(fallback_obstacles) {
                self.call_proc_pos(me.clone(), sym::BUMP_PROC, "Bump", &[Value::Ref(b)], usr.clone())?;
            }
            return Ok(Value::bool(false));
        }
        drop(_bump_roots);

        // A step to an adjacent turf is a "slide" and returns the pixels
        // moved (a tile); any other move is a "jump" and returns 1.
        let turf_xyz = |vm: &Vm, t: Option<ObjId>| t.and_then(|t| vm.obj(t)).filter(|o| o.kind == Kind::Turf).map(|o| o.xyz);
        let slide = match (turf_xyz(self, old), turf_xyz(self, Some(new))) {
            (Some(a), Some(b)) => a.2 == b.2 && (a.0 - b.0).abs().max((a.1 - b.1).abs()) == 1,
            _ => false,
        };
        let has_multi = !self.ext.bound_locs.is_empty();
        let left: Vec<ObjId> = if !self.overridden("Uncrossed") {
            Vec::new()
        } else if !custom_bounds {
            old.filter(|o| turf_xyz(self, Some(*o)).is_some())
                .map(|o| {
                    let mut list = self.movables_in(o, id);
                    if has_multi && o != new {
                        list.retain(|&m| !self.obj(new).is_some_and(|nobj| nobj.contents.contains(m)));
                    }
                    list
                })
                .unwrap_or_default()
        } else {
            let mut list = Vec::new();
            for &lt in &left_turfs {
                for m in self.movables_in(lt, id) {
                    if !list.contains(&m) && !dest_turfs.iter().any(|&dt| self.obj(dt).is_some_and(|obj| obj.contents.contains(m))) {
                        list.push(m);
                    }
                }
            }
            list
        };
        let crossed_list: Option<Vec<ObjId>> = if self.overridden("Crossed") && new_is_turf && (custom_bounds || (has_multi && old_is_turf)) {
            let mut list = Vec::new();
            let target_slice: &[ObjId] = if custom_bounds { &entered_turfs } else { std::slice::from_ref(&new) };
            for &et in target_slice {
                for m in self.movables_in(et, id) {
                    let already = if custom_bounds {
                        old_locs.iter().any(|&lt| self.obj(lt).is_some_and(|obj| obj.contents.contains(m)))
                    } else {
                        old.is_some_and(|o_id| o_id != new && self.obj(o_id).is_some_and(|obj| obj.contents.contains(m)))
                    };
                    if !already && !list.contains(&m) {
                        list.push(m);
                    }
                }
            }
            Some(list)
        } else {
            None
        };

        self.place_at(id, Some(new))?;
        if self.obj(id).is_none() { return Ok(Value::bool(false)) }
        if let Some(((sx, sy), _)) = pixel_move {
            self.set_var_sym(&me, sym::STEP_X, Value::Num(sx as f32))?;
            self.set_var_sym(&me, sym::STEP_Y, Value::Num(sy as f32))?;
        }
        let uncrossed_overridden = self.overridden("Uncrossed");
        let crossed_overridden = self.overridden("Crossed");
        if !custom_bounds {
            if let Some(old) = old {
                self.call_proc_pos(Value::Ref(old), sym::EXITED_PROC, "Exited", &[me.clone(), Value::Ref(new)], usr.clone())?;
                if old_is_turf && uncrossed_overridden && self.has_user_proc(old, sym::UNCROSSED_PROC, "Uncrossed") {
                    self.call_proc_pos(Value::Ref(old), sym::UNCROSSED_PROC, "Uncrossed", std::slice::from_ref(&me), usr.clone())?;
                }
            }
        } else if let Some(old_id) = old.filter(|_| !old_is_turf) {
            self.call_proc_pos(Value::Ref(old_id), sym::EXITED_PROC, "Exited", &[me.clone(), Value::Ref(new)], usr.clone())?;
        } else {
            for &t in &left_turfs {
                self.call_proc_pos(Value::Ref(t), sym::EXITED_PROC, "Exited", &[me.clone(), Value::Ref(new)], usr.clone())?;
                if uncrossed_overridden && self.has_user_proc(t, sym::UNCROSSED_PROC, "Uncrossed") {
                    self.call_proc_pos(Value::Ref(t), sym::UNCROSSED_PROC, "Uncrossed", std::slice::from_ref(&me), usr.clone())?;
                }
            }
        }
        for o in left {
            self.call_proc_pos(Value::Ref(o), sym::UNCROSSED_PROC, "Uncrossed", std::slice::from_ref(&me), usr.clone())?;
        }
        if let (true, Some(a)) = (area_change && old_area != Some(new), old_area) {
            self.call_proc_pos(Value::Ref(a), sym::EXITED_PROC, "Exited", &[me.clone(), Value::Ref(new)], usr.clone())?;
            if uncrossed_overridden && self.has_user_proc(a, sym::UNCROSSED_PROC, "Uncrossed") {
                self.call_proc_pos(Value::Ref(a), sym::UNCROSSED_PROC, "Uncrossed", std::slice::from_ref(&me), usr.clone())?;
            }
        }
        if !custom_bounds || !new_is_turf {
            self.call_proc_pos(Value::Ref(new), sym::ENTERED_PROC, "Entered", &[me.clone(), old_v.clone()], usr.clone())?;
            if new_is_turf && crossed_overridden && self.has_user_proc(new, sym::CROSSED_PROC, "Crossed") {
                self.call_proc_pos(Value::Ref(new), sym::CROSSED_PROC, "Crossed", std::slice::from_ref(&me), usr.clone())?;
            }
        } else {
            for &t in &entered_turfs {
                self.call_proc_pos(Value::Ref(t), sym::ENTERED_PROC, "Entered", &[me.clone(), old_v.clone()], usr.clone())?;
                if crossed_overridden && self.has_user_proc(t, sym::CROSSED_PROC, "Crossed") {
                    self.call_proc_pos(Value::Ref(t), sym::CROSSED_PROC, "Crossed", std::slice::from_ref(&me), usr.clone())?;
                }
            }
        }
        if let Some(list) = crossed_list {
            for o in list {
                self.call_proc_pos(Value::Ref(o), sym::CROSSED_PROC, "Crossed", std::slice::from_ref(&me), usr.clone())?;
            }
        } else if crossed_overridden && new_is_turf {
            for o in self.movables_in(new, id) {
                self.call_proc_pos(Value::Ref(o), sym::CROSSED_PROC, "Crossed", std::slice::from_ref(&me), usr.clone())?;
            }
        }
        if let (true, Some(a)) = (area_change, new_area) {
            self.call_proc_pos(Value::Ref(a), sym::ENTERED_PROC, "Entered", &[me.clone(), old_v], usr.clone())?;
            if crossed_overridden && self.has_user_proc(a, sym::CROSSED_PROC, "Crossed") {
                self.call_proc_pos(Value::Ref(a), sym::CROSSED_PROC, "Crossed", std::slice::from_ref(&me), usr.clone())?;
            }
        }
        Ok(Value::Num(pixel_move.map_or_else(
            || if slide { f32::from(self.icon_size.0) } else { 1.0 },
            |(_, distance)| distance,
        )))
    }

    /// True when `id`'s type defines a non-builtin user proc (or override) for `sym`/`name`.
    #[inline]
    fn has_user_proc(&mut self, id: ObjId, sym: Sym, name: &'static str) -> bool {
        let Some(ty) = self.obj(id).map(|o| o.ty) else { return false };
        let Some(proc_id) = self.resolve_proc_dispatch(ty, sym, name) else { return false };
        self.refresh_entry(proc_id);
        let e = &self.proc_entries[proc_id as usize];
        e.has_code || e.has_override
    }

    fn turf_exit_and_uncross(
        &mut self,
        turf: ObjId,
        me: &Value,
        new: ObjId,
        usr: &Value,
        uncross_overridden: bool,
    ) -> RtResult<bool> {
        let custom_uncross = uncross_overridden && self.has_user_proc(turf, sym::UNCROSS_PROC, "Uncross");
        if custom_uncross && !self.has_user_proc(turf, sym::EXIT_PROC, "Exit") {
            // Default turf/Exit() calls turf.Uncross(mover) before movables' Uncross().
            if !self.call_proc_pos(Value::Ref(turf), sym::UNCROSS_PROC, "Uncross", std::slice::from_ref(me), usr.clone())?.truthy() {
                return Ok(false);
            }
            return Ok(self.call_proc_pos(Value::Ref(turf), sym::EXIT_PROC, "Exit", &[me.clone(), Value::Ref(new)], usr.clone())?.truthy());
        }
        if !self.call_proc_pos(Value::Ref(turf), sym::EXIT_PROC, "Exit", &[me.clone(), Value::Ref(new)], usr.clone())?.truthy() {
            return Ok(false);
        }
        if custom_uncross {
            return Ok(self.call_proc_pos(Value::Ref(turf), sym::UNCROSS_PROC, "Uncross", std::slice::from_ref(me), usr.clone())?.truthy());
        }
        Ok(true)
    }

    /// The movables in a turf other than `except`.
    pub fn movables_in(&self, turf: ObjId, except: ObjId) -> Vec<ObjId> {
        self.obj(turf).map(|t| t.contents.iter().filter(|&c| c != except && self.obj(c).is_some_and(|o| o.kind.is_movable())).collect()).unwrap_or_default()
    }

    /// Whether any type's code defines this proc (cached): built-in no-op
    /// callbacks such as Crossed() are skipped when nobody overrides them.
    pub fn overridden(&mut self, name: &'static str) -> bool {
        if let Some(b) = self.builtin_overridden.get(name) {
            return *b;
        }
        let b = self.tree.iter_types().any(|t| t.get().procs.get(name).is_some_and(|p| p.value.iter().any(|v| self.active_proc(v).code.is_some())));
        self.builtin_overridden.insert(name, b);
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vm_for(code: &str) -> Vm {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("test.dme");
        std::fs::write(&dme, code).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        vm
    }

    fn call(vm: &mut Vm, name: &str) -> String {
        let mut f = Frame::new(Value::Null, Value::Null);
        let result = vm.call_global_pub(&mut f, name, Vec::new()).unwrap();
        vm.flat(&result).to_string()
    }

    #[test]
    fn area_callbacks_follow_crossings_and_a_refused_turf_still_asks_the_area() {
        let mut vm = vm_for(r#"
/world
    maxx = 2
    maxy = 1
    maxz = 1
/var/calls = ""
/var/open = 1
/area/two
/area/Enter()
    calls += " asked"
    return ..()
/area/Entered()
    calls += " entered"
/area/Exited()
    calls += " exited"
/turf/Enter()
    return open
/obj/floor/Crossed()
    calls += " crossed"
/obj/floor/Uncrossed()
    calls += " uncrossed"
/obj/mover/Bump(atom/A)
    calls += " bump[isturf(A)]"
/proc/go()
    var/area/two/two = new
    two.contents += locate(2, 1, 1)
    new /obj/floor(locate(1, 1, 1))
    new /obj/floor(locate(2, 1, 1))
    var/obj/mover/M = new(locate(1, 1, 1))
    calls = ""
    open = 0
    M.Move(locate(2, 1, 1))
    calls += ","
    open = 1
    M.Move(locate(2, 1, 1))
    return calls
"#);
        assert_eq!(call(&mut vm, "go"), " asked bump1, asked uncrossed exited crossed entered");
    }

    #[test]
    fn move_invokes_turf_and_area_cross_uncross_crossed_uncrossed_in_byond_order() {
        let mut vm = vm_for(r#"
/world
    maxx = 4
    maxy = 1
    maxz = 1
/var/list/ev = list()
/var/deny = ""
/area
    name = "a1"
    Uncross(atom/movable/O)
        ev += "[name].Uncross"
        return deny != "[name].Uncross"
    Cross(atom/movable/O)
        ev += "[name].Cross"
        return deny != "[name].Cross"
    Uncrossed(atom/movable/O)
        ev += "[name].Uncrossed"
    Crossed(atom/movable/O)
        ev += "[name].Crossed"
/area/two
    name = "a2"
/turf
    New()
        name = "t[x]"
    Uncross(atom/movable/O)
        ev += "[name].Uncross"
        return deny != "[name].Uncross"
    Cross(atom/movable/O)
        ev += "[name].Cross"
        if(deny == "[name].Cross") return 0
        if(deny == "allow_dense") return 1
        return ..()
    Uncrossed(atom/movable/O)
        ev += "[name].Uncrossed"
    Crossed(atom/movable/O)
        ev += "[name].Crossed"
/obj/floor
    Uncross(atom/movable/O)
        ev += "[name].Uncross"
        return ..()
    Cross(atom/movable/O)
        ev += "[name].Cross"
        return ..()
    Uncrossed(atom/movable/O)
        ev += "[name].Uncrossed"
    Crossed(atom/movable/O)
        ev += "[name].Crossed"
/obj/mover
    density = 1
    Bump(atom/A)
        ev += "Bump([A.name])"
/proc/run_cases()
    var/area/two/A2 = new
    A2.contents += locate(2, 1, 1)
    A2.contents += locate(3, 1, 1)
    var/obj/floor/F1 = new(locate(1, 1, 1)); F1.name = "f1"
    var/obj/floor/F2 = new(locate(2, 1, 1)); F2.name = "f2"
    var/obj/mover/M = new(locate(1, 1, 1))
    var/list/out = list()

    ev = list()
    var/r1 = M.Move(locate(2, 1, 1))
    out += "ok([r1]):" + jointext(ev, ",")

    // Deny turf Uncross stops before f1.Uncross
    M.loc = locate(1, 1, 1)
    deny = "t1.Uncross"
    ev = list()
    var/r2 = M.Move(locate(2, 1, 1))
    out += "t1u([r2]):" + jointext(ev, ",")

    // Deny area Cross bumps area then turf
    deny = "a2.Cross"
    ev = list()
    var/r3 = M.Move(locate(2, 1, 1))
    out += "a2c([r3]):" + jointext(ev, ",")

    // Dense turf still invokes turf.Cross and bumps turf when ..() refuses
    deny = ""
    var/turf/T2 = locate(2, 1, 1)
    T2.density = 1
    ev = list()
    var/r4 = M.Move(T2)
    out += "dense([r4]):" + jointext(ev, ",")

    // Dense turf whose Cross() returns 1 lets mover enter!
    deny = "allow_dense"
    ev = list()
    var/r5 = M.Move(T2)
    out += "dense_ok([r5]):" + jointext(ev, ",")

    return jointext(out, " | ")
"#);
        assert_eq!(
            call(&mut vm, "run_cases"),
            "ok(32):t1.Uncross,f1.Uncross,a1.Uncross,t2.Cross,f2.Cross,a2.Cross,t1.Uncrossed,f1.Uncrossed,a1.Uncrossed,t2.Crossed,f2.Crossed,a2.Crossed \
| t1u(0):t1.Uncross \
| a2c(0):t1.Uncross,f1.Uncross,a1.Uncross,t2.Cross,f2.Cross,a2.Cross,Bump(a2),Bump(t2) \
| dense(0):t1.Uncross,f1.Uncross,a1.Uncross,t2.Cross,a2.Cross,Bump(t2) \
| dense_ok(32):t1.Uncross,f1.Uncross,a1.Uncross,t2.Cross,f2.Cross,a2.Cross,t1.Uncrossed,f1.Uncrossed,a1.Uncrossed,t2.Crossed,f2.Crossed,a2.Crossed"
        );
    }
}
