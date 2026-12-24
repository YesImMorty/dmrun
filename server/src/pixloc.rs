//! BYOND 516's /pixloc: a map position in world pixels (x, y from 1) plus z.
//! `loc`, `step_x` and `step_y` are derived from x/y; the tile is clamped to
//! the map, so far-off positions get large steps. tests/diff/pixloc.dme.

use crate::interp::{err, sym, Kind, RtResult, Sym, Vm};
use crate::value::{ObjId, Value};
use dm::bits;

/// The tile (1-based, clamped to 1..=max) and step of a world pixel coordinate.
fn split(p: f32, max: i32, tile_px: f32) -> (i32, f32) {
    let tile = (((p - 1.0) / tile_px).floor() as i32 + 1).clamp(1, max.max(1));
    (tile, p - 1.0 - (tile - 1) as f32 * tile_px)
}

fn join(tile: i32, step: f32, tile_px: f32) -> f32 {
    (tile - 1) as f32 * tile_px + step + 1.0
}

impl Vm {
    pub fn is_pixloc(&self, v: &Value) -> bool {
        self.obj_has_type_flag(v, crate::interp::tflags::PIXLOC)
    }

    pub fn pixloc_parts(&self, id: ObjId) -> (f32, f32, i32) {
        let vars = &self.obj(id).unwrap().vars;
        let get = |k| vars.get_sym(k).and_then(Value::as_num).unwrap_or(0.0);
        (get(crate::interp::sym::X), get(crate::interp::sym::Y), get(crate::interp::sym::Z) as i32)
    }

    fn set_pixloc(&mut self, id: ObjId, x: f32, y: f32, z: i32) {
        let vars = &mut self.obj_mut(id).unwrap().vars;
        vars.insert_sym(crate::interp::sym::X, Value::Num(x));
        vars.insert_sym(crate::interp::sym::Y, Value::Num(y));
        vars.insert_sym(crate::interp::sym::Z, Value::Num(z as f32));
    }

    pub fn new_pixloc(&mut self, x: f32, y: f32, z: i32) -> RtResult<Value> {
        let ty = self.ty_pixloc.ok_or_else(|| crate::interp::RtError { msg: "no builtin type /pixloc".into(), ..Default::default() })?;
        let id = self.instantiate(ty)?;
        self.set_pixloc(id, x, y, z);
        self.gc_queue_candidate(id);
        Ok(Value::Ref(id))
    }

    pub fn pixloc_text(&self, id: ObjId) -> String {
        let (x, y, z) = self.pixloc_parts(id);
        let n = crate::text::fmt_num;
        format!("pixloc({},{},{})", n(x), n(y), z)
    }

    /// The south-west pixel of an atom's bounds; None off the map.
    pub fn atom_pixloc(&self, id: ObjId) -> Option<(f32, f32, i32)> {
        let o = self.obj(id)?;
        let (tw, th) = (f32::from(self.icon_size.0), f32::from(self.icon_size.1));
        match o.kind {
            Kind::Turf => Some((join(o.xyz.0, 0.0, tw), join(o.xyz.1, 0.0, th), o.xyz.2)),
            Kind::Area => {
                let (x, y, z) = self.atom_var_coords(id);
                (z > 0).then(|| (join(x, 0.0, tw), join(y, 0.0, th), z))
            }
            k if k.is_movable() => {
                let loc = self.obj(o.loc?)?;
                if loc.kind != Kind::Turf {
                    return None;
                }
                let n = |k| o.vars.get_sym(k).and_then(Value::as_num).unwrap_or(0.0);
                Some((join(loc.xyz.0, n(sym::STEP_X) + n(sym::BOUND_X), tw), join(loc.xyz.1, n(sym::STEP_Y) + n(sym::BOUND_Y), th), loc.xyz.2))
            }
            _ => None,
        }
    }

    /// `pixloc` var reads on a pixloc datum by pre-interned `Sym`. None: not a pixloc var.
    #[inline]
    pub fn pixloc_get_sym(&self, id: ObjId, field: Sym) -> Option<Value> {
        let vars = &self.obj(id)?.vars;
        let get = |k| vars.get_sym(k).and_then(Value::as_num).unwrap_or(0.0);
        match field {
            sym::X => Some(Value::Num(get(sym::X))),
            sym::Y => Some(Value::Num(get(sym::Y))),
            sym::Z => Some(Value::Num(get(sym::Z) as i32 as f32)),
            sym::STEP_X => {
                let (_, sx) = split(get(sym::X), self.maxx, f32::from(self.icon_size.0));
                Some(Value::Num(sx))
            }
            sym::STEP_Y => {
                let (_, sy) = split(get(sym::Y), self.maxy, f32::from(self.icon_size.1));
                Some(Value::Num(sy))
            }
            sym::LOC => {
                let (tw, th) = (f32::from(self.icon_size.0), f32::from(self.icon_size.1));
                let (tx, _) = split(get(sym::X), self.maxx, tw);
                let (ty, _) = split(get(sym::Y), self.maxy, th);
                let z = get(sym::Z) as i32;
                Some(self.grid.get(&(tx, ty, z)).map(|t| Value::Ref(*t)).unwrap_or(Value::Null))
            }
            _ => None,
        }
    }

