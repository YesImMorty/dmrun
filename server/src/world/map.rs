use std::path::{Path, PathBuf};
use rayon::prelude::*;
use dm::objtree::NodeIndex;
use crate::fast::HashMap;
use crate::interp::*;
use crate::value::*;
use super::dmm::{literal_value, parse_dmm, Dmm};

/// The map's areas and turfs exist for static initializers. Mapped movables
/// are constructed later, after area and turf New calls.
#[derive(Default)]
struct PendingMap {
    areas: Vec<ObjId>,
    area_variants: HashMap<(NodeIndex, Vec<(String, MapConstant)>), ObjId>,
    turfs: Vec<ObjId>,
    movables: Vec<(NodeIndex, Vec<(String, String)>, ObjId)>,
}

// Compare mapped area prototypes by the values of their overrides. A list
// literal has structural identity here, before any DM code can mutate it.
#[derive(Hash, Eq, PartialEq)]
enum MapConstant {
    Scalar(Key),
    List(Vec<(MapConstant, Option<MapConstant>)>),
    Unsupported(String),
}

impl MapConstant {
    fn from_value(value: &Value) -> Self {
        if let Value::List(list) = value {
            let list = list.borrow();
            Self::List(list.items.iter().map(|key| {
                (Self::from_value(key), list.assoc.get(&key.key()).map(Self::from_value))
            }).collect())
        } else {
            Self::Scalar(value.key())
        }
    }
}

impl Vm {
    pub fn boot(&mut self, maps: &[std::path::PathBuf]) -> anyhow::Result<()> {
        self.snapshot_declared_resources(maps)?;
        let world_ty = self.find_type("/world").expect("/world");
        self.world = self.instantiate(world_ty).map_err(|e| anyhow::anyhow!(e.msg))?;
        self.icon_size = self.read_world_icon_size();
        let w = self.obj_mut(self.world).unwrap();
        // A world compiled with `fps = 20` ticks every 0.5 ds (BYOND keeps both in step).
        let (fps, lag) = (w.vars.get_sym(sym::FPS).and_then(|v| v.as_num()), w.vars.get_sym(sym::TICK_LAG).and_then(|v| v.as_num()));
        match (fps, lag) {
            (Some(f), Some(l)) if f > 0.0 && f != 10.0 && l == 1.0 => {
                w.vars.insert_sym(sym::TICK_LAG, Value::Num(10.0 / f));
            }
            (_, Some(l)) if l > 0.0 && l != 1.0 => {
                w.vars.insert_sym(sym::FPS, Value::Num(10.0 / l));
            }
            _ => {}
        }
        w.vars.insert_sym(sym::PARAMS, Value::list(Vec::new()));
        w.vars.insert_sym(sym::CPU, Value::Num(0.0));
        w.vars.insert_sym(sym::TICK_USAGE, Value::Num(0.0));
        w.vars.insert_sym(sym::MAP_CPU, Value::Num(0.0));
        // Boot is one task: world/New may sleep (tg's does), and the server
        // starts accepting clients as soon as it does, like BYOND.
        let maps = maps.to_vec();
        self.top_level(move |vm| {
            let mut pending = PendingMap::default();
            vm.map_preinit = true;
            // Workers only build DMM dictionaries and coordinate blocks. Apply
            // them on this task in include order; z offsets and IDs depend on it.
            let parse = |path: &PathBuf| parse_dmm(&std::fs::read_to_string(path)?);
            for batch in maps.chunks(8) {
                let parsed: Vec<_> = if batch.len() == 1 {
                    vec![parse(&batch[0])]
                } else {
                    batch.par_iter().map(parse).collect()
                };
                for (path, dmm) in batch.iter().zip(parsed) {
                    if let Err(e) = dmm.and_then(|dmm| vm.load_map(path, dmm, &mut pending)) {
                        eprintln!("[map] {}: {e}", path.display());
                    }
                }
            }
            vm.map_preinit = false;
            vm.init_proc_statics();
            vm.init_globals();
            for id in pending.areas.into_iter().chain(pending.turfs) {
                // A mapped atom's New() can sleep without delaying other map
                // constructors or world/New(). Start each on its own task.
                if let Some(Err(e)) = vm.run_task(move |vm| vm.call_proc(Value::Ref(id), "New", Vec::new(), Value::Null)) {
                    vm.report(&e);
                }
            }
            for (ty, vars, turf) in pending.movables {
                match vm.instantiate(ty) {
                    Ok(id) => {
                        vm.apply_map_vars(id, &vars);
                        vm.relocate(id, Some(turf));
                        if let Some(Err(e)) = vm.run_task(move |vm| vm.call_proc(Value::Ref(id), "New", vec![(None, Value::Ref(turf))], Value::Null)) {
                            vm.report(&e);
                        }
                    }
                    Err(e) => vm.report(&e),
                }
            }
            // A world bigger than its maps (or without one) is filled with
            // world.turf, as BYOND does with the compiled maxx/maxy/maxz.
            let size = |vm: &Vm, k: Sym| match vm.obj(vm.world).and_then(|w| w.vars.get_sym(k)) {
                Some(Value::Num(n)) => *n as i32,
                _ => 0,
            };
            let (wx, wy, mut wz) = (size(vm, sym::MAXX), size(vm, sym::MAXY), size(vm, sym::MAXZ));
            if wx > 0 && wy > 0 && wz == 0 {
                wz = 1;
            }
            for (axis, n) in [("maxx", wx), ("maxy", wy), ("maxz", wz)] {
                let current = match axis {
                    "maxx" => vm.maxx,
                    "maxy" => vm.maxy,
                    _ => vm.maxz,
                };
                if n <= current {
                    continue;
                }
                if let Err(e) = vm.resize_world(axis, n) {
                    vm.report(&e);
                }
            }
            let world = vm.world;
            vm.call_proc(Value::Ref(world), "New", Vec::new(), Value::Null)
        });
        Ok(())
    }

