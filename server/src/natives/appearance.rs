use crate::interp::*;
use crate::value::*;
use super::color::color_bytes;
use super::state::{anim_key, filter_anim_key, AnimStep, AnimTrack};

pub(crate) const FILTER_FIELDS: &[&str] = &["type", "size", "color", "x", "y", "offset", "flags", "border", "render_source", "icon", "space", "transform", "blend_mode", "density", "threshold", "factor", "repeat", "radius", "falloff", "alpha", "name"];

const IDENTITY_COLOR_MATRIX: [f32; 20] = [
    1.0, 0.0, 0.0, 0.0,
    0.0, 1.0, 0.0, 0.0,
    0.0, 0.0, 1.0, 0.0,
    0.0, 0.0, 0.0, 1.0,
    0.0, 0.0, 0.0, 0.0,
];

/// Exact BYOND 516 valid field names per filter type (matching DreamDaemon 516.1689).
pub(crate) fn filter_allowed_fields(kind: &str) -> Option<&'static [&'static str]> {
    Some(match kind {
        "alpha" => &["type", "name", "x", "y", "flags", "render_source", "icon"],
        "angular_blur" => &["type", "name", "x", "y", "size", "offset"],
        "bloom" => &["type", "name", "size", "offset", "threshold", "alpha"],
        "blur" => &["type", "name", "size"],
        "color" => &["type", "name", "color", "alpha", "space"],
        "displace" => &["type", "name", "x", "y", "size", "flags", "render_source", "icon"],
        "drop_shadow" => &["type", "name", "x", "y", "size", "offset", "color", "alpha"],
        "layer" => &["type", "name", "x", "y", "flags", "color", "alpha", "blend_mode", "render_source", "icon", "transform"],
        "motion_blur" => &["type", "name", "x", "y"],
        "outline" => &["type", "name", "size", "flags", "color", "alpha"],
        "radial_blur" => &["type", "name", "x", "y", "size", "offset"],
        "rays" => &["type", "name", "x", "y", "size", "offset", "flags", "color", "alpha", "density", "threshold", "factor"],
        "ripple" => &["type", "name", "x", "y", "size", "flags", "repeat", "radius", "falloff"],
        "wave" => &["type", "name", "x", "y", "size", "offset", "flags"],
        _ => return None,
    })
}

