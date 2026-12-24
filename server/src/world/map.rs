use std::path::{Path, PathBuf};
use std::rc::Rc;
use anyhow::Context;
use rayon::prelude::*;
use dm::objtree::NodeIndex;
use crate::fast::HashMap;
use crate::interp::*;
use crate::value::*;
use super::dmm::{literal_value, parse_dmm, Dmm, Prefab};

type Overrides = Rc<[(String, String)]>;

/// Held startup can span several ticks. A map variable initializer can
/// suspend the boot task before the next map has even been applied.
#[derive(Default)]
pub(crate) enum StartupMaps {
    #[default]
    Ready,
    Loading,
    Failed(anyhow::Error),
}

impl StartupMaps {
    pub(crate) fn pending(&self) -> anyhow::Result<bool> {
        match self {
            Self::Ready => Ok(false),
            Self::Loading => Ok(true),
            Self::Failed(error) => anyhow::bail!("{error:#}"),
        }
    }
}

fn read_map(path: &Path, strict: bool) -> anyhow::Result<std::sync::Arc<Dmm>> {
    use std::sync::{Arc, LazyLock, Mutex};
    type Maps = HashMap<(PathBuf, bool), (dm::dependencies::FileStamp, Arc<Dmm>)>;
    static MAPS: LazyLock<Mutex<Maps>> = LazyLock::new(Default::default);
    let path = std::path::absolute(path)?;
    crate::standby::opened(&path);
    let stamp = crate::standby::stamp(&path);
    let key = (path.clone(), strict);
    if let Some((_, map)) = MAPS.lock().unwrap().get(&key).filter(|(s, _)| Some(*s) == stamp) {
        return Ok(map.clone());
    }
    let map = Arc::new(parse_dmm(&std::fs::read_to_string(path)?, strict)?);
    if let Some(s) = stamp.filter(|_| crate::standby::enabled()) {
        MAPS.lock().unwrap().insert(key, (s, map.clone()));
    }
    Ok(map)
}

/// Parser-only prewarm must not run world/New or instantiate any objects.
/// Check the active maps on every attempt, including compiler cache hits.
pub(crate) fn check_startup_maps(maps: &[PathBuf]) -> anyhow::Result<()> {
    let mut levels = 0i32;
    for path in maps {
        let map = read_map(path, true)
            .with_context(|| format!("invalid startup map {}", path.display()))?;
        let depth = map.blocks.iter().map(|((_, _, z), _)| *z).max().unwrap_or(0);
        levels = levels.checked_add(depth).context("combined DMM z overflow")?;
    }
    Ok(())
}