    fn load_map(&mut self, path: &Path, dmm: Dmm, pending: &mut PendingMap) -> anyhow::Result<()> {
        let z_base = self.maxz;
        let mut modified_areas = HashMap::default();
        let mut unknown = std::collections::BTreeSet::new();
        for ((x0, y0, z0), rows) in &dmm.blocks {
            let n = rows.len() as i32;
            for (r, row) in rows.iter().enumerate() {
                for c in 0..row.len() / dmm.keylen.max(1) {
                    let key = &row[c * dmm.keylen..(c + 1) * dmm.keylen];
                    let (x, y, z) = (x0 + c as i32, y0 + (n - 1 - r as i32), z0 + z_base);
                    self.maxx = self.maxx.max(x);
                    self.maxy = self.maxy.max(y);
                    self.maxz = self.maxz.max(z);
                    let Some(prefabs) = dmm.dict.get(key) else { continue };
                    let mut area = None;
                    let mut turf = None;
                    let mut movables = Vec::new();
                    for p in prefabs {
                        let Some(ty) = self.find_type(&p.path) else {
                            unknown.insert(p.path.clone());
                            continue;
                        };
                        match self.kind_of_type(ty) {
                            Kind::Area => area = Some((ty, p)),
                            Kind::Turf => turf = Some((ty, p)),
                            _ => movables.push((ty, p)),
                        }
                    }
                    let area_id = match area {
                        Some((ty, p)) if !p.vars.is_empty() => {
                            let id = match modified_areas.get(key) {
                                Some(&id) => id,
                                None => {
                                    let id = self.mapped_area_variant(ty, &p.vars, pending)?;
                                    modified_areas.insert(key, id);
                                    id
                                }
                            };
                            Some(id)
                        }
                        Some((ty, _)) => Some(match self.areas.get(&ty) {
                            Some(a) => *a,
                            None => {
                                let a = self.instantiate(ty).map_err(|e| anyhow::anyhow!(e.msg))?;
                                self.areas.insert(ty, a);
                                pending.areas.push(a);
                                a
                            }
                        }),
                        None => {
                            let count = self.areas.len();
                            let area = self.default_area();
                            if self.areas.len() != count {
                                if let Some(id) = area {
                                    pending.areas.push(id);
                                }
                            }
                            area
                        }
                    };
                    let Some((tty, tp)) = turf else { continue };
                    let t = self.instantiate(tty).map_err(|e| anyhow::anyhow!(e.msg))?;
                    self.apply_map_vars(t, &tp.vars);
                    self.obj_mut(t).unwrap().xyz = (x, y, z);
                    self.grid.insert((x, y, z), t);
                    self.relocate(t, area_id);
                    pending.turfs.push(t);
                    for (ty, p) in movables {
                        pending.movables.push((ty, p.vars.clone(), t));
                    }
                }
            }
        }
        if !unknown.is_empty() {
            eprintln!("[map] {} unknown types skipped: {:?}", unknown.len(), unknown);
        }
        eprintln!("[map] {} loaded: {}x{}x{}", path.display(), self.maxx, self.maxy, self.maxz);
        self.opacity_rev = self.opacity_rev.wrapping_add(1);
        Ok(())
    }