fn format_filter_rgba8([r, g, b, a]: [u8; 4]) -> String {
    if a == 255 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

fn parse_filter_rgba8(value: &Value) -> RtResult<[u8; 4]> {
    let Value::Text(text) = value else { return err("bad color") };
    let flat = text.flat();
    let Some(([r, g, b], a)) = color_bytes(flat.trim()) else {
        return err("bad color");
    };
    Ok([r, g, b, a.unwrap_or(255)])
}

fn expand_filter_color_matrix(value: &Value) -> RtResult<[f32; 20]> {
    match value {
        Value::Null => Ok(IDENTITY_COLOR_MATRIX),
        Value::Text(_) => {
            let [r, g, b, a] = parse_filter_rgba8(value)?;
            let mut m = [0.0f32; 20];
            m[0] = f32::from(r) / 255.0;
            m[5] = f32::from(g) / 255.0;
            m[10] = f32::from(b) / 255.0;
            m[15] = f32::from(a) / 255.0;
            Ok(m)
        }
        Value::List(list) => {
            let items = list.borrow();
            let nums: Vec<f32> = items.items.iter().map(|v| v.as_num().unwrap_or(0.0)).collect();
            let mut m = [0.0f32; 20];
            match nums.len() {
                9 => {
                    m[0..3].copy_from_slice(&nums[0..3]);
                    m[4..7].copy_from_slice(&nums[3..6]);
                    m[8..11].copy_from_slice(&nums[6..9]);
                    m[15] = 1.0;
                    Ok(m)
                }
                12 => {
                    m[0..3].copy_from_slice(&nums[0..3]);
                    m[4..7].copy_from_slice(&nums[3..6]);
                    m[8..11].copy_from_slice(&nums[6..9]);
                    m[15] = 1.0;
                    m[16..19].copy_from_slice(&nums[9..12]);
                    Ok(m)
                }
                16 => {
                    m[0..16].copy_from_slice(&nums[0..16]);
                    Ok(m)
                }
                20 => {
                    m.copy_from_slice(&nums[0..20]);
                    Ok(m)
                }
                _ => err("bad color"),
            }
        }
        _ => err("bad color"),
    }
}

fn color_matrix_list(m: [f32; 20]) -> Value {
    Value::list(m.into_iter().map(Value::Num).collect())
}

/// Convert a diagonal 20-element color matrix (used by `rays` in DM) to a
/// `#rrggbb` / `#rrggbbaa` string for wire consumers that expect a color string.
pub(crate) fn filter_color_matrix_to_hex(list: &DmList) -> Option<String> {
    if list.items.len() != 20 {
        return None;
    }
    let ch = |idx: usize| -> Option<u8> {
        let v = list.items[idx].as_num()?;
        Some((v.clamp(0.0, 1.0) * 255.0).round() as u8)
    };
    Some(format_filter_rgba8([ch(0)?, ch(5)?, ch(10)?, ch(15)?]))
}

impl Vm {
    /// Attaching a filter makes a separate mutable copy, as BYOND does.
    pub fn copy_filter(&mut self, value: &Value) -> RtResult<Value> {
        if let Value::List(list) = value {
            let backing = self.resolve_args_list(list);
            let items = backing.as_ref().unwrap_or(list).borrow().items.clone();
            let mut copies = Vec::with_capacity(items.len());
            for item in &items { copies.push(self.copy_filter(item)?); }
            return Ok(Value::list(copies));
        }
        let Some(id) = value.as_ref() else { return Ok(value.clone()) };
        let Some(obj) = self.obj(id) else { return Ok(value.clone()) };
        if self.ty_dm_filter != Some(obj.ty) { return Ok(value.clone()); }
        let fields: Vec<(Sym, Value)> = FILTER_FIELDS.iter().filter_map(|key| {
            let sym = self.intern(key);
            self.obj(id)?.vars.get_sym(sym).cloned().map(|v| (sym, v))
        }).collect();
        let ty = self.obj(id).unwrap().ty;
        let copy = self.instantiate(ty)?;
        for (sym, value) in fields {
            let value = match value {
                Value::List(l) => Value::list(l.borrow().items.to_vec()),
                m if sym == sym::TRANSFORM && self.is_matrix(&m) => {
                    let mat = self.mat_of(m.as_ref().unwrap());
                    self.new_matrix(mat)?
                }
                other => other,
            };
            self.gc_retain(&value);
            self.obj_mut(copy).unwrap().vars.insert_sym(sym, value);
        }
        self.gc_queue_candidate(copy);
        Ok(Value::Ref(copy))
    }

    fn filter_value_eq(&self, a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::List(la), Value::List(lb)) => {
                let (la, lb) = (la.borrow(), lb.borrow());
                la.items.len() == lb.items.len() && la.items.iter().zip(&lb.items).all(|(x, y)| x.dm_eq(y))
            }
            (va, vb) if self.is_matrix(va) && self.is_matrix(vb) => {
                self.mat_of(va.as_ref().unwrap()) == self.mat_of(vb.as_ref().unwrap())
            }
            _ => a.dm_eq(b),
        }
    }

    /// Whether an attached filter `attached_id` matches a removal argument `target`
    /// (by exact ref, by string name, by shared filter name, or by abstract filter equality).
    fn filter_matches(&self, attached_id: ObjId, target: &Value) -> bool {
        match target {
            Value::Text(name) => self.filter_name(&Value::Ref(attached_id)).as_deref() == Some(name.as_str()),
            Value::Ref(tid) => {
                if attached_id == *tid {
                    return true;
                }
                if let Some(tname) = self.filter_name(target) {
                    return self.filter_name(&Value::Ref(attached_id)).as_ref() == Some(&tname);
                }
                // Unnamed abstract filter removes a structurally matching unnamed filter.
                if self.filter_name(&Value::Ref(attached_id)).is_some() {
                    return false;
                }
                let (Some(ao), Some(to)) = (self.obj(attached_id), self.obj(*tid)) else { return false };
                if self.ty_dm_filter != Some(ao.ty) || self.ty_dm_filter != Some(to.ty) {
                    return false;
                }
                let kind = ao.vars.get_sym(sym::TYPE).map(|v| self.flat(v).to_string()).unwrap_or_default();
                let tkind = to.vars.get_sym(sym::TYPE).map(|v| self.flat(v).to_string()).unwrap_or_default();
                if kind != tkind {
                    return false;
                }
                let Some(fields) = filter_allowed_fields(&kind) else { return false };
                fields.iter().all(|&key| {
                    let av = ao.vars.get(&self.syms, key).cloned().unwrap_or(Value::Null);
                    let tv = to.vars.get(&self.syms, key).cloned().unwrap_or(Value::Null);
                    self.filter_value_eq(&av, &tv)
                })
            }
            _ => false,
        }
    }

    /// Remove matching filters from an atom's filter list by ref, name string,
    /// abstract filter, or list thereof. Returns the number of filters removed.
    pub(crate) fn remove_filters_from(&mut self, target: &ListRef, value: &Value, remove_all: bool) -> usize {
        let targets: Vec<Value> = match value {
            Value::List(l) => self.list_items_vec(l),
            other => vec![other.clone()],
        };
        let mut removed_count = 0;
        let mut released = Vec::new();
        for item in &targets {
            loop {
                let pos = {
                    let lb = target.borrow();
                    lb.items.iter().rposition(|entry| {
                        entry.as_ref().is_some_and(|aid| self.filter_matches(aid, item))
                    })
                };
                let Some(idx) = pos else { break };
                let old = target.borrow_mut().items.remove(idx);
                released.push(old);
                removed_count += 1;
                if !remove_all {
                    break;
                }
            }
        }
        for old in released {
            self.gc_list_release_item(target, &old);
        }
        removed_count
    }

    /// Indexed assignment on `atom.filters[key] = value`: replaces an existing
    /// filter by name or numeric index, or removes it when assigned `null`.
    pub(crate) fn set_filter_at(&mut self, target: &ListRef, index: &Value, value: Value) -> RtResult<()> {
        let slot = match index {
            Value::Text(name) => {
                let name = name.flat();
                target.borrow().items.iter().rposition(|v| self.filter_name(v).as_ref() == Some(&name))
            }
            Value::Num(n) => {
                let idx = *n as usize;
                let len = target.borrow().items.len();
                if idx == 0 || idx > len {
                    return err("list index out of bounds");
                }
                Some(idx - 1)
            }
            _ => None,
        };
        let Some(pos) = slot else { return Ok(()) };
        if matches!(value, Value::Null) {
            let old = target.borrow_mut().items.remove(pos);
            self.gc_list_release_item(target, &old);
            return Ok(());
        }
        let copied = self.copy_filter(&value)?;
        if copied.as_ref().and_then(|id| self.obj(id)).is_none_or(|o| self.ty_dm_filter != Some(o.ty)) {
            return Ok(());
        }
        let mut released = Vec::new();
        self.gc_list_retain_item(target, &copied);
        let old = std::mem::replace(&mut target.borrow_mut().items[pos], copied.clone());
        released.push(old);
        if let Some(new_name) = self.filter_name(&copied) {
            let mut idx = 0;
            loop {
                let len = target.borrow().items.len();
                if idx >= len { break; }
                let dup = idx != pos && self.filter_name(&target.borrow().items[idx]).as_ref() == Some(&new_name);
                if dup {
                    let removed = target.borrow_mut().items.remove(idx);
                    released.push(removed);
                } else {
                    idx += 1;
                }
            }
        }
        for old in released {
            self.gc_list_release_item(target, &old);
        }
        Ok(())
    }

    /// Appending a named filter removes the old entry and moves the new
    /// copy to the end. Assignment keeps the position of the first entry.
    pub(crate) fn append_filters(&mut self, target: &ListRef, value: &Value) -> RtResult<()> {
        let copied = self.copy_filter(value)?;
        let items = match copied {
            Value::List(l) => l.borrow().items.to_vec(),
            item => vec![item],
        };
        for item in items {
            if let Some(name) = self.filter_name(&item) {
                let old_index = target.borrow().items.iter().position(|v| self.filter_name(v).as_ref() == Some(&name));
                if let Some(i) = old_index {
                    let old = target.borrow_mut().items.remove(i);
                    self.gc_list_release_item(target, &old);
                }
            }
            self.gc_list_retain_item(target, &item);
            target.borrow_mut().items.push(item);
        }
        Ok(())
    }

    /// Assignment collapses duplicate names at the first position.
    pub fn assign_filters(&mut self, value: &Value) -> RtResult<Value> {
        let copy = self.copy_filter(value)?;
        if let Value::List(list) = &copy {
            let items = std::mem::take(&mut list.borrow_mut().items);
            let mut result = Vec::with_capacity(items.len());
            for item in items {
                let name = self.filter_name(&item);
                if let Some(index) = name.as_ref().and_then(|name| result.iter().position(|v| self.filter_name(v).as_ref() == Some(name))) {
                    result[index] = item;
                } else {
                    result.push(item);
                }
            }
            list.borrow_mut().items = result.into();
        }
        Ok(copy)
    }

    /// Read a field on a `/dm_filter` datum with BYOND 516 per-type validation.
    pub(crate) fn get_filter_field(&mut self, id: ObjId, sym: Sym) -> RtResult<Value> {
        let key = self.sym_str(sym);
        let kind = self.obj(id)
            .and_then(|o| o.vars.get_sym(sym::TYPE))
            .map(|v| self.flat(v).to_string())
            .unwrap_or_default();
        if let Some(allowed) = filter_allowed_fields(&kind) {
            if !allowed.contains(&key) {
                return err(format!("filter argument {key} not found"));
            }
        }
        if sym == sym::TRANSFORM {
            let cur = self.obj(id).and_then(|o| o.vars.get_sym(sym::TRANSFORM).cloned());
            let m = match cur {
                Some(v) if self.is_matrix(&v) => self.mat_of(v.as_ref().unwrap()),
                _ => [1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            };
            return self.new_matrix(m);
        }
        let val = self.obj(id)
            .and_then(|o| o.vars.get_sym(sym).cloned())
            .unwrap_or(Value::Null);
        Ok(self.live(val))
    }

    fn apply_filter_field(&mut self, id: ObjId, kind: &str, key: &str, value: Value) -> RtResult<()> {
        match (kind, key) {
            ("outline" | "drop_shadow", "color") | ("bloom", "threshold") => {
                let rgba = parse_filter_rgba8(&value)?;
                let formatted = Value::str(&format_filter_rgba8(rgba));
                self.gc_assign_own(id, key, formatted);
                self.gc_assign_own_sym(id, sym::ALPHA, Value::Num(f32::from(rgba[3])));
                Ok(())
            }
            ("outline" | "drop_shadow" | "bloom", "alpha") => {
                let color_key = if kind == "bloom" { "threshold" } else { "color" };
                let existing = self.obj(id)
                    .and_then(|o| o.vars.get(&self.syms, color_key).cloned())
                    .and_then(|v| parse_filter_rgba8(&v).ok())
                    .unwrap_or([0, 0, 0, 0]);
                let a = value.as_num().unwrap_or(0.0).clamp(0.0, 255.0).round() as u8;
                let updated = [existing[0], existing[1], existing[2], a];
                self.gc_assign_own(id, color_key, Value::str(&format_filter_rgba8(updated)));
                self.gc_assign_own_sym(id, sym::ALPHA, Value::Num(f32::from(a)));
                Ok(())
            }
            ("color" | "layer" | "rays", "color") => {
                let m = expand_filter_color_matrix(&value)?;
                self.gc_assign_own_sym(id, sym::COLOR, color_matrix_list(m));
                self.gc_assign_own_sym(id, sym::ALPHA, Value::Num(m[15]));
                Ok(())
            }
            ("color" | "layer" | "rays", "alpha") => {
                let a = value.as_num().unwrap_or(0.0);
                let mut m = self.obj(id)
                    .and_then(|o| o.vars.get_sym(sym::COLOR).cloned())
                    .and_then(|v| expand_filter_color_matrix(&v).ok())
                    .unwrap_or(IDENTITY_COLOR_MATRIX);
                m[15] = a;
                self.gc_assign_own_sym(id, sym::COLOR, color_matrix_list(m));
                self.gc_assign_own_sym(id, sym::ALPHA, Value::Num(a));
                Ok(())
            }
            ("layer", "transform") => {
                let m = if self.is_matrix(&value) {
                    self.mat_of(value.as_ref().unwrap())
                } else {
                    [1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
                };
                let copy = self.new_matrix(m)?;
                self.gc_assign_own_sym(id, sym::TRANSFORM, copy);
                Ok(())
            }
            (_, "name") => {
                let v = match value {
                    Value::Null => Value::Null,
                    Value::Text(_) => value,
                    other => Value::str(&self.flat(&other)),
                };
                self.gc_assign_own_sym(id, sym::NAME, v);
                Ok(())
            }
            (_, "render_source") => {
                let v = match value {
                    Value::Null => Value::str(""),
                    Value::Text(_) => value,
                    other => Value::str(&self.flat(&other)),
                };
                self.gc_assign_own_sym(id, sym::RENDER_SOURCE, v);
                Ok(())
            }
            (_, "icon") => {
                let v = match value {
                    Value::Null => Value::Null,
                    other => self.icon_var_value(other),
                };
                self.gc_assign_own_sym(id, sym::ICON, v);
                Ok(())
            }
            (_, "x" | "y" | "size" | "offset" | "flags" | "space" | "blend_mode" | "density" | "threshold" | "factor" | "repeat" | "radius" | "falloff") => {
                let n = value.as_num().unwrap_or(0.0);
                self.gc_assign_own(id, key, Value::Num(n));
                Ok(())
            }
            _ => {
                self.gc_assign_own(id, key, value);
                Ok(())
            }
        }
    }

    /// Write a field on a `/dm_filter` datum with BYOND 516 validation and color/alpha sync.
    pub(crate) fn set_filter_field_sym(&mut self, id: ObjId, sym: Sym, value: Value) -> RtResult<()> {
        let key = self.sym_str(sym).to_owned();
        let kind = self.obj(id)
            .and_then(|o| o.vars.get_sym(sym::TYPE))
            .map(|v| self.flat(v).to_string())
            .unwrap_or_default();
        if let Some(allowed) = filter_allowed_fields(&kind) {
            if !allowed.contains(&key.as_str()) {
                return err(format!("filter argument {key} not found"));
            }
        }
        if sym == sym::TYPE {
            return err("Cannot modify read-only var type");
        }
        self.apply_filter_field(id, &kind, &key, value)
    }

    /// An animatable var's value as the client draws it (see appearance_json).
    fn anim_value(&self, key: &str, v: &Value) -> serde_json::Value {
        match (key, v) {
            ("tr", m) if self.is_matrix(m) => serde_json::json!(self.mat_of(m.as_ref().unwrap()).to_vec()),
            ("tr", _) => serde_json::json!([1.0, 0.0, 0.0, 0.0, 1.0, 0.0]),
            ("c", Value::Text(t)) => serde_json::json!(t.flat().to_string()),
            ("c", Value::List(list)) => {
                let nums: Vec<serde_json::Value> = list
                    .borrow()
                    .items
                    .iter()
                    .map(|item| match item {
                        Value::Num(n) if n.is_finite() => serde_json::json!(n),
                        Value::Text(t) => serde_json::json!(t.flat().to_string()),
                        _ => serde_json::Value::Null,
                    })
                    .collect();
                serde_json::Value::Array(nums)
            }
            ("c", _) => serde_json::Value::Null,
            ("threshold", Value::Text(t)) => serde_json::json!(t.flat().to_string()),
            ("a", Value::Null) => serde_json::json!(255.0),
            (_, v) => serde_json::json!(v.as_num().unwrap_or(0.0)),
        }
    }

    /// animate(Object, var = value..., time, loop, easing, flags, delay), and
    /// animate(var = value..., time, ...) adding a step to the last one. The
    /// vars take their final values at once (as BYOND reports them); the
    /// timeline is recorded for the client, which plays it.
    pub(crate) fn native_animate(&mut self, f: &mut Frame, args: Vec<(Option<String>, Value)>) -> RtResult<Value> {
        let mut target = None;
        let mut changes = Vec::new();
        let (mut time, mut loops, mut easing, mut flags, mut delay) = (0.0f32, 1i32, 0i32, 0i32, 0.0f32);
        let mut pos = 0;
        for (name, value) in args {
            match name.as_deref() {
                Some("time") => {
                    time = value.as_num().unwrap_or(0.0);
                    pos = pos.max(1);
                }
                Some("loop") => {
                    loops = value.as_num().unwrap_or(1.0) as i32;
                    pos = pos.max(2);
                }
                Some("easing") => {
                    easing = value.as_num().unwrap_or(0.0) as i32;
                    pos = pos.max(3);
                }
                Some("flags") => {
                    flags = value.as_num().unwrap_or(0.0) as i32;
                    pos = pos.max(4);
                }
                Some("delay") => {
                    delay = value.as_num().unwrap_or(0.0);
                    pos = pos.max(5);
                }
                Some("tag" | "command" | "space") => {}
                Some(name) => changes.push((name.to_owned(), value)),
                None if pos == 0 && target.is_none() && value.as_ref().is_some() => target = Some(value),
                None => {
                    // Positional: time, loop, easing, flags, delay.
                    let n = value.as_num().unwrap_or(0.0);
                    match pos {
                        0 => time = n,
                        1 => loops = n as i32,
                        2 => easing = n as i32,
                        3 => flags = n as i32,
                        4 => delay = n,
                        _ => {}
                    }
                    pos += 1;
                }
            }
        }
        // ANIMATION_PARALLEL can start a new track on the previous target.
        let new_sequence = target.is_some() || flags & 4 != 0;
        let target = match target {
            Some(target) => {
                self.gc_retain(&target);
                let old = std::mem::replace(&mut f.last_animation, target.clone());
                self.gc_release(&old);
                target
            }
            None => f.last_animation.clone(),
        };
        let Some(id) = target.as_ref() else { return Ok(Value::Null) };
        let is_filter = self.obj(id).is_some_and(|o| self.ty_dm_filter == Some(o.ty));
        let relative = flags & 256 != 0;
        // Each animated var: (client key, from, to), from its value before this step.
        let mut vars = Vec::new();
        for (key, mut value) in changes {
            if !self.has_var(id, &key) {
                continue;
            }
            let before = self.get_var(&target, &key)?;
            if relative {
                if let (Some(old), Some(delta)) = (before.as_num(), value.as_num()) {
                    value = Value::Num(old + delta);
                }
            }
            let client_key = if is_filter { filter_anim_key(&key) } else { anim_key(&key) };
            if let Some(k) = client_key {
                let from = self.anim_value(k, &before);
                self.set_var(&target, &key, value.clone())?;
                let after = self.get_var(&target, &key)?;
                let to = self.anim_value(k, &after);
                vars.push((k, from, to));
            } else {
                self.set_var(&target, &key, value)?;
            }
        }
        let now = self.time;
        let tracks = self.ext.animations.entry(id).or_default();
        if new_sequence {
            // ANIMATION_PARALLEL (4) and ANIMATION_CONTINUE (512) keep what runs;
            // otherwise a new animate() replaces the object's animations.
            if flags & (4 | 512) == 0 {
                tracks.clear();
            } else {
                // Drop already-finished tracks so ANIMATION_CONTINUE never appends
                // onto an expired track and repeated calls never accumulate stale
                // timelines between tick sweeps.
                tracks.retain(|t| t.loops <= 0 || t.start + t.duration() * t.loops as f32 > now);
            }
            if vars.is_empty() && time <= 0.0 {
                if tracks.is_empty() {
                    self.ext.animations.remove(&id);
                }
                return Ok(Value::Null);
            }
            if flags & 512 != 0 && flags & 4 == 0 && !tracks.is_empty() {
                tracks.last_mut().unwrap().steps.push(AnimStep { time, easing, vars });
            } else {
                // When ANIMATION_PARALLEL | ANIMATION_CONTINUE is passed (e.g. SS13
                // multi-turf projectiles stepping between turfs in one tick), chain
                // onto the end of any running finite track animating overlapping vars
                // instead of starting an overlapping duplicate track at `t = now`.
                // Calls on disjoint vars (e.g. runechat pixel_z alongside alpha) or
                // alongside infinite loops still start at `now + delay`.
                let chain_start = if flags & 512 != 0 {
                    tracks
                        .iter()
                        .filter(|t| {
                            t.loops > 0
                                && (vars.is_empty()
                                    || t.steps.iter().any(|s| {
                                        s.vars.iter().any(|(k, _, _)| {
                                            vars.iter().any(|(vk, _, _)| vk == k)
                                        })
                                    }))
                        })
                        .map(|t| t.start + t.duration() * t.loops as f32)
                        .fold(now, f32::max)
                } else {
                    now
                };
                tracks.push(AnimTrack {
                    parallel: flags & 4 != 0,
                    start: chain_start + delay,
                    // DreamDaemon encodes an explicit loop=0 as one play.
                    loops: if loops == 0 { 1 } else { loops },
                    steps: vec![AnimStep { time, easing, vars }],
                });
            }
        } else if let Some(track) = tracks.last_mut() {
            track.steps.push(AnimStep { time, easing, vars });
        }
        self.mark_replay_dirty(id);
        Ok(Value::Null)
    }


    pub(crate) fn native_filter(&mut self, args: Vec<(Option<String>, Value)>) -> RtResult<Value> {
        // Resolve positional arguments and extract the filter `type` first.
        let mut named: Vec<(String, Value)> = Vec::with_capacity(args.len());
        let mut pos = 0usize;
        let mut filter_type: Option<String> = None;
        for (name, value) in args {
            let key = match name {
                Some(name) => name,
                None => {
                    let Some(field) = FILTER_FIELDS.get(pos) else { continue };
                    pos += 1;
                    (*field).to_owned()
                }
            };
            if key == "type" {
                filter_type = match &value {
                    Value::Text(t) => Some(t.flat().to_string()),
                    _ => None,
                };
            } else {
                named.push((key, value));
            }
        }
        let Some(kind) = filter_type else { return Ok(Value::Null) };
        let Some(allowed) = filter_allowed_fields(&kind) else { return Ok(Value::Null) };
        for (key, _) in &named {
            if !allowed.contains(&key.as_str()) {
                return err(format!("filter argument {key} not found"));
            }
        }
        let Some(ty) = self.find_type("/dm_filter") else { return err("no builtin type /dm_filter") };
        let id = self.instantiate(ty)?;
        self.gc_queue_candidate(id);
        self.gc_assign_own_sym(id, sym::TYPE, Value::str(&kind));
        self.gc_assign_own_sym(id, sym::NAME, Value::Null);
        // Populate exact BYOND 516.1689 defaults per filter type.
        match kind.as_str() {
            "alpha" => {
                for (k, v) in [("x", Value::Num(0.0)), ("y", Value::Num(0.0)), ("flags", Value::Num(0.0)),
                               ("render_source", Value::str("")), ("icon", Value::Null)] {
                    self.gc_assign_own(id, k, v);
                }
            }
            "angular_blur" => {
                for (k, v) in [("x", Value::Num(0.0)), ("y", Value::Num(0.0)), ("size", Value::Num(0.01)), ("offset", Value::Num(0.0))] {
                    self.gc_assign_own(id, k, v);
                }
            }
            "bloom" => {
                for (k, v) in [("size", Value::Num(0.0)), ("offset", Value::Num(0.0)),
                               ("threshold", Value::str("#00000000")), ("alpha", Value::Num(0.0))] {
                    self.gc_assign_own(id, k, v);
                }
            }
            "blur" => {
                self.gc_assign_own_sym(id, sym::SIZE, Value::Num(1.0));
            }
            "color" => {
                self.gc_assign_own_sym(id, sym::COLOR, color_matrix_list(IDENTITY_COLOR_MATRIX));
                self.gc_assign_own_sym(id, sym::ALPHA, Value::Num(1.0));
                self.gc_assign_own(id, "space", Value::Num(0.0));
            }
            "displace" => {
                for (k, v) in [("x", Value::Num(0.0)), ("y", Value::Num(0.0)), ("size", Value::Num(0.0)),
                               ("flags", Value::Num(0.0)), ("render_source", Value::str("")), ("icon", Value::str(""))] {
                    self.gc_assign_own(id, k, v);
                }
            }
            "drop_shadow" => {
                for (k, v) in [("x", Value::Num(1.0)), ("y", Value::Num(-1.0)), ("size", Value::Num(0.0)),
                               ("offset", Value::Num(0.0)), ("color", Value::str("#00000080")), ("alpha", Value::Num(128.0))] {
                    self.gc_assign_own(id, k, v);
                }
            }
            "layer" => {
                let mat = self.new_matrix([1.0, 0.0, 0.0, 0.0, 1.0, 0.0])?;
                for (k, v) in [("x", Value::Num(0.0)), ("y", Value::Num(0.0)), ("flags", Value::Num(0.0)),
                               ("color", color_matrix_list(IDENTITY_COLOR_MATRIX)), ("alpha", Value::Num(1.0)),
                               ("blend_mode", Value::Num(0.0)), ("render_source", Value::str("")),
                               ("icon", Value::Null), ("transform", mat)] {
                    self.gc_assign_own(id, k, v);
                }
            }
            "motion_blur" => {
                self.gc_assign_own_sym(id, sym::X, Value::Num(0.0));
                self.gc_assign_own_sym(id, sym::Y, Value::Num(0.0));
            }
            "outline" => {
                for (k, v) in [("size", Value::Num(1.0)), ("flags", Value::Num(0.0)),
                               ("color", Value::str("#000000")), ("alpha", Value::Num(255.0))] {
                    self.gc_assign_own(id, k, v);
                }
            }
            "radial_blur" => {
                for (k, v) in [("x", Value::Num(0.0)), ("y", Value::Num(0.0)), ("size", Value::Num(1.0)), ("offset", Value::Num(0.0))] {
                    self.gc_assign_own(id, k, v);
                }
            }
            "rays" => {
                let rays_size = self.world_icon_size().0 as f32 * 0.5;
                for (k, v) in [("x", Value::Num(0.0)), ("y", Value::Num(0.0)), ("size", Value::Num(rays_size)),
                               ("offset", Value::Num(0.0)), ("flags", Value::Num(3.0)),
                               ("color", color_matrix_list(IDENTITY_COLOR_MATRIX)), ("alpha", Value::Num(1.0)),
                               ("density", Value::Num(20.0)), ("threshold", Value::Num(0.5)), ("factor", Value::Num(0.5))] {
                    self.gc_assign_own(id, k, v);
                }
            }
            "ripple" => {
                for (k, v) in [("x", Value::Num(0.0)), ("y", Value::Num(0.0)), ("size", Value::Num(1.0)),
                               ("flags", Value::Num(0.0)), ("repeat", Value::Num(2.0)),
                               ("radius", Value::Num(0.0)), ("falloff", Value::Num(1.0))] {
                    self.gc_assign_own(id, k, v);
                }
            }
            "wave" => {
                for (k, v) in [("x", Value::Num(0.0)), ("y", Value::Num(0.0)), ("size", Value::Num(1.0)),
                               ("offset", Value::Num(0.0)), ("flags", Value::Num(0.0))] {
                    self.gc_assign_own(id, k, v);
                }
            }
            _ => unreachable!(),
        }
        // Apply explicit arguments; defer `alpha` so explicit alpha overrides color/threshold alpha.
        let mut deferred_alpha = Vec::new();
        for (key, value) in named {
            if key == "alpha" {
                deferred_alpha.push(value);
                continue;
            }
            self.apply_filter_field(id, &kind, &key, value)?;
        }
        for value in deferred_alpha {
            self.apply_filter_field(id, &kind, "alpha", value)?;
        }
        self.gc_queue_candidate(id);
        Ok(Value::Ref(id))
    }


    pub(crate) fn init_image_args(&mut self, id: ObjId, args: Vec<(Option<String>, Value)>) -> RtResult<()> {
        const NAMES: [&str; 9] = ["icon", "loc", "icon_state", "layer", "dir", "pixel_x", "pixel_y", "pixel_w", "pixel_z"];
        let mut positional: Vec<Value> = Vec::new();
        let mut named: Vec<(String, Value)> = Vec::new();
        for (n, v) in args {
            match n {
                Some(n) => named.push((n, v)),
                None => positional.push(v),
            }
        }
        if positional.len() >= 2 && matches!(positional[1], Value::Text(_)) {
            positional.insert(1, Value::Null);
        }
        let mut set: Vec<(&str, Value)> = Vec::new();
        for (i, v) in positional.into_iter().enumerate().take(NAMES.len()) {
            set.push((NAMES[i], v));
        }
        for (n, v) in named {
            if let Some(k) = NAMES.iter().find(|k| **k == n) {
                set.retain(|(x, _)| x != k);
                set.push((k, v));
            }
        }
        // An /icon object is drawn from the file it renders to.
        for (k, v) in set.iter_mut() {
            if *k == "icon" && (self.is_icon_obj(v).is_some() || matches!(v, Value::Icon(_))) {
                *v = self.icon_var_value(v.clone());
            }
        }
        // Object prototypes are appearance sources just like instances, but
        // must not run the object's constructor.
        const PROTOTYPE_SKIP: &[Sym] = &[sym::OVERLAYS, sym::UNDERLAYS];
        // `override` belongs to /image (not immutable appearances), so preserve
        // it when cloning an /image instance or /image subtype prototype.
        let mut override_val = None;
        let source = match set.iter().find(|(key, _)| *key == "icon").map(|(_, value)| value) {
            Some(Value::Path(ty)) => {
                let is_img = self.has_type_flag(*ty, crate::interp::tflags::IMAGE);
                let source = if self.kind_of_type(*ty).is_atom() || is_img {
                    if is_img {
                        override_val = self.type_var_default(*ty, "override").ok();
                    }
                    self.to_appearance(&Value::Path(*ty))?.as_ref()
                } else {
                    None
                };
                set.retain(|(key, _)| *key != "icon");
                (source, PROTOTYPE_SKIP)
            }
            Some(Value::Ref(src)) if self.obj(*src).is_some_and(|obj| Some(obj.ty) != self.ty_icon) => {
                let src = *src;
                if let Some(obj) = self.obj(src) {
                    if obj.kind != Kind::Appearance && self.has_type_flag(obj.ty, crate::interp::tflags::IMAGE) {
                        override_val = obj.vars.get_sym(sym::OVERRIDE).cloned();
                    }
                }
                let source = self.to_appearance(&Value::Ref(src))?.as_ref();
                (source, &[][..])
            }
            _ => (None, &[][..]),
        };
        if let (Some(source), skip) = source {
            self.copy_appearance_vars(source, id, skip)?;
            if let Some(override_val) = override_val {
                self.gc_assign_own_sym(id, sym::OVERRIDE, override_val);
            }
            set.retain(|(key, _)| *key != "icon");
        }
        for (k, v) in set {
            // Null placeholders before a positional dir leave the layer alone.
            if k == "layer" && matches!(v, Value::Null) { continue; }
            if k == "dir" {
                if matches!(v, Value::Null) { continue; }
                let dir = v.as_num().unwrap_or_default() as u8;
                self.obj_mut(id).unwrap().dir_mode = crate::appearance::AppearanceDir::new(
                    dir != 0,
                    dir != 0,
                );
                self.gc_assign_own_sym(id, sym::DIR, Value::Num(f32::from(dir)));
                continue;
            }
            if k == "loc" && !v.as_ref().and_then(|r| self.obj(r)).is_some_and(|o| o.kind.is_atom()) {
                continue;
            }
            let sym = self.intern(k);
            let v = self.stored_var(id, sym, v);
            self.gc_assign_own_sym(id, sym, v);
        }
        Ok(())
    }

    pub(crate) fn copy_appearance_vars(&mut self, src: ObjId, dst: ObjId, skip: &[Sym]) -> RtResult<()> {
        self.obj_mut(dst).unwrap().dir_mode = self.obj(src).unwrap().dir_mode;
        let live_owner = self.obj(dst).is_some_and(|o| self.is_live_overlay_owner(o.kind, o.ty));
        let raw: Vec<(Sym, Value)> = crate::appearance::APPEARANCE_VAR_SYMS
            .iter()
            .filter(|key| !skip.contains(key))
            .filter_map(|&k| self.obj(src).and_then(|o| o.vars.get_sym(k)).cloned().map(|v| (k, v)))
            .collect();
        for (k, v) in raw {
            let v = match v {
                Value::List(l) if k == sym::FILTERS => {
                    let copied = self.assign_filters(&Value::List(l))?;
                    if self.obj(dst).is_some_and(|o| o.kind.is_atom() || o.kind == Kind::Appearance || self.has_type_flag(o.ty, tflags::IMAGE)) {
                        if let Value::List(r) = &copied {
                            r.borrow_mut().set_filters_of(dst);
                        }
                    }
                    copied
                }
                // Overlays are copied, not shared.
                Value::List(l) => {
                    let copied = Value::list(l.borrow().items.to_vec());
                    if live_owner && matches!(k, sym::OVERLAYS | sym::UNDERLAYS) {
                        if let Value::List(r) = &copied {
                            r.borrow_mut().set_appearances(dst);
                        }
                    }
                    copied
                }
                m if k == sym::TRANSFORM && self.is_matrix(&m) => {
                    let mat = self.mat_of(m.as_ref().unwrap());
                    self.new_matrix(mat)?
                }
                v => v,
            };
            self.gc_assign_own_sym(dst, k, v);
        }
        if self.obj(dst).is_some_and(|o| o.kind.is_movable()) {
            self.sync_oversized_transform(dst);
        }
        Ok(())
    }

    pub(crate) fn native_image(&mut self, args: Vec<(Option<String>, Value)>) -> RtResult<Value> {
        let Some(ty) = self.find_type("/image") else { return err("no /image type") };
        let id = self.instantiate(ty)?;
        self.init_image_args(id, args)?;
        self.gc_queue_candidate(id);
        Ok(Value::Ref(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animate_client_updates_pixel_vars_records_track_and_cancels_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("client_animate.dme");
        std::fs::write(
            &dme,
            r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
/mob/Login()
    ..()
    loc = locate(3, 3, 1)
    animate(client, pixel_x = 128, pixel_y = -64, time = 11, easing = 3)
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        let login = crate::net::Login {
            key: "Peerer".into(),
            locale: "en".into(),
            address: "127.0.0.1".into(),
            token: String::new(),
            cid: String::new(),
            view_delta: false,
        };
        let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));
        assert_eq!(vm.get_var(&Value::Ref(client), "pixel_x").unwrap().as_num(), Some(128.0));
        assert_eq!(vm.get_var(&Value::Ref(client), "pixel_y").unwrap().as_num(), Some(-64.0));
        assert_eq!(vm.get_var(&Value::Ref(client), "pixel_w").unwrap().as_num(), Some(0.0));
        assert_eq!(vm.get_var(&Value::Ref(client), "pixel_z").unwrap().as_num(), Some(0.0));
        let tracks = vm.ext.animations.get(&client).expect("client animation track");
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].steps.len(), 1);
        assert_eq!(tracks[0].steps[0].time, 11.0);
        assert_eq!(tracks[0].steps[0].easing, 3);
        assert_eq!(
            tracks[0].steps[0].vars,
            vec![
                ("x", serde_json::json!(0.0), serde_json::json!(128.0)),
                ("y", serde_json::json!(0.0), serde_json::json!(-64.0)),
            ]
        );

        // Cancel via bare `animate(client)` clears the map entry without leaving an empty Vec.
        let mut frame = Frame::new(Value::Null, Value::Null);
        vm.native_animate(&mut frame, vec![(None, Value::Ref(client))]).unwrap();
        assert!(!vm.ext.animations.contains_key(&client));
    }

    #[test]
    fn new_image_from_image_copies_override() {
        let src = r#"
/image/static_ov
    override = 1
    layer = 9

/obj/sample
    icon_state = "sample"

/world/New()
    var/image/a = image('x.dmi')
    a.override = 1
    a.plane = -5
    a.appearance_flags = 4

    var/image/b = new /image(a)
    var/image/c = image(a)
    var/image/d = new /image(a.appearance)
    var/image/e = new /image(/image/static_ov)
    var/obj/sample/o = new
    var/image/static_ov/f = new(o)
    var/image/g = new /image(a, loc = o)

    world.log << "b:[b.override],[b.plane],[b.appearance_flags],[isnull(b.loc)]"
    world.log << "c:[c.override],[c.plane]"
    world.log << "d:[d.override],[d.plane]"
    world.log << "e:[e.override],[e.layer]"
    world.log << "f:[f.override],[f.icon_state]"
    world.log << "g:[g.override],[g.loc == o]"
    del(world)
"#;
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("image_override.dme");
        std::fs::write(&dme, src).unwrap();
        for vm_enabled in [true, false] {
            let res = crate::run_headless_case(
                &dme,
                &crate::HeadlessConfig {
                    vm_enabled,
                    gc_verify: true,
                    max_ticks: 10,
                    trusted: true,
                    lenient: false,
                },
            )
            .unwrap();
            assert_eq!(res.exit_code, 0, "vm={vm_enabled}");
            assert_eq!(
                res.world_log,
                vec![
                    "b:1,-5,4,1",
                    "c:1,-5",
                    "d:0,-5",
                    "e:1,9",
                    "f:1,sample",
                    "g:1,1",
                ],
                "vm={vm_enabled}"
            );
        }
    }

    #[test]
    fn animate_positional_after_named_does_not_clobber_time() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("animate_named_pos.dme");
        std::fs::write(
            &dme,
            r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
/mob/Login()
    ..()
    loc = locate(3, 3, 1)
    animate(src, alpha = 255, time = 2, 129)
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        let login = crate::net::Login {
            key: "Animator".into(),
            locale: "en".into(),
            address: "127.0.0.1".into(),
            token: String::new(),
            cid: String::new(),
            view_delta: false,
        };
        let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));
        let mob = vm.get_var(&Value::Ref(client), "mob").unwrap().as_ref().unwrap();
        let tracks = vm.ext.animations.get(&mob).expect("mob animation track");
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].steps.len(), 1);
        assert_eq!(tracks[0].steps[0].time, 2.0);
    }

    #[test]
    fn animate_parallel_continue_chains_multi_turf_projectile_and_prunes_expired() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("projectile_anim.dme");
        std::fs::write(
            &dme,
            r#"
/world
    maxx = 8
    maxy = 5
    maxz = 1
    tick_lag = 0.5
/obj/bolt
    icon = 'bolt.dmi'
    animate_movement = NO_STEPS
    proc/step_multi_turf()
        // Cross 2 turfs (64px east in one 0.5 ds tick: 16px + 32px + 16px).
        loc = locate(3, 2, 1)
        pixel_x -= 32
        animate(src, pixel_x = -16, pixel_y = 0, time = 0.125, flags = ANIMATION_PARALLEL | ANIMATION_CONTINUE)
        loc = locate(4, 2, 1)
        pixel_x -= 32
        animate(src, pixel_x = -16, pixel_y = 0, time = 0.25, flags = ANIMATION_PARALLEL | ANIMATION_CONTINUE)
        animate(src, pixel_x = 0, pixel_y = 0, time = 0.125, flags = ANIMATION_PARALLEL | ANIMATION_CONTINUE)
    proc/step_next_tick()
        loc = locate(5, 2, 1)
        pixel_x -= 32
        animate(src, pixel_x = 0, pixel_y = 0, time = 0.5, flags = ANIMATION_PARALLEL | ANIMATION_CONTINUE)
/obj/runechat
    icon = 'bolt.dmi'
    alpha = 0
    proc/popup()
        animate(src, alpha = 255, time = 2)
        animate(src, alpha = 255, time = 30, flags = ANIMATION_CONTINUE)
        animate(src, alpha = 0, time = 5, flags = ANIMATION_CONTINUE)
        animate(src, pixel_z = 32, time = 2, flags = ANIMATION_CONTINUE | ANIMATION_PARALLEL)
/obj/spinner
    icon = 'bolt.dmi'
    proc/spin_and_fly()
        animate(src, transform = turn(matrix(), 120), time = 5, loop = -1)
        animate(src, pixel_x = 16, time = 0.25, flags = ANIMATION_PARALLEL | ANIMATION_CONTINUE)
        animate(src, pixel_x = 32, time = 0.25, flags = ANIMATION_PARALLEL | ANIMATION_CONTINUE)
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        // 1. Multi-turf projectile chains 3 segments sequentially over [start, start + 0.5].
        let bolt = vm.instantiate(vm.find_type("/obj/bolt").unwrap()).unwrap();
        let start_turf = *vm.grid.get(&(2, 2, 1)).unwrap();
        vm.relocate(bolt, Some(start_turf));
        let t0 = vm.time;
        vm.call_proc(Value::Ref(bolt), "step_multi_turf", Vec::new(), Value::Null).unwrap();
        {
            let tracks = vm.ext.animations.get(&bolt).expect("bolt animation tracks");
            assert_eq!(tracks.len(), 3);
            assert_eq!(tracks[0].start, t0);
            assert_eq!(tracks[0].duration(), 0.125);
            assert!(tracks[0].parallel);
            assert_eq!(tracks[1].start, t0 + 0.125);
            assert_eq!(tracks[1].duration(), 0.25);
            assert!(tracks[1].parallel);
            assert_eq!(tracks[2].start, t0 + 0.375);
            assert_eq!(tracks[2].duration(), 0.125);
            assert!(tracks[2].parallel);
        }

        // Next tick (t0 + 0.5): all 3 previous tracks have ended and MUST be pruned immediately.
        vm.time = t0 + 0.5;
        vm.call_proc(Value::Ref(bolt), "step_next_tick", Vec::new(), Value::Null).unwrap();
        {
            let tracks = vm.ext.animations.get(&bolt).expect("next tick bolt track");
            assert_eq!(tracks.len(), 1, "expired projectile tracks must be pruned on next animate()");
            assert_eq!(tracks[0].start, t0 + 0.5);
            assert_eq!(tracks[0].duration(), 0.5);
        }

        // 2. Disjoint vars (runechat alpha + pixel_z with ANIMATION_CONTINUE | ANIMATION_PARALLEL)
        // must still start pixel_z immediately at `now`, not after the 37 ds alpha fadeout.
        let chat = vm.instantiate(vm.find_type("/obj/runechat").unwrap()).unwrap();
        let chat_t = vm.time;
        vm.call_proc(Value::Ref(chat), "popup", Vec::new(), Value::Null).unwrap();
        {
            let tracks = vm.ext.animations.get(&chat).expect("runechat tracks");
            assert_eq!(tracks.len(), 2);
            assert_eq!(tracks[0].start, chat_t);
            assert_eq!(tracks[0].steps.len(), 3);
            assert_eq!(tracks[1].start, chat_t, "disjoint pixel_z track must run immediately in parallel with alpha");
            assert!(tracks[1].parallel);
        }

        // 3. Infinite-loop base track (transform) does not delay parallel movement chaining.
        let spinner = vm.instantiate(vm.find_type("/obj/spinner").unwrap()).unwrap();
        let spin_t = vm.time;
        vm.call_proc(Value::Ref(spinner), "spin_and_fly", Vec::new(), Value::Null).unwrap();
        {
            let tracks = vm.ext.animations.get(&spinner).expect("spinner tracks");
            assert_eq!(tracks.len(), 3);
            assert_eq!(tracks[0].loops, -1);
            assert_eq!(tracks[1].start, spin_t);
            assert_eq!(tracks[2].start, spin_t + 0.25);
        }

        // 4. Plain ANIMATION_CONTINUE after a previous track expired must start fresh at `now`
        // rather than appending into the already-expired track.
        let mut frame = Frame::new(Value::Null, Value::Null);
        vm.time = spin_t + 100.0;
        vm.native_animate(
            &mut frame,
            vec![
                (None, Value::Ref(chat)),
                (Some("alpha".into()), Value::Num(128.0)),
                (Some("time".into()), Value::Num(2.0)),
                (Some("flags".into()), Value::Num(512.0)),
            ],
        )
        .unwrap();
        let tracks = vm.ext.animations.get(&chat).expect("fresh track after expiry");
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].start, spin_t + 100.0);
        assert_eq!(tracks[0].steps.len(), 1);
    }
}