#[derive(Default)]
struct CellTemplate<'a> {
    area: Option<(NodeIndex, &'a Prefab)>,
    turf: Option<(NodeIndex, &'a Prefab)>,
    movables: Vec<(NodeIndex, Overrides)>,
}

/// The map's areas and turfs exist for static initializers. Mapped movables
/// are constructed later, after area and turf New calls.
#[derive(Default)]
struct PendingMap {
    areas: Vec<ObjId>,
    area_variants: HashMap<(NodeIndex, Vec<(String, MapConstant)>), ObjId>,
    turfs: Vec<ObjId>,
    movables: Vec<(NodeIndex, Overrides, ObjId)>,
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
    // Mapped /area and /turf use an empty native New when there is no DM
    // implementation. These two kinds are also excluded from GC candidates,
    // so the temporary native root has no observable retain/release effects.
    // Never extend this to movables, whose New and GC rules are different.
    fn empty_mapped_new(&self, id: ObjId, declarations: &mut Vec<Option<bool>>) -> bool {
        let Some(o) = self.obj(id) else { return false };
        if !matches!(o.kind, Kind::Area | Kind::Turf) { return false }
        // A previous constructor may have deleted or replaced this turf.
        // Cache only immutable tree facts by the current type, never by id.
        let i = o.ty.index();
        if declarations.len() <= i {
            declarations.resize(i + 1, None);
        }
        *declarations[i].get_or_insert_with(|| self.empty_mapped_declaration(o.ty))
            && self.overrides.is_empty() && self.hot_procs.is_empty() && self.hot_proc_chains.is_empty()
            && !self.profile.enabled && !self.profile.maps_enabled
            && !trace_active() && !proc_stats_enabled() && !native_stats_enabled()
    }

    fn empty_mapped_declaration(&self, ty: NodeIndex) -> bool {
        if self.has_type_flag(ty, tflags::IMAGE) { return false }
        let path = self.type_path(ty);
        if !(path == "/turf" || path.starts_with("/turf/") || path == "/area" || path.starts_with("/area/")) {
            return false;
        }
        let Some(new) = self.sym_opt("New") else { return false };
        match self.find_proc_sym(ty, new) {
            None => true,
            Some((owner, idx)) => {
                let Some(proc) = self.active_proc_at(owner, idx, "New") else { return false };
                proc.location.is_builtins() && proc.code.is_none()
                    && matches!(self.type_path(owner), "/datum" | "/atom" | "/area" | "/turf")
            }
        }
    }

    pub fn boot(&mut self, maps: &[std::path::PathBuf]) -> anyhow::Result<()> {
        let trace = crate::settings::env_var_os("DMRUN_STARTUP_PROFILE").is_some();
        let boot_t0 = std::time::Instant::now();
        for map in maps{crate::standby::opened(map);}
        self.snapshot_declared_resources(maps)?;
        let rsc_dur = boot_t0.elapsed();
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
        let held = self.standby_mode || crate::net::admission::verifying();
        self.startup_maps = if held { StartupMaps::Loading } else { StartupMaps::Ready };
        self.top_level(move |vm| {
            let t_maps = std::time::Instant::now();
            let mut pending = PendingMap::default();
            vm.map_preinit = true;
            // Workers only build DMM dictionaries and coordinate blocks. Apply
            // them on this task in include order; z offsets and IDs depend on it.
            let parse = |path: &PathBuf| read_map(path, held);
            for batch in maps.chunks(8) {
                if crate::standby::standby_cancelled() {
                    vm.map_preinit = false;
                    return Ok(Value::Null);
                }
                let parsed: Vec<_> = if batch.len() == 1 {
                    vec![parse(&batch[0])]
                } else {
                    batch.par_iter().map(parse).collect()
                };
                for (path, dmm) in batch.iter().zip(parsed) {
                    if crate::standby::standby_cancelled() {
                        vm.map_preinit = false;
                        return Ok(Value::Null);
                    }
                    if let Err(e) = dmm.and_then(|dmm| vm.load_map(path, dmm, &mut pending)) {
                        if held {
                            vm.startup_maps = StartupMaps::Failed(e.context(format!("invalid startup map {}", path.display())));
                            vm.map_preinit = false;
                            return Ok(Value::Null);
                        }
                        eprintln!("[map] {}: {e}", path.display());
                    }
                }
            }
            vm.map_preinit = false;
            if crate::standby::standby_cancelled() {
                return Ok(Value::Null);
            }
            let maps_dur = t_maps.elapsed();
            let t_statics = std::time::Instant::now();
            vm.init_proc_statics();
            let statics_dur = t_statics.elapsed();
            if crate::standby::standby_cancelled() {
                return Ok(Value::Null);
            }
            let t_globals = std::time::Instant::now();
            vm.init_globals();
            let globals_dur = t_globals.elapsed();
            if crate::standby::standby_cancelled() {
                return Ok(Value::Null);
            }
            let t_mapnew = std::time::Instant::now();
            let mut declarations = Vec::new();
            for (step, id) in pending.areas.into_iter().chain(pending.turfs).enumerate() {
                if (step & 255) == 0 && crate::standby::standby_cancelled() {
                    return Ok(Value::Null);
                }
                if vm.empty_mapped_new(id, &mut declarations) {
                    // Preserve task identities (including later sleeping tasks
                    // and snapshots) without constructing an empty coroutine.
                    vm.task_count += 1;
                    continue;
                }
                // A mapped atom's New() can sleep without delaying other map
                // constructors or world/New(). Start each on its own task.
                if let Some(Err(e)) = vm.run_task(move |vm| vm.call_proc(Value::Ref(id), "New", Vec::new(), Value::Null)) {
                    vm.report(&e);
                }
            }
            for (step, (ty, vars, turf)) in pending.movables.into_iter().enumerate() {
                if (step & 255) == 0 && crate::standby::standby_cancelled() {
                    return Ok(Value::Null);
                }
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
            if crate::standby::standby_cancelled() {
                return Ok(Value::Null);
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
            let mapnew_dur = t_mapnew.elapsed();
            // Subsequent sleeps inside world/New follow normal DM behavior.
            // A game needing a later milestone can set DMRUN_READY_WHEN.
            vm.startup_maps = StartupMaps::Ready;
            let t_wnew = std::time::Instant::now();
            let world = vm.world;
            let res = vm.call_proc(Value::Ref(world), "New", Vec::new(), Value::Null);
            if trace {
                eprintln!("[boot-profile] rsc={rsc_dur:.2?} maps={maps_dur:.2?} statics={statics_dur:.2?} globals={globals_dur:.2?} map_new={mapnew_dur:.2?} world_new={:.2?} total={:.2?}",
                    t_wnew.elapsed(), boot_t0.elapsed());
            }
            res
        });
        self.startup_maps.pending()?;
        Ok(())
    }

    fn load_map(&mut self, path: &Path, dmm: std::sync::Arc<Dmm>, pending: &mut PendingMap) -> anyhow::Result<()> {
        let z_base = self.maxz;
        let mut modified_areas = HashMap::default();
        let mut unknown = std::collections::BTreeSet::new();
        // Resolve each used dictionary entry once, in first-use order. Only
        // share the literal source: DM lists and objects must stay per-cell.
        let mut templates = HashMap::default();
        for ((x0, y0, z0), rows) in &dmm.blocks {
            if crate::standby::standby_cancelled() {
                return Ok(());
            }
            let z = z0.checked_add(z_base).context("combined DMM z overflow")?;
            let n = rows.len() as i32;
            for (r, row) in rows.iter().enumerate() {
                if (r & 15) == 0 && crate::standby::standby_cancelled() {
                    return Ok(());
                }
                for c in 0..row.len() / dmm.keylen.max(1) {
                    let key = &row[c * dmm.keylen..(c + 1) * dmm.keylen];
                    let (x, y) = (x0 + c as i32, y0 + (n - 1 - r as i32));
                    self.maxx = self.maxx.max(x);
                    self.maxy = self.maxy.max(y);
                    self.maxz = self.maxz.max(z);
                    let cell = templates.entry(key).or_insert_with(|| {
                        let mut cell = CellTemplate::default();
                        for p in dmm.dict.get(key)? {
                            let Some(ty) = self.find_type(&p.path) else {
                                unknown.insert(p.path.clone());
                                continue;
                            };
                            match self.kind_of_type(ty) {
                                Kind::Area => cell.area = Some((ty, p)),
                                Kind::Turf => cell.turf = Some((ty, p)),
                                _ => cell.movables.push((ty, Rc::from(p.vars.as_slice()))),
                            }
                        }
                        Some(cell)
                    });
                    let Some(cell) = cell else { continue };
                    let area_id = match cell.area {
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
                    let Some((tty, tp)) = cell.turf else { continue };
                    let t = self.instantiate(tty).map_err(|e| anyhow::anyhow!(e.msg))?;
                    self.apply_map_vars(t, &tp.vars);
                    self.obj_mut(t).unwrap().xyz = (x, y, z);
                    self.grid.insert((x, y, z), t);
                    self.relocate(t, area_id);
                    pending.turfs.push(t);
                    for (ty, vars) in &cell.movables {
                        pending.movables.push((*ty, vars.clone(), t));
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
                    let v = self.stored_var(id, sym, v);
                    self.gc_retain(&v);
                    let is_light = crate::interp::VarStore::is_light_sym(sym);
                    let (old, is_atom) = {
                        let o = self.obj_mut(id).unwrap();
                        (o.vars.insert_sym_inner(sym, v, !is_light), o.kind.is_atom())
                    };
                    if is_light && is_atom {
                        if let Some(pos) = self.coords(id) {
                            self.grid.bump_chunk_light_rev(pos);
                        }
                    }
                    if let Some(old) = old {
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

    /// Setting world.maxx/maxy/maxz cuts the map or grows it with `world.turf` turfs.
    pub fn resize_world(&mut self, which: &str, n: i32) -> RtResult<()> {
        self.cut_tiles(which, n)?;
        let (old_x, old_y, old_z) = (self.maxx, self.maxy, self.maxz);
        match which {
            "maxx" => self.maxx = n,
            "maxy" => self.maxy = n,
            _ => self.maxz = n,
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
            if !self.non_default_bounds.is_empty() {
                let bound_candidates: Vec<ObjId> = self.non_default_bounds.iter().copied().collect();
                for id in bound_candidates {
                    self.sync_bounds_locs(id);
                }
            }
        }
        let new_sym = self.intern("New");
        for t in created {
            let loc = self.obj(t).and_then(|o| o.loc).map(Value::Ref).unwrap_or(Value::Null);
            self.call_proc_pos(Value::Ref(t), new_sym, "New", &[loc], Value::Null)?;
        }
        Ok(())
    }

    fn cut_tiles(&mut self, which: &str, n: i32) -> RtResult<()> {
        let first = n.saturating_add(1);
        let (x0, y0, z0) = match which {
            "maxx" => (first, 1, 1),
            "maxy" => (1, first, 1),
            _ => (1, 1, first),
        };
        let (maxx, maxy, maxz) = (self.maxx, self.maxy, self.maxz);
        if x0 > maxx || y0 > maxy || z0 > maxz {
            return Ok(());
        }
        // A failing Del() does not stop the cut.
        let try_depth = std::mem::replace(&mut self.try_depth, 0);
        let mut tiles = (z0..=maxz).flat_map(|z| (y0..=maxy).flat_map(move |y| (x0..=maxx).map(move |x| (x, y, z))));
        let result = tiles.try_for_each(|pos| self.cut_tile(pos));
        self.try_depth = try_depth;
        self.opacity_rev = self.opacity_rev.wrapping_add(1);
        result
    }

    /// Deletes a turf, then everything that was on it, each before its own contents.
    fn cut_tile(&mut self, pos: (i32, i32, i32)) -> RtResult<()> {
        let Some(&turf) = self.grid.get(&pos) else { return Ok(()) };
        let _roots = crate::gc::TemporaryRoots::new(self);
        let mut doomed = match self.obj(turf) {
            Some(o) if o.kind == Kind::Turf => self.delete_detaching(turf)?,
            _ => Vec::new(),
        };
        self.grid.remove(pos);
        doomed.iter().for_each(|&id| self.gc_push_id_root(id));
        doomed.reverse();
        while let Some(id) = doomed.pop() {
            // Another Del() may have put it back on the map.
            if self.obj(id).is_none_or(|o| o.loc.is_some()) {
                continue;
            }
            let inner = self.delete_detaching(id)?;
            inner.iter().for_each(|&id| self.gc_push_id_root(id));
            doomed.extend(inner.into_iter().rev());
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
        let Some(mut new_obj) = self.objs.take(fresh.0 as usize) else { return };
        let Some(old_obj) = self.objs.take(old.0 as usize) else { return };
        if let Some(counts) = &mut self.flight_counts {
            counts.remove(old_obj.ty.index());
        }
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
        self.grid.invalidate_opacity(old_obj.xyz, self.opacity_rev);
        self.grid.bump_chunk_light_rev(old_obj.xyz);
        if crate::replay_visual::recording() {
            self.grid.bump_chunk_rev(old_obj.xyz);
        }
        new_obj.xyz = old_obj.xyz;
        new_obj.loc = old_obj.loc;
        new_obj.contents = old_obj.contents;
        new_obj.has_vis_locs = self.vis_locs_lists.contains_key(&old);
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
        self.objs.set(old.0 as usize, new_obj);
        for (_, value) in old_obj.vars.own {
            self.gc_release(&value);
        }
    }
}

#[cfg(test)]
mod mapped_new_tests {
    use super::*;

    #[test]
    fn mapped_new_matches_coroutines_with_inheritance_sleep_and_gc() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        let map = dir.path().join("world.dmm");
        std::fs::write(&dme, r#"
/area/plain
/area/active/New()
    ..()
    world.log << "area"
/turf/plain
/turf/active/New()
    ..()
    world.log << "start [x] [loc.type]"
    if(x == 2)
        sleep(1)
        world.log << "awake [x] [loc.type]"
/turf/active/child
/obj/marker/New()
    ..()
    world.log << "marker [x] [loc.type]"
/world/New()
    ..()
    world.log << "world"
"#).unwrap();
        std::fs::write(&map, r#"
"a" = (/turf/plain,/area/plain)
"b" = (/obj/marker,/turf/active/child,/area/active)
"c" = (/turf/active,/area/plain)
(1,1,1) = {"
abac
"}
"#).unwrap();
        let run = |compiled, profile| {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.profile.maps_enabled = profile; // Profiling always takes the original coroutine path.
            vm.gc_verify_override = Some((1, true));
            vm.log_sink = Some(Default::default());
            vm.boot(std::slice::from_ref(&map)).unwrap();
            let plain = *vm.grid.get(&(1, 1, 1)).unwrap();
            let inherited = *vm.grid.get(&(2, 1, 1)).unwrap();
            let live = !profile && !trace_active() && !proc_stats_enabled() && !native_stats_enabled();
            let mut cached = Vec::new();
            assert_eq!(vm.empty_mapped_new(plain, &mut cached), live);
            assert_eq!(vm.empty_mapped_new(vm.obj(plain).unwrap().loc.unwrap(), &mut cached), live);
            assert!(!vm.empty_mapped_new(inherited, &mut cached));
            assert!(!vm.empty_mapped_new(vm.obj(inherited).unwrap().loc.unwrap(), &mut cached));
            assert!(!vm.empty_mapped_new(vm.world, &mut cached));
            assert!(!vm.empty_mapped_new(ObjId(u32::MAX), &mut cached));
            vm.profile.enabled = true;
            assert!(!vm.empty_mapped_new(plain, &mut cached));
            vm.profile.enabled = false;
            let mut tasks = vec![vm.task_count];
            for _ in 0..4 {
                vm.tick_start = std::time::Instant::now();
                vm.tick();
                tasks.push(vm.task_count);
            }
            let output = vm.log_sink.take().unwrap().into_inner();
            assert_eq!(
                output,
                ["area", "start 2 /area/active", "start 4 /area/plain",
                 "marker 2 /turf/active/child", "world", "awake 2 /area/active"]
            );
            (tasks, output, plain, inherited)
        };
        for compiled in [true, false] {
            assert_eq!(run(compiled, false), run(compiled, true));
        }
    }

    #[test]
    fn smaller_world_deletes_the_cut_off_tiles_and_their_contents() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 4
    maxy = 2
    maxz = 1
/var/obj/o/saved
/turf/Del()
    world.log << "turf [x],[y] of [world.maxx]"
    ..()
/obj/o/Del()
    world.log << "[name] [isnull(loc)] [length(contents)]"
    if(name == "broken")
        saved.loc = locate(1, 1, 1)
        CRASH("bang")
    ..()
/proc/put(where, name)
    var/obj/o/O = new(where)
    O.name = name
    return O
/world/New()
    var/turf/edge = locate(4, 1, 1)
    var/obj/bag = put(edge, "bag")
    put(put(bag, "box"), "coin")
    put(edge, "broken")
    saved = put(edge, "saved")
    world.maxx = 3
    world.log << "[world.maxx] [isnull(edge)] [isnull(bag)] [saved.x] [isnull(locate(4, 1, 1))] [length(block(1, 1, 1, 9, 9, 1))]"
    world.maxx = 4
    world.log << "[locate(4, 2, 1)]"
"#).unwrap();
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.gc_verify_override = Some((1, true));
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            let output = vm.log_sink.take().unwrap().into_inner();
            let output: Vec<&str> = output.iter().map(String::as_str).filter(|l| !l.starts_with("  ") && !l.starts_with("proc") && !l.contains("()")).collect();
            assert_eq!(
                output,
                ["turf 4,1 of 4", "bag 1 1", "box 1 1", "coin 1 0", "broken 1 0", "runtime error: bang", "turf 4,2 of 4",
                 "3 1 1 1 1 6", "The turf"],
                "compiled {compiled}"
            );
        }
    }
}