    fn mapped_area_variant(&mut self, ty: NodeIndex, vars: &[(String, String)], pending: &mut PendingMap) -> anyhow::Result<ObjId> {
        let mut fields = Vec::with_capacity(vars.len());
        for (name, raw) in vars {
            let value = literal_value(self, raw).as_ref().map(MapConstant::from_value)
                .unwrap_or_else(|| MapConstant::Unsupported(raw.clone()));
            fields.push((name.clone(), value));
        }
        fields.sort_by(|a, b| a.0.cmp(&b.0));
        let variant = (ty, fields);
        if let Some(&id) = pending.area_variants.get(&variant) {
            return Ok(id);
        }
        let id = self.instantiate(ty).map_err(|e| anyhow::anyhow!(e.msg))?;
        self.apply_map_vars(id, vars);
        pending.area_variants.insert(variant, id);
        pending.areas.push(id);
        Ok(id)
    }

    fn apply_map_vars(&mut self, id: ObjId, vars: &[(String, String)]) {
        for (k, raw) in vars {
            match literal_value(self, raw) {
                Some(v) => {
                    let sym = self.intern(k.as_str());
                    self.gc_retain(&v);
                    if let Some(old) = self.obj_mut(id).unwrap().vars.insert_sym(sym, v) {
                        self.gc_release(&old);
                    }
                }
                None => self.warn_once(&format!("mapvar:{raw}"), &format!("map var {k} = {raw}: unsupported literal")),
            }
        }
    }

    /// The `world.area` instance that holds turfs with no area of their own.
    pub fn default_area(&mut self) -> Option<ObjId> {
        let ty = match self.obj(self.world).and_then(|w| w.vars.get_sym(sym::AREA)) {
            Some(Value::Path(p)) => *p,
            _ => self.find_type("/area")?,
        };
        if let Some(a) = self.areas.get(&ty) {
            return Some(*a);
        }
        let a = self.instantiate(ty).ok()?;
        self.areas.insert(ty, a);
        Some(a)
    }

