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

struct NormalizedRow {
    z0: i32,
    y: i32,
    x0: i32,
    keys: String,
}

struct CachedMap {
    dict: HashMap<String, Vec<Prefab>>,
    rows: Vec<NormalizedRow>,
    keylen: usize,
    max_z: i32,
    #[cfg(test)]
    block_count: usize,
}

#[derive(Clone, Copy)]
struct RowSpan {
    z0: i32,
    y: i32,
    x0: i32,
    block: u32,
    row: u32,
}

impl CachedMap {
    /// Buckets and normalizes DMM block rows into bottom-up `(z0, y, x0)` order
    /// once per parse (reused across `MAPS` standby cache hits). On TGM maps
    /// (one block per X column), contiguous single-tile strips in the same
    /// `(z0, y)` row coalesce into one contiguous row string, eliminating both
    /// repeated reallocations and per-boot O(N log N) sorting.
    fn from_dmm(dmm: Dmm) -> Self {
        let Dmm { dict, mut blocks, keylen } = dmm;
        #[cfg(test)]
        let block_count = blocks.len();
        let keylen_nz = keylen.max(1);
        let total_rows: usize = blocks.iter().map(|(_, b)| b.len()).sum();
        let mut max_z = 0i32;
        let mut max_y = 0i32;
        for &((_, y0, z0), ref block) in &blocks {
            max_z = max_z.max(z0);
            if !block.is_empty() {
                max_y = max_y.max(y0 + block.len() as i32 - 1);
            }
        }

        let mut rows = Vec::new();
        let dense_buckets = if max_z >= 1 && max_y >= 1 {
            (max_z as u64).checked_mul(max_y as u64).filter(|&n| n <= 1_048_576)
        } else {
            None
        };

        if let Some(num_buckets_u64) = dense_buckets {
            let num_buckets = num_buckets_u64 as usize;
            let stride = max_y as usize;
            let mut counts = vec![0u32; num_buckets];
            for &((_, y0, z0), ref block) in &blocks {
                let base = (z0 - 1) as usize * stride + (y0 - 1) as usize;
                for r in 0..block.len() {
                    counts[base + r] += 1;
                }
            }
            let mut offsets = Vec::with_capacity(num_buckets + 1);
            let mut acc = 0usize;
            for &c in &counts {
                offsets.push(acc);
                acc += c as usize;
            }
            offsets.push(acc);
            let mut cursor = offsets[..num_buckets].to_vec();
            let mut ordered = vec![
                RowSpan { z0: 0, y: 0, x0: 0, block: 0, row: 0 };
                total_rows
            ];
            for (bi, &((x0, y0, z0), ref block)) in blocks.iter().enumerate() {
                let h = block.len();
                let base = (z0 - 1) as usize * stride + (y0 - 1) as usize;
                for r in 0..h {
                    let b = base + r;
                    let dst = cursor[b];
                    cursor[b] = dst + 1;
                    // DMM blocks list rows from top to bottom; BYOND builds from bottom up.
                    ordered[dst] = RowSpan {
                        z0,
                        y: y0 + r as i32,
                        x0,
                        block: bi as u32,
                        row: (h - 1 - r) as u32,
                    };
                }
            }
            rows.reserve(num_buckets.min(total_rows));
            for b in 0..num_buckets {
                let slice = &mut ordered[offsets[b]..offsets[b + 1]];
                if slice.is_empty() {
                    continue;
                }
                if slice.len() > 1 && !slice.is_sorted_by_key(|s| s.x0) {
                    slice.sort_by_key(|s| s.x0);
                }
                Self::coalesce_bucket(slice, &mut blocks, keylen_nz, &mut rows);
            }
        } else {
            let mut ordered = Vec::with_capacity(total_rows);
            for (bi, &((x0, y0, z0), ref block)) in blocks.iter().enumerate() {
                let h = block.len();
                for r in 0..h {
                    ordered.push(RowSpan {
                        z0,
                        y: y0 + r as i32,
                        x0,
                        block: bi as u32,
                        row: (h - 1 - r) as u32,
                    });
                }
            }
            ordered.sort_by_key(|s| (s.z0, s.y, s.x0));
            let mut start = 0usize;
            while start < ordered.len() {
                let (z0, y) = (ordered[start].z0, ordered[start].y);
                let mut end = start + 1;
                while end < ordered.len() && ordered[end].z0 == z0 && ordered[end].y == y {
                    end += 1;
                }
                Self::coalesce_bucket(&ordered[start..end], &mut blocks, keylen_nz, &mut rows);
                start = end;
            }
        }

        Self {
            dict,
            rows,
            keylen,
            max_z,
            #[cfg(test)]
            block_count,
        }
    }

    fn coalesce_bucket(
        bucket: &[RowSpan],
        blocks: &mut [((i32, i32, i32), Vec<String>)],
        keylen: usize,
        out: &mut Vec<NormalizedRow>,
    ) {
        let mut run_start = 0usize;
        while run_start < bucket.len() {
            let first = bucket[run_start];
            let first_len = blocks[first.block as usize].1[first.row as usize].len();
            let mut run_end_x = i64::from(first.x0) + (first_len / keylen) as i64;
            let mut run_bytes = first_len;
            let mut run_end = run_start + 1;
            while run_end < bucket.len() {
                let next = bucket[run_end];
                if i64::from(next.x0) != run_end_x {
                    break;
                }
                let next_len = blocks[next.block as usize].1[next.row as usize].len();
                run_end_x += (next_len / keylen) as i64;
                run_bytes += next_len;
                run_end += 1;
            }
            let keys = if run_end - run_start == 1 {
                std::mem::take(&mut blocks[first.block as usize].1[first.row as usize])
            } else {
                let mut merged = String::with_capacity(run_bytes);
                for s in &bucket[run_start..run_end] {
                    let piece = std::mem::take(&mut blocks[s.block as usize].1[s.row as usize]);
                    merged.push_str(&piece);
                }
                merged
            };
            out.push(NormalizedRow {
                z0: first.z0,
                y: first.y,
                x0: first.x0,
                keys,
            });
            run_start = run_end;
        }
    }
}