    /// `pixloc` var writes on a pixloc datum by pre-interned `Sym`. `Ok(false)`: not a pixloc var.
    #[inline]
    pub fn pixloc_set_sym(&mut self, id: ObjId, field: Sym, v: &Value) -> RtResult<bool> {
        match field {
            sym::X => {
                let n = v.as_num().unwrap_or(0.0);
                self.obj_mut(id).unwrap().vars.insert_sym(sym::X, Value::Num(n));
                Ok(true)
            }
            sym::Y => {
                let n = v.as_num().unwrap_or(0.0);
                self.obj_mut(id).unwrap().vars.insert_sym(sym::Y, Value::Num(n));
                Ok(true)
            }
            sym::Z => {
                let n = v.as_num().unwrap_or(0.0);
                if n < 1.0 || n as i32 > self.maxz {
                    return err("turf out of bounds");
                }
                self.obj_mut(id).unwrap().vars.insert_sym(sym::Z, Value::Num(n as i32 as f32));
                Ok(true)
            }
            sym::STEP_X => {
                let n = v.as_num().unwrap_or(0.0);
                let tw = f32::from(self.icon_size.0);
                let x = self.obj(id).unwrap().vars.get_sym(sym::X).and_then(Value::as_num).unwrap_or(0.0);
                let (tx, _) = split(x, self.maxx, tw);
                self.obj_mut(id).unwrap().vars.insert_sym(sym::X, Value::Num(join(tx, n, tw)));
                Ok(true)
            }
            sym::STEP_Y => {
                let n = v.as_num().unwrap_or(0.0);
                let th = f32::from(self.icon_size.1);
                let y = self.obj(id).unwrap().vars.get_sym(sym::Y).and_then(Value::as_num).unwrap_or(0.0);
                let (ty, _) = split(y, self.maxy, th);
                self.obj_mut(id).unwrap().vars.insert_sym(sym::Y, Value::Num(join(ty, n, th)));
                Ok(true)
            }
            sym::LOC => {
                let Some(t) = v.as_ref().and_then(|t| self.obj(t)).filter(|t| t.kind == Kind::Turf) else {
                    return err("bad pixloc loc");
                };
                let (lx, ly, lz) = t.xyz;
                let (x, y, _) = self.pixloc_parts(id);
                let (tw, th) = (f32::from(self.icon_size.0), f32::from(self.icon_size.1));
                let (_, sx) = split(x, self.maxx, tw);
                let (_, sy) = split(y, self.maxy, th);
                self.set_pixloc(id, join(lx, sx, tw), join(ly, sy, th), lz);
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// `pixloc` var reads and writes on a pixloc datum. None: not a pixloc var.
    pub fn pixloc_get(&self, id: ObjId, name: &str) -> Option<Value> {
        let field = match name {
            "x" => sym::X,
            "y" => sym::Y,
            "z" => sym::Z,
            "step_x" => sym::STEP_X,
            "step_y" => sym::STEP_Y,
            "loc" => sym::LOC,
            _ => return None,
        };
        self.pixloc_get_sym(id, field)
    }

    pub fn pixloc_set(&mut self, id: ObjId, name: &str, v: &Value) -> RtResult<bool> {
        let field = match name {
            "x" => sym::X,
            "y" => sym::Y,
            "z" => sym::Z,
            "step_x" => sym::STEP_X,
            "step_y" => sym::STEP_Y,
            "loc" => sym::LOC,
            _ => return Ok(false),
        };
        self.pixloc_set_sym(id, field, v)
    }

    /// Moves a movable to a pixloc (its `pixloc` var).
    pub fn set_atom_pixloc(&mut self, atom: &Value, p: &Value) -> RtResult<()> {
        let Some(pid) = p.as_ref().filter(|_| self.is_pixloc(p)) else { return err("bad pixloc") };
        let (x, y, z) = self.pixloc_parts(pid);
        let (tw, th) = (f32::from(self.icon_size.0), f32::from(self.icon_size.1));
        let (tx, sx) = split(x, self.maxx, tw);
        let (ty, sy) = split(y, self.maxy, th);
        let Some(turf) = self.grid.get(&(tx, ty, z)).copied() else { return err("turf out of bounds") };
        let id = atom.as_ref().unwrap();
        let n = |vm: &Vm, k| vm.obj(id).and_then(|o| o.vars.get_sym(k)).and_then(Value::as_num).unwrap_or(0.0);
        let (bx, by) = (n(self, sym::BOUND_X), n(self, sym::BOUND_Y));
        self.set_var_sym(atom, sym::LOC, Value::Ref(turf))?;
        self.set_var_sym(atom, sym::STEP_X, Value::Num(sx - bx))?;
        self.set_var_sym(atom, sym::STEP_Y, Value::Num(sy - by))?;
        Ok(())
    }

    /// pixloc(x, y, z), pixloc(atom or pixloc[, x, y | vector]); also `new /pixloc(...)`.
    pub fn native_pixloc(&mut self, a: &[Value]) -> RtResult<Value> {
        let first = a.first().cloned().unwrap_or(Value::Null);
        let base = if self.is_pixloc(&first) {
            Some(self.pixloc_parts(first.as_ref().unwrap()))
        } else if let Some(id) = first.as_ref() {
            match self.atom_pixloc(id) {
                Some(p) => Some(p),
                None => return Ok(Value::Null),
            }
        } else {
            None
        };
        let Some((x, y, z)) = base else {
            let n = |i: usize| a.get(i).and_then(Value::as_num).unwrap_or(0.0);
            let z = n(2) as i32;
            if z < 1 || z > self.maxz {
                return err(format!("z={z} is out of bounds in pixloc()"));
            }
            return self.new_pixloc(n(0), n(1), z);
        };
        let (dx, dy) = match a.get(1) {
            Some(v) if self.is_vector(v) => {
                let (c, _) = self.vector_parts(v.as_ref().unwrap());
                (c[0], c[1])
            }
            _ => (a.get(1).and_then(Value::as_num).unwrap_or(0.0), a.get(2).and_then(Value::as_num).unwrap_or(0.0)),
        };
        self.new_pixloc(x + dx, y + dy, z)
    }

    /// bound_pixloc(atom, dir): a corner, side or (dir 0) the center of its bounds.
    pub fn native_bound_pixloc(&mut self, a: &[Value]) -> RtResult<Value> {
        let Some(id) = a.first().and_then(Value::as_ref) else { return Ok(Value::Null) };
        let Some((x, y, z)) = self.atom_pixloc(id) else { return Ok(Value::Null) };
        let o = self.obj(id).unwrap();
        let movable = o.kind.is_movable();
        let (tw, th) = (f32::from(self.icon_size.0), f32::from(self.icon_size.1));
        let n = |k, def| if movable { o.vars.get_sym(k).and_then(Value::as_num).unwrap_or(def) } else { def };
        let (w, h) = (n(crate::interp::sym::BOUND_WIDTH, tw), n(crate::interp::sym::BOUND_HEIGHT, th));
        let dir = a.get(1).and_then(Value::as_num).unwrap_or(0.0) as i32;
        let fx = if dir & 4 != 0 { w } else if dir & 8 != 0 { 0.0 } else { w / 2.0 };
        let fy = if dir & 1 != 0 { h } else if dir & 2 != 0 { 0.0 } else { h / 2.0 };
        self.new_pixloc(x + fx, y + fy, z)
    }

    /// pixloc ± vector, pixloc - pixloc, pixloc % n, pixloc %% n.
    pub fn pixloc_binop(&mut self, op: dm::ast::BinaryOp, l: &Value, r: &Value) -> Option<RtResult<Value>> {
        use dm::ast::BinaryOp::*;
        let lp = l.as_ref().filter(|_| self.is_pixloc(l)).map(|id| self.pixloc_parts(id));
        let rp = r.as_ref().filter(|_| self.is_pixloc(r)).map(|id| self.pixloc_parts(id));
        if lp.is_none() && rp.is_none() || self.is_matrix(l) && matches!(op, Mul | Div | Add | Sub) {
            return None;
        }
        let rv = r.as_ref().filter(|_| self.is_vector(r)).map(|id| self.vector_parts(id).0);
        let undefined = |vm: &Vm| err(format!("Undefined operation: {} {} {}", vm.flat(l), op_text(op), vm.flat(r)));
        Some(match (op, lp, rp, rv) {
            (Add, Some((x, y, z)), None, Some(v)) => self.new_pixloc(x + v[0], y + v[1], z),
            (Sub, Some((x, y, z)), None, Some(v)) => self.new_pixloc(x - v[0], y - v[1], z),
            (Add, None, Some((x, y, z)), _) if self.is_vector(l) => {
                let v = self.vector_parts(l.as_ref().unwrap()).0;
                self.new_pixloc(x + v[0], y + v[1], z)
            }
            (Sub, Some((ax, ay, _)), Some((bx, by, _)), _) => self.new_vector([ax - bx, ay - by, 0.0], 2),
            (Mod | FloatMod, Some((x, y, _)), None, None) => match r.as_num() {
                Some(m) => {
                    if op == Mod {
                        let rx = match bits::rem_checked(x, m) {
                            Ok(v) => v,
                            Err("Division by zero") => return Some(err("division by zero")),
                            Err(msg) => return Some(err(msg)),
                        };
                        let ry = match bits::rem_checked(y, m) {
                            Ok(v) => v,
                            Err("Division by zero") => return Some(err("division by zero")),
                            Err(msg) => return Some(err(msg)),
                        };
                        self.new_vector([rx, ry, 0.0], 2)
                    } else if m == 0.0 {
                        err("Division by zero")
                    } else {
                        self.new_vector([x % m, y % m, 0.0], 2)
                    }
                }
                None => undefined(self),
            },
            _ => undefined(self),
        })
    }

    /// `min`/`max` in the given order. An item replaces the best one only by beating it strictly.
    pub(crate) fn extremum<'a>(&mut self, max: bool, mut items: impl Iterator<Item = &'a Value>) -> RtResult<Value> {
        let Some(mut best) = items.next() else { return Ok(Value::Null) };
        let mut merged: Option<([f32; 3], usize)> = None;
        for v in items {
            let beats = match (v, best) {
                (Value::Text(a), Value::Text(b)) => if max { *a.flat() > *b.flat() } else { *a.flat() < *b.flat() },
                (Value::Null, Value::Text(_)) => !max,
                _ if self.is_vector(v) && self.is_vector(best) || self.is_pixloc(v) && self.is_pixloc(best) => {
                    let (mut out, len) = merged.unwrap_or_else(|| self.spatial_parts(best).unwrap());
                    let (parts, other_len) = self.spatial_parts(v).unwrap();
                    for (out, x) in out.iter_mut().zip(parts) {
                        if if max { x > *out } else { x < *out } { *out = x; }
                    }
                    merged = Some((out, len.max(other_len)));
                    false
                }
                (Value::Null, _) if self.spatial_parts(best).is_some() => true,
                _ => match crate::natives::math::number_beats(max, v, best) {
                    Some(beats) => beats,
                    None if matches!(best, Value::Null) => false,
                    None => return err(format!("type mismatch: cannot compare {} to {}", self.mismatch_operand(best), self.mismatch_operand(v))),
                },
            };
            if beats {
                best = v;
                merged = None;
            }
        }
        Ok(match merged {
            Some((out, _)) if self.is_pixloc(best) => self.new_pixloc(out[0], out[1], out[2] as i32)?,
            Some((out, len)) => self.new_vector(out, len)?,
            None => best.clone(),
        })
    }

    /// Components of a vector or pixloc and the vector's length.
    fn spatial_parts(&self, v: &Value) -> Option<([f32; 3], usize)> {
        let id = v.as_ref()?;
        if self.is_pixloc(v) {
            let (x, y, z) = self.pixloc_parts(id);
            Some(([x, y, z as f32], 2))
        } else if self.is_vector(v) {
            Some(self.vector_parts(id))
        } else {
            None
        }
    }

    /// Componentwise round/floor/ceil/trunc/fract over pixlocs
    /// and vectors. None when no argument involves one.
    pub fn spatial_math(&mut self, name: &str, items: &[Value]) -> Option<RtResult<Value>> {
        let first = items.first()?;
        let is_pix = self.is_pixloc(first);
        if !is_pix && items.iter().any(|v| self.is_vector(v)) {
            return Some(self.vector_spatial_math(name, items));
        }
        if !is_pix {
            return None;
        }
        let (base, len) = self.spatial_parts(first)?;
        let step = match items.get(1) {
            Some(v) if name == "round" => match self.round_step(v, len) {
                Some(step) if !step[..len].contains(&0.0) => Some(step),
                _ => return Some(err("division by zero")),
            },
            _ => None,
        };
        let mut out = base;
        for i in 0..len {
            let x = base[i];
            out[i] = match name {
                _ if step.is_some() => crate::natives::math::round_to(x, step.unwrap()[i]),
                "round" | "floor" => x.floor(),
                "ceil" => x.ceil(),
                "trunc" => x.trunc(),
                // BYOND gives fract(pixloc) as the fractional step on tile 0.
                "fract" => join(0, (x - 1.0).fract(), f32::from(if i == 0 { self.icon_size.0 } else { self.icon_size.1 })),
                _ => return None,
            };
        }
        Some(self.new_pixloc(out[0], out[1], base[2] as i32))
    }

    /// The second argument of `round` for a base of `len` components, None when BYOND calls it a zero division.
    fn round_step(&self, v: &Value, len: usize) -> Option<[f32; 3]> {
        if self.is_vector(v) {
            return self.spatial_parts(v).filter(|(_, step_len)| *step_len >= len).map(|(step, _)| step);
        }
        v.as_num().filter(|n| *n != 0.0).map(|n| [n; 3])
    }

    fn vector_spatial_math(&mut self, name: &str, items: &[Value]) -> RtResult<Value> {
        match name {
            "round" => {
                if !self.is_vector(&items[0]) {
                    return err("Division by zero");
                }
                let (base, len) = self.spatial_parts(&items[0]).unwrap();
                let Some(step) = items.get(1) else {
                    return self.new_vector(base.map(f32::floor), len);
                };
                // A zero inside a long enough step vector gives nan instead.
                let Some(step) = self.round_step(step, len) else {
                    return err("division by zero");
                };
                let mut out = base;
                for i in 0..len {
                    out[i] = crate::natives::math::round_to(base[i], step[i]);
                }
                self.new_vector(out, len)
            }
            "floor" | "ceil" | "trunc" | "fract" => {
                let Some((base, len)) = self.spatial_parts(&items[0]) else {
                    return err(format!("unsupported vector operation {name}"));
                };
                let out = match name {
                    "floor" => base.map(f32::floor),
                    "ceil" => base.map(f32::ceil),
                    "trunc" => base.map(f32::trunc),
                    _ => base.map(f32::fract),
                };
                self.new_vector(out, len)
            }
            _ => err(format!("unsupported vector operation {name}")),
        }
    }

    /// A pixel box [x0, x1) x [y0, y1) in pixloc coordinates: a pixloc is a
    /// point, an atom its bounds.
    fn pixel_rect(&self, v: &Value) -> Option<(f32, f32, f32, f32, i32)> {
        let id = v.as_ref()?;
        if self.is_pixloc(v) {
            let (x, y, z) = self.pixloc_parts(id);
            return Some((x, x, y, y, z));
        }
        let (x0, y0, x1, y1, z) = self.pixel_box(id)?;
        Some((x0 as f32 + 1.0, x1 as f32 + 1.0, y0 as f32 + 1.0, y1 as f32 + 1.0, z))
    }

    /// get_dir()/get_dist() when a pixloc is involved: BYOND compares pixel
    /// boxes. A box at or past the other's far edge is that way (so two equal
    /// points are north-east of each other); the distance is the larger gap
    /// in tiles.
    pub fn pixloc_dir_dist(&self, dir: bool, a: &Value, b: &Value) -> Value {
        if !dir && a.dm_eq(b) {
            return Value::Num(-1.0);
        }
        let (Some(p), Some(q)) = (self.pixel_rect(a), self.pixel_rect(b)) else {
            return Value::Num(if dir { 0.0 } else { f32::INFINITY });
        };
        let axis = |a0: f32, a1: f32, b0: f32, b1: f32| -> (i32, f32) {
            if b0 >= a1 { (1, b0 - a1) } else if b1 <= a0 { (-1, a0 - b1) } else { (0, 0.0) }
        };
        let (sx, gx) = axis(p.0, p.1, q.0, q.1);
        let (sy, gy) = axis(p.2, p.3, q.2, q.3);
        if dir {
            let d = match sx { 1 => 4, -1 => 8, _ => 0 } | match sy { 1 => 1, -1 => 2, _ => 0 };
            Value::Num(d as f32)
        } else {
            let (tw, th) = (f32::from(self.icon_size.0), f32::from(self.icon_size.1));
            Value::Num((gx / tw).max(gy / th))
        }
    }

    pub fn pixloc_equiv(&self, a: &Value, b: &Value) -> Option<bool> {
        if !self.is_pixloc(a) || !self.is_pixloc(b) {
            return None;
        }
        Some(self.pixloc_parts(a.as_ref().unwrap()) == self.pixloc_parts(b.as_ref().unwrap()))
    }
}

fn op_text(op: dm::ast::BinaryOp) -> &'static str {
    use dm::ast::BinaryOp::*;
    match op {
        Add => "+", Sub => "-", Mul => "*", Div => "/", Mod => "%", FloatMod => "%%", Pow => "**",
        _ => "?",
    }
}