    /// Setting world.maxx/maxy/maxz grows the map with `world.turf` turfs.
    pub fn resize_world(&mut self, which: &str, n: i32) -> RtResult<()> {
        let (old_x, old_y, old_z) = (self.maxx, self.maxy, self.maxz);
        match which {
            "maxx" => self.maxx = self.maxx.max(n),
            "maxy" => self.maxy = self.maxy.max(n),
            _ => self.maxz = self.maxz.max(n),
        }
        let turf_ty = match self.obj(self.world).and_then(|w| w.vars.get_sym(sym::TURF)) {
            Some(Value::Path(p)) => *p,
            _ => self.find_type("/turf").unwrap(),
        };
        let area = self.default_area();
        let mut created = Vec::new();
        for z in 1..=self.maxz {
            for y in 1..=self.maxy {
                for x in 1..=self.maxx {
                    if x <= old_x && y <= old_y && z <= old_z {
                        continue;
                    }
                    if self.grid.get(&(x, y, z)).is_some() {
                        continue;
                    }
                    let t = self.instantiate(turf_ty)?;
                    self.obj_mut(t).unwrap().xyz = (x, y, z);
                    self.grid.insert((x, y, z), t);
                    self.relocate(t, area);
                    created.push(t);
                }
            }
        }
        if !created.is_empty() {
            self.opacity_rev = self.opacity_rev.wrapping_add(1);
            let bound_candidates: Vec<ObjId> = (0..self.objs.len())
                .filter_map(|i| {
                    let id = ObjId(i as u32);
                    self.obj(id)
                        .filter(|o| o.kind.is_movable() && o.loc.is_some() && !self.has_default_bounds(o))
                        .map(|_| id)
                })
                .collect();
            for id in bound_candidates {
                self.sync_bounds_locs(id);
            }
        }
        for t in created {
            let loc = self.obj(t).and_then(|o| o.loc).map(Value::Ref).unwrap_or(Value::Null);
            self.call_proc(Value::Ref(t), "New", vec![(None, loc)], Value::Null)?;
        }
        Ok(())
    }

    /// `new /turf/x(old)`: the freshly built turf moves into the old turf's
    /// slot, keeping its id, location, area and contents.
    pub fn replace_turf(&mut self, old: ObjId, fresh: ObjId) {
        self.vis_clear_holder(old);
        self.vis_clear_child(old);
        self.ext.animations.remove(&old);
        self.ext.icons.remove(&old);
        self.ext.regexes.remove(&old);
        if let Some(generator) = self.ext.generators.remove(&old) {
            self.gc_release_generator(&generator);
        }
        let walks: Vec<(ObjId, Value)> = self.ext.walks.iter()
            .filter(|w| w.mover == old)
            .map(|w| (w.mover, w.target.clone()))
            .collect();
        self.ext.walks.retain(|w| w.mover != old);
        for (mover, target) in walks {
            self.gc_release_id(mover);
            self.gc_release(&target);
        }
        let Some(mut new_obj) = self.objs[fresh.0 as usize].take() else { return };
        let Some(old_obj) = self.objs[old.0 as usize].take() else { return };
        if old_obj.kind.is_atom() {
            // Both slots are turfs. The replacement adopts the old ID and its iteration position.
            self.world_by_kind[new_obj.kind as usize].remove(fresh);
            self.world_atom_count = self.world_atom_count.saturating_sub(1);
        }
        self.contents_lists.remove(&fresh);
        self.vis_contents_lists.remove(&fresh);
        self.vis_locs_lists.remove(&fresh);
        self.atom_app_cache.remove(&fresh);
        self.atom_app_cache.remove(&old);
        self.opacity_rev = self.opacity_rev.wrapping_add(1);
        new_obj.xyz = old_obj.xyz;
        new_obj.loc = old_obj.loc;
        new_obj.contents = old_obj.contents;
        let new_has_tag = new_obj.vars.get_sym(sym::TAG).is_some_and(|v| !matches!(v, Value::Null));
        if !new_has_tag {
            if let Some(old_tag) = old_obj.vars.get_sym(sym::TAG).cloned() {
                if !matches!(old_tag, Value::Null) {
                    new_obj.vars.insert_sym(sym::TAG, old_tag);
                }
            }
        } else {
            if let Some(Value::Text(tag)) = old_obj.vars.get_sym(sym::TAG) {
                let tag = tag.flat();
                if self.tags.get(tag.as_ref()) == Some(&old) {
                    self.tags.remove(tag.as_ref());
                }
                if !tag.is_empty() {
                    self.gc_release_id(old);
                }
            }
            if let Some(Value::Text(tag)) = new_obj.vars.get_sym(sym::TAG) {
                let tag = tag.flat();
                if !tag.is_empty() {
                    self.tags.insert(tag.to_string(), old);
                    self.gc_retain_id(old);
                }
            }
        }
        self.objs[old.0 as usize] = Some(new_obj);
        for (_, value) in old_obj.vars.own {
            self.gc_release(&value);
        }
    }
}