fn read_map(path: &Path, strict: bool) -> anyhow::Result<std::sync::Arc<CachedMap>> {
    use std::sync::{Arc, LazyLock, Mutex};
    type Maps = HashMap<(PathBuf, bool), (dm::dependencies::FileStamp, Arc<CachedMap>)>;
    static MAPS: LazyLock<Mutex<Maps>> = LazyLock::new(Default::default);
    let path = std::path::absolute(path)?;
    crate::standby::opened(&path);
    let stamp = crate::standby::stamp(&path);
    let key = (path.clone(), strict);
    if let Some((_, map)) = MAPS.lock().unwrap().get(&key).filter(|(s, _)| Some(*s) == stamp) {
        return Ok(map.clone());
    }
    let bytes = std::fs::read(&path)?;
    let text = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => e.into_bytes().into_iter().map(char::from).collect(),
    };
    let map = Arc::new(CachedMap::from_dmm(parse_dmm(&text, strict)?));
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
        levels = levels.checked_add(map.max_z).context("combined DMM z overflow")?;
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

/// Merges or sorts `(key, id)` pairs into `out_ids` in O(N) when `entries`
/// consists of 1 or 2 sorted runs (normal world growth / startup fill),
/// falling back to stable `sort_by_key` only if there are 3+ runs.
/// Returns `false` if `entries` is already sorted (leaving `out_ids` untouched).
fn merge_sorted_turf_runs(entries: &mut [((i32, i32, i32), ObjId)], out_ids: &mut Vec<ObjId>) -> bool {
    let n = entries.len();
    if n <= 1 {
        return false;
    }
    let mut split = 0usize;
    for i in 1..n {
        if entries[i].0 < entries[i - 1].0 {
            split = i;
            break;
        }
    }
    if split == 0 {
        return false;
    }
    let run2_sorted = entries[split..].windows(2).all(|w| w[0].0 <= w[1].0);
    out_ids.clear();
    out_ids.reserve(n);
    if run2_sorted {
        let (left, right) = entries.split_at(split);
        let (mut i, mut j) = (0usize, 0usize);
        while i < left.len() && j < right.len() {
            if left[i].0 <= right[j].0 {
                out_ids.push(left[i].1);
                i += 1;
            } else {
                out_ids.push(right[j].1);
                j += 1;
            }
        }
        out_ids.extend(left[i..].iter().map(|&(_, id)| id));
        out_ids.extend(right[j..].iter().map(|&(_, id)| id));
    } else {
        entries.sort_by_key(|&(k, _)| k);
        out_ids.extend(entries.iter().map(|&(_, id)| id));
    }
    true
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
            if crate::standby::standby_cancelled() {
                vm.map_preinit = false;
                return Ok(Value::Null);
            }
            // A world bigger than its maps (or without one), or with sparse/mismatched
            // map blocks, fills every missing tile with world.turf in world.area before
            // statics/globals and New() so all startup turfs construct in reverse (z, y, x) order.
            let size = |vm: &Vm, k: Sym| match vm.obj(vm.world).and_then(|w| w.vars.get_sym(k)) {
                Some(Value::Num(n)) => (*n as i32).max(0),
                _ => 0,
            };
            let (wx, wy, mut wz) = (size(vm, sym::MAXX), size(vm, sym::MAXY), size(vm, sym::MAXZ));
            if wx > 0 && wy > 0 && wz == 0 {
                wz = 1;
            }
            vm.fill_startup_tiles(wx, wy, wz, &mut pending);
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
            // BYOND calls New() on turfs from the last tile back to 1,1,1, then on movables in tile order.
            for (step, id) in pending.areas.into_iter().chain(pending.turfs.into_iter().rev()).enumerate() {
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

    fn load_map(&mut self, path: &Path, dmm: std::sync::Arc<CachedMap>, pending: &mut PendingMap) -> anyhow::Result<()> {
        let z_base = self.maxz;
        dmm.max_z.checked_add(z_base).context("combined DMM z overflow")?;
        let mut modified_areas = HashMap::default();
        let mut unknown = std::collections::BTreeSet::new();
        // Resolve each used dictionary entry once, in first-use order. Only
        // share the literal source: DM lists and objects must stay per-cell.
        let mut templates = HashMap::default();
        let mut had_overlap = false;
        let mut overlapped_areas = crate::fast::HashSet::default();
        let keylen = dmm.keylen.max(1);
        for (step, row) in dmm.rows.iter().enumerate() {
            if (step & 15) == 0 && crate::standby::standby_cancelled() {
                return Ok(());
            }
            let z = row.z0 + z_base;
            let y = row.y;
            let x0 = row.x0;
            for c in 0..row.keys.len() / keylen {
                let key = &row.keys[c * dmm.keylen..(c + 1) * dmm.keylen];
                let x = x0 + c as i32;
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
                let prev = self.grid.get(&(x, y, z)).copied();
                let t = self.instantiate(tty).map_err(|e| anyhow::anyhow!(e.msg))?;
                self.apply_map_vars(t, &tp.vars);
                self.obj_mut(t).unwrap().xyz = (x, y, z);
                if let Some(old_t) = prev {
                    had_overlap = true;
                    // Cleanly remove the superseded turf so non-strict overlapping
                    // DMM blocks never leak duplicate turfs into world or area.contents.
                    self.destroy_without_del(old_t);
                    if let Some(pos) = pending.turfs.iter().rposition(|&id| id == old_t) {
                        pending.turfs[pos] = t;
                    } else {
                        pending.turfs.push(t);
                    }
                    for (_, _, mt) in pending.movables.iter_mut().rev() {
                        if *mt == old_t {
                            *mt = t;
                        }
                    }
                    if let Some(aid) = area_id {
                        overlapped_areas.insert(aid);
                    }
                } else {
                    pending.turfs.push(t);
                }
                self.grid.insert((x, y, z), t);
                self.relocate(t, area_id);
                for (ty, vars) in &cell.movables {
                    pending.movables.push((*ty, vars.clone(), t));
                }
            }
        }
        if had_overlap {
            let mut out_ids = Vec::new();
            let mut out_ranks = Vec::new();
            self.sort_world_turfs(&mut out_ids, &mut out_ranks);
            for aid in overlapped_areas {
                self.sort_area_turfs(aid, &mut out_ids, &mut out_ranks);
            }
        }
        if !unknown.is_empty() {
            eprintln!("[map] {} unknown types skipped: {:?}", unknown.len(), unknown);
        }
        eprintln!("[map] {} loaded: {}x{}x{}", path.display(), self.maxx, self.maxy, self.maxz);
        self.opacity_rev = self.opacity_rev.wrapping_add(1);
        Ok(())
    }

    /// Populates any unmapped cells in `1..=target_x, 1..=target_y, 1..=target_z`
    /// during startup (compiled `world.maxx/maxy/maxz`, sparse DMM holes, or
    /// mismatched-size multi-DMM includes), merging them into `world_by_kind[Turf]`,
    /// `default_area.contents`, and `pending.turfs` in unified `(z, y, x)` order.
    fn fill_startup_tiles(&mut self, wx: i32, wy: i32, wz: i32, pending: &mut PendingMap) {
        let target_x = self.maxx.max(wx);
        let target_y = self.maxy.max(wy);
        let target_z = self.maxz.max(wz);
        self.maxx = target_x;
        self.maxy = target_y;
        self.maxz = target_z;
        let expected = (target_x as u64)
            .saturating_mul(target_y as u64)
            .saturating_mul(target_z as u64);
        // Complete maps with no larger compiled world dimensions take O(1).
        if expected == 0 || pending.turfs.len() as u64 == expected {
            return;
        }
        let turf_ty = self.world_turf_type();
        let had_mapped = !pending.turfs.is_empty();
        let mut area: Option<ObjId> = None;
        let mut area_resolved = false;
        let mut turfs_added = false;
        let mut step = 0usize;
        'tiles: for z in 1..=target_z {
            for y in 1..=target_y {
                for x in 1..=target_x {
                    if self.grid.get(&(x, y, z)).is_some() {
                        continue;
                    }
                    if (step & 255) == 0 && crate::standby::standby_cancelled() {
                        return;
                    }
                    step += 1;
                    if !area_resolved {
                        area_resolved = true;
                        let area_count = self.areas.len();
                        area = self.default_area();
                        if self.areas.len() != area_count {
                            if let Some(a) = area {
                                pending.areas.push(a);
                            }
                        }
                    }
                    let t = match self.instantiate(turf_ty) {
                        Ok(t) => t,
                        Err(e) => {
                            self.report(&e);
                            break 'tiles;
                        }
                    };
                    self.obj_mut(t).unwrap().xyz = (x, y, z);
                    self.grid.insert((x, y, z), t);
                    self.relocate(t, area);
                    pending.turfs.push(t);
                    turfs_added = true;
                }
            }
        }
        if turfs_added {
            if had_mapped {
                self.sort_tiles(area);
                let mut entries: Vec<((i32, i32, i32), ObjId)> = Vec::with_capacity(pending.turfs.len());
                for &id in &pending.turfs {
                    let key = self.obj(id)
                        .filter(|o| o.kind == Kind::Turf)
                        .map_or((i32::MAX, i32::MAX, i32::MAX), |o| (o.xyz.2, o.xyz.1, o.xyz.0));
                    entries.push((key, id));
                }
                let mut merged = Vec::new();
                if merge_sorted_turf_runs(&mut entries, &mut merged) {
                    pending.turfs = merged;
                }
            }
            self.opacity_rev = self.opacity_rev.wrapping_add(1).max(1);
            if !self.non_default_bounds.is_empty() {
                let bound_candidates: Vec<ObjId> = self.non_default_bounds.iter().copied().collect();
                for id in bound_candidates {
                    self.sync_bounds_locs(id);
                }
            }
        }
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
        let (is_atom, is_atom_or_img) = self.obj(id).map_or((false, false), |o| {
            let atom = o.kind.is_atom();
            (atom, atom || self.has_type_flag(o.ty, crate::interp::tflags::IMAGE))
        });
        for (k, raw) in vars {
            match literal_value(self, raw) {
                Some(v) => {
                    let sym = self.intern(k.as_str());
                    if sym == sym::DIR && is_atom_or_img {
                        let dir = v.as_num().unwrap_or_default() as u8;
                        let same = self.obj(id).is_some_and(|o| {
                            matches!(o.vars.get_sym(sym), Some(Value::Num(n)) if *n == f32::from(dir))
                        });
                        if is_atom && (dir == 0 || same) {
                            continue;
                        }
                        self.obj_mut(id).unwrap().dir_mode.set_overridden(dir != 0);
                        self.gc_assign_own_sym(id, sym, Value::Num(f32::from(dir)));
                        continue;
                    }
                    let v = if sym == sym::TRANSFORM && is_atom_or_img {
                        self.stored_transform(v).unwrap_or(Value::Null)
                    } else {
                        self.stored_var(id, sym, v)
                    };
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
            Some(Value::Path(p)) if self.kind_of_type(*p) == Kind::Area => *p,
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
        let cur = match which {
            "maxx" => self.maxx,
            "maxy" => self.maxy,
            _ => self.maxz,
        };
        if self.resizing_world {
            if n == cur {
                return Ok(());
            }
            return err("cannot resize world while shrinking");
        }
        self.cut_tiles(which, n);
        let mut created = Vec::new();
        let grown = self.grow_world(which, n, &mut created);
        self.new_tiles(created)?;
        grown
    }

    /// Adds the new tiles to `created`, a new default area first. They still need New(), also after an error.
    fn grow_world(&mut self, which: &str, n: i32, created: &mut Vec<ObjId>) -> RtResult<()> {
        let (old_x, old_y, old_z) = (self.maxx, self.maxy, self.maxz);
        match which {
            "maxx" => self.maxx = n,
            "maxy" => self.maxy = n,
            _ => self.maxz = n,
        }
        if self.maxx <= 0 || self.maxy <= 0 || self.maxz <= 0
            || (self.maxx <= old_x && self.maxy <= old_y && self.maxz <= old_z)
        {
            return Ok(());
        }
        let (x_start, y_start, z_start) = match which {
            "maxx" => (old_x.max(0) + 1, 1, 1),
            "maxy" => (1, old_y.max(0) + 1, 1),
            _ => (1, 1, old_z.max(0) + 1),
        };
        let turf_ty = self.world_turf_type();
        let mut area: Option<ObjId> = None;
        let mut area_resolved = false;
        let mut turfs_added = false;
        let mut grown = Ok(());
        'tiles: for z in z_start..=self.maxz {
            for y in y_start..=self.maxy {
                for x in x_start..=self.maxx {
                    if self.grid.get(&(x, y, z)).is_some() {
                        continue;
                    }
                    if !area_resolved {
                        area_resolved = true;
                        let area_count = self.areas.len();
                        area = self.default_area();
                        if self.areas.len() != area_count {
                            created.extend(area);
                        }
                    }
                    let t = match self.instantiate(turf_ty) {
                        Ok(t) => t,
                        Err(e) => {
                            grown = Err(e);
                            break 'tiles;
                        }
                    };
                    self.obj_mut(t).unwrap().xyz = (x, y, z);
                    self.grid.insert((x, y, z), t);
                    self.relocate(t, area);
                    created.push(t);
                    turfs_added = true;
                }
            }
        }
        if turfs_added {
            // Tiles of a new z level already come last.
            if which != "maxz" {
                self.sort_tiles(area);
            }
            self.opacity_rev = self.opacity_rev.wrapping_add(1).max(1);
            if !self.non_default_bounds.is_empty() {
                let bound_candidates: Vec<ObjId> = self.non_default_bounds.iter().copied().collect();
                for id in bound_candidates {
                    self.sync_bounds_locs(id);
                }
            }
        }
        grown
    }

    #[inline]
    fn area_contents_rank(&self, holder: ObjId, id: ObjId) -> u8 {
        let Some(o) = self.obj(id) else { return 3 };
        if o.loc != Some(holder) {
            return 3;
        }
        match o.kind {
            Kind::Turf => 0,
            Kind::Obj | Kind::Movable => 1,
            Kind::Mob => 2,
            _ => 3,
        }
    }

    fn sort_world_turfs(&mut self, out_ids: &mut Vec<ObjId>, out_ranks: &mut Vec<u8>) {
        let listed = &self.world_by_kind[Kind::Turf as usize];
        let n = listed.len();
        if n <= 1 {
            return;
        }
        let mut entries: Vec<((i32, i32, i32), ObjId)> = Vec::with_capacity(n);
        for id in listed.iter() {
            let key = self.obj(id)
                .filter(|o| o.kind == Kind::Turf)
                .map_or((i32::MAX, i32::MAX, i32::MAX), |o| (o.xyz.2, o.xyz.1, o.xyz.0));
            entries.push((key, id));
        }
        if merge_sorted_turf_runs(&mut entries, out_ids) {
            out_ranks.clear();
            out_ranks.resize(out_ids.len(), 3);
            self.world_by_kind[Kind::Turf as usize].rebuild_ranked(out_ids, out_ranks);
        }
    }

    fn sort_area_turfs(&mut self, area: ObjId, out_ids: &mut Vec<ObjId>, out_ranks: &mut Vec<u8>) {
        let Some(ao) = self.obj(area) else { return };
        let total = ao.contents.len();
        if total == 0 {
            return;
        }
        let was_ranked = ao.contents.is_ranked();
        let mut turfs: Vec<((i32, i32, i32), ObjId)> = Vec::with_capacity(total);
        let mut non_turfs: Vec<(ObjId, u8)> = Vec::new();
        let mut non_turfs_need_rank_sort = false;
        let mut max_non_turf_rank = 0u8;
        for id in ao.contents.iter() {
            let rank = self.area_contents_rank(area, id);
            if rank == 0 {
                let key = self.obj(id)
                    .map_or((i32::MAX, i32::MAX, i32::MAX), |o| (o.xyz.2, o.xyz.1, o.xyz.0));
                turfs.push((key, id));
            } else {
                if rank < max_non_turf_rank {
                    non_turfs_need_rank_sort = true;
                } else {
                    max_non_turf_rank = rank;
                }
                non_turfs.push((id, rank));
            }
        }
        let turfs_changed = merge_sorted_turf_runs(&mut turfs, out_ids);
        if !turfs_changed && was_ranked {
            return;
        }
        if !turfs_changed {
            out_ids.clear();
            out_ids.reserve(total);
            out_ids.extend(turfs.iter().map(|&(_, id)| id));
        } else {
            out_ids.reserve(non_turfs.len());
        }
        out_ranks.clear();
        out_ranks.reserve(out_ids.len() + non_turfs.len());
        out_ranks.resize(out_ids.len(), 0);
        if non_turfs_need_rank_sort {
            non_turfs.sort_by_key(|&(_, r)| r);
        }
        for (id, rank) in non_turfs {
            out_ids.push(id);
            out_ranks.push(rank);
        }
        if let Some(ao) = self.obj_mut(area) {
            ao.contents.rebuild_ranked(out_ids, out_ranks);
        }
    }

    /// Turfs are always listed in tile order, also after new ones appear between them.
    /// Uses an O(N) 2-way merge and preserves 4-rank `ObjContents` on `area.contents`.
    fn sort_tiles(&mut self, area: Option<ObjId>) {
        let mut out_ids = Vec::new();
        let mut out_ranks = Vec::new();
        self.sort_world_turfs(&mut out_ids, &mut out_ranks);
        if let Some(area) = area {
            self.sort_area_turfs(area, &mut out_ids, &mut out_ranks);
        }
    }

    fn new_tiles(&mut self, created: Vec<ObjId>) -> RtResult<()> {
        let new_sym = self.intern("New");
        for t in created {
            let Some(kind) = self.obj(t).map(|o| o.kind) else {
                continue;
            };
            // BYOND passes no arguments to /area/New() and passes src to /turf/New()
            // when creating tiles via runtime world.maxx/maxy/maxz growth.
            let arg = (kind == Kind::Turf).then_some(Value::Ref(t));
            self.call_proc_pos(Value::Ref(t), new_sym, "New", arg.as_slice(), Value::Null)?;
        }
        Ok(())
    }

    fn cut_tiles(&mut self, which: &str, n: i32) {
        let first = n.saturating_add(1);
        let (x0, y0, z0) = match which {
            "maxx" => (first, 1, 1),
            "maxy" => (1, first, 1),
            _ => (1, 1, first),
        };
        let (maxx, maxy, maxz) = (self.maxx, self.maxy, self.maxz);
        if x0 > maxx || y0 > maxy || z0 > maxz {
            return;
        }
        let mut cut = Vec::new();
        for z in z0..=maxz {
            for y in y0..=maxy {
                for x in x0..=maxx {
                    let pos = (x, y, z);
                    if let Some(&turf) = self.grid.get(&pos) {
                        cut.push((pos, turf));
                    }
                }
            }
        }
        if cut.is_empty() {
            if which == "maxz" {
                self.grid.truncate_z(n);
            }
            return;
        }

        // RAII guard guarantees re-entrancy state is restored even on unwind.
        struct ShrinkGuard(*mut Vm);
        impl Drop for ShrinkGuard {
            fn drop(&mut self) {
                let vm = unsafe { &mut *self.0 };
                vm.resizing_world = false;
            }
        }
        self.resizing_world = true;
        let _guard = ShrinkGuard(self);

        // Phase 1: keep all cut turfs live in `grid`, `objs`, and `area.contents`
        // while running each turf's `Del()` and draining its owned contents one by one.
        let _roots = crate::gc::TemporaryRoots::new(self);
        for &(_, turf) in &cut {
            self.gc_push_id_root(turf);
        }
        for &(_, turf) in &cut {
            self.cut_tile(turf);
        }

        // Phase 2: remove every cut turf from `grid`, detach any remaining contents
        // (such as objects moved onto already-cut turfs) to null, and destroy the turfs.
        for &(pos, turf) in &cut {
            self.grid.remove(pos);
            if self.obj(turf).is_some() {
                let _detached = self.destroy_without_del(turf);
            }
        }
        if which == "maxz" {
            self.grid.truncate_z(n);
        }
        self.opacity_rev = self.opacity_rev.wrapping_add(1).max(1);
    }

    /// Runs `Del()` on a cut turf while keeping it placed, then drains its owned
    /// movables one by one so siblings remain observable and rescuable until their turn.
    fn cut_tile(&mut self, turf: ObjId) {
        if self.obj(turf).is_none_or(|o| o.kind != Kind::Turf) {
            return;
        }
        self.run_shrink_del_task(turf, false);
        self.drain_shrink_contents(turf);
    }

    /// Runs a single shrink `Del()` inside an isolated task so `sleep()` detaches
    /// instead of suspending `resize_world` mid-cut, and any uncaught error (including
    /// `MAX_DEPTH`) is reported without aborting the remaining tiles.
    fn run_shrink_del_task(&mut self, id: ObjId, track_movable: bool) {
        if track_movable {
            self.shrink_survived.remove(&id);
            self.shrink_deleting.insert(id);
        }
        let res = self.run_task(move |vm| {
            let r = vm.call_proc(Value::Ref(id), "Del", Vec::new(), Value::Null);
            if track_movable && vm.shrink_deleting.remove(&id) && vm.obj(id).is_some() {
                // Movable's `Del()` returned or errored without reaching base `..()`:
                // BYOND leaves it alive in nullspace without re-running `Del()` via GC.
                vm.shrink_survived.insert(id);
            }
            r
        });
        if let Some(Err(e)) = res {
            if let Some(ty) = self.obj(id).map(|o| o.ty) {
                self.runtime_error(&e, ty, "Del", &Value::Ref(id), &Value::Null);
            } else {
                self.report(&e);
            }
        }
    }

    /// Drains `parent`'s owned contents (`o.loc == Some(parent)`) one item at a time.
    fn drain_shrink_contents(&mut self, parent: ObjId) {
        let mut seen = crate::fast::HashSet::default();
        loop {
            let next = self.obj(parent).and_then(|o| {
                o.contents
                    .iter()
                    .find(|&c| !seen.contains(&c) && self.obj(c).and_then(|co| co.loc) == Some(parent))
            });
            let Some(child) = next else { break };
            seen.insert(child);
            self.shrink_delete_movable(child);
        }
    }

    /// Detaches a single movable from its container to null and runs its shrink `Del()`.
    fn shrink_delete_movable(&mut self, id: ObjId) {
        if self.obj(id).is_none() {
            return;
        }
        let _roots = crate::gc::TemporaryRoots::new(self);
        self.gc_push_id_root(id);
        self.relocate(id, None);
        self.run_shrink_del_task(id, true);
    }

    /// Called from base `Del()` (`..()`) for a movable undergoing map shrink:
    /// drains its owned contents one by one while keeping `id` alive, then destroys `id`.
    pub(crate) fn shrink_finish_movable(&mut self, id: ObjId) {
        if self.obj(id).is_none() {
            return;
        }
        let _roots = crate::gc::TemporaryRoots::new(self);
        self.gc_push_id_root(id);
        self.drain_shrink_contents(id);
        if self.obj(id).is_some() {
            let _detached = self.destroy_without_del(id);
        }
    }

    pub(crate) fn world_turf_type(&self) -> NodeIndex {
        match self.obj(self.world).and_then(|w| w.vars.get_sym(sym::TURF)) {
            Some(Value::Path(p)) if self.kind_of_type(*p) == Kind::Turf => *p,
            _ => self.find_type("/turf").unwrap(),
        }
    }

    /// False for a turf made without a location.
    pub(crate) fn is_placed_turf(&self, id: ObjId) -> bool {
        self.obj(id).is_some_and(|o| o.kind == Kind::Turf && self.grid.get(&o.xyz) == Some(&id))
    }

    /// `new /turf/x(old)`: the freshly built turf moves into the old turf's
    /// slot, keeping its id, location, area, contents, vis_contents and vis_locs.
    pub fn replace_turf(&mut self, old: ObjId, fresh: ObjId) {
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
        new_obj.xyz = old_obj.xyz;
        new_obj.loc = old_obj.loc;
        new_obj.contents = old_obj.contents;
        new_obj.has_vis_locs = self.vis_locs_lists.contains_key(&old)
            || self.vis_image_holders.contains_key(&old);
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
        self.mark_replay_dirty(old);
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
                ["area", "start 4 /area/plain", "start 2 /area/active",
                 "marker 2 /turf/active/child", "world", "awake 2 /area/active"]
            );
            (tasks, output, plain, inherited)
        };
        for compiled in [true, false] {
            assert_eq!(run(compiled, false), run(compiled, true));
        }
    }

    #[test]
    fn tiles_are_listed_from_the_bottom_row_and_constructed_from_the_last_one() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        let map = dir.path().join("world.dmm");
        std::fs::write(&dme, r#"
/var/order = ""
/proc/show()
    world.log << order
    order = ""
/turf/New()
    order += "[x],[y] "
/obj/o/New()
    order += "o[x],[y] "
/area/New()
    order += "[type] "
/area/a
/area/b
/world/New()
    show()
    world.maxx = 3
    show()
    for(var/turf/T in world)
        order += "[T.x],[T.y] "
    show()
"#).unwrap();
        // The second level is split into one block per column, the right one first.
        std::fs::write(&map, r#"
"a" = (/obj/o,/turf,/area/a)
"b" = (/obj/o,/turf,/area/b)
(1,1,1) = {"
ab
ba
"}
(2,1,2) = {"
a
b
"}
(1,1,2) = {"
b
a
"}
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.headless = true;
        vm.log_sink = Some(Default::default());
        vm.boot(&[map]).unwrap();
        assert_eq!(vm.log_sink.take().unwrap().into_inner(), [
            "/area/b /area/a 2,2 1,2 2,1 1,1 2,2 1,2 2,1 1,1 o1,1 o2,1 o1,2 o2,2 o1,1 o2,1 o1,2 o2,2 ",
            "/area 3,1 3,2 3,1 3,2 ",
            "1,1 2,1 3,1 1,2 2,2 3,2 1,1 2,1 3,1 1,2 2,2 3,2 ",
        ]);
    }

    #[test]
    fn tiles_made_before_a_failing_one_are_constructed() {
        for (left, boot, grown) in [(0, "/area ", ""), (3, "/area 1,2 2,1 1,1 ", ""), (5, "/area 2,2 1,2 2,1 1,1 ", "3,1 ")] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("world.dme");
            std::fs::write(&dme, format!(r#"
/world
    maxx = 2
    maxy = 2
/var/left = {left}
/var/order = ""
/turf/var/n = 1 / max(left--, 0)
/turf/New()
    order += "[x],[y] "
/area/New()
    order += "[type] "
/world/New()
    world.log << order
    order = ""
    try
        world.maxx = 3
    catch
        order += ""
    world.log << order
"#)).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            assert_eq!(vm.log_sink.take().unwrap().into_inner(), [boot, grown], "left = {left}");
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

    #[test]
    fn shrink_guards_reentrant_resize_handles_max_depth_and_truncates_z() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 5
    maxy = 2
    maxz = 3
/var/mode = ""
/var/obj/o/crash_obj
/var/obj/o/crash_child
/var/obj/o/throw_obj
/var/obj/o/throw_child
/turf/Del()
    if(mode == "grow" && x == 4 && y == 1 && z == 1)
        world.maxx = 6
    if(mode == "shrink" && x == 4 && y == 1 && z == 1)
        world.maxx = 2
    ..()
/obj/o/Del()
    if(name == "crash_obj")
        CRASH("boom")
    if(name == "throw_obj")
        throw "thrown"
    ..()
/world/New()
    crash_obj = new /obj/o(locate(5, 1, 1))
    crash_obj.name = "crash_obj"
    crash_child = new /obj/o(crash_obj)
    crash_child.name = "crash_child"
    throw_obj = new /obj/o(locate(5, 2, 1))
    throw_obj.name = "throw_obj"
    throw_child = new /obj/o(throw_obj)
    throw_child.name = "throw_child"
"#).unwrap();
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.gc_verify_override = Some((1, true));
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();

            // 1. Re-entrant grow attempt inside turf/Del() must not orphan turfs at x=6.
            let mode_sym = vm.intern("mode");
            vm.set_var_sym(&Value::Global, mode_sym, Value::str("grow")).unwrap();
            vm.resize_world("maxx", 3).unwrap();
            assert_eq!(vm.maxx, 3);
            assert!(vm.grid.get(&(4, 1, 1)).is_none());
            assert!(vm.grid.get(&(5, 1, 1)).is_none());
            assert!(vm.grid.get(&(6, 1, 1)).is_none());
            assert!(vm.opacity_rev >= 1);

            // Movables whose Del() crashed or threw before ..() survive in nullspace with contents intact.
            let c_sym = vm.intern("crash_obj");
            let cc_sym = vm.intern("crash_child");
            let t_sym = vm.intern("throw_obj");
            let tc_sym = vm.intern("throw_child");
            let c_id = vm.get_global_sym(c_sym).unwrap().unwrap().as_ref().unwrap();
            let cc_id = vm.get_global_sym(cc_sym).unwrap().unwrap().as_ref().unwrap();
            let t_id = vm.get_global_sym(t_sym).unwrap().unwrap().as_ref().unwrap();
            let tc_id = vm.get_global_sym(tc_sym).unwrap().unwrap().as_ref().unwrap();
            assert_eq!(vm.obj(c_id).unwrap().loc, None);
            assert_eq!(vm.obj(cc_id).unwrap().loc, Some(c_id));
            assert_eq!(vm.obj(t_id).unwrap().loc, None);
            assert_eq!(vm.obj(tc_id).unwrap().loc, Some(t_id));

            // 2. Re-grow to 5, then re-entrant shrink attempt inside turf/Del() must not desync dims.
            vm.set_var_sym(&Value::Global, mode_sym, Value::str("")).unwrap();
            vm.resize_world("maxx", 5).unwrap();
            vm.set_var_sym(&Value::Global, mode_sym, Value::str("shrink")).unwrap();
            vm.resize_world("maxx", 3).unwrap();
            assert_eq!(vm.maxx, 3);
            assert!(vm.grid.get(&(3, 1, 1)).is_some());
            assert!(vm.grid.get(&(4, 1, 1)).is_none());

            // 3. MAX_DEPTH reached during cut_tiles must NOT abort the cut or skip dimension updates.
            vm.set_var_sym(&Value::Global, mode_sym, Value::str("")).unwrap();
            let saved_depth = vm.depth;
            vm.depth = 400;
            vm.resize_world("maxx", 2).unwrap();
            vm.depth = saved_depth;
            assert_eq!(vm.maxx, 2);
            assert!(vm.grid.get(&(3, 1, 1)).is_none());
            assert!(vm.grid.get(&(2, 1, 1)).is_some());

            // 4. Shrinking maxz truncates TurfGrid levels and clears cut Z-levels.
            vm.resize_world("maxz", 1).unwrap();
            assert_eq!(vm.maxz, 1);
            assert!(vm.grid.get(&(1, 1, 2)).is_none());
            assert!(vm.grid.get(&(1, 1, 3)).is_none());
            assert!(vm.grid.get(&(1, 1, 1)).is_some());
            assert!(vm.grid.first_matching(|id| vm.obj(id).is_some_and(|o| o.xyz.2 > 1)).is_none());
            assert!(vm.opacity_rev >= 1);
        }
    }

    #[test]
    fn read_map_decodes_latin1_dmm_bytes_without_error() {
        let dir = tempfile::tempdir().unwrap();
        let dmm = dir.path().join("legacy_latin1.dmm");
        let mut raw = b"\"a\" = (/turf{desc = \"don".to_vec();
        raw.push(0x92); // Windows-1252 apostrophe
        raw.extend_from_slice(b"t caf");
        raw.push(0xe9); // Latin-1 'e-acute'
        raw.extend_from_slice(b"\"},/area)\n\n(1,1,1) = {\"\na\n\"}\n");
        std::fs::write(&dmm, &raw).unwrap();
        let map = read_map(&dmm, true).expect("Latin-1 DMM should decode and parse cleanly");
        assert_eq!(map.block_count, 1);
        assert_eq!(map.rows.len(), 1);
        assert_eq!(map.dict["a"][0].vars[0].0, "desc");
        assert!(map.dict["a"][0].vars[0].1.contains('\u{00e9}'));
    }

    #[test]
    fn sort_tiles_preserves_four_rank_obj_contents_on_large_default_area() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 10
    maxy = 8
    maxz = 1
/turf/Enter(atom/movable/A)
    return 0
/obj/o
/mob/m
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let area = vm.default_area().unwrap();
        let obj_ty = vm.find_type("/obj/o").unwrap();
        let mob_ty = vm.find_type("/mob/m").unwrap();
        let o1 = vm.create(obj_ty, vec![(None, Value::Ref(area))], Value::Null).unwrap();
        let m1 = vm.create(mob_ty, vec![(None, Value::Ref(area))], Value::Null).unwrap();
        let o2 = vm.create(obj_ty, vec![(None, Value::Ref(area))], Value::Null).unwrap();

        assert!(vm.obj(area).unwrap().contents.is_ranked());
        // Grow maxx and maxy across > 64 turfs (LargeContents) so sort_tiles merges rank-0 turfs.
        vm.resize_world("maxx", 12).unwrap();
        vm.resize_world("maxy", 10).unwrap();
        vm.resize_world("maxz", 2).unwrap();
        assert!(vm.obj(area).unwrap().contents.is_ranked());

        // Add another obj/mob after resize to ensure 4-rank insertion still works with zero downgrade.
        let o3 = vm.create(obj_ty, vec![(None, Value::Ref(area))], Value::Null).unwrap();
        let m2 = vm.create(mob_ty, vec![(None, Value::Ref(area))], Value::Null).unwrap();
        assert!(vm.obj(area).unwrap().contents.is_ranked());

        let items = vm.obj(area).unwrap().contents.to_vec();
        let expected_turf_count = 12 * 10 * 2;
        assert_eq!(items.len(), expected_turf_count + 5);
        let mut prev_key = (0, 0, 0);
        for &id in &items[..expected_turf_count] {
            let o = vm.obj(id).unwrap();
            assert_eq!(o.kind, Kind::Turf);
            let k = (o.xyz.2, o.xyz.1, o.xyz.0);
            assert!(k > prev_key, "turf out of order: {prev_key:?} -> {k:?}");
            prev_key = k;
        }
        assert_eq!(&items[expected_turf_count..], &[o1, o2, o3, m1, m2]);
    }

    #[test]
    fn grow_world_lazily_creates_default_area_only_when_turfs_are_created() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        let map = dir.path().join("custom.dmm");
        std::fs::write(&dme, r#"
/area/custom
/area/New()
    world.log << "ANew [type]([args.len])"
/turf/New()
    world.log << "TNew [x],[y],[z] argc=[args.len] is_src=[args.len ? (args[1] == src) : -1]"
"#).unwrap();
        std::fs::write(&map, r#"
"a" = (/turf,/area/custom)
(1,1,1) = {"
aaa
"}
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.headless = true;
        vm.log_sink = Some(Default::default());
        vm.boot(&[map]).unwrap();
        let area_ty = vm.find_type("/area").unwrap();
        assert!(!vm.areas.contains_key(&area_ty));

        // No-op resize must not instantiate /area, call /area/New(), or bump opacity_rev.
        let rev_before = vm.opacity_rev;
        vm.resize_world("maxx", 3).unwrap();
        assert!(!vm.areas.contains_key(&area_ty));
        assert_eq!(vm.opacity_rev, rev_before);

        // Shrink on a custom-area-only map must not instantiate /area or call /area/New().
        vm.resize_world("maxx", 2).unwrap();
        assert!(!vm.areas.contains_key(&area_ty));

        // Growing creates /area (0 args) and turf (1 arg == src).
        vm.resize_world("maxx", 3).unwrap();
        assert!(vm.areas.contains_key(&area_ty));
        let log = vm.log_sink.take().unwrap().into_inner();
        assert_eq!(log, [
            "ANew /area/custom(0)",
            "TNew 3,1,1 argc=0 is_src=-1",
            "TNew 2,1,1 argc=0 is_src=-1",
            "TNew 1,1,1 argc=0 is_src=-1",
            "ANew /area(0)",
            "TNew 3,1,1 argc=1 is_src=1",
        ]);

        // Zero-volume growth from 0x0x0 must not instantiate /area until all 3 axes > 0.
        let dme2 = dir.path().join("empty.dme");
        std::fs::write(&dme2, r#"
/area/New()
    world.log << "ANew [type] [world.maxx]x[world.maxy]x[world.maxz]([args.len])"
/turf/New()
    world.log << "TNew [x],[y],[z]([args.len]:[args.len ? (args[1] == src) : 0])"
/world/New()
    world.maxx = 2
    world.log << "after x"
    world.maxy = 1
    world.log << "after y"
    world.maxz = 1
    world.log << "after z"
"#).unwrap();
        let (ctx2, tree2, _) = crate::load(&dme2, false, None).unwrap();
        let mut vm2 = Vm::new(ctx2, tree2, dir.path().into(), Default::default());
        vm2.headless = true;
        vm2.log_sink = Some(Default::default());
        vm2.boot(&[]).unwrap();
        assert_eq!(vm2.log_sink.take().unwrap().into_inner(), [
            "after x",
            "after y",
            "ANew /area 2x1x1(0)",
            "TNew 1,1,1(1:1)",
            "TNew 2,1,1(1:1)",
            "after z",
        ]);
    }

    #[test]
    fn boot_fills_compiled_dims_sparse_holes_and_cleans_non_strict_overlaps() {
        let dir = tempfile::tempdir().unwrap();

        // 1. Compiled world larger than DMM: extra tiles construct in unified reverse (z,y,x)
        //    order with 0 args BEFORE mapped movables.
        let dme1 = dir.path().join("bigger.dme");
        let map1 = dir.path().join("small.dmm");
        std::fs::write(&dme1, r#"
/world
    maxx = 2
    maxy = 2
    maxz = 2
/area/a
/turf/t1
/obj/o
/var/list/ev = list()
/area/New()
    ev += "A:[type]([args.len])"
/turf/New()
    ev += "T:[x],[y],[z]([args.len])"
/obj/New()
    ev += "O:[x],[y],[z]"
/world/New()
    world.log << ev.Join(" ")
"#).unwrap();
        std::fs::write(&map1, r#"
"a" = (/obj/o,/turf/t1,/area/a)
(1,1,1) = {"
a
"}
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme1, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.headless = true;
        vm.gc_verify_override = Some((1, true));
        vm.log_sink = Some(Default::default());
        vm.boot(&[map1]).unwrap();
        assert_eq!(vm.log_sink.take().unwrap().into_inner(), [
            "A:/area/a(0) A:/area(0) T:2,2,2(0) T:1,2,2(0) T:2,1,2(0) T:1,1,2(0) T:2,2,1(0) T:1,2,1(0) T:2,1,1(0) T:1,1,1(0) O:1,1,1",
        ]);

        // 2. Sparse DMM hole + mismatched multi-DMM sizes fill every missing tile.
        let dme2 = dir.path().join("sparse.dme");
        let m1 = dir.path().join("m1.dmm");
        let m2 = dir.path().join("m2.dmm");
        std::fs::write(&dme2, r#"
/area/a
/area/b
/turf/t1
/turf/t2
/var/list/ev = list()
/turf/New()
    ev += "[type]@[x],[y],[z]([args.len])"
/world/New()
    world.log << ev.Join(" ")
    var/list/wt = list()
    for(var/turf/T in world)
        wt += "[T.type]@[T.x],[T.y],[T.z]"
    world.log << wt.Join(" ")
"#).unwrap();
        std::fs::write(&m1, r#"
"a" = (/turf/t1,/area/a)
(1,1,1) = {"
a
"}
(3,1,1) = {"
a
"}
"#).unwrap();
        std::fs::write(&m2, r#"
"b" = (/turf/t2,/area/b)
(1,1,1) = {"
bb
"}
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme2, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.headless = true;
        vm.gc_verify_override = Some((1, true));
        vm.log_sink = Some(Default::default());
        vm.boot(&[m1, m2]).unwrap();
        assert_eq!(vm.log_sink.take().unwrap().into_inner(), [
            "/turf@3,1,2(0) /turf/t2@2,1,2(0) /turf/t2@1,1,2(0) /turf/t1@3,1,1(0) /turf@2,1,1(0) /turf/t1@1,1,1(0)",
            "/turf/t1@1,1,1 /turf@2,1,1 /turf/t1@3,1,1 /turf/t2@1,1,2 /turf/t2@2,1,2 /turf@3,1,2",
        ]);

        // 3. Non-strict overlapping DMM blocks cleanly replace the superseded turf without leaking duplicates.
        let dme3 = dir.path().join("overlap.dme");
        let ov = dir.path().join("overlap.dmm");
        std::fs::write(&dme3, r#"
/area/a
/area/b
/turf/t1
/turf/t2
/obj/o1
/obj/o2
/var/list/ev = list()
/turf/New()
    ev += "[type]@[x],[y],[z]"
/world/New()
    world.log << ev.Join(" ")
    var/list/wt = list()
    for(var/turf/T in world)
        wt += "[T.type]@[T.x],[T.y],[T.z]([T.loc.type])"
    world.log << wt.Join(" ")
    var/list/wo = list()
    for(var/obj/O in world)
        wo += "[O.type]@[O.x],[O.y],[O.z]"
    world.log << wo.Join(" ")
"#).unwrap();
        std::fs::write(&ov, r#"
"a" = (/obj/o1,/turf/t1,/area/a)
"b" = (/obj/o2,/turf/t2,/area/b)
(1,1,1) = {"
aaa
"}
(2,1,1) = {"
b
"}
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme3, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.headless = true;
        vm.gc_verify_override = Some((1, true));
        vm.log_sink = Some(Default::default());
        vm.boot(&[ov]).unwrap();
        assert_eq!(vm.log_sink.take().unwrap().into_inner(), [
            "/turf/t1@3,1,1 /turf/t2@2,1,1 /turf/t1@1,1,1",
            "/turf/t1@1,1,1(/area/a) /turf/t2@2,1,1(/area/b) /turf/t1@3,1,1(/area/a)",
            "/obj/o1@1,1,1 /obj/o1@2,1,1 /obj/o1@3,1,1 /obj/o2@2,1,1",
        ]);
        let area_a = *vm.areas.get(&vm.find_type("/area/a").unwrap()).unwrap();
        let area_b = *vm.areas.get(&vm.find_type("/area/b").unwrap()).unwrap();
        assert_eq!(vm.obj(area_a).unwrap().contents.len(), 2);
        assert_eq!(vm.obj(area_b).unwrap().contents.len(), 1);
    }

    #[test]
    fn cached_map_coalesces_tgm_columns_and_preserves_gaps_and_overlaps() {
        let dir = tempfile::tempdir().unwrap();
        let tgm = dir.path().join("tgm.dmm");
        std::fs::write(&tgm, r#"
"a" = (/turf,/area)
"b" = (/turf,/area)
"c" = (/turf,/area)
(3,1,1) = {"
c
a
"}
(1,1,1) = {"
a
b
"}
(2,1,1) = {"
b
c
"}
(5,1,1) = {"
a
b
"}
"#).unwrap();
        let map = read_map(&tgm, true).unwrap();
        assert_eq!(map.block_count, 4);
        assert_eq!(map.max_z, 1);
        // Columns 1..3 coalesce per row; column 5 stays separate due to gap at x=4.
        let rows: Vec<_> = map.rows.iter().map(|r| (r.z0, r.y, r.x0, r.keys.as_str())).collect();
        assert_eq!(rows, [
            (1, 1, 1, "bca"),
            (1, 1, 5, "b"),
            (1, 2, 1, "abc"),
            (1, 2, 5, "a"),
        ]);
    }
}
