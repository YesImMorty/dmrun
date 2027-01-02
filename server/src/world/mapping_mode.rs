//! Live Engine Mapping Mode Bridge + Snapshot Time-Rewind.
//!
//! Runs exclusively on the VM thread (invoked via `NetEvent::Mapping` from the
//! authenticated `/admin/map/*` and `/admin/vv/*` HTTP routes), enabling
//! World Studio to pause/step the simulation, inspect & mutate live atoms
//! (ViewVariables), apply/capture two-way tile patches, and save/restore
//! `.dmsnap` world checkpoints without restarting the server.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value as JsonValue};

use super::dmm::literal_value;
use super::grid::tile_to_chunk;
use crate::fast::{HashMap, HashSet};
use crate::interp::{sym, Kind, Obj, Sym, Vm};
use crate::snapshot::SnapshotLoadError;
use crate::value::{DmList, ObjId, Value};

/// Maximum number of tiles accepted in a single `PatchTiles` request.
pub(crate) const MAX_PATCH_TILES: usize = 4096;
/// Maximum edge length (`width` or `height`) in a single `CaptureTiles` request.
pub(crate) const MAX_CAPTURE_DIM: i32 = 128;
/// Maximum number of movables returned by `VvTile` (prevents unbounded JSON payloads).
const MAX_VV_TILE_MOVABLES: usize = 256;
/// Maximum number of step ticks queued in a single `Step` request.
pub(crate) const MAX_STEP_TICKS: u32 = 10_000;
/// Maximum list length serialized into a DM map literal.
const MAX_LITERAL_LIST_LEN: usize = 256;
/// Maximum nesting depth for DM literal list serialization/comparison.
const MAX_LITERAL_DEPTH: u32 = 4;
/// BYOND sight bitflags granted to free-cam / ghost mapping observers
/// (`SEE_MOBS | SEE_OBJS | SEE_TURFS`).
const GHOST_SIGHT_FLAGS: i32 = (1 << 2) | (1 << 3) | (1 << 4);

/// HTTP response `(status_code, json_body)` returned to the admin worker thread.
pub(crate) type MappingReply = (u16, JsonValue);

/// Mutable mapping-mode controller state owned by the VM main loop.
#[derive(Default)]
pub(crate) struct MappingState {
    pub paused: bool,
    pub step_budget: u32,
    pub initializing: bool,
    pub snapshots: HashMap<String, PathBuf>,
    pub mem_snapshots: crate::net::diagnostics::MemProfileStore,
}

impl MappingState {
    #[inline]
    pub(crate) fn is_paused(&self) -> bool {
        self.paused && self.step_budget == 0
    }
}

/// Immutable host metadata required for snapshot save/restore on the VM thread.
pub(crate) struct MappingContext<'a> {
    pub dme_path: &'a Path,
    pub dme_dir: &'a Path,
    pub maps: &'a [PathBuf],
    pub defines: &'a [(String, String)],
    pub world_fingerprint: [u8; 32],
}

/// Single variable key/value override represented as a DM literal string.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LiveVar {
    #[serde(alias = "name")]
    pub key: String,
    pub value: String,
}

/// Ordered prefab entry inside a live tile patch or capture stack.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LivePrefab {
    #[serde(default)]
    pub kind: String,
    pub path: String,
    #[serde(default)]
    pub vars: Vec<LiveVar>,
}

/// Complete tile stack (`[...objs/mobs, turf, area]`) for two-way live map sync.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LiveTilePatch {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub stack: Vec<LivePrefab>,
}

/// Compact summary of a live atom returned by `VvTile` and `VvSpawn`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct LiveAtomSummary {
    pub id: u32,
    pub kind: String,
    pub path: String,
    pub name: String,
    pub icon: Option<String>,
    pub icon_state: Option<String>,
    pub dir: i32,
    pub color: Option<String>,
    pub layer: Option<f32>,
    pub plane: Option<f32>,
    pub own_vars: Vec<LiveVar>,
}

/// Command dispatched from `/admin/map/*` and `/admin/vv/*` to the VM thread.
#[derive(Debug)]
pub(crate) enum MappingCmd {
    Status,
    Pause,
    Resume,
    Step {
        ticks: u32,
    },
    SnapshotSave {
        name: String,
    },
    SnapshotRestore {
        name: String,
    },
    VvTile {
        x: i32,
        y: i32,
        z: i32,
    },
    VvObj {
        id: u32,
    },
    VvSet {
        id: u32,
        key: String,
        value: String,
    },
    VvSpawn {
        path: String,
        x: i32,
        y: i32,
        z: i32,
        vars: Vec<(String, String)>,
        skip_new: bool,
    },
    VvDelete {
        id: u32,
    },
    PatchTiles {
        edits: Vec<LiveTilePatch>,
    },
    CaptureTiles {
        x: i32,
        y: i32,
        z: i32,
        width: i32,
        height: i32,
        strip_runtime_noise: bool,
    },
    MapAreas {
        z: i32,
    },
    MapClients,
    MapControl {
        action: String,
        ckey: Option<String>,
        x: Option<i32>,
        y: Option<i32>,
        z: Option<i32>,
        relative_z: bool,
        type_path: Option<String>,
        mob_id: Option<u32>,
        resume: bool,
    },
    RefScan {
        id: u32,
        max_depth: usize,
        max_paths: usize,
    },
    MemProfile {
        top: usize,
        text: bool,
    },
    MemProfileSnapshot {
        label: Option<String>,
    },
    MemProfileDiff {
        from: Option<String>,
        to: Option<String>,
        top: usize,
    },
}

impl MappingCmd {
    pub(crate) fn needs_fingerprint(&self) -> bool {
        matches!(self, Self::SnapshotSave { .. } | Self::SnapshotRestore { .. })
    }
}

impl Vm {
    /// Push updated views to connected clients without advancing simulation ticks,
    /// timers, walks, or `world/Tick()`. Used while mapping mode is paused so live
    /// tile/VV edits render immediately in connected WebGPU/browser clients.
    pub fn flush_views(&mut self) -> Duration {
        let start = Instant::now();
        if !self.clients.is_empty() {
            self.caches.view_time = Some(self.time);
            self.send_views();
            self.caches.view_time = None;
        }
        start.elapsed()
    }
}

/// Execute a single mapping command synchronously on the VM thread.
pub(crate) fn handle_mapping_cmd(
    vm: &mut Vm,
    mapping: &mut MappingState,
    conns: &mut HashMap<u64, ObjId>,
    ctx: &MappingContext<'_>,
    cmd: MappingCmd,
) -> MappingReply {
    match cmd {
        MappingCmd::Status => handle_status(vm, mapping, ctx),
        MappingCmd::Pause => {
            mapping.paused = true;
            mapping.step_budget = 0;
            (
                200,
                json!({
                    "ok": true,
                    "paused": true,
                    "step_budget": 0,
                    "tick_count": vm.tick_count,
                    "world_time": vm.time,
                }),
            )
        }
        MappingCmd::Resume => {
            mapping.paused = false;
            mapping.step_budget = 0;
            (
                200,
                json!({
                    "ok": true,
                    "paused": false,
                    "step_budget": 0,
                    "tick_count": vm.tick_count,
                    "world_time": vm.time,
                }),
            )
        }
        MappingCmd::Step { ticks } => {
            if ticks == 0 || ticks > MAX_STEP_TICKS {
                return (
                    400,
                    json!({
                        "ok": false,
                        "error": format!("ticks must be between 1 and {MAX_STEP_TICKS}"),
                    }),
                );
            }
            mapping.paused = true;
            mapping.step_budget = mapping.step_budget.saturating_add(ticks);
            (
                200,
                json!({
                    "ok": true,
                    "paused": true,
                    "ticks": ticks,
                    "step_budget": mapping.step_budget,
                    "tick_count": vm.tick_count,
                    "world_time": vm.time,
                }),
            )
        }
        MappingCmd::SnapshotSave { name } => handle_snapshot_save(vm, mapping, ctx, name),
        MappingCmd::SnapshotRestore { name } => handle_snapshot_restore(vm, mapping, conns, ctx, name),
        MappingCmd::VvTile { x, y, z } => handle_vv_tile(vm, x, y, z),
        MappingCmd::VvObj { id } => handle_vv_obj(vm, id),
        MappingCmd::VvSet { id, key, value } => handle_vv_set(vm, id, key, value),
        MappingCmd::VvSpawn {
            path,
            x,
            y,
            z,
            vars,
            skip_new,
        } => handle_vv_spawn(vm, path, x, y, z, vars, skip_new),
        MappingCmd::VvDelete { id } => handle_vv_delete(vm, id),
        MappingCmd::PatchTiles { edits } => handle_patch_tiles(vm, edits),
        MappingCmd::CaptureTiles {
            x,
            y,
            z,
            width,
            height,
            strip_runtime_noise,
        } => handle_capture_tiles(vm, x, y, z, width, height, strip_runtime_noise),
        MappingCmd::MapAreas { z } => handle_map_areas(vm, z),
        MappingCmd::MapClients => handle_map_clients(vm, mapping),
        MappingCmd::MapControl {
            action,
            ckey,
            x,
            y,
            z,
            relative_z,
            type_path,
            mob_id,
            resume,
        } => handle_map_control(
            vm, mapping, action, ckey, x, y, z, relative_z, type_path, mob_id, resume,
        ),
        MappingCmd::RefScan {
            id,
            max_depth,
            max_paths,
        } => handle_refscan(vm, id, max_depth, max_paths),
        MappingCmd::MemProfile { top, text } => handle_memprofile(vm, top, text),
        MappingCmd::MemProfileSnapshot { label } => {
            handle_memprofile_snapshot(vm, mapping, label)
        }
        MappingCmd::MemProfileDiff { from, to, top } => {
            handle_memprofile_diff(vm, mapping, from, to, top)
        }
    }
}

fn ok_serialized<T: Serialize>(value: &T) -> MappingReply {
    match serde_json::to_value(value) {
        Ok(JsonValue::Object(mut map)) => {
            map.insert("ok".to_owned(), JsonValue::Bool(true));
            (200, JsonValue::Object(map))
        }
        Ok(other) => (200, json!({ "ok": true, "data": other })),
        Err(err) => (
            500,
            json!({ "ok": false, "error": format!("serialization failed: {err}") }),
        ),
    }
}

fn handle_refscan(vm: &Vm, id: u32, max_depth: usize, max_paths: usize) -> MappingReply {
    let report = crate::net::diagnostics::scan_references(vm, ObjId(id), max_depth, max_paths);
    ok_serialized(&report)
}

fn handle_memprofile(vm: &Vm, top: usize, text: bool) -> MappingReply {
    let report = crate::net::diagnostics::build_mem_profile(vm, top);
    if text {
        (
            200,
            json!({
                "ok": true,
                "format": "text",
                "text": report.format_text(),
            }),
        )
    } else {
        ok_serialized(&report)
    }
}

fn handle_memprofile_snapshot(
    vm: &Vm,
    mapping: &mut MappingState,
    label: Option<String>,
) -> MappingReply {
    let clean_label = match label {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else if trimmed.len() > 128 || trimmed.chars().any(char::is_control) {
                return (
                    400,
                    json!({
                        "ok": false,
                        "error": "invalid snapshot label (max 128 non-control characters)",
                    }),
                );
            } else {
                Some(trimmed.to_owned())
            }
        }
        None => None,
    };
    let snap = crate::net::diagnostics::MemProfileSnapshot::capture(vm, clean_label);
    let summary = mapping.mem_snapshots.push(snap);
    ok_serialized(&summary)
}

fn handle_memprofile_diff(
    vm: &Vm,
    mapping: &MappingState,
    from: Option<String>,
    to: Option<String>,
    top: usize,
) -> MappingReply {
    let live_snap;
    let (before, after): (
        &crate::net::diagnostics::MemProfileSnapshot,
        &crate::net::diagnostics::MemProfileSnapshot,
    ) = match (from.as_deref(), to.as_deref()) {
        (Some(from_ref), Some(to_ref)) => {
            let Some(b) = mapping.mem_snapshots.get_by_ref(from_ref) else {
                return (
                    404,
                    json!({
                        "ok": false,
                        "error": format!("from snapshot '{from_ref}' not found"),
                    }),
                );
            };
            let Some(a) = mapping.mem_snapshots.get_by_ref(to_ref) else {
                return (
                    404,
                    json!({
                        "ok": false,
                        "error": format!("to snapshot '{to_ref}' not found"),
                    }),
                );
            };
            (b, a)
        }
        (Some(from_ref), None) => {
            let Some(b) = mapping.mem_snapshots.get_by_ref(from_ref) else {
                return (
                    404,
                    json!({
                        "ok": false,
                        "error": format!("from snapshot '{from_ref}' not found"),
                    }),
                );
            };
            live_snap = crate::net::diagnostics::MemProfileSnapshot::capture(vm, None);
            (b, &live_snap)
        }
        (None, Some(to_ref)) => {
            let Some(a) = mapping.mem_snapshots.get_by_ref(to_ref) else {
                return (
                    404,
                    json!({
                        "ok": false,
                        "error": format!("to snapshot '{to_ref}' not found"),
                    }),
                );
            };
            let Some(b) = mapping.mem_snapshots.previous_before(a.id) else {
                return (
                    404,
                    json!({
                        "ok": false,
                        "error": format!("no earlier snapshot stored before '{to_ref}'"),
                    }),
                );
            };
            (b, a)
        }
        (None, None) => {
            let Some(b) = mapping.mem_snapshots.latest() else {
                return (
                    404,
                    json!({
                        "ok": false,
                        "error": "no memprofile snapshots stored; POST /admin/memprofile/snapshot first",
                    }),
                );
            };
            live_snap = crate::net::diagnostics::MemProfileSnapshot::capture(vm, None);
            (b, &live_snap)
        }
    };
    let diff = before.diff(after, top);
    ok_serialized(&diff)
}

// ---------------------------------------------------------------------------
// Status & Snapshot Time-Rewind

fn snapshot_dir_candidates(dme_dir: &Path) -> Vec<PathBuf> {
    vec![
        dme_dir.join(".dmrun-cache").join("mapping-snaps"),
        dme_dir.join("tmp").join("dmrun-mapping-snaps"),
        dme_dir.join("data").join("dmrun-mapping-snaps"),
        std::env::temp_dir().join("dmrun-mapping-snaps"),
    ]
}

fn ensure_writable_snapshot_dir(dme_dir: &Path) -> Result<PathBuf, String> {
    let mut last_err = String::new();
    for dir in snapshot_dir_candidates(dme_dir) {
        if let Err(err) = std::fs::create_dir_all(&dir) {
            last_err = format!("{}: {err}", dir.display());
            continue;
        }
        let probe = dir.join(format!(".write-probe-{}", std::process::id()));
        match std::fs::write(&probe, b"") {
            Ok(()) => {
                let _ = std::fs::remove_file(&probe);
                return Ok(dir);
            }
            Err(err) => {
                last_err = format!("{}: {err}", dir.display());
            }
        }
    }
    Err(last_err)
}

fn find_snapshot_file(dme_dir: &Path, name: &str) -> PathBuf {
    let filename = format!("{name}.dmsnap");
    for dir in snapshot_dir_candidates(dme_dir) {
        let candidate = dir.join(&filename);
        if candidate.is_file() {
            return candidate;
        }
    }
    dme_dir.join(".dmrun-cache").join("mapping-snaps").join(filename)
}

/// Strictly validate snapshot checkpoint names: 1..=64 ASCII `[A-Za-z0-9_-]`.
pub(crate) fn valid_snapshot_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    (1..=64).contains(&bytes.len())
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
}

fn live_obj_count(vm: &Vm) -> usize {
    vm.objs.live_count()
}

fn list_snapshot_names(mapping: &MappingState, dme_dir: &Path) -> Vec<String> {
    let mut names: BTreeSet<String> = mapping.snapshots.keys().cloned().collect();
    for dir in snapshot_dir_candidates(dme_dir) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("dmsnap") {
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        if valid_snapshot_name(stem) {
                            names.insert(stem.to_owned());
                        }
                    }
                }
            }
        }
    }
    names.into_iter().collect()
}

pub(crate) fn read_obj_var_readonly<'a>(vm: &'a Vm, id: ObjId, field: &str) -> Option<&'a Value> {
    let sym = vm.sym_opt(field)?;
    let obj = vm.obj(id)?;
    match vm.static_owner_sym(obj.ty, sym) {
        Some(owner) => vm.statics.get(&(owner, sym)),
        None => obj.vars.get_sym(sym),
    }
}

/// Returns `true` when TGStation-style core subsystems (`SSatoms` or `SSmapping`)
/// exist as live global objects whose `initialized` var is still `0` or `null`.
/// Purely inspects existing VM vars with no DM proc calls or side effects.
pub(crate) fn world_subsystems_initializing(vm: &Vm) -> bool {
    if let Some(master_sym) = vm.sym_opt("Master") {
        if let Some(id) = vm.globals.get(&master_sym).and_then(Value::as_ref) {
            if matches!(read_obj_var_readonly(vm, id, "current_initializing_subsystem"), Some(Value::Ref(_))) {
                return true;
            }
        }
    }
    let Some(init_sym) = vm.sym_opt("initialized") else {
        return false;
    };
    for global_name in ["SSatoms", "SSmapping"] {
        let Some(gsym) = vm.sym_opt(global_name) else {
            continue;
        };
        let Some(id) = vm.globals.get(&gsym).and_then(Value::as_ref) else {
            continue;
        };
        let Some(obj) = vm.obj(id) else {
            continue;
        };
        let val = match vm.static_owner_sym(obj.ty, init_sym) {
            Some(owner) => vm.statics.get(&(owner, init_sym)),
            None => obj.vars.get_sym(init_sym),
        };
        if matches!(val, Some(Value::Null))
            || matches!(val, Some(Value::Num(n)) if *n == 0.0)
        {
            return true;
        }
    }
    false
}

/// Returns sorted, deduplicated 1-based Z-levels marked with the `"Station"` trait
/// in `SSmapping.z_trait_levels["Station"]` (clamped to `1..=vm.maxz`).
/// Purely reads existing VM state with no DM proc calls or side effects; returns an
/// empty `Vec` on worlds without `SSmapping`.
pub(crate) fn station_z_levels(vm: &Vm) -> Vec<i32> {
    if vm.maxz < 1 {
        return Vec::new();
    }
    let Some(ss_sym) = vm.sym_opt("SSmapping") else {
        return Vec::new();
    };
    let Some(ss_id) = vm.globals.get(&ss_sym).and_then(Value::as_ref) else {
        return Vec::new();
    };
    let Some(Value::List(ztl_list_ref)) = read_obj_var_readonly(vm, ss_id, "z_trait_levels") else {
        return Vec::new();
    };
    let Ok(ztl_list) = ztl_list_ref.try_borrow() else {
        return Vec::new();
    };
    let station_key = Value::str("Station").key();
    let Some(Value::List(station_list_ref)) = ztl_list.assoc.get(&station_key) else {
        return Vec::new();
    };
    let Ok(station_list) = station_list_ref.try_borrow() else {
        return Vec::new();
    };
    let mut levels = Vec::new();
    for item in &station_list.items {
        if let Value::Num(n) = item {
            if n.is_finite() && n.fract() == 0.0 {
                let z = *n as i32;
                if z >= 1 && z <= vm.maxz {
                    levels.push(z);
                }
            }
        }
    }
    levels.sort_unstable();
    levels.dedup();
    levels
}

fn resolve_control_z(vm: &Vm, z: Option<i32>, relative_z: bool) -> Option<i32> {
    if !relative_z {
        return z;
    }
    let ez = z?;
    if ez < 1 {
        return Some(ez);
    }
    let station_zs = station_z_levels(vm);
    if station_zs.is_empty() {
        return Some(ez);
    }
    let idx = ((ez - 1) as usize).min(station_zs.len() - 1);
    Some(station_zs[idx])
}

pub(crate) fn value_as_clean_string(val: &Value) -> Option<String> {
    match val {
        Value::Text(t) => {
            let flat = crate::text::strip_markers(&t.flat());
            let trimmed = flat.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        Value::Resource(r) => {
            let norm = r.as_ref().replace('\\', "/");
            let trimmed = norm.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        _ => None,
    }
}

fn resolve_live_map_rel_path(dme_dir: &Path, map_path: Option<&str>, file_entry: &str) -> String {
    let raw_file = file_entry.trim().replace('\\', "/");
    let raw_file = raw_file.trim_start_matches("./").trim_start_matches('/');
    let raw_dir = map_path
        .unwrap_or("")
        .trim()
        .replace('\\', "/")
        .trim_matches('/')
        .to_owned();

    let joined = if raw_dir.is_empty()
        || raw_file.starts_with(&format!("{raw_dir}/"))
        || raw_file.starts_with("_maps/")
    {
        raw_file.to_owned()
    } else {
        format!("{raw_dir}/{raw_file}")
    };

    let mut candidates = Vec::with_capacity(3);
    if !joined.is_empty() {
        candidates.push(joined.clone());
        if !joined.starts_with("_maps/") {
            candidates.push(format!("_maps/{joined}"));
        }
    }
    if !raw_file.is_empty() && raw_file != joined {
        candidates.push(raw_file.to_owned());
    }

    for cand in &candidates {
        if dme_dir.join(cand).is_file() {
            return cand.clone();
        }
    }

    if !joined.is_empty() && !joined.starts_with("_maps/") && raw_dir.starts_with("map_files") {
        format!("_maps/{joined}")
    } else {
        joined
    }
}

/// Purely read-only lookup of the active station map's display name from
/// `SSmapping.current_map` (`map_name` or `name`), without touching disk or invoking DM procs.
pub(crate) fn read_live_map_name(vm: &Vm) -> Option<String> {
    let ss_sym = vm.sym_opt("SSmapping")?;
    let ss_id = vm.globals.get(&ss_sym).and_then(Value::as_ref)?;
    let cm_id = read_obj_var_readonly(vm, ss_id, "current_map").and_then(Value::as_ref)?;
    read_obj_var_readonly(vm, cm_id, "map_name")
        .and_then(value_as_clean_string)
        .or_else(|| read_obj_var_readonly(vm, cm_id, "name").and_then(value_as_clean_string))
}

/// Purely read-only inspection of the currently loaded map metadata from
/// `SSmapping.current_map` (TG-style codebases), falling back to `ctx.maps`
/// for non-TG worlds. Never invokes DM procs.
pub(crate) fn live_current_map(vm: &Vm, ctx: &MappingContext<'_>) -> Option<JsonValue> {
    if let Some(ss_sym) = vm.sym_opt("SSmapping") {
        if let Some(ss_id) = vm.globals.get(&ss_sym).and_then(Value::as_ref) {
            if let Some(cm_id) = read_obj_var_readonly(vm, ss_id, "current_map").and_then(Value::as_ref) {
                let map_name = read_obj_var_readonly(vm, cm_id, "map_name")
                    .and_then(value_as_clean_string)
                    .or_else(|| {
                        read_obj_var_readonly(vm, cm_id, "name").and_then(value_as_clean_string)
                    });
                let map_path = read_obj_var_readonly(vm, cm_id, "map_path")
                    .and_then(value_as_clean_string);
                let config_filename = read_obj_var_readonly(vm, cm_id, "config_filename")
                    .and_then(value_as_clean_string);

                let mut map_files = Vec::new();
                if let Some(mf_val) = read_obj_var_readonly(vm, cm_id, "map_file") {
                    match mf_val {
                        Value::List(list_ref) => {
                            if let Ok(list) = list_ref.try_borrow() {
                                for item in &list.items {
                                    if let Some(s) = value_as_clean_string(item) {
                                        let rel = resolve_live_map_rel_path(ctx.dme_dir, map_path.as_deref(), &s);
                                        if !rel.is_empty() && !map_files.contains(&rel) {
                                            map_files.push(rel);
                                        }
                                    }
                                }
                            }
                        }
                        other => {
                            if let Some(s) = value_as_clean_string(other) {
                                let rel = resolve_live_map_rel_path(ctx.dme_dir, map_path.as_deref(), &s);
                                if !rel.is_empty() {
                                    map_files.push(rel);
                                }
                            }
                        }
                    }
                }

                if map_name.is_some() || !map_files.is_empty() {
                    return Some(json!({
                        "name": map_name.unwrap_or_else(|| {
                            map_files
                                .first()
                                .and_then(|p| Path::new(p).file_stem().and_then(|s| s.to_str()))
                                .unwrap_or("Station")
                                .to_owned()
                        }),
                        "map_path": map_path,
                        "map_files": map_files,
                        "config_filename": config_filename,
                    }));
                }
            }
        }
    }

    if !ctx.maps.is_empty() {
        let map_files: Vec<String> = ctx
            .maps
            .iter()
            .filter_map(|p| {
                let rel = p.strip_prefix(ctx.dme_dir).unwrap_or(p);
                let s = rel.to_string_lossy().replace('\\', "/");
                (!s.is_empty()).then_some(s)
            })
            .collect();
        if !map_files.is_empty() {
            let name = Path::new(&map_files[0])
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Map")
                .to_owned();
            return Some(json!({
                "name": name,
                "map_path": Path::new(&map_files[0])
                    .parent()
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .filter(|s| !s.is_empty()),
                "map_files": map_files,
                "config_filename": JsonValue::Null,
            }));
        }
    }

    None
}

/// Purely read-only inspection of every loaded Z-level (`1..=vm.maxz`),
/// enriched with `SSmapping.z_list` names and traits when available.
pub(crate) fn live_z_levels(vm: &Vm, station_zs: &[i32]) -> Vec<JsonValue> {
    if vm.maxz < 1 {
        return Vec::new();
    }
    let mut by_z: BTreeMap<i32, (String, Vec<String>)> = BTreeMap::new();

    if let Some(ss_sym) = vm.sym_opt("SSmapping") {
        if let Some(ss_id) = vm.globals.get(&ss_sym).and_then(Value::as_ref) {
            if let Some(Value::List(zlist_ref)) = read_obj_var_readonly(vm, ss_id, "z_list") {
                if let Ok(zlist) = zlist_ref.try_borrow() {
                    for (idx, item) in zlist.items.iter().enumerate() {
                        let Some(lvl_id) = item.as_ref() else {
                            continue;
                        };
                        let z = read_obj_var_readonly(vm, lvl_id, "z_value")
                            .and_then(Value::as_num)
                            .filter(|n| n.is_finite() && n.fract() == 0.0)
                            .map(|n| n as i32)
                            .unwrap_or((idx + 1) as i32);
                        if z < 1 || z > vm.maxz {
                            continue;
                        }
                        let name = read_obj_var_readonly(vm, lvl_id, "name")
                            .and_then(value_as_clean_string)
                            .unwrap_or_else(|| format!("Z{z}"));
                        let mut traits = Vec::new();
                        if let Some(Value::List(tref)) = read_obj_var_readonly(vm, lvl_id, "traits") {
                            if let Ok(tlist) = tref.try_borrow() {
                                for t_item in &tlist.items {
                                    let Some(t_name) = value_as_clean_string(t_item) else {
                                        continue;
                                    };
                                    let active = match tlist.assoc.get(&t_item.key()) {
                                        None => true,
                                        Some(Value::Null) => false,
                                        Some(Value::Num(n)) => *n != 0.0,
                                        Some(_) => true,
                                    };
                                    if active && !traits.contains(&t_name) {
                                        traits.push(t_name);
                                    }
                                }
                            }
                        }
                        by_z.insert(z, (name, traits));
                    }
                }
            }
        }
    }

    let mut out = Vec::with_capacity(vm.maxz as usize);
    for z in 1..=vm.maxz {
        let (name, mut traits) = by_z
            .remove(&z)
            .unwrap_or_else(|| (format!("Z{z}"), Vec::new()));
        let is_station = station_zs.contains(&z)
            || traits.iter().any(|t| t.eq_ignore_ascii_case("Station"));
        if is_station && !traits.iter().any(|t| t.eq_ignore_ascii_case("Station")) {
            traits.push("Station".to_owned());
        }
        out.push(json!({
            "z": z,
            "name": name,
            "traits": traits,
            "is_station": is_station,
        }));
    }
    out
}

fn handle_status(vm: &Vm, mapping: &MappingState, ctx: &MappingContext<'_>) -> MappingReply {
    let snapshots = list_snapshot_names(mapping, ctx.dme_dir);
    let initializing = mapping.initializing || world_subsystems_initializing(vm);
    let station_zs = station_z_levels(vm);
    let current_map = live_current_map(vm, ctx);
    let z_levels = live_z_levels(vm, &station_zs);
    (
        200,
        json!({
            "ok": true,
            "paused": mapping.paused,
            "initializing": initializing,
            "step_budget": mapping.step_budget,
            "ticks": vm.tick_count,
            "tick_count": vm.tick_count,
            "world_time": vm.time,
            "tick_lag": vm.tick_lag(),
            "maxx": vm.maxx,
            "maxy": vm.maxy,
            "maxz": vm.maxz,
            "station_z_levels": station_zs,
            "current_map": current_map,
            "z_levels": z_levels,
            "live_objs": live_obj_count(vm),
            "players": vm.clients.len(),
            "clients": vm.clients.len(),
            "pending_tasks": vm.tasks.len(),
            "pending_spawns": vm.spawns.len(),
            "snapshots": snapshots,
        }),
    )
}

fn handle_snapshot_save(
    vm: &mut Vm,
    mapping: &mut MappingState,
    ctx: &MappingContext<'_>,
    name: String,
) -> MappingReply {
    if !valid_snapshot_name(&name) {
        return (
            400,
            json!({
                "ok": false,
                "error": "invalid snapshot name (must be 1..=64 ASCII [A-Za-z0-9_-])",
            }),
        );
    }
    let dir = match ensure_writable_snapshot_dir(ctx.dme_dir) {
        Ok(dir) => dir,
        Err(err) => {
            return (
                500,
                json!({
                    "ok": false,
                    "error": format!("create writable snapshot directory failed: {err}"),
                }),
            );
        }
    };
    let path = dir.join(format!("{name}.dmsnap"));
    let dme_str = ctx.dme_path.to_string_lossy().into_owned();

    // Temporarily detach live client transport handles while capturing the heap:
    // `/client` objects themselves stay in `vm.objs` (exempt from GC), while
    // `snapshot::validate_quiescent` requires `vm.clients.is_empty()`.
    let saved_clients = std::mem::take(&mut vm.clients);
    let result = crate::snapshot::save_snapshot(
        vm,
        &path,
        &dme_str,
        ctx.world_fingerprint,
        ctx.defines.to_vec(),
    );
    vm.clients = saved_clients;

    match result {
        Ok(summary) => {
            mapping.snapshots.insert(name.clone(), path);
            (
                200,
                json!({
                    "ok": true,
                    "name": name,
                    "bytes": summary.bytes_written,
                    "live_objs": summary.live_objs,
                    "elapsed_ms": (summary.elapsed.as_secs_f64() * 1000.0 * 100.0).round() / 100.0,
                }),
            )
        }
        Err(err) => (
            400,
            json!({
                "ok": false,
                "error": format!("{err:#}"),
            }),
        ),
    }
}

fn handle_snapshot_restore(
    vm: &mut Vm,
    mapping: &mut MappingState,
    conns: &mut HashMap<u64, ObjId>,
    ctx: &MappingContext<'_>,
    name: String,
) -> MappingReply {
    if !valid_snapshot_name(&name) {
        return (
            400,
            json!({
                "ok": false,
                "error": "invalid snapshot name (must be 1..=64 ASCII [A-Za-z0-9_-])",
            }),
        );
    }
    let path = mapping
        .snapshots
        .get(&name)
        .cloned()
        .unwrap_or_else(|| find_snapshot_file(ctx.dme_dir, &name));

    // Construct a completely fresh `Vm` first so a failed restore (missing,
    // corrupt, or stale snapshot) never mutates or corrupts the live world.
    let mut fresh_vm = Vm::from_context(vm.ctx.clone(), vm.tree, vm.rsc_root.clone(), Default::default());
    fresh_vm.headless = vm.headless;
    fresh_vm.lenient = vm.lenient;
    fresh_vm.vm_enabled = vm.vm_enabled;
    fresh_vm.gc_verify_override = vm.gc_verify_override;

    let summary = match crate::snapshot::load_and_restore(
        &mut fresh_vm,
        &path,
        &ctx.world_fingerprint,
        ctx.maps,
    ) {
        Ok(summary) => summary,
        Err(SnapshotLoadError::NotFound(_)) => {
            return (
                404,
                json!({
                    "ok": false,
                    "error": format!("snapshot '{name}' not found"),
                }),
            );
        }
        Err(SnapshotLoadError::Stale { reason }) => {
            return (
                409,
                json!({
                    "ok": false,
                    "error": format!("stale snapshot '{name}': {reason}"),
                }),
            );
        }
        Err(SnapshotLoadError::Invalid(err)) => {
            return (
                400,
                json!({
                    "ok": false,
                    "error": format!("invalid snapshot '{name}': {err:#}"),
                }),
            );
        }
    };

    // Preserve host/runtime shell state shared with HTTP/native listeners.
    fresh_vm.catalogs = std::mem::take(&mut vm.catalogs);
    fresh_vm.compat = std::mem::take(&mut vm.compat);
    fresh_vm.overrides = std::mem::take(&mut vm.overrides);
    fresh_vm.transfer_hot_state_from(vm);
    fresh_vm.log_sink = vm.log_sink.take();
    fresh_vm.ext.rsc_cache = vm.ext.rsc_cache.clone();
    fresh_vm.ext.native_resources = vm.ext.native_resources.clone();
    fresh_vm.ext.gags.cache_dir = vm.ext.gags.cache_dir.clone();
    fresh_vm.ext.skin_controls = std::mem::take(&mut vm.ext.skin_controls);
    fresh_vm.ext.world_port = vm.ext.world_port;
    fresh_vm.ext.world_address = vm.ext.world_address.take();

    // Capture ckeys of currently connected clients before swapping the VM so
    // we can seamlessly rebind surviving client slots and cleanly ask clients
    // created after the snapshot to reconnect.
    let old_clients = std::mem::take(&mut vm.clients);
    let mut old_ckeys: HashMap<ObjId, String> = HashMap::default();
    for &cid in old_clients.keys() {
        let ck = vm
            .obj(cid)
            .and_then(|o| o.vars.get_sym(sym::CKEY))
            .map(|v| vm.flat(v).to_string())
            .unwrap_or_default();
        old_ckeys.insert(cid, ck);
    }

    let mut reattached = 0usize;
    let mut detached_ids: HashSet<ObjId> = HashSet::default();
    for (cid, mut conn) in old_clients {
        let old_ck = old_ckeys.get(&cid).map(String::as_str).unwrap_or("");
        let matches_restored = fresh_vm.obj(cid).is_some_and(|o| {
            if o.kind != Kind::Client {
                return false;
            }
            if old_ck.is_empty() {
                return true;
            }
            o.vars
                .get_sym(sym::CKEY)
                .is_some_and(|v| fresh_vm.flat(v).as_ref() == old_ck)
        }) && fresh_vm.client_mob(cid).is_some();

        if matches_restored {
            // Reset incremental view caches so the next `flush_views()` emits a
            // complete, consistent full view of the rewound world.
            conn.last_view.clear();
            if let Some(native) = &mut conn.native { native.forget_reach(); }
            conn.last_snapshot = None;
            conn.spare_snapshot = None;
            conn.last_stat.clear();
            conn.stat_ids.clear();
            conn.early_observer_view_tick = None;
            conn.early_observer_sent_tick = None;
            conn.early_observer_view_order = None;
            conn.move_trace = None;
            if let Some(native) = conn.native.as_mut() {
                *native = Default::default();
            } else {
                let clock = json!({
                    "t": "clock",
                    "wt": fresh_vm.time,
                    "tl": fresh_vm.tick_lag(),
                })
                .to_string();
                let _ = conn.out.send(clock);
            }
            fresh_vm.clients.insert(cid, conn);
            reattached += 1;
        } else {
            detached_ids.insert(cid);
            fresh_vm
                .ext
                .rsc_cache
                .lock()
                .unwrap()
                .remove(&conn.cache_scope);
            if conn.native.is_none() {
                let _ = conn.out.send(
                    json!({
                        "t": "snapshot_restored",
                        "name": name,
                        "reconnect": true,
                    })
                    .to_string(),
                );
            }
            conn.out.close_with_reason("snapshot_restore");
        }
    }

    if !detached_ids.is_empty() {
        conns.retain(|_, cid| !detached_ids.contains(cid));
    }

    *vm = fresh_vm;
    mapping.snapshots.insert(name.clone(), path);
    mapping.paused = true;
    mapping.step_budget = 0;

    // Immediately push refreshed full views to every reattached client.
    vm.flush_views();

    (
        200,
        json!({
            "ok": true,
            "name": name,
            "paused": true,
            "live_objs": summary.live_objs,
            "tick_count": vm.tick_count,
            "world_time": vm.time,
            "clients_reattached": reattached,
            "clients_detached": detached_ids.len(),
            "elapsed_ms": (summary.elapsed.as_secs_f64() * 1000.0 * 100.0).round() / 100.0,
        }),
    )
}

// ---------------------------------------------------------------------------
// Live ViewVariables (VV)

fn kind_str(kind: Kind) -> &'static str {
    match kind {
        Kind::Area => "area",
        Kind::Turf => "turf",
        Kind::Obj => "obj",
        Kind::Mob => "mob",
        Kind::Movable => "movable",
        Kind::Atom => "atom",
        Kind::Datum => "datum",
        Kind::Client => "client",
        Kind::World => "world",
        Kind::Appearance => "appearance",
    }
}

fn validate_coords(vm: &Vm, x: i32, y: i32, z: i32) -> Result<(), MappingReply> {
    if x < 1 || x > vm.maxx || y < 1 || y > vm.maxy || z < 1 || z > vm.maxz {
        return Err((
            400,
            json!({
                "ok": false,
                "error": format!(
                    "coordinates ({x}, {y}, {z}) out of bounds (1..={}, 1..={}, 1..={})",
                    vm.maxx, vm.maxy, vm.maxz
                ),
            }),
        ));
    }
    Ok(())
}

fn is_connected_client_mob(vm: &Vm, id: ObjId) -> bool {
    let Some(obj) = vm.obj(id) else {
        return false;
    };
    if obj.kind == Kind::Mob
        && obj
            .vars
            .get_sym(sym::CLIENT)
            .and_then(Value::as_ref)
            .is_some_and(|cid| vm.clients.contains_key(&cid))
    {
        return true;
    }
    vm.clients.keys().any(|&cid| {
        vm.obj(cid).is_some_and(|c| {
            c.vars.get_sym(sym::MOB).and_then(Value::as_ref) == Some(id)
                || c.vars.get_sym(sym::EYE).and_then(Value::as_ref) == Some(id)
        })
    })
}

fn is_excluded_from_capture(vm: &Vm, id: ObjId, strip_runtime_noise: bool) -> bool {
    if is_connected_client_mob(vm, id) {
        return true;
    }
    let Some(obj) = vm.obj(id) else {
        return true;
    };
    if obj.kind == Kind::Mob {
        if strip_runtime_noise {
            return true;
        }
        return vm
            .find_type("/mob/dead/observer")
            .is_some_and(|ty| vm.is_subtype(obj.ty, ty))
            || vm
                .find_type("/mob/new_player")
                .is_some_and(|ty| vm.is_subtype(obj.ty, ty));
    }
    if !strip_runtime_noise {
        return false;
    }
    const NOISE_PREFIXES: &[&str] = &[
        "/obj/projectile",
        "/obj/effect/decal/cleanable",
        "/obj/effect/temp_visual",
        "/obj/effect/particle_effect",
        "/obj/effect/overlay",
        "/obj/effect/abstract",
        "/obj/effect/hotspot",
        "/obj/effect/lighting",
        "/obj/effect/client_image_holder",
        "/atom/movable/lighting_object",
        "/atom/movable/light",
    ];
    let path = vm.type_path(obj.ty);
    NOISE_PREFIXES.iter().any(|prefix| {
        path == *prefix
            || (path.starts_with(prefix) && path.as_bytes().get(prefix.len()) == Some(&b'/'))
    })
}

fn mark_tile_dirty(vm: &mut Vm, xyz: Option<(i32, i32, i32)>, bump_opacity: bool) {
    if let Some(pos) = xyz {
        vm.grid.bump_chunk_rev(pos);
        if bump_opacity {
            vm.opacity_rev = vm.opacity_rev.wrapping_add(1).max(1);
            vm.grid.invalidate_opacity(pos, vm.opacity_rev);
        }
    }
}

fn is_proxy_list(list: &DmList) -> bool {
    list.global_vars
        || list.appearances().is_some()
        || list.filters_of().is_some()
        || list.contents_of().is_some()
        || list.vis_contents_of().is_some()
        || list.vis_locs_of().is_some()
        || list.vars_of().is_some()
        || list.savedir_of().is_some()
        || list.args_of().is_some()
        || list.client_list().is_some()
}

fn escape_dm_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '[' => out.push_str("\\["),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\x0d"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn format_dm_number(n: f32) -> Option<String> {
    if !n.is_finite() {
        return None;
    }
    if n == 0.0 {
        return Some("0".to_owned());
    }
    if n.fract() == 0.0 && n.abs() < 16_777_216.0 {
        return Some(format!("{}", n as i64));
    }
    Some(format!("{n}"))
}

/// Format a DM `Value` as a valid DM literal string compatible with
/// `dmm::literal_value`, or return `None` if it is a runtime-only value
/// (object reference, icon datum, proxy list, cyclic list, etc.).
pub(crate) fn format_dm_literal(vm: &Vm, val: &Value) -> Option<String> {
    let mut visited = HashSet::default();
    format_dm_literal_inner(vm, val, MAX_LITERAL_DEPTH, &mut visited)
}

fn format_dm_literal_inner(
    vm: &Vm,
    val: &Value,
    depth: u32,
    visited: &mut HashSet<usize>,
) -> Option<String> {
    match val {
        Value::Null => Some("null".to_owned()),
        Value::Num(n) => format_dm_number(*n),
        Value::Text(t) => Some(escape_dm_string(&t.flat())),
        Value::Path(ni) => Some(vm.type_path(*ni).to_owned()),
        Value::Resource(r) => {
            let norm = r.as_ref().replace('\\', "/");
            if norm.contains('\'') || norm.chars().any(char::is_control) {
                None
            } else {
                Some(format!("'{norm}'"))
            }
        }
        Value::LazyEmptyList => Some("list()".to_owned()),
        Value::List(lr) => {
            if depth == 0 {
                return None;
            }
            let ptr = Rc::as_ptr(lr) as usize;
            if !visited.insert(ptr) {
                return None;
            }
            let result = (|| {
                let list = lr.try_borrow().ok()?;
                if is_proxy_list(&list) || list.items.len() > MAX_LITERAL_LIST_LEN {
                    return None;
                }
                let mut parts = Vec::with_capacity(list.items.len());
                for item in &list.items {
                    let k_str = format_dm_literal_inner(vm, item, depth - 1, visited)?;
                    if let Some(assoc_val) = list.assoc.get(&item.key()) {
                        let v_str = format_dm_literal_inner(vm, assoc_val, depth - 1, visited)?;
                        parts.push(format!("{k_str} = {v_str}"));
                    } else {
                        parts.push(k_str);
                    }
                }
                Some(format!("list({})", parts.join(", ")))
            })();
            visited.remove(&ptr);
            result
        }
        _ => None,
    }
}

/// Format any live DM `Value` for ViewVariables display: uses valid DM literal
/// syntax whenever possible, with clean readable notation for live refs/lists.
fn format_vv_value(vm: &Vm, val: &Value) -> String {
    if let Some(lit) = format_dm_literal(vm, val) {
        return lit;
    }
    match val {
        Value::Ref(id) => match vm.obj(*id) {
            Some(o) => format!("#{} ({})", id.0, vm.type_path(o.ty)),
            None => "null".to_owned(),
        },
        Value::DeletedSrc(_) => "null".to_owned(),
        Value::Icon(id) => format!("icon(#{})", id.0),
        Value::List(lr) => format!("list[{}]", vm.list_len(lr)),
        Value::ProcRef(_) => vm.flat(val).to_string(),
        Value::WorldLog => "world.log".to_owned(),
        Value::Global => "global".to_owned(),
        Value::External(ext) => format!("external({}:{})", ext.0, ext.1),
        Value::Pointer(_) => "pointer".to_owned(),
        Value::EmptyListInitializer(_) => "list()".to_owned(),
        Value::GlobalInitializer(_) | Value::ListTemplate(_) => String::new(),
        Value::Num(n) => format!("{n}"),
        Value::Resource(r) => format!("'{}'", r.as_ref().replace('\\', "/")),
        _ => "null".to_owned(),
    }
}

/// Structural literal equality used to skip redundant `own_vars` that already
/// match an atom's `TypeDefaults`.
fn same_literal_value(a: &Value, b: &Value) -> bool {
    same_literal_value_depth(a, b, MAX_LITERAL_DEPTH)
}

fn same_literal_value_depth(a: &Value, b: &Value, depth: u32) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) | (Value::LazyEmptyList, Value::LazyEmptyList) => true,
        (Value::Num(x), Value::Num(y)) => {
            x.to_bits() == y.to_bits() || (*x == 0.0 && *y == 0.0)
        }
        (Value::Text(x), Value::Text(y)) => x.flat().as_ref() == y.flat().as_ref(),
        (Value::Path(x), Value::Path(y)) => x == y,
        (Value::Resource(x), Value::Resource(y)) => {
            x.as_ref().replace('\\', "/") == y.as_ref().replace('\\', "/")
        }
        (Value::List(l), Value::LazyEmptyList) | (Value::LazyEmptyList, Value::List(l)) => l
            .try_borrow()
            .is_ok_and(|b| !is_proxy_list(&b) && b.items.is_empty() && b.assoc.is_empty()),
        (Value::List(la), Value::List(lb)) if depth > 0 => {
            if Rc::ptr_eq(la, lb) {
                return true;
            }
            let (Ok(ba), Ok(bb)) = (la.try_borrow(), lb.try_borrow()) else {
                return false;
            };
            if is_proxy_list(&ba)
                || is_proxy_list(&bb)
                || ba.items.len() != bb.items.len()
                || ba.assoc.len() != bb.assoc.len()
            {
                return false;
            }
            for (ia, ib) in ba.items.iter().zip(bb.items.iter()) {
                if !same_literal_value_depth(ia, ib, depth - 1) {
                    return false;
                }
                match (ba.assoc.get(&ia.key()), bb.assoc.get(&ib.key())) {
                    (Some(va), Some(vb)) => {
                        if !same_literal_value_depth(va, vb, depth - 1) {
                            return false;
                        }
                    }
                    (None, None) => {}
                    _ => return false,
                }
            }
            true
        }
        _ => false,
    }
}

fn is_runtime_only_map_var(s: Sym) -> bool {
    matches!(
        s,
        sym::X
            | sym::Y
            | sym::Z
            | sym::LOC
            | sym::LOCS
            | sym::CONTENTS
            | sym::TYPE
            | sym::PARENT_TYPE
            | sym::VARS
            | sym::VERBS
            | sym::CLIENT
            | sym::KEY
            | sym::CKEY
            | sym::OVERLAYS
            | sym::UNDERLAYS
            | sym::FILTERS
            | sym::VIS_CONTENTS
            | sym::VIS_LOCS
            | sym::APPEARANCE
            | sym::SCREEN
            | sym::IMAGES
    )
}

fn collect_own_override_vars(vm: &Vm, obj: &Obj, literal_only: bool) -> Vec<LiveVar> {
    let mut vars = Vec::new();
    for (&s, val) in obj.vars.own.iter() {
        if literal_only && is_runtime_only_map_var(s) {
            continue;
        }
        if obj
            .vars
            .defaults
            .get(s)
            .is_some_and(|def| same_literal_value(val, def))
        {
            continue;
        }
        let formatted = if literal_only {
            match format_dm_literal(vm, val) {
                Some(lit) => lit,
                None => continue,
            }
        } else {
            format_vv_value(vm, val)
        };
        vars.push(LiveVar {
            key: vm.sym_str(s).to_owned(),
            value: formatted,
        });
    }
    vars.sort_by(|a, b| a.key.cmp(&b.key));
    vars
}

fn summarize_atom(vm: &Vm, id: ObjId) -> Option<LiveAtomSummary> {
    let obj = vm.obj(id)?;
    let name = obj
        .vars
        .get_sym(sym::NAME)
        .map(|v| crate::text::strip_markers(&vm.flat(v)))
        .unwrap_or_default();
    let icon = match obj.vars.get_sym(sym::ICON) {
        Some(Value::Resource(r)) => Some(r.as_ref().replace('\\', "/")),
        Some(Value::Text(t)) => {
            let s = t.flat();
            (!s.is_empty()).then(|| s.to_string())
        }
        Some(Value::Icon(iid)) => Some(format!("icon(#{})", iid.0)),
        _ => None,
    };
    let icon_state = match obj.vars.get_sym(sym::ICON_STATE) {
        Some(Value::Text(t)) => Some(t.flat().to_string()),
        _ => None,
    };
    let dir = obj
        .vars
        .get_sym(sym::DIR)
        .and_then(Value::as_num)
        .map(|n| n as i32)
        .unwrap_or(2);
    let color = match obj.vars.get_sym(sym::COLOR) {
        Some(Value::Text(t)) => Some(t.flat().to_string()),
        Some(Value::Null) | None => None,
        Some(other) => Some(format_vv_value(vm, other)),
    };
    let layer = obj.vars.get_sym(sym::LAYER).and_then(Value::as_num);
    let plane = obj.vars.get_sym(sym::PLANE).and_then(Value::as_num);
    let own_vars = collect_own_override_vars(vm, obj, false);

    Some(LiveAtomSummary {
        id: id.0,
        kind: kind_str(obj.kind).to_owned(),
        path: vm.type_path(obj.ty).to_owned(),
        name,
        icon,
        icon_state,
        dir,
        color,
        layer,
        plane,
        own_vars,
    })
}

fn handle_vv_tile(vm: &Vm, x: i32, y: i32, z: i32) -> MappingReply {
    if let Err(reply) = validate_coords(vm, x, y, z) {
        return reply;
    }
    let Some(&turf_id) = vm.grid.get(&(x, y, z)) else {
        return (
            404,
            json!({
                "ok": false,
                "error": format!("no turf at ({x}, {y}, {z})"),
            }),
        );
    };
    let Some(turf_summary) = summarize_atom(vm, turf_id) else {
        return (
            404,
            json!({
                "ok": false,
                "error": format!("turf #{} at ({x}, {y}, {z}) is missing", turf_id.0),
            }),
        );
    };
    let area_id = vm
        .obj(turf_id)
        .and_then(|t| t.loc)
        .filter(|&aid| vm.obj(aid).is_some_and(|o| o.kind == Kind::Area));
    let area_summary = area_id.and_then(|aid| summarize_atom(vm, aid));

    let mut movables = Vec::new();
    let mut truncated = false;
    if let Some(turf) = vm.obj(turf_id) {
        for cid in turf.contents.iter() {
            if vm.obj(cid).is_none() {
                continue;
            }
            if movables.len() >= MAX_VV_TILE_MOVABLES {
                truncated = true;
                break;
            }
            if let Some(summary) = summarize_atom(vm, cid) {
                movables.push(summary);
            }
        }
    }

    let mut atoms = Vec::with_capacity(movables.len() + 2);
    atoms.extend(movables.iter().cloned());
    atoms.push(turf_summary.clone());
    if let Some(area) = &area_summary {
        atoms.push(area.clone());
    }

    (
        200,
        json!({
            "ok": true,
            "x": x,
            "y": y,
            "z": z,
            "turf": turf_summary,
            "area": area_summary,
            "movables": movables,
            "atoms": atoms,
            "truncated": truncated,
        }),
    )
}

fn handle_vv_obj(vm: &Vm, id: u32) -> MappingReply {
    let oid = ObjId(id);
    let Some(obj) = vm.obj(oid) else {
        return (
            404,
            json!({
                "ok": false,
                "error": format!("object #{id} not found"),
            }),
        );
    };

    let own_vars = collect_own_override_vars(vm, obj, false);
    let mut all_vars: BTreeMap<String, String> = BTreeMap::new();
    for (slot, &s) in obj.vars.defaults.syms.iter().enumerate() {
        let val = obj.vars.defaults.at(slot);
        all_vars.insert(vm.sym_str(s).to_owned(), format_vv_value(vm, val));
    }
    for (&s, val) in obj.vars.own.iter() {
        all_vars.insert(vm.sym_str(s).to_owned(), format_vv_value(vm, val));
    }

    // Populate computed built-in vars so VV reflects live runtime state.
    all_vars.insert("type".to_owned(), vm.type_path(obj.ty).to_owned());
    let parent_str = vm
        .parent_type_of(obj.ty)
        .map(|p| vm.type_path(p).to_owned())
        .unwrap_or_else(|| "null".to_owned());
    all_vars.insert("parent_type".to_owned(), parent_str);

    let xyz = vm.atom_var_coords(oid);
    if obj.kind.is_atom() {
        all_vars.insert("x".to_owned(), xyz.0.to_string());
        all_vars.insert("y".to_owned(), xyz.1.to_string());
        all_vars.insert("z".to_owned(), xyz.2.to_string());
        let loc_str = match obj.loc {
            Some(l) => format_vv_value(vm, &Value::Ref(l)),
            None => "null".to_owned(),
        };
        all_vars.insert("loc".to_owned(), loc_str);
    }

    let vars: Vec<LiveVar> = all_vars
        .into_iter()
        .map(|(key, value)| LiveVar { key, value })
        .collect();
    let contents: Vec<u32> = obj
        .contents
        .iter()
        .take(MAX_VV_TILE_MOVABLES)
        .map(|c| c.0)
        .collect();

    let obj_name = obj
        .vars
        .get_sym(sym::NAME)
        .map(|v| crate::text::strip_markers(&vm.flat(v)))
        .unwrap_or_default();

    (
        200,
        json!({
            "ok": true,
            "id": id,
            "kind": kind_str(obj.kind),
            "path": vm.type_path(obj.ty),
            "name": obj_name,
            "loc": obj.loc.map(|l| l.0),
            "xyz": [xyz.0, xyz.1, xyz.2],
            "contents_count": obj.contents.len(),
            "contents": contents,
            "own_vars": own_vars,
            "vars": vars,
        }),
    )
}

fn handle_vv_set(vm: &mut Vm, id: u32, key: String, value: String) -> MappingReply {
    let oid = ObjId(id);
    let Some(kind) = vm.obj(oid).map(|o| o.kind) else {
        return (
            404,
            json!({
                "ok": false,
                "error": format!("object #{id} not found"),
            }),
        );
    };
    if kind == Kind::Appearance {
        return (
            400,
            json!({
                "ok": false,
                "error": format!("cannot modify immutable appearance #{id}"),
            }),
        );
    }
    let key = key.trim().to_owned();
    if key.is_empty() {
        return (
            400,
            json!({
                "ok": false,
                "error": "var key must not be empty",
            }),
        );
    }
    let Some(parsed) = literal_value(vm, &value) else {
        return (
            400,
            json!({
                "ok": false,
                "error": format!("invalid DM literal value: {value}"),
            }),
        );
    };

    let before_xyz = vm.coords(oid);
    if let Err(err) = vm.set_var(&Value::Ref(oid), &key, parsed) {
        return (
            400,
            json!({
                "ok": false,
                "error": err.msg,
            }),
        );
    }

    vm.atom_app_cache.remove(&oid);
    if let Some(obj) = vm.obj_mut(oid) {
        obj.vars.bump_rev();
    }
    let after_xyz = vm.coords(oid);
    let affects_los = matches!(
        key.as_str(),
        "opacity" | "density" | "loc" | "x" | "y" | "z"
    );
    mark_tile_dirty(vm, before_xyz, affects_los);
    if after_xyz != before_xyz {
        mark_tile_dirty(vm, after_xyz, affects_los);
    }

    let formatted = vm
        .get_var(&Value::Ref(oid), &key)
        .map(|v| format_vv_value(vm, &v))
        .unwrap_or(value);

    (
        200,
        json!({
            "ok": true,
            "id": id,
            "key": key,
            "value": formatted,
        }),
    )
}

fn handle_vv_spawn(
    vm: &mut Vm,
    path: String,
    x: i32,
    y: i32,
    z: i32,
    vars: Vec<(String, String)>,
    skip_new: bool,
) -> MappingReply {
    if let Err(reply) = validate_coords(vm, x, y, z) {
        return reply;
    }
    let Some(&turf_id) = vm.grid.get(&(x, y, z)) else {
        return (
            404,
            json!({
                "ok": false,
                "error": format!("no turf at ({x}, {y}, {z})"),
            }),
        );
    };
    let Some(ty) = vm.find_type(path.trim()) else {
        return (
            404,
            json!({
                "ok": false,
                "error": format!("unknown type path: {path}"),
            }),
        );
    };
    let kind = vm.kind_of_type(ty);
    if !kind.is_movable() && kind != Kind::Turf {
        return (
            400,
            json!({
                "ok": false,
                "error": format!("cannot spawn {} type '{path}' on a tile (expected /obj, /mob, or /turf)", kind_str(kind)),
            }),
        );
    }

    // Parse all var literals upfront before mutating the VM heap.
    let mut parsed_vars: Vec<(String, Value)> = Vec::with_capacity(vars.len());
    for (k, raw) in &vars {
        let k = k.trim();
        if k.is_empty() {
            return (
                400,
                json!({ "ok": false, "error": "var key must not be empty" }),
            );
        }
        let Some(v) = literal_value(vm, raw) else {
            return (
                400,
                json!({
                    "ok": false,
                    "error": format!("invalid DM literal for var '{k}': {raw}"),
                }),
            );
        };
        parsed_vars.push((k.to_owned(), v));
    }

    let fresh = match vm.instantiate(ty) {
        Ok(id) => id,
        Err(err) => {
            return (
                400,
                json!({
                    "ok": false,
                    "error": format!("failed to instantiate {path}: {}", err.msg),
                }),
            );
        }
    };

    let target_id = if kind == Kind::Turf {
        let old_ty = vm.obj(turf_id).map(|o| o.ty);
        let used_change_turf = !skip_new
            && old_ty.is_some_and(|ot| vm.find_proc(ot, "ChangeTurf").is_some())
            && {
                let res = vm.run_task(move |vm| {
                    vm.try_depth += 1;
                    let r = vm.call_proc(
                        Value::Ref(turf_id),
                        "ChangeTurf",
                        vec![(None, Value::Path(ty))],
                        Value::Null,
                    );
                    vm.try_depth -= 1;
                    r
                });
                matches!(res, Some(Ok(_))) && vm.obj(turf_id).is_some_and(|o| o.ty == ty)
            };
        if used_change_turf {
            // Release the unused pre-instantiated turf object.
            let _ = vm.delete(fresh);
        } else {
            replace_turf_preserving_runtime(vm, turf_id, fresh, &[]);
        }
        turf_id
    } else {
        vm.relocate(fresh, Some(turf_id));
        fresh
    };

    // Apply initial var overrides before New() (matching DM prefab / map semantics).
    let mut warnings: Vec<String> = Vec::new();
    for (k, v) in &parsed_vars {
        if let Err(err) = vm.set_var(&Value::Ref(target_id), k, v.clone()) {
            warnings.push(format!("var {k}: {}", err.msg));
        }
    }

    if !skip_new {
        // If ChangeTurf already ran and initialized the turf, skip calling New() a second time.
        let already_initialized_turf = kind == Kind::Turf
            && vm.obj(target_id).is_some_and(|o| {
                o.vars.own.iter().any(|(&s, _)| {
                    matches!(
                        vm.sym_str(s),
                        "lighting_object" | "lighting_corners_initialised" | "air"
                    )
                })
            });
        if !already_initialized_turf {
            let new_args = if kind == Kind::Turf {
                Vec::new()
            } else {
                vec![(None, Value::Ref(turf_id))]
            };
            if let Some(Err(err)) = vm.run_task(move |vm| {
                vm.try_depth += 1;
                let res = vm.call_proc(Value::Ref(target_id), "New", new_args, Value::Null);
                vm.try_depth -= 1;
                res
            }) {
                warnings.push(format!("New() runtime error: {}", err.msg));
            }
        }
        // Re-apply explicit vars if the atom survived New() so user overrides win.
        if vm.obj(target_id).is_some() {
            for (k, v) in parsed_vars {
                let _ = vm.set_var(&Value::Ref(target_id), &k, v);
            }
        }
    }

    if vm.obj(target_id).is_some() {
        vm.atom_app_cache.remove(&target_id);
        if let Some(obj) = vm.obj_mut(target_id) {
            obj.vars.bump_rev();
        }
    }
    mark_tile_dirty(vm, Some((x, y, z)), true);

    let Some(atom) = summarize_atom(vm, target_id) else {
        return (
            200,
            json!({
                "ok": true,
                "atom": null,
                "deleted_in_new": true,
                "warnings": warnings,
            }),
        );
    };

    (
        200,
        json!({
            "ok": true,
            "atom": atom,
            "warnings": warnings,
        }),
    )
}

fn handle_vv_delete(vm: &mut Vm, id: u32) -> MappingReply {
    let oid = ObjId(id);
    let Some(kind) = vm.obj(oid).map(|o| o.kind) else {
        return (
            404,
            json!({
                "ok": false,
                "error": format!("object #{id} not found"),
            }),
        );
    };
    if matches!(
        kind,
        Kind::Turf | Kind::Area | Kind::World | Kind::Client | Kind::Appearance
    ) || !kind.is_movable()
    {
        return (
            400,
            json!({
                "ok": false,
                "error": format!("cannot delete {} object #{id}", kind_str(kind)),
            }),
        );
    }
    if is_connected_client_mob(vm, oid) {
        return (
            400,
            json!({
                "ok": false,
                "error": format!("cannot delete connected client mob #{id}"),
            }),
        );
    }

    let xyz = vm.coords(oid);
    let result = vm.run_task(move |vm| vm.delete_with_usr(oid, Value::Null).map(Value::bool));
    let detached = match &result {
        None => true,
        Some(Ok(v)) => v.truthy(),
        Some(Err(_)) => false,
    };
    if !detached && vm.obj(oid).is_some() {
        let reason = match result {
            Some(Err(err)) => format!("delete #{id} failed in Del(): {}", err.msg),
            _ => format!("#{id} is still there after its Del()"),
        };
        return (400, json!({ "ok": false, "error": reason }));
    }
    mark_tile_dirty(vm, xyz, true);

    (
        200,
        json!({
            "ok": true,
            "id": id,
            "deleted": true,
        }),
    )
}

// ---------------------------------------------------------------------------
// Two-Way Live Map Sync (`PatchTiles` & `CaptureTiles`)

fn apply_prefab_vars(vm: &mut Vm, id: ObjId, vars: &[LiveVar], warnings: &mut Vec<String>) {
    for lv in vars {
        let key = lv.key.trim();
        if key.is_empty() {
            continue;
        }
        let Some(val) = literal_value(vm, &lv.value) else {
            warnings.push(format!("atom #{}.{key}: invalid literal '{}'", id.0, lv.value));
            continue;
        };
        if let Err(err) = vm.set_var(&Value::Ref(id), key, val) {
            warnings.push(format!("atom #{}.{key}: {}", id.0, err.msg));
        }
    }
}

fn area_matches_prefab(vm: &Vm, area_id: ObjId, ty: dm::objtree::NodeIndex, vars: &[LiveVar]) -> bool {
    let Some(obj) = vm.obj(area_id) else {
        return false;
    };
    if obj.ty != ty {
        return false;
    }
    let current = collect_own_override_vars(vm, obj, true);
    let mut want: Vec<LiveVar> = vars
        .iter()
        .filter_map(|lv| {
            let parsed = literal_value(vm, &lv.value)?;
            let sym = vm.sym_opt(lv.key.trim());
            if let Some(s) = sym {
                if obj
                    .vars
                    .defaults
                    .get(s)
                    .is_some_and(|def| same_literal_value(&parsed, def))
                {
                    return None;
                }
            }
            Some(LiveVar {
                key: lv.key.trim().to_owned(),
                value: format_dm_literal(vm, &parsed)?,
            })
        })
        .collect();
    want.sort_by(|a, b| a.key.cmp(&b.key));
    current == want
}

fn resolve_patch_area(
    vm: &mut Vm,
    current_area: Option<ObjId>,
    ty: dm::objtree::NodeIndex,
    vars: &[LiveVar],
    warnings: &mut Vec<String>,
) -> Option<ObjId> {
    if let Some(cur) = current_area {
        if area_matches_prefab(vm, cur, ty, vars) {
            return Some(cur);
        }
    }
    if vars.is_empty() {
        if let Some(&existing) = vm.areas.get(&ty) {
            if vm.obj(existing).is_some() {
                return Some(existing);
            }
        }
        match vm.instantiate(ty) {
            Ok(id) => {
                vm.areas.insert(ty, id);
                Some(id)
            }
            Err(err) => {
                warnings.push(format!("instantiate area {}: {}", vm.type_path(ty), err.msg));
                None
            }
        }
    } else {
        match vm.instantiate(ty) {
            Ok(id) => {
                apply_prefab_vars(vm, id, vars, warnings);
                Some(id)
            }
            Err(err) => {
                warnings.push(format!("instantiate area {}: {}", vm.type_path(ty), err.msg));
                None
            }
        }
    }
}

/// Runtime subsystem fields on a live turf that must survive direct `replace_turf`
/// when `ChangeTurf` is unavailable (non-TG worlds or minimal fixtures).
const PRESERVED_TURF_RUNTIME_VARS: &[&str] = &[
    "lighting_object",
    "lighting_corner_NE",
    "lighting_corner_NW",
    "lighting_corner_SE",
    "lighting_corner_SW",
    "lighting_corners_initialised",
    "air",
    "atmos_adjacent_turfs",
    "baseturfs",
    "luminosity",
];

fn is_lighting_system_movable(vm: &Vm, id: ObjId, turf_id: ObjId) -> bool {
    let Some(obj) = vm.obj(id) else {
        return false;
    };
    let path = vm.type_path(obj.ty);
    if path == "/atom/movable/lighting_object"
        || path.starts_with("/atom/movable/lighting_object/")
        || path == "/atom/movable/lighting_mask"
        || path.starts_with("/atom/movable/lighting_mask/")
    {
        return true;
    }
    // Also protect any movable referenced directly by the turf's `lighting_object` var.
    vm.sym_opt("lighting_object").is_some_and(|lo_sym| {
        vm.obj(turf_id)
            .and_then(|t| t.vars.get_sym(lo_sym))
            .and_then(Value::as_ref)
            == Some(id)
    })
}

/// Replace `turf_id` with `fresh` while preserving runtime lighting/atmos state
/// and lighting `vis_contents` entries so live patching never creates black or
/// vacuum tiles on codebases without `/turf/proc/ChangeTurf`.
fn replace_turf_preserving_runtime(
    vm: &mut Vm,
    turf_id: ObjId,
    fresh: ObjId,
    explicit_vars: &[LiveVar],
) {
    let mut saved_vars: Vec<(String, Value)> = Vec::new();
    let mut saved_vis_lights: Vec<ObjId> = Vec::new();

    if let Some(old_turf) = vm.obj(turf_id) {
        for &key in PRESERVED_TURF_RUNTIME_VARS {
            if explicit_vars.iter().any(|lv| lv.key.trim() == key) {
                continue;
            }
            if let Some(s) = vm.sym_opt(key) {
                if let Some((_, val)) = old_turf.vars.own.iter().find(|(&k, _)| k == s) {
                    saved_vars.push((key.to_owned(), val.clone()));
                }
            }
        }
    }
    if let Some(vc) = vm.vis_contents_lists.get(&turf_id) {
        for item in &vc.borrow().items {
            if let Some(cid) = item.as_ref() {
                if is_lighting_system_movable(vm, cid, turf_id) {
                    saved_vis_lights.push(cid);
                }
            }
        }
    }

    vm.replace_turf(turf_id, fresh);

    for (key, val) in saved_vars {
        let _ = vm.set_var(&Value::Ref(turf_id), &key, val);
    }
    for lid in saved_vis_lights {
        if vm.obj(lid).is_some() {
            vm.vis_link_at(turf_id, &Value::Ref(lid), None);
        }
    }
}

fn movable_matches_prefab(
    vm: &Vm,
    id: ObjId,
    ty: dm::objtree::NodeIndex,
    vars: &[LiveVar],
) -> bool {
    let Some(obj) = vm.obj(id) else {
        return false;
    };
    if obj.ty != ty {
        return false;
    }
    let current = collect_own_override_vars(vm, obj, true);
    let mut want: Vec<LiveVar> = vars
        .iter()
        .filter_map(|lv| {
            let key = lv.key.trim();
            if key.is_empty() {
                return None;
            }
            let parsed = literal_value(vm, &lv.value)?;
            if let Some(s) = vm.sym_opt(key) {
                if obj
                    .vars
                    .defaults
                    .get(s)
                    .is_some_and(|def| same_literal_value(&parsed, def))
                {
                    return None;
                }
            }
            Some(LiveVar {
                key: key.to_owned(),
                value: format_dm_literal(vm, &parsed)?,
            })
        })
        .collect();
    want.sort_by(|a, b| a.key.cmp(&b.key));
    current == want
}

fn handle_patch_tiles(vm: &mut Vm, edits: Vec<LiveTilePatch>) -> MappingReply {
    if edits.len() > MAX_PATCH_TILES {
        return (
            400,
            json!({
                "ok": false,
                "error": format!("too many tile edits ({} > max {MAX_PATCH_TILES})", edits.len()),
            }),
        );
    }
    for edit in &edits {
        if let Err(reply) = validate_coords(vm, edit.x, edit.y, edit.z) {
            return reply;
        }
    }

    let mut applied = 0usize;
    let mut dirty_chunks: HashSet<(i32, i32, i32)> = HashSet::default();
    let mut warnings: Vec<String> = Vec::new();

    for edit in edits {
        let pos = (edit.x, edit.y, edit.z);
        let Some(&turf_id) = vm.grid.get(&pos) else {
            warnings.push(format!("no turf at ({}, {}, {})", edit.x, edit.y, edit.z));
            continue;
        };

        let mut turf_prefab: Option<(dm::objtree::NodeIndex, &LivePrefab)> = None;
        let mut area_prefab: Option<(dm::objtree::NodeIndex, &LivePrefab)> = None;
        let mut movable_prefabs: Vec<(dm::objtree::NodeIndex, &LivePrefab)> = Vec::new();

        for prefab in &edit.stack {
            let path = prefab.path.trim();
            let Some(ty) = vm.find_type(path) else {
                warnings.push(format!("unknown type path '{path}' at ({}, {}, {})", edit.x, edit.y, edit.z));
                continue;
            };
            match vm.kind_of_type(ty) {
                Kind::Turf => turf_prefab = Some((ty, prefab)),
                Kind::Area => area_prefab = Some((ty, prefab)),
                k if k.is_movable() => movable_prefabs.push((ty, prefab)),
                other => warnings.push(format!(
                    "ignoring non-tile {} prefab '{path}' at ({}, {}, {})",
                    kind_str(other),
                    edit.x,
                    edit.y,
                    edit.z
                )),
            }
        }

        // 1. Update turf safely:
        //    - If the turf type did NOT change, keep the live turf intact so runtime
        //      `air`, `atmos_adjacent_turfs`, `lighting_object`, `lighting_corner_*`,
        //      and `vis_contents` are never wiped when editing objects on top of it.
        //    - If the turf type DID change, prefer TGStation's `/turf/proc/ChangeTurf`
        //      so lighting + atmospherics + smoothing re-initialize natively; otherwise
        //      fall back to `replace_turf_preserving_runtime`.
        if let Some((turf_ty, prefab)) = turf_prefab {
            let current_ty = vm.obj(turf_id).map(|o| o.ty);
            if current_ty == Some(turf_ty) {
                apply_prefab_vars(vm, turf_id, &prefab.vars, &mut warnings);
                vm.atom_app_cache.remove(&turf_id);
                if let Some(t) = vm.obj_mut(turf_id) {
                    t.vars.bump_rev();
                }
            } else {
                let changed_via_proc = current_ty
                    .is_some_and(|ot| vm.find_proc(ot, "ChangeTurf").is_some())
                    && {
                        match vm.run_task(move |vm| {
                            vm.try_depth += 1;
                            let r = vm.call_proc(
                                Value::Ref(turf_id),
                                "ChangeTurf",
                                vec![(None, Value::Path(turf_ty))],
                                Value::Null,
                            );
                            vm.try_depth -= 1;
                            r
                        }) {
                            Some(Ok(_)) => vm.obj(turf_id).is_some_and(|o| o.ty == turf_ty),
                            Some(Err(err)) => {
                                warnings.push(format!(
                                    "ChangeTurf({}) at ({}, {}, {}) failed, using fallback: {}",
                                    prefab.path, edit.x, edit.y, edit.z, err.msg
                                ));
                                false
                            }
                            None => false,
                        }
                    };
                if changed_via_proc {
                    apply_prefab_vars(vm, turf_id, &prefab.vars, &mut warnings);
                    vm.atom_app_cache.remove(&turf_id);
                    if let Some(t) = vm.obj_mut(turf_id) {
                        t.vars.bump_rev();
                    }
                } else {
                    match vm.instantiate(turf_ty) {
                        Ok(fresh) => {
                            replace_turf_preserving_runtime(vm, turf_id, fresh, &prefab.vars);
                            apply_prefab_vars(vm, turf_id, &prefab.vars, &mut warnings);
                            vm.atom_app_cache.remove(&turf_id);
                            if let Some(t) = vm.obj_mut(turf_id) {
                                t.vars.bump_rev();
                            }
                        }
                        Err(err) => warnings.push(format!(
                            "instantiate turf {} at ({}, {}, {}): {}",
                            prefab.path, edit.x, edit.y, edit.z, err.msg
                        )),
                    }
                }
            }
        }

        // 2. Update tile's area if an area prefab was provided.
        if let Some((area_ty, prefab)) = area_prefab {
            let current_area = vm
                .obj(turf_id)
                .and_then(|t| t.loc)
                .filter(|&a| vm.obj(a).is_some_and(|o| o.kind == Kind::Area));
            if let Some(area_id) =
                resolve_patch_area(vm, current_area, area_ty, &prefab.vars, &mut warnings)
            {
                if current_area != Some(area_id) {
                    vm.relocate(turf_id, Some(area_id));
                }
            }
        }

        // 3. Reconcile existing movables anchored on this tile:
        //    - Never remove connected client mobs or lighting system movables.
        //    - Preserve existing movables that already match an entry in `movable_prefabs`
        //      (keeps live pipe/power networks, smoothing, and contents intact).
        let existing: Vec<ObjId> = vm
            .obj(turf_id)
            .map(|t| t.contents.to_vec())
            .unwrap_or_default();
        let mut matched_prefab = vec![false; movable_prefabs.len()];
        for cid in existing {
            let is_anchored_movable = vm
                .obj(cid)
                .is_some_and(|o| o.kind.is_movable() && o.loc == Some(turf_id));
            if !is_anchored_movable
                || is_connected_client_mob(vm, cid)
                || is_lighting_system_movable(vm, cid, turf_id)
            {
                continue;
            }
            if let Some(idx) = movable_prefabs.iter().enumerate().find_map(|(i, &(ty, prefab))| {
                (!matched_prefab[i] && movable_matches_prefab(vm, cid, ty, &prefab.vars))
                    .then_some(i)
            }) {
                matched_prefab[idx] = true;
                continue;
            }
            if let Some(Err(err)) = vm.run_task(move |vm| vm.delete(cid).map(|()| Value::Null)) {
                warnings.push(format!("delete #{} during patch: {}", cid.0, err.msg));
            }
            if vm.obj(cid).is_some() {
                vm.relocate(cid, None);
            }
        }

        // 4. Spawn newly added movables from the tile stack with their var overrides.
        for (idx, (ty, prefab)) in movable_prefabs.into_iter().enumerate() {
            if matched_prefab[idx] {
                continue;
            }
            match vm.instantiate(ty) {
                Ok(id) => {
                    apply_prefab_vars(vm, id, &prefab.vars, &mut warnings);
                    vm.relocate(id, Some(turf_id));
                    vm.atom_app_cache.remove(&id);
                    if let Some(obj) = vm.obj_mut(id) {
                        obj.vars.bump_rev();
                    }
                }
                Err(err) => warnings.push(format!(
                    "instantiate {} at ({}, {}, {}): {}",
                    prefab.path, edit.x, edit.y, edit.z, err.msg
                )),
            }
        }

        mark_tile_dirty(vm, Some(pos), true);
        let (cx, _) = tile_to_chunk(edit.x);
        let (cy, _) = tile_to_chunk(edit.y);
        dirty_chunks.insert((edit.z, cx, cy));
        applied += 1;
    }

    (
        200,
        json!({
            "ok": true,
            "applied": applied,
            "dirty_chunks": dirty_chunks.len(),
            "warnings": warnings,
        }),
    )
}

fn capture_prefab(vm: &Vm, id: ObjId) -> Option<LivePrefab> {
    let obj = vm.obj(id)?;
    Some(LivePrefab {
        kind: kind_str(obj.kind).to_owned(),
        path: vm.type_path(obj.ty).to_owned(),
        vars: collect_own_override_vars(vm, obj, true),
    })
}

fn handle_capture_tiles(
    vm: &Vm,
    x: i32,
    y: i32,
    z: i32,
    width: i32,
    height: i32,
    strip_runtime_noise: bool,
) -> MappingReply {
    if !(1..=MAX_CAPTURE_DIM).contains(&width) || !(1..=MAX_CAPTURE_DIM).contains(&height) {
        return (
            400,
            json!({
                "ok": false,
                "error": format!("width and height must be between 1 and {MAX_CAPTURE_DIM}"),
            }),
        );
    }
    if let Err(reply) = validate_coords(vm, x, y, z) {
        return reply;
    }

    let x_end = x.saturating_add(width - 1).min(vm.maxx);
    let y_end = y.saturating_add(height - 1).min(vm.maxy);
    let actual_w = (x_end - x + 1).max(0);
    let actual_h = (y_end - y + 1).max(0);
    let mut tiles = Vec::with_capacity((actual_w * actual_h) as usize);

    for ty_y in y..=y_end {
        for tx_x in x..=x_end {
            let Some(&turf_id) = vm.grid.get(&(tx_x, ty_y, z)) else {
                continue;
            };
            let mut stack = Vec::new();
            if let Some(turf) = vm.obj(turf_id) {
                for cid in turf.contents.iter() {
                    let Some(obj) = vm.obj(cid) else { continue };
                    if !obj.kind.is_movable() || obj.loc != Some(turf_id) {
                        continue;
                    }
                    if is_excluded_from_capture(vm, cid, strip_runtime_noise) {
                        continue;
                    }
                    if let Some(prefab) = capture_prefab(vm, cid) {
                        stack.push(prefab);
                    }
                }
            }
            if let Some(turf_prefab) = capture_prefab(vm, turf_id) {
                stack.push(turf_prefab);
            }
            if let Some(area_id) = vm
                .obj(turf_id)
                .and_then(|t| t.loc)
                .filter(|&aid| vm.obj(aid).is_some_and(|o| o.kind == Kind::Area))
            {
                if let Some(area_prefab) = capture_prefab(vm, area_id) {
                    stack.push(area_prefab);
                }
            }
            tiles.push(LiveTilePatch {
                x: tx_x,
                y: ty_y,
                z,
                stack,
            });
        }
    }

    (
        200,
        json!({
            "ok": true,
            "x": x,
            "y": y,
            "z": z,
            "width": actual_w,
            "height": actual_h,
            "strip_runtime_noise": strip_runtime_noise,
            "tiles": tiles,
        }),
    )
}

const MAX_MAP_AREAS_RETURNED: usize = 512;

fn handle_map_areas(vm: &Vm, z: i32) -> MappingReply {
    if vm.maxz < 1 || z < 1 || z > vm.maxz {
        return (
            400,
            json!({
                "ok": false,
                "error": format!("z={z} out of bounds (1..={})", vm.maxz.max(0)),
            }),
        );
    }

    struct AreaBounds {
        min_x: i32,
        min_y: i32,
        max_x: i32,
        max_y: i32,
        tile_count: usize,
    }

    let mut by_area: HashMap<ObjId, AreaBounds> = HashMap::default();
    for y in 1..=vm.maxy {
        for x in 1..=vm.maxx {
            let Some(&turf_id) = vm.grid.get(&(x, y, z)) else {
                continue;
            };
            let Some(area_id) = vm
                .obj(turf_id)
                .and_then(|t| t.loc)
                .filter(|&aid| vm.obj(aid).is_some_and(|o| o.kind == Kind::Area))
            else {
                continue;
            };
            by_area
                .entry(area_id)
                .and_modify(|b| {
                    b.min_x = b.min_x.min(x);
                    b.min_y = b.min_y.min(y);
                    b.max_x = b.max_x.max(x);
                    b.max_y = b.max_y.max(y);
                    b.tile_count += 1;
                })
                .or_insert(AreaBounds {
                    min_x: x,
                    min_y: y,
                    max_x: x,
                    max_y: y,
                    tile_count: 1,
                });
        }
    }

    struct AreaRow {
        area_id: u32,
        path: String,
        name: String,
        min_x: i32,
        min_y: i32,
        max_x: i32,
        max_y: i32,
        width: i32,
        height: i32,
        tile_count: usize,
        is_ruin: bool,
        is_default_space: bool,
    }

    let mut rows: Vec<AreaRow> = by_area
        .into_iter()
        .filter_map(|(aid, b)| {
            let obj = vm.obj(aid)?;
            let path = vm.type_path(obj.ty).to_owned();
            let lower = path.to_ascii_lowercase();
            let name = obj
                .vars
                .get_sym(sym::NAME)
                .and_then(value_as_clean_string)
                .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(&path).to_owned());
            let is_default_space = matches!(
                lower.as_str(),
                "/area" | "/area/space" | "/area/template_noop" | "/area/space/nearstation"
            );
            let is_ruin = lower.contains("/ruin")
                || lower.contains("/away")
                || lower.contains("/lavaland/surface/outdoors/explor")
                || lower.contains("/lavaland/surface/interior")
                || lower.contains("/shuttle");
            Some(AreaRow {
                area_id: aid.0,
                path,
                name,
                min_x: b.min_x,
                min_y: b.min_y,
                max_x: b.max_x,
                max_y: b.max_y,
                width: (b.max_x - b.min_x + 1).max(1),
                height: (b.max_y - b.min_y + 1).max(1),
                tile_count: b.tile_count,
                is_ruin,
                is_default_space,
            })
        })
        .collect();

    rows.sort_by(|a, b| {
        a.is_default_space
            .cmp(&b.is_default_space)
            .then_with(|| b.is_ruin.cmp(&a.is_ruin))
            .then_with(|| b.tile_count.cmp(&a.tile_count))
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.area_id.cmp(&b.area_id))
    });
    let total_areas = rows.len();
    rows.truncate(MAX_MAP_AREAS_RETURNED);

    let areas_json: Vec<JsonValue> = rows
        .into_iter()
        .map(|r| {
            json!({
                "area_id": r.area_id,
                "path": r.path,
                "name": r.name,
                "min_x": r.min_x,
                "min_y": r.min_y,
                "max_x": r.max_x,
                "max_y": r.max_y,
                "width": r.width,
                "height": r.height,
                "tile_count": r.tile_count,
                "is_ruin": r.is_ruin,
                "is_default_space": r.is_default_space,
            })
        })
        .collect();

    (
        200,
        json!({
            "ok": true,
            "z": z,
            "maxx": vm.maxx,
            "maxy": vm.maxy,
            "total_areas": total_areas,
            "areas": areas_json,
        }),
    )
}

// ---------------------------------------------------------------------------
// Live Mapping Character Control (`MapClients` & `MapControl`)

fn is_ghost_mob(vm: &Vm, mob_id: ObjId) -> bool {
    let Some(obj) = vm.obj(mob_id) else {
        return false;
    };
    if obj.kind != Kind::Mob {
        return false;
    }
    if vm
        .find_type("/mob/dead/observer")
        .is_some_and(|ty| vm.is_subtype(obj.ty, ty))
        || vm
            .find_type("/mob/observer")
            .is_some_and(|ty| vm.is_subtype(obj.ty, ty))
    {
        return true;
    }
    let density = obj
        .vars
        .get_sym(sym::DENSITY)
        .and_then(Value::as_num)
        .unwrap_or(1.0);
    let sight = obj
        .vars
        .get_sym(sym::SIGHT)
        .and_then(Value::as_num)
        .map(|n| n as i32)
        .unwrap_or(0);
    density == 0.0 && (sight & GHOST_SIGHT_FLAGS) == GHOST_SIGHT_FLAGS
}

fn sorted_client_ids(vm: &Vm) -> Vec<ObjId> {
    let mut ids: Vec<ObjId> = vm.clients.keys().copied().collect();
    ids.sort_by_key(|id| id.0);
    ids
}

fn client_key_and_ckey(vm: &Vm, cid: ObjId) -> (String, String) {
    let key = vm
        .obj(cid)
        .and_then(|o| o.vars.get_sym(sym::KEY))
        .map(|v| vm.flat(v).to_string())
        .unwrap_or_default();
    let ckey = vm
        .obj(cid)
        .and_then(|o| o.vars.get_sym(sym::CKEY))
        .map(|v| vm.flat(v).to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| super::ckey(&key));
    (key, ckey)
}

fn handle_map_clients(vm: &Vm, mapping: &MappingState) -> MappingReply {
    let mut clients_out = Vec::with_capacity(vm.clients.len());
    for cid in sorted_client_ids(vm) {
        let (key, ckey) = client_key_and_ckey(vm, cid);
        let mob_id = vm.client_mob(cid);
        let (mob_path, mob_name, x, y, z, is_ghost) = match mob_id.and_then(|mid| vm.obj(mid).map(|o| (mid, o))) {
            Some((mid, mob)) => {
                let path = vm.type_path(mob.ty).to_owned();
                let name = mob
                    .vars
                    .get_sym(sym::NAME)
                    .map(|v| crate::text::strip_markers(&vm.flat(v)))
                    .unwrap_or_default();
                let coords = vm.coords(mid);
                (
                    Some(path),
                    Some(name),
                    coords.map(|c| c.0),
                    coords.map(|c| c.1),
                    coords.map(|c| c.2),
                    is_ghost_mob(vm, mid),
                )
            }
            None => (None, None, None, None, None, false),
        };
        clients_out.push(json!({
            "ckey": ckey,
            "key": key,
            "mob_id": mob_id.map(|m| m.0),
            "mob_path": mob_path,
            "mob_name": mob_name,
            "x": x,
            "y": y,
            "z": z,
            "is_ghost": is_ghost,
        }));
    }

    (
        200,
        json!({
            "ok": true,
            "paused": mapping.paused,
            "tick": vm.tick_count,
            "clients": clients_out,
        }),
    )
}

fn resolve_target_client(vm: &Vm, ckey: Option<&str>) -> Result<ObjId, MappingReply> {
    let ids = sorted_client_ids(vm);
    if ids.is_empty() {
        return Err((
            409,
            json!({
                "ok": false,
                "error": "no_connected_client",
                "message": "No live client connected yet. Open the Live View or Native Client window first.",
            }),
        ));
    }
    let want = ckey
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(super::ckey)
        .filter(|s| !s.is_empty());
    let Some(want) = want else {
        if ids.len() == 1 {
            return Ok(ids[0]);
        }
        return Err((
            400,
            json!({
                "ok": false,
                "error": "target_client_required",
                "message": format!(
                    "{} live clients are connected; specify an explicit target ckey to avoid affecting another player.",
                    ids.len()
                ),
            }),
        ));
    };
    for cid in ids {
        let (_, ck) = client_key_and_ckey(vm, cid);
        if ck.eq_ignore_ascii_case(&want) {
            return Ok(cid);
        }
    }
    Err((
        404,
        json!({
            "ok": false,
            "error": "client_not_found",
            "message": format!("No connected client matching ckey '{want}'."),
        }),
    ))
}

fn resolve_control_turf(
    vm: &Vm,
    fallback_mob: Option<ObjId>,
    x: Option<i32>,
    y: Option<i32>,
    z: Option<i32>,
) -> Result<(ObjId, (i32, i32, i32)), MappingReply> {
    let maxx = vm.maxx.max(1);
    let maxy = vm.maxy.max(1);
    let maxz = vm.maxz.max(1);
    let default_xyz = fallback_mob
        .and_then(|mid| vm.coords(mid))
        .unwrap_or(((maxx + 1) / 2, (maxy + 1) / 2, 1));
    let tx = x.unwrap_or(default_xyz.0).clamp(1, maxx);
    let ty = y.unwrap_or(default_xyz.1).clamp(1, maxy);
    let tz = z.unwrap_or(default_xyz.2).clamp(1, maxz);

    if let Some(&turf_id) = vm.grid.get(&(tx, ty, tz)) {
        return Ok((turf_id, (tx, ty, tz)));
    }
    if let Some(open) = vm.first_open_turf() {
        let xyz = vm.coords(open).unwrap_or((tx, ty, tz));
        return Ok((open, xyz));
    }
    Err((
        404,
        json!({
            "ok": false,
            "error": "no_turf",
            "message": format!("No turf available at ({tx}, {ty}, {tz})"),
        }),
    ))
}

fn resolve_mob_type(
    vm: &Vm,
    explicit: Option<&str>,
    candidates: &[&str],
    include_world_mob: bool,
) -> Result<dm::objtree::NodeIndex, MappingReply> {
    if let Some(raw) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        let Some(ty) = vm.find_type(raw) else {
            return Err((
                404,
                json!({
                    "ok": false,
                    "error": "unknown_type",
                    "message": format!("Unknown mob type path: {raw}"),
                }),
            ));
        };
        if vm.kind_of_type(ty) != Kind::Mob {
            return Err((
                400,
                json!({
                    "ok": false,
                    "error": "invalid_mob_type",
                    "message": format!("Type '{raw}' is not a /mob subtype"),
                }),
            ));
        }
        return Ok(ty);
    }

    for &path in candidates {
        if let Some(ty) = vm.find_type(path) {
            if vm.kind_of_type(ty) == Kind::Mob {
                return Ok(ty);
            }
        }
    }

    if include_world_mob {
        if let Some(Value::Path(wty)) = vm.obj(vm.world).and_then(|w| w.vars.get_sym(sym::MOB)) {
            if vm.kind_of_type(*wty) == Kind::Mob {
                return Ok(*wty);
            }
        }
    }

    if let Some(ty) = vm.find_type("/mob") {
        return Ok(ty);
    }

    Err((
        500,
        json!({
            "ok": false,
            "error": "mob_type_unavailable",
            "message": "No valid /mob type found in compiled ObjectTree",
        }),
    ))
}

fn clear_other_disconnected_keyed_mobs_for_control(vm: &mut Vm, keep: ObjId, want_ckey: &str) {
    if want_ckey.is_empty() {
        return;
    }
    let want_lower = want_ckey.to_lowercase();
    let stale: Vec<ObjId> = vm.world_by_kind[Kind::Mob as usize]
        .iter()
        .filter(|&other| {
            other != keep
                && vm.obj(other).is_some_and(|mob| {
                    matches!(mob.vars.get_sym(sym::CLIENT), None | Some(Value::Null))
                        && matches!(
                            mob.vars.get_sym(sym::CKEY),
                            Some(Value::Text(ck)) if ck.flat().to_lowercase() == want_lower
                        )
                })
        })
        .collect();
    for other in stale {
        let old_keyed = vm.obj(other).is_some_and(|o| {
            o.kind == Kind::Mob
                && o.vars
                    .get_sym(sym::KEY)
                    .is_some_and(|key| matches!(key, Value::Text(text) if !text.flat().is_empty()))
        });
        vm.gc_assign_own_sym(other, sym::KEY, Value::Null);
        vm.gc_assign_own_sym(other, sym::CKEY, Value::Null);
        vm.gc_sync_mob_key(other, old_keyed, false);
        vm.gc_queue_candidate(other);
    }
}

fn reset_client_view_caches(vm: &mut Vm, client_id: ObjId) {
    if let Some(conn) = vm.clients.get_mut(&client_id) {
        conn.last_view.clear();
        if let Some(native) = &mut conn.native { native.forget_reach(); }
        conn.last_snapshot = None;
        conn.spare_snapshot = None;
        conn.last_stat.clear();
        conn.stat_ids.clear();
        conn.early_observer_view_tick = None;
        conn.early_observer_sent_tick = None;
        conn.early_observer_view_order = None;
        conn.move_trace = None;
    }
}

fn attach_client_to_mob(
    vm: &mut Vm,
    client_id: ObjId,
    new_mob: ObjId,
    desired_turf: Option<ObjId>,
    warnings: &mut Vec<String>,
) -> Result<(), MappingReply> {
    let old_mob = vm.client_mob(client_id);
    let key_val = vm
        .obj(client_id)
        .and_then(|c| c.vars.get_sym(sym::KEY))
        .cloned()
        .unwrap_or(Value::Null);
    let ckey_val = vm
        .obj(client_id)
        .and_then(|c| c.vars.get_sym(sym::CKEY))
        .cloned()
        .unwrap_or(Value::Null);
    let ckey_str = match &ckey_val {
        Value::Text(t) => t.flat().to_string(),
        _ => String::new(),
    };

    // If another connected client previously owned `new_mob`, detach its mob/eye references.
    let other_owners: Vec<ObjId> = vm
        .clients
        .keys()
        .copied()
        .filter(|&cid| cid != client_id && vm.client_mob(cid) == Some(new_mob))
        .collect();
    for other_cid in other_owners {
        vm.gc_assign_own_sym(other_cid, sym::MOB, Value::Null);
        vm.gc_assign_own_sym(other_cid, sym::EYE, Value::Null);
        vm.gc_queue_candidate(other_cid);
        reset_client_view_caches(vm, other_cid);
    }

    if !ckey_str.is_empty() {
        clear_other_disconnected_keyed_mobs_for_control(vm, new_mob, &ckey_str);
    }

    if old_mob != Some(new_mob) {
        if let Some(old) = old_mob {
            vm.clear_player_step(old);
            let old_keyed = vm.obj(old).is_some_and(|o| {
                o.kind == Kind::Mob
                    && o.vars
                        .get_sym(sym::KEY)
                        .is_some_and(|k| matches!(k, Value::Text(t) if !t.flat().is_empty()))
            });
            vm.gc_assign_own_sym(old, sym::CLIENT, Value::Null);
            vm.gc_assign_own_sym(old, sym::KEY, Value::Null);
            vm.gc_assign_own_sym(old, sym::CKEY, Value::Null);
            vm.gc_sync_mob_key(old, old_keyed, false);
            vm.gc_queue_candidate(old);
        }

        vm.clear_player_step(new_mob);
        let new_keyed = vm.obj(new_mob).is_some_and(|o| {
            o.kind == Kind::Mob
                && o.vars
                    .get_sym(sym::KEY)
                    .is_some_and(|k| matches!(k, Value::Text(t) if !t.flat().is_empty()))
        });
        let has_key = matches!(&key_val, Value::Text(t) if !t.flat().is_empty());
        vm.gc_assign_own_sym(new_mob, sym::CLIENT, Value::Ref(client_id));
        vm.gc_assign_own_sym(new_mob, sym::KEY, key_val);
        vm.gc_assign_own_sym(new_mob, sym::CKEY, ckey_val);
        vm.gc_sync_mob_key(new_mob, new_keyed, has_key);
        vm.gc_assign_own_sym(client_id, sym::MOB, Value::Ref(new_mob));
        vm.gc_assign_own_sym(client_id, sym::EYE, Value::Ref(new_mob));
        vm.gc_assign_own_sym(client_id, sym::PERSPECTIVE, Value::Num(0.0));
        vm.gc_queue_candidate(new_mob);
        vm.gc_queue_candidate(client_id);

        if let Some(old) = old_mob {
            if vm.obj(old).is_some() {
                if let Some(Err(err)) = vm.run_task(move |vm| {
                    vm.try_depth += 1;
                    let res = vm.call_proc(Value::Ref(old), "Logout", Vec::new(), Value::Ref(old));
                    vm.try_depth -= 1;
                    res
                }) {
                    warnings.push(format!("Logout() runtime error: {}", err.msg));
                }
            }
        }

        if vm.obj(new_mob).is_some() {
            if let Some(Err(err)) = vm.run_task(move |vm| {
                vm.try_depth += 1;
                let res = vm.call_proc(
                    Value::Ref(new_mob),
                    "Login",
                    Vec::new(),
                    Value::Ref(new_mob),
                );
                vm.try_depth -= 1;
                res
            }) {
                warnings.push(format!("Login() runtime error: {}", err.msg));
            }
        }
    }

    if vm.obj(new_mob).is_none() {
        return Err((
            500,
            json!({
                "ok": false,
                "error": "mob_deleted_in_login",
                "message": format!("Mob #{} was deleted during Login()", new_mob.0),
                "warnings": warnings,
            }),
        ));
    }

    // Re-assert desired turf if Login() warped the mob to a fixed lobby/spawn landmark.
    if let Some(turf_id) = desired_turf {
        if vm.obj(turf_id).is_some() && vm.obj(new_mob).and_then(|o| o.loc) != Some(turf_id) {
            vm.relocate(new_mob, Some(turf_id));
            vm.clear_player_step(new_mob);
        }
    }

    // Ensure client mob/eye point cleanly at `new_mob`.
    vm.gc_assign_own_sym(client_id, sym::MOB, Value::Ref(new_mob));
    vm.gc_assign_own_sym(client_id, sym::EYE, Value::Ref(new_mob));
    vm.gc_assign_own_sym(client_id, sym::PERSPECTIVE, Value::Num(0.0));
    vm.gc_assign_own_sym(new_mob, sym::GLIDE_SIZE, Value::Num(0.0));
    vm.atom_app_cache.remove(&new_mob);
    if let Some(obj) = vm.obj_mut(new_mob) {
        obj.vars.bump_rev();
    }

    reset_client_view_caches(vm, client_id);
    vm.send_verbs(client_id);
    Ok(())
}

fn apply_ghost_properties(vm: &mut Vm, mob_id: ObjId, is_plain_mob: bool, warnings: &mut Vec<String>) {
    if let Err(err) = vm.set_var(&Value::Ref(mob_id), "density", Value::Num(0.0)) {
        warnings.push(format!("ghost density: {}", err.msg));
    }
    let current_sight = vm
        .obj(mob_id)
        .and_then(|o| o.vars.get_sym(sym::SIGHT))
        .and_then(Value::as_num)
        .map(|n| n as i32)
        .unwrap_or(0);
    let next_sight = current_sight | GHOST_SIGHT_FLAGS;
    if let Err(err) = vm.set_var(&Value::Ref(mob_id), "sight", Value::Num(next_sight as f32)) {
        warnings.push(format!("ghost sight: {}", err.msg));
    }
    if is_plain_mob {
        if let Err(err) = vm.set_var(&Value::Ref(mob_id), "invisibility", Value::Num(0.0)) {
            warnings.push(format!("ghost invisibility: {}", err.msg));
        }
    }
    vm.atom_app_cache.remove(&mob_id);
    if let Some(obj) = vm.obj_mut(mob_id) {
        obj.vars.bump_rev();
    }
}

/// TGStation-style atom `flags_1` bit marking that `Initialize()` has completed (`INITIALIZED_1`).
const INITIALIZED_1_FLAG: i32 = 1 << 1;

fn human_needs_initialize(vm: &Vm, mob_id: ObjId) -> bool {
    let Some(mob) = vm.obj(mob_id) else {
        return false;
    };
    if vm.find_proc(mob.ty, "Initialize").is_none() {
        return false;
    }
    let ssatoms_missing = vm
        .sym_opt("SSatoms")
        .and_then(|s| vm.globals.get(&s))
        .and_then(Value::as_ref)
        .and_then(|id| vm.obj(id))
        .is_none();
    match read_obj_var_readonly(vm, mob_id, "flags_1") {
        Some(Value::Num(n)) => ((*n as i32) & INITIALIZED_1_FLAG) == 0,
        Some(Value::Null) => true,
        _ => ssatoms_missing,
    }
}

fn ensure_human_hud(vm: &mut Vm, mob_id: ObjId, warnings: &mut Vec<String>) {
    let should_create_hud = vm.obj(mob_id).is_some_and(|mob| {
        matches!(read_obj_var_readonly(vm, mob_id, "hud_used"), Some(Value::Null))
            && vm.find_proc(mob.ty, "create_mob_hud").is_some()
    });
    if !should_create_hud {
        return;
    }
    if let Some(Err(err)) = vm.run_task(move |vm| {
        vm.try_depth += 1;
        let res = vm.call_proc(
            Value::Ref(mob_id),
            "create_mob_hud",
            Vec::new(),
            Value::Ref(mob_id),
        );
        vm.try_depth -= 1;
        res
    }) {
        warnings.push(format!("create_mob_hud() runtime error: {}", err.msg));
    }
    let hud_ref = read_obj_var_readonly(vm, mob_id, "hud_used")
        .and_then(Value::as_ref)
        .filter(|&hid| {
            vm.obj(hid)
                .is_some_and(|hobj| vm.find_proc(hobj.ty, "show_hud").is_some())
        });
    if let Some(hud_id) = hud_ref {
        if let Some(Err(err)) = vm.run_task(move |vm| {
            vm.try_depth += 1;
            let res = vm.call_proc(
                Value::Ref(hud_id),
                "show_hud",
                vec![(None, Value::Num(1.0))],
                Value::Ref(mob_id),
            );
            vm.try_depth -= 1;
            res
        }) {
            warnings.push(format!("show_hud() runtime error: {}", err.msg));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_map_control(
    vm: &mut Vm,
    mapping: &mut MappingState,
    action: String,
    ckey: Option<String>,
    x: Option<i32>,
    y: Option<i32>,
    z: Option<i32>,
    relative_z: bool,
    type_path: Option<String>,
    mob_id: Option<u32>,
    resume: bool,
) -> MappingReply {
    let action_norm = action.trim().to_ascii_lowercase();
    if !matches!(action_norm.as_str(), "human" | "ghost" | "possess" | "teleport") {
        return (
            400,
            json!({
                "ok": false,
                "error": "invalid_action",
                "message": "action must be one of: human, ghost, possess, teleport",
            }),
        );
    }

    let client_id = match resolve_target_client(vm, ckey.as_deref()) {
        Ok(cid) => cid,
        Err(reply) => return reply,
    };
    let (_, client_ckey) = client_key_and_ckey(vm, client_id);
    let mut warnings: Vec<String> = Vec::new();
    let resolved_z = resolve_control_z(vm, z, relative_z);

    match action_norm.as_str() {
        "human" | "ghost" => {
            let is_ghost = action_norm == "ghost";
            let ty = if is_ghost {
                match resolve_mob_type(
                    vm,
                    type_path.as_deref(),
                    &["/mob/dead/observer", "/mob/observer", "/mob"],
                    false,
                ) {
                    Ok(ty) => ty,
                    Err(reply) => return reply,
                }
            } else {
                match resolve_mob_type(
                    vm,
                    type_path.as_deref(),
                    &[
                        "/mob/living/carbon/human",
                        "/mob/living/simple_animal",
                        "/mob/living",
                    ],
                    true,
                ) {
                    Ok(ty) => ty,
                    Err(reply) => return reply,
                }
            };

            let fallback_mob = vm.client_mob(client_id);
            let (turf_id, (tx, ty_y, tz)) =
                match resolve_control_turf(vm, fallback_mob, x, y, resolved_z) {
                    Ok(v) => v,
                    Err(reply) => return reply,
                };

            let new_mob = match vm.instantiate(ty) {
                Ok(id) => id,
                Err(err) => {
                    return (
                        500,
                        json!({
                            "ok": false,
                            "error": "instantiate_failed",
                            "message": format!("Failed to instantiate {}: {}", vm.type_path(ty), err.msg),
                        }),
                    );
                }
            };
            vm.relocate(new_mob, Some(turf_id));

            if let Some(Err(err)) = vm.run_task(move |vm| {
                vm.try_depth += 1;
                let res = vm.call_proc(
                    Value::Ref(new_mob),
                    "New",
                    vec![(None, Value::Ref(turf_id))],
                    Value::Null,
                );
                vm.try_depth -= 1;
                res
            }) {
                warnings.push(format!("New() runtime error: {}", err.msg));
            }

            if vm.obj(new_mob).is_none() {
                return (
                    500,
                    json!({
                        "ok": false,
                        "error": "mob_deleted_in_new",
                        "message": format!("Spawned mob {} was deleted during New()", vm.type_path(ty)),
                        "warnings": warnings,
                    }),
                );
            }

            if !is_ghost && human_needs_initialize(vm, new_mob) {
                if let Some(Err(err)) = vm.run_task(move |vm| {
                    vm.try_depth += 1;
                    let res = vm.call_proc(
                        Value::Ref(new_mob),
                        "Initialize",
                        vec![(None, Value::Num(0.0))],
                        Value::Null,
                    );
                    vm.try_depth -= 1;
                    res
                }) {
                    warnings.push(format!("Initialize() runtime error: {}", err.msg));
                }
                if vm.obj(new_mob).is_none() {
                    return (
                        500,
                        json!({
                            "ok": false,
                            "error": "mob_deleted_in_initialize",
                            "message": format!(
                                "Spawned mob {} was deleted during Initialize()",
                                vm.type_path(ty)
                            ),
                            "warnings": warnings,
                        }),
                    );
                }
            }

            let is_plain_mob = vm.type_path(ty) == "/mob";
            if is_ghost {
                apply_ghost_properties(vm, new_mob, is_plain_mob, &mut warnings);
            }

            if let Err(reply) = attach_client_to_mob(vm, client_id, new_mob, Some(turf_id), &mut warnings) {
                return reply;
            }

            if !is_ghost {
                ensure_human_hud(vm, new_mob, &mut warnings);
            }

            // Re-apply ghost properties after Login() so observer noclip/sight always stick.
            if is_ghost {
                apply_ghost_properties(vm, new_mob, is_plain_mob, &mut warnings);
            }

            let final_xyz = vm.coords(new_mob).unwrap_or((tx, ty_y, tz));
            mark_tile_dirty(vm, Some(final_xyz), false);

            if resume && mapping.paused {
                mapping.paused = false;
                mapping.step_budget = 0;
            }
            vm.flush_views();

            let mob_path = vm
                .obj(new_mob)
                .map(|o| vm.type_path(o.ty).to_owned())
                .unwrap_or_else(|| vm.type_path(ty).to_owned());

            (
                200,
                json!({
                    "ok": true,
                    "action": action_norm,
                    "ckey": client_ckey,
                    "mob_id": new_mob.0,
                    "mob_path": mob_path,
                    "x": final_xyz.0,
                    "y": final_xyz.1,
                    "z": final_xyz.2,
                    "paused": mapping.paused,
                    "warnings": warnings,
                }),
            )
        }
        "possess" => {
            let Some(mid) = mob_id else {
                return (
                    400,
                    json!({
                        "ok": false,
                        "error": "mob_id_required",
                        "message": "mob_id is required for possess action",
                    }),
                );
            };
            let target_id = ObjId(mid);
            let Some(obj) = vm.obj(target_id) else {
                return (
                    404,
                    json!({
                        "ok": false,
                        "error": "mob_not_found",
                        "message": format!("Mob #{mid} not found"),
                    }),
                );
            };
            if obj.kind != Kind::Mob {
                return (
                    400,
                    json!({
                        "ok": false,
                        "error": "not_a_mob",
                        "message": format!("Object #{mid} ({}) is not a /mob", vm.type_path(obj.ty)),
                    }),
                );
            }

            let desired_turf = if x.is_some() || y.is_some() || resolved_z.is_some() {
                match resolve_control_turf(vm, Some(target_id), x, y, resolved_z) {
                    Ok((tid, _)) => Some(tid),
                    Err(reply) => return reply,
                }
            } else {
                obj.loc
                    .filter(|&loc| vm.obj(loc).is_some_and(|o| o.kind == Kind::Turf))
            };

            if let Err(reply) = attach_client_to_mob(vm, client_id, target_id, desired_turf, &mut warnings) {
                return reply;
            }

            let final_xyz = vm.coords(target_id);
            mark_tile_dirty(vm, final_xyz, false);

            if resume && mapping.paused {
                mapping.paused = false;
                mapping.step_budget = 0;
            }
            vm.flush_views();

            let mob_path = vm
                .obj(target_id)
                .map(|o| vm.type_path(o.ty).to_owned())
                .unwrap_or_default();

            (
                200,
                json!({
                    "ok": true,
                    "action": "possess",
                    "ckey": client_ckey,
                    "mob_id": target_id.0,
                    "mob_path": mob_path,
                    "x": final_xyz.map(|c| c.0),
                    "y": final_xyz.map(|c| c.1),
                    "z": final_xyz.map(|c| c.2),
                    "paused": mapping.paused,
                    "warnings": warnings,
                }),
            )
        }
        "teleport" => {
            let Some(mob_id) = vm.client_mob(client_id) else {
                return (
                    409,
                    json!({
                        "ok": false,
                        "error": "client_has_no_mob",
                        "message": "Connected client has no active mob to teleport.",
                    }),
                );
            };
            let before_xyz = vm.coords(mob_id);
            let (turf_id, (tx, ty_y, tz)) =
                match resolve_control_turf(vm, Some(mob_id), x, y, resolved_z) {
                    Ok(v) => v,
                    Err(reply) => return reply,
                };

            vm.clear_player_step(mob_id);
            vm.gc_assign_own_sym(mob_id, sym::GLIDE_SIZE, Value::Num(0.0));
            vm.relocate(mob_id, Some(turf_id));
            vm.clear_player_step(mob_id);
            vm.gc_assign_own_sym(client_id, sym::EYE, Value::Ref(mob_id));
            vm.gc_assign_own_sym(client_id, sym::PERSPECTIVE, Value::Num(0.0));
            vm.atom_app_cache.remove(&mob_id);
            if let Some(obj) = vm.obj_mut(mob_id) {
                obj.vars.bump_rev();
            }
            reset_client_view_caches(vm, client_id);

            mark_tile_dirty(vm, before_xyz, false);
            mark_tile_dirty(vm, Some((tx, ty_y, tz)), false);

            if resume && mapping.paused {
                mapping.paused = false;
                mapping.step_budget = 0;
            }
            vm.flush_views();

            let mob_path = vm
                .obj(mob_id)
                .map(|o| vm.type_path(o.ty).to_owned())
                .unwrap_or_default();

            (
                200,
                json!({
                    "ok": true,
                    "action": "teleport",
                    "ckey": client_ckey,
                    "mob_id": mob_id.0,
                    "mob_path": mob_path,
                    "x": tx,
                    "y": ty_y,
                    "z": tz,
                    "paused": mapping.paused,
                }),
            )
        }
        _ => unreachable!(),
    }
}

// ---------------------------------------------------------------------------
// Tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{Login, WsOut};
    use std::sync::mpsc;

    const MAPPING_TEST_DM: &str = r##"
/world
    maxx = 6
    maxy = 6
    maxz = 1
    turf = /turf/floor
    area = /area/station

/area/station
    name = "Station"

/area/engineering
    name = "Engineering"
    var/power_zone = 1

/turf/floor
    name = "steel floor"
    icon = 'turf.dmi'
    icon_state = "floor"
    layer = 2

/turf/wall
    name = "reinforced wall"
    icon = 'turf.dmi'
    icon_state = "wall"
    density = 1
    opacity = 1
    layer = 2

/obj/crate
    name = "steel crate"
    icon = 'objs.dmi'
    icon_state = "crate"
    dir = 2
    var/capacity = 10
    var/label = "cargo"
    var/list/tags = list()
    var/datum/runtime_ref = null

/obj/crate/New(loc)
    ..()
    capacity = 20

/obj/broken_new
    name = "broken"
    New(loc)
        ..()
        CRASH("boom in New")

/obj/throwing_new
    name = "thrower"
    New(loc)
        ..()
        throw EXCEPTION("thrown in New")

/mob/npc
    name = "assistant bot"
    icon = 'mobs.dmi'
    icon_state = "bot"

/mob/dead/observer
    name = "ghost"

/obj/kept/Del()
    return

/obj/sleeping_del/Del()
    sleep(1)
    ..()

/mob/Login()
    ..()
    loc = locate(2, 2, 1)

/world/New()
    ..()
    var/obj/crate/C = new(locate(2, 2, 1))
    C.label = "initial"
"##;

    struct Fixture {
        dir: tempfile::TempDir,
        dme: PathBuf,
        fingerprint: [u8; 32],
        vm: Vm,
        mapping: MappingState,
        conns: HashMap<u64, ObjId>,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("mapping_test.dme");
            std::fs::write(&dme, MAPPING_TEST_DM).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            crate::snapshot::capture_proc_static_index(tree);
            let fingerprint = crate::replay::compute_world_fingerprint(&dme, ctx, tree, &[], &[]);
            let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
            vm.headless = true;
            vm.boot(&[]).unwrap();
            Self {
                dir,
                dme,
                fingerprint,
                vm,
                mapping: MappingState::default(),
                conns: HashMap::default(),
            }
        }

        fn call(&mut self, cmd: MappingCmd) -> MappingReply {
            let mctx = MappingContext {
                dme_path: &self.dme,
                dme_dir: self.dir.path(),
                maps: &[],
                defines: &[],
                world_fingerprint: self.fingerprint,
            };
            handle_mapping_cmd(&mut self.vm, &mut self.mapping, &mut self.conns, &mctx, cmd)
        }
    }

    #[test]
    fn vv_tile_obj_set_spawn_and_delete_round_trip() {
        let mut fx = Fixture::new();

        // 1. VvTile on (2, 2, 1) returns turf, area, and the booted crate.
        let (st, tile) = fx.call(MappingCmd::VvTile { x: 2, y: 2, z: 1 });
        assert_eq!(st, 200, "{tile}");
        assert_eq!(tile["ok"], true);
        assert_eq!(tile["turf"]["path"], "/turf/floor");
        assert_eq!(tile["area"]["path"], "/area/station");
        let movables = tile["movables"].as_array().unwrap();
        assert_eq!(movables.len(), 1);
        let crate_id = movables[0]["id"].as_u64().unwrap() as u32;
        assert_eq!(movables[0]["path"], "/obj/crate");

        // Out-of-bounds VvTile returns 400.
        let (st, _) = fx.call(MappingCmd::VvTile { x: 99, y: 1, z: 1 });
        assert_eq!(st, 400);

        // 2. VvObj lists own overrides and alphabetically sorted vars.
        let (st, obj) = fx.call(MappingCmd::VvObj { id: crate_id });
        assert_eq!(st, 200, "{obj}");
        assert_eq!(obj["path"], "/obj/crate");
        assert_eq!(obj["xyz"], json!([2, 2, 1]));
        let own_vars = obj["own_vars"].as_array().unwrap();
        assert!(own_vars
            .iter()
            .any(|v| v["key"] == "label" && v["value"] == "\"initial\""));
        let all_vars = obj["vars"].as_array().unwrap();
        let keys: Vec<&str> = all_vars.iter().map(|v| v["key"].as_str().unwrap()).collect();
        let mut sorted_keys = keys.clone();
        sorted_keys.sort();
        assert_eq!(keys, sorted_keys, "VvObj vars must be sorted alphabetically");
        assert!(all_vars
            .iter()
            .any(|v| v["key"] == "icon_state" && v["value"] == "\"crate\""));

        // 3. VvSet mutates vars with DM literals and bumps chunk dirty rev.
        let (cx, _) = tile_to_chunk(2);
        let (cy, _) = tile_to_chunk(2);
        let rev_before = fx.vm.grid.chunk_rev(1, cx, cy);
        let (st, set_resp) = fx.call(MappingCmd::VvSet {
            id: crate_id,
            key: "name".into(),
            value: "\"Renamed Crate\"".into(),
        });
        assert_eq!(st, 200, "{set_resp}");
        assert_eq!(set_resp["value"], "\"Renamed Crate\"");
        assert!(fx.vm.grid.chunk_rev(1, cx, cy) > rev_before);

        let (st, set_list) = fx.call(MappingCmd::VvSet {
            id: crate_id,
            key: "tags".into(),
            value: "list(\"a\", \"b\" = 42)".into(),
        });
        assert_eq!(st, 200, "{set_list}");
        assert_eq!(set_list["value"], "list(\"a\", \"b\" = 42)");

        // 4. VvSpawn with skip_new=true skips New() (capacity stays 10) vs skip_new=false (New() sets 20).
        let (st, spawned_skip) = fx.call(MappingCmd::VvSpawn {
            path: "/obj/crate".into(),
            x: 3,
            y: 3,
            z: 1,
            vars: vec![("dir".into(), "4".into()), ("label".into(), "\"custom\"".into())],
            skip_new: true,
        });
        assert_eq!(st, 200, "{spawned_skip}");
        let skip_id = spawned_skip["atom"]["id"].as_u64().unwrap() as u32;
        assert_eq!(spawned_skip["atom"]["dir"], 4);
        let (_, skip_obj) = fx.call(MappingCmd::VvObj { id: skip_id });
        assert!(skip_obj["vars"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["key"] == "capacity" && v["value"] == "10"));

        let (st, spawned_new) = fx.call(MappingCmd::VvSpawn {
            path: "/obj/crate".into(),
            x: 3,
            y: 3,
            z: 1,
            vars: vec![("label".into(), "\"after_new\"".into())],
            skip_new: false,
        });
        assert_eq!(st, 200, "{spawned_new}");
        let new_id = spawned_new["atom"]["id"].as_u64().unwrap() as u32;
        let (_, new_obj) = fx.call(MappingCmd::VvObj { id: new_id });
        assert!(new_obj["vars"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["key"] == "capacity" && v["value"] == "20"));
        assert!(new_obj["own_vars"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["key"] == "label" && v["value"] == "\"after_new\""));

        // VvSpawn safely catches both CRASH() and uncaught throw in New() without crashing!
        let (st, broken) = fx.call(MappingCmd::VvSpawn {
            path: "/obj/broken_new".into(),
            x: 4,
            y: 4,
            z: 1,
            vars: vec![],
            skip_new: false,
        });
        assert_eq!(st, 200, "{broken}");
        assert_eq!(broken["atom"]["path"], "/obj/broken_new");

        let (st, thrown) = fx.call(MappingCmd::VvSpawn {
            path: "/obj/throwing_new".into(),
            x: 4,
            y: 4,
            z: 1,
            vars: vec![],
            skip_new: false,
        });
        assert_eq!(st, 200, "{thrown}");
        assert_eq!(thrown["atom"]["path"], "/obj/throwing_new");
        assert!(!thrown["warnings"].as_array().unwrap().is_empty(), "{thrown}");

        // 5. VvDelete deletes obj, but refuses deleting turf, area, and world with 400.
        let turf_id = tile["turf"]["id"].as_u64().unwrap() as u32;
        let area_id = tile["area"]["id"].as_u64().unwrap() as u32;
        let world_id = fx.vm.world.0;
        assert_eq!(fx.call(MappingCmd::VvDelete { id: turf_id }).0, 400);
        assert_eq!(fx.call(MappingCmd::VvDelete { id: area_id }).0, 400);
        assert_eq!(fx.call(MappingCmd::VvDelete { id: world_id }).0, 400);

        let (st, del_resp) = fx.call(MappingCmd::VvDelete { id: skip_id });
        assert_eq!(st, 200, "{del_resp}");
        assert_eq!(del_resp["deleted"], true);
        assert_eq!(fx.call(MappingCmd::VvObj { id: skip_id }).0, 404);

        let kept_ty = fx.vm.find_type("/obj/kept").unwrap();
        let kept = fx.vm.create(kept_ty, Vec::new(), Value::Null).unwrap();
        let (st, del_resp) = fx.call(MappingCmd::VvDelete { id: kept.0 });
        assert_eq!(st, 400, "{del_resp}");
        assert!(fx.vm.obj(kept).is_some());

        // Sleeping Del() detaches and still returns 200 + marks its tile dirty.
        let sleep_ty = fx.vm.find_type("/obj/sleeping_del").unwrap();
        let turf_22 = *fx.vm.grid.get(&(2, 2, 1)).unwrap();
        let sleeper = fx.vm.create(sleep_ty, vec![(None, Value::Ref(turf_22))], Value::Null).unwrap();
        let rev_before = fx.vm.opacity_rev;
        let (st, del_resp) = fx.call(MappingCmd::VvDelete { id: sleeper.0 });
        assert_eq!(st, 200, "{del_resp}");
        assert_eq!(del_resp["deleted"], true);
        assert!(fx.vm.obj(sleeper).is_some(), "sleeping Del() has not woken yet");
        assert!(fx.vm.opacity_rev > rev_before, "tile must be marked dirty for sleeping Del()");
        for _ in 0..3 {
            fx.vm.tick_start = std::time::Instant::now();
            fx.vm.tick();
        }
        assert!(fx.vm.obj(sleeper).is_none(), "sleeping Del() should delete once it wakes");
    }

    #[test]
    fn patch_tiles_and_capture_tiles_round_trip_with_minimal_diff_and_client_protection() {
        let mut fx = Fixture::new();

        // Connect a live client whose mob lands on (2, 2, 1), plus spawn an observer mob.
        let (ws_tx, _ws_rx) = mpsc::channel();
        let login = Login {
            key: "MapperAlice".into(),
            locale: "en".into(),
            token: String::new(),
            cid: "12345".into(),
            address: "127.0.0.1".into(),
            view_delta: false,
        };
        let client_id = fx.vm.connect(&login, WsOut::from_channel(ws_tx));
        fx.conns.insert(1, client_id);
        let player_mob = fx.vm.client_mob(client_id).expect("client mob");
        assert_eq!(fx.vm.coords(player_mob), Some((2, 2, 1)));

        let (_, obs_resp) = fx.call(MappingCmd::VvSpawn {
            path: "/mob/dead/observer".into(),
            x: 2,
            y: 2,
            z: 1,
            vars: vec![],
            skip_new: true,
        });
        assert_eq!(obs_resp["ok"], true);

        // Patch (2, 2, 1) with a wall, engineering area, and a crate with both a custom var and a default var (`dir = 2`).
        let patch = LiveTilePatch {
            x: 2,
            y: 2,
            z: 1,
            stack: vec![
                LivePrefab {
                    kind: "obj".into(),
                    path: "/obj/crate".into(),
                    vars: vec![
                        LiveVar {
                            key: "dir".into(),
                            value: "2".into(), // matches TypeDefaults -> must NOT appear in CaptureTiles!
                        },
                        LiveVar {
                            key: "label".into(),
                            value: "\"patched_box\"".into(), // differs -> MUST appear!
                        },
                        LiveVar {
                            key: "capacity".into(),
                            value: "99".into(), // differs -> MUST appear!
                        },
                    ],
                },
                LivePrefab {
                    kind: "turf".into(),
                    path: "/turf/wall".into(),
                    vars: vec![LiveVar {
                        key: "name".into(),
                        value: "\"vault wall\"".into(),
                    }],
                },
                LivePrefab {
                    kind: "area".into(),
                    path: "/area/engineering".into(),
                    vars: vec![],
                },
            ],
        };
        let (st, patch_resp) = fx.call(MappingCmd::PatchTiles { edits: vec![patch] });
        assert_eq!(st, 200, "{patch_resp}");
        assert_eq!(patch_resp["applied"], 1);
        assert_eq!(patch_resp["dirty_chunks"], 1);

        // Connected player mob MUST still exist on (2, 2, 1) and never be kicked!
        assert!(fx.vm.obj(player_mob).is_some());
        assert_eq!(fx.vm.coords(player_mob), Some((2, 2, 1)));
        assert_eq!(fx.vm.client_mob(client_id), Some(player_mob));

        // Assign a non-literal ObjId reference onto the patched crate's `runtime_ref`;
        // CaptureTiles must omit non-literal runtime refs cleanly.
        let (_, tile_after) = fx.call(MappingCmd::VvTile { x: 2, y: 2, z: 1 });
        let crate_id = tile_after["movables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["path"] == "/obj/crate")
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let turf_id = *fx.vm.grid.get(&(2, 2, 1)).unwrap();
        fx.vm
            .set_var(&Value::Ref(ObjId(crate_id)), "runtime_ref", Value::Ref(turf_id))
            .unwrap();

        // Capture a 2x2 region starting at (2, 2, 1).
        let (st, cap) = fx.call(MappingCmd::CaptureTiles {
            x: 2,
            y: 2,
            z: 1,
            width: 2,
            height: 2,
            strip_runtime_noise: false,
        });
        assert_eq!(st, 200, "{cap}");
        let tiles: Vec<LiveTilePatch> = serde_json::from_value(cap["tiles"].clone()).unwrap();
        assert_eq!(tiles.len(), 4);
        let t22 = tiles.iter().find(|t| t.x == 2 && t.y == 2).unwrap();

        // Player mob and observer mob must be excluded from captured map data!
        assert!(
            !t22.stack.iter().any(|p| p.kind == "mob"),
            "connected client / observer mobs must be excluded: {:?}",
            t22.stack
        );
        assert_eq!(t22.stack.len(), 3, "expected [crate, wall, engineering]: {:?}", t22.stack);
        assert_eq!(t22.stack[0].path, "/obj/crate");
        assert_eq!(
            t22.stack[0].vars,
            vec![
                LiveVar { key: "capacity".into(), value: "99".into() },
                LiveVar { key: "label".into(), value: "\"patched_box\"".into() },
            ],
            "default vars (`dir = 2`) and non-literal refs (`runtime_ref`) must be excluded!"
        );
        assert_eq!(t22.stack[1].path, "/turf/wall");
        assert_eq!(
            t22.stack[1].vars,
            vec![LiveVar { key: "name".into(), value: "\"vault wall\"".into() }]
        );
        assert_eq!(t22.stack[2].path, "/area/engineering");
        assert!(t22.stack[2].vars.is_empty());

        // Round-trip: patch the captured tile onto (4, 4, 1) and capture (4, 4, 1) -> identical stack!
        let mut relocated = t22.clone();
        relocated.x = 4;
        relocated.y = 4;
        let (st, _) = fx.call(MappingCmd::PatchTiles {
            edits: vec![relocated],
        });
        assert_eq!(st, 200);
        let (st, cap44) = fx.call(MappingCmd::CaptureTiles {
            x: 4,
            y: 4,
            z: 1,
            width: 1,
            height: 1,
            strip_runtime_noise: false,
        });
        assert_eq!(st, 200);
        let t44: Vec<LiveTilePatch> = serde_json::from_value(cap44["tiles"].clone()).unwrap();
        assert_eq!(t44[0].stack, t22.stack);
    }

    #[test]
    fn snapshot_save_mutate_and_restore_rewinds_vars_tiles_and_reattaches_clients() {
        let mut fx = Fixture::new();

        // Pause/Step/Resume state check.
        assert_eq!(fx.call(MappingCmd::Pause).0, 200);
        assert!(fx.mapping.is_paused());
        assert_eq!(fx.call(MappingCmd::Step { ticks: 3 }).0, 200);
        assert_eq!(fx.mapping.step_budget, 3);
        assert!(!fx.mapping.is_paused());

        // Reject invalid snapshot names (path traversal, empty, spaces).
        assert_eq!(
            fx.call(MappingCmd::SnapshotSave { name: "../escape".into() }).0,
            400
        );
        assert_eq!(fx.call(MappingCmd::SnapshotSave { name: String::new() }).0, 400);
        assert_eq!(
            fx.call(MappingCmd::SnapshotSave { name: "bad name".into() }).0,
            400
        );

        // Connect Client A BEFORE snapshot (should survive rewind and receive fresh view).
        let (tx_a, rx_a) = mpsc::channel();
        let login_a = Login {
            key: "ClientA".into(),
            locale: "en".into(),
            token: String::new(),
            cid: "11111".into(),
            address: "127.0.0.1".into(),
            view_delta: false,
        };
        let client_a = fx.vm.connect(&login_a, WsOut::from_channel(tx_a));
        fx.conns.insert(10, client_a);
        fx.vm.flush_views();
        while rx_a.try_recv().is_ok() {}

        // Save checkpoint "clean_base".
        let (st, save_resp) = fx.call(MappingCmd::SnapshotSave {
            name: "clean_base".into(),
        });
        assert_eq!(st, 200, "{save_resp}");
        assert_eq!(save_resp["ok"], true);
        assert_eq!(save_resp["name"], "clean_base");
        assert!(save_resp["bytes"].as_u64().unwrap() > 64);

        // Connect Client B AFTER snapshot (did not exist before snapshot -> gracefully detached).
        let (tx_b, rx_b) = mpsc::channel();
        let login_b = Login {
            key: "ClientB".into(),
            locale: "en".into(),
            token: String::new(),
            cid: "22222".into(),
            address: "127.0.0.1".into(),
            view_delta: false,
        };
        let client_b = fx.vm.connect(&login_b, WsOut::from_channel(tx_b));
        fx.conns.insert(20, client_b);

        // Heavily mutate world state: change turf on (3, 3, 1) to wall, mutate crate label, spawn extra mob, resume & tick!
        let (_, tile22) = fx.call(MappingCmd::VvTile { x: 2, y: 2, z: 1 });
        let crate_id = tile22["movables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["path"] == "/obj/crate")
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        assert_eq!(
            fx.call(MappingCmd::VvSet {
                id: crate_id,
                key: "label".into(),
                value: "\"mutated_after_snap\"".into(),
            })
            .0,
            200
        );
        assert_eq!(
            fx.call(MappingCmd::PatchTiles {
                edits: vec![LiveTilePatch {
                    x: 3,
                    y: 3,
                    z: 1,
                    stack: vec![
                        LivePrefab {
                            kind: "mob".into(),
                            path: "/mob/npc".into(),
                            vars: vec![],
                        },
                        LivePrefab {
                            kind: "turf".into(),
                            path: "/turf/wall".into(),
                            vars: vec![],
                        },
                    ],
                }],
            })
            .0,
            200
        );
        assert_eq!(fx.call(MappingCmd::Resume).0, 200);
        fx.vm.tick();
        fx.vm.tick();
        assert_eq!(fx.vm.tick_count, 2);

        // Verify mutations actually happened before restore.
        let (_, mutated_tile) = fx.call(MappingCmd::VvTile { x: 3, y: 3, z: 1 });
        assert_eq!(mutated_tile["turf"]["path"], "/turf/wall");
        assert_eq!(mutated_tile["movables"].as_array().unwrap().len(), 1);

        // Restore "clean_base" -> time rewinds!
        let (st, restore_resp) = fx.call(MappingCmd::SnapshotRestore {
            name: "clean_base".into(),
        });
        assert_eq!(st, 200, "{restore_resp}");
        assert_eq!(restore_resp["ok"], true);
        assert_eq!(restore_resp["name"], "clean_base");
        assert_eq!(restore_resp["paused"], true);
        assert_eq!(restore_resp["clients_reattached"], 1);
        assert_eq!(restore_resp["clients_detached"], 1);
        assert!(fx.mapping.paused);
        assert_eq!(fx.mapping.step_budget, 0);
        assert_eq!(fx.vm.tick_count, 0);

        // Tile (3, 3, 1) must be restored back to empty /turf/floor!
        let (_, restored_tile33) = fx.call(MappingCmd::VvTile { x: 3, y: 3, z: 1 });
        assert_eq!(restored_tile33["turf"]["path"], "/turf/floor");
        assert!(restored_tile33["movables"].as_array().unwrap().is_empty());

        // Crate label on (2, 2, 1) must be rewound back to "initial"!
        let (_, restored_crate) = fx.call(MappingCmd::VvObj { id: crate_id });
        assert!(restored_crate["own_vars"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["key"] == "label" && v["value"] == "\"initial\""));

        // Client A stayed connected and received a refreshed view; Client B was cleanly detached and closed.
        assert!(fx.vm.clients.contains_key(&client_a));
        assert_eq!(fx.conns.get(&10), Some(&client_a));
        assert!(!fx.conns.contains_key(&20));
        let msgs_a: Vec<String> = rx_a.try_iter().collect();
        assert!(
            msgs_a.iter().any(|m| m.contains("\"t\":\"view\"")),
            "expected full view refresh for Client A after snapshot restore, got: {msgs_a:?}"
        );
        let msgs_b: Vec<String> = rx_b.try_iter().collect();
        assert!(
            msgs_b.iter().any(|m| m == crate::net::CLOSE),
            "expected CLOSE for post-snapshot Client B, got: {msgs_b:?}"
        );

        // Status reports the saved snapshot in its list.
        let (st, status) = fx.call(MappingCmd::Status);
        assert_eq!(st, 200);
        assert_eq!(status["paused"], true);
        assert!(status["snapshots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s == "clean_base"));
    }

    #[test]
    fn paused_live_edits_flush_views_without_running_ticks() {
        let mut fx = Fixture::new();
        assert_eq!(fx.call(MappingCmd::Pause).0, 200);
        assert!(fx.mapping.is_paused());

        let (tx, rx) = mpsc::channel();
        let login = Login {
            key: "PausedViewer".into(),
            locale: "en".into(),
            token: String::new(),
            cid: "99999".into(),
            address: "127.0.0.1".into(),
            view_delta: false,
        };
        let client = fx.vm.connect(&login, WsOut::from_channel(tx));
        fx.conns.insert(1, client);

        // Initial view flush while paused (0 simulation ticks run).
        fx.vm.flush_views();
        assert_eq!(fx.vm.tick_count, 0);
        let initial: Vec<String> = rx.try_iter().collect();
        assert!(initial.iter().any(|m| m.contains("\"t\":\"view\"")));

        // Apply a live VvSet edit and flush views again without calling `vm.tick()`.
        let (_, tile) = fx.call(MappingCmd::VvTile { x: 2, y: 2, z: 1 });
        let crate_id = tile["movables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["path"] == "/obj/crate")
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        assert_eq!(
            fx.call(MappingCmd::VvSet {
                id: crate_id,
                key: "name".into(),
                value: "\"Live Paused Edit\"".into(),
            })
            .0,
            200
        );
        fx.vm.flush_views();
        assert_eq!(fx.vm.tick_count, 0, "vm.tick() must not run while paused");

        let updates: Vec<String> = rx.try_iter().collect();
        assert!(
            updates.iter().any(|m| m.contains("Live Paused Edit")),
            "connected client must immediately see live VV edit while paused, got: {updates:?}"
        );
    }

    #[test]
    fn map_clients_and_control_actions_cover_human_ghost_possess_teleport_and_errors() {
        let mut fx = Fixture::new();
        assert_eq!(fx.call(MappingCmd::Pause).0, 200);
        assert!(fx.mapping.is_paused());

        // 1. With no clients connected: MapClients returns empty list, and MapControl returns 409 no_connected_client.
        let (st, empty_clients) = fx.call(MappingCmd::MapClients);
        assert_eq!(st, 200, "{empty_clients}");
        assert_eq!(empty_clients["ok"], true);
        assert_eq!(empty_clients["paused"], true);
        assert_eq!(empty_clients["tick"], 0);
        assert!(empty_clients["clients"].as_array().unwrap().is_empty());

        for action in ["human", "ghost", "possess", "teleport"] {
            let (st, err_resp) = fx.call(MappingCmd::MapControl {
                action: action.into(),
                ckey: None,
                x: Some(3),
                y: Some(3),
                z: Some(1),
                relative_z: false,
                type_path: None,
                mob_id: None,
                resume: false,
            });
            assert_eq!(st, 409, "expected 409 no_connected_client for {action}: {err_resp}");
            assert_eq!(err_resp["ok"], false);
            assert_eq!(err_resp["error"], "no_connected_client");
            assert!(err_resp["message"].as_str().is_some_and(|m| !m.is_empty()));
        }

        // Invalid action returns 400.
        let (st, bad_action) = fx.call(MappingCmd::MapControl {
            action: "fly".into(),
            ckey: None,
            x: None,
            y: None,
            z: None,
            relative_z: false,
            type_path: None,
            mob_id: None,
            resume: false,
        });
        assert_eq!(st, 400, "{bad_action}");
        assert_eq!(bad_action["error"], "invalid_action");

        // 2. Connect a live client while paused; verify MapClients reports it.
        let (tx, rx) = mpsc::channel();
        let login = Login {
            key: "Mapper One".into(),
            locale: "en".into(),
            token: String::new(),
            cid: "77777".into(),
            address: "127.0.0.1".into(),
            view_delta: false,
        };
        let client_id = fx.vm.connect(&login, WsOut::from_channel(tx));
        fx.conns.insert(1, client_id);
        fx.vm.flush_views();
        while rx.try_iter().next().is_some() {}

        let (st, list) = fx.call(MappingCmd::MapClients);
        assert_eq!(st, 200, "{list}");
        let clients = list["clients"].as_array().unwrap();
        assert_eq!(clients.len(), 1);
        assert_eq!(clients[0]["ckey"], "mapperone");
        assert_eq!(clients[0]["key"], "Mapper One");
        assert_eq!(clients[0]["x"], 2);
        assert_eq!(clients[0]["y"], 2);
        assert_eq!(clients[0]["z"], 1);
        assert_eq!(clients[0]["is_ghost"], false);
        let initial_mob_id = clients[0]["mob_id"].as_u64().unwrap() as u32;

        let marked = Value::str(&format!("{}calm woman", crate::text::PROPER));
        fx.vm.set_var(&Value::Ref(ObjId(initial_mob_id)), "name", marked).unwrap();
        let (_, list) = fx.call(MappingCmd::MapClients);
        assert_eq!(list["clients"][0]["mob_name"], "calm woman");
        assert_eq!(summarize_atom(&fx.vm, ObjId(initial_mob_id)).unwrap().name, "calm woman");

        // 3. `human`: spawns playable mob at clamped (5, 4, 1) while paused, updates client + old mob, flushes views!
        let (st, human_resp) = fx.call(MappingCmd::MapControl {
            action: "human".into(),
            ckey: None,
            x: Some(5),
            y: Some(4),
            z: Some(99), // clamped to maxz=1
            relative_z: false,
            type_path: None,
            mob_id: None,
            resume: false,
        });
        assert_eq!(st, 200, "{human_resp}");
        assert_eq!(human_resp["ok"], true);
        assert_eq!(human_resp["action"], "human");
        assert_eq!(human_resp["ckey"], "mapperone");
        assert_eq!(human_resp["x"], 5);
        assert_eq!(human_resp["y"], 4);
        assert_eq!(human_resp["z"], 1);
        assert_eq!(human_resp["paused"], true);
        let human_mob_id = ObjId(human_resp["mob_id"].as_u64().unwrap() as u32);
        assert_ne!(human_mob_id.0, initial_mob_id);
        assert_eq!(fx.vm.client_mob(client_id), Some(human_mob_id));
        assert_eq!(fx.vm.coords(human_mob_id), Some((5, 4, 1)));
        // Old mob must have client/key/ckey cleared.
        let old_mob = fx.vm.obj(ObjId(initial_mob_id)).expect("old mob still alive");
        assert!(matches!(old_mob.vars.get_sym(sym::CLIENT), None | Some(Value::Null)));
        assert!(matches!(old_mob.vars.get_sym(sym::KEY), None | Some(Value::Null)));
        assert!(matches!(old_mob.vars.get_sym(sym::CKEY), None | Some(Value::Null)));
        // Flush views pushed a view frame while paused.
        let msgs: Vec<String> = rx.try_iter().collect();
        assert!(
            msgs.iter().any(|m| m.contains("\"t\":\"view\"")),
            "human control must immediately flush views while paused: {msgs:?}"
        );

        // 4. `ghost`: resolves /mob/dead/observer, sets density=0 and sight |= SEE_TURFS|SEE_MOBS|SEE_OBJS.
        let (st, ghost_resp) = fx.call(MappingCmd::MapControl {
            action: "ghost".into(),
            ckey: Some("Mapper One".into()),
            x: Some(3),
            y: Some(5),
            z: Some(1),
            relative_z: false,
            type_path: None,
            mob_id: None,
            resume: false,
        });
        assert_eq!(st, 200, "{ghost_resp}");
        assert_eq!(ghost_resp["action"], "ghost");
        assert_eq!(ghost_resp["mob_path"], "/mob/dead/observer");
        assert_eq!(ghost_resp["x"], 3);
        assert_eq!(ghost_resp["y"], 5);
        assert_eq!(ghost_resp["z"], 1);
        let ghost_id = ObjId(ghost_resp["mob_id"].as_u64().unwrap() as u32);
        let ghost_obj = fx.vm.obj(ghost_id).unwrap();
        assert_eq!(ghost_obj.vars.get_sym(sym::DENSITY).and_then(Value::as_num), Some(0.0));
        let sight_bits = ghost_obj.vars.get_sym(sym::SIGHT).and_then(Value::as_num).unwrap_or(0.0) as i32;
        assert_eq!(sight_bits & GHOST_SIGHT_FLAGS, GHOST_SIGHT_FLAGS);
        let (_, clients_after_ghost) = fx.call(MappingCmd::MapClients);
        assert_eq!(clients_after_ghost["clients"][0]["is_ghost"], true);
        let msgs: Vec<String> = rx.try_iter().collect();
        assert!(msgs.iter().any(|m| m.contains("\"t\":\"view\"")));

        // Explicit plain `/mob` ghost sets invisibility = 0 as well.
        let (st, plain_ghost) = fx.call(MappingCmd::MapControl {
            action: "ghost".into(),
            ckey: None,
            x: Some(4),
            y: Some(2),
            z: Some(1),
            relative_z: false,
            type_path: Some("/mob".into()),
            mob_id: None,
            resume: false,
        });
        assert_eq!(st, 200, "{plain_ghost}");
        let plain_ghost_id = ObjId(plain_ghost["mob_id"].as_u64().unwrap() as u32);
        let pg_obj = fx.vm.obj(plain_ghost_id).unwrap();
        assert_eq!(pg_obj.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num), Some(0.0));
        assert_eq!(pg_obj.vars.get_sym(sym::DENSITY).and_then(Value::as_num), Some(0.0));
        assert_eq!(
            (pg_obj.vars.get_sym(sym::SIGHT).and_then(Value::as_num).unwrap_or(0.0) as i32)
                & GHOST_SIGHT_FLAGS,
            GHOST_SIGHT_FLAGS
        );
        while rx.try_iter().next().is_some() {}

        // 5. `possess`: error cases (missing mob_id -> 400, invalid id -> 404, non-mob -> 400) and valid NPC possess.
        assert_eq!(
            fx.call(MappingCmd::MapControl {
                action: "possess".into(),
                ckey: None,
                x: None,
                y: None,
                z: None,
                relative_z: false,
                type_path: None,
                mob_id: None,
                resume: false,
            })
            .0,
            400
        );
        assert_eq!(
            fx.call(MappingCmd::MapControl {
                action: "possess".into(),
                ckey: None,
                x: None,
                y: None,
                z: None,
                relative_z: false,
                type_path: None,
                mob_id: Some(999_999),
                resume: false,
            })
            .0,
            404
        );
        // Crate on (2, 2, 1) is an /obj, not a /mob -> 400.
        let (_, tile22) = fx.call(MappingCmd::VvTile { x: 2, y: 2, z: 1 });
        let crate_id = tile22["movables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["path"] == "/obj/crate")
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        assert_eq!(
            fx.call(MappingCmd::MapControl {
                action: "possess".into(),
                ckey: None,
                x: None,
                y: None,
                z: None,
                relative_z: false,
                type_path: None,
                mob_id: Some(crate_id),
                resume: false,
            })
            .0,
            400
        );

        // Spawn an NPC mob at (4, 5, 1) and possess it; verify coordinates stay (4, 5, 1) even though /mob/Login() tries to move to (2, 2, 1)!
        let (_, npc_spawn) = fx.call(MappingCmd::VvSpawn {
            path: "/mob/npc".into(),
            x: 4,
            y: 5,
            z: 1,
            vars: vec![],
            skip_new: false,
        });
        let npc_id = npc_spawn["atom"]["id"].as_u64().unwrap() as u32;
        let (st, pos_resp) = fx.call(MappingCmd::MapControl {
            action: "possess".into(),
            ckey: None,
            x: None,
            y: None,
            z: None,
            relative_z: false,
            type_path: None,
            mob_id: Some(npc_id),
            resume: false,
        });
        assert_eq!(st, 200, "{pos_resp}");
        assert_eq!(pos_resp["action"], "possess");
        assert_eq!(pos_resp["mob_id"], npc_id);
        assert_eq!(pos_resp["mob_path"], "/mob/npc");
        assert_eq!(pos_resp["x"], 4);
        assert_eq!(pos_resp["y"], 5);
        assert_eq!(pos_resp["z"], 1);
        assert_eq!(fx.vm.client_mob(client_id), Some(ObjId(npc_id)));
        assert_eq!(fx.vm.coords(ObjId(npc_id)), Some((4, 5, 1)));
        let msgs: Vec<String> = rx.try_iter().collect();
        assert!(msgs.iter().any(|m| m.contains("\"t\":\"view\"")));

        // 6. `teleport`: set cell_step & glide_size on active mob, teleport to (6, 6, 1) with resume=true.
        assert!(fx.vm.set_cell_step(ObjId(npc_id), 8.0, -4.0));
        fx.vm
            .set_var(&Value::Ref(ObjId(npc_id)), "glide_size", Value::Num(8.0))
            .unwrap();
        assert!(fx.vm.obj(ObjId(npc_id)).unwrap().cell_step);

        let (st, tp_resp) = fx.call(MappingCmd::MapControl {
            action: "teleport".into(),
            ckey: None,
            x: Some(6),
            y: Some(6),
            z: Some(1),
            relative_z: false,
            type_path: None,
            mob_id: None,
            resume: true,
        });
        assert_eq!(st, 200, "{tp_resp}");
        assert_eq!(tp_resp["action"], "teleport");
        assert_eq!(tp_resp["mob_id"], npc_id);
        assert_eq!(tp_resp["x"], 6);
        assert_eq!(tp_resp["y"], 6);
        assert_eq!(tp_resp["z"], 1);
        assert_eq!(tp_resp["paused"], false);
        assert!(!fx.mapping.paused, "resume=true must unpause mapping mode");
        assert_eq!(fx.vm.coords(ObjId(npc_id)), Some((6, 6, 1)));
        assert!(!fx.vm.obj(ObjId(npc_id)).unwrap().cell_step, "teleport must clear cell_step");
        assert_eq!(
            fx.vm
                .obj(ObjId(npc_id))
                .unwrap()
                .vars
                .get_sym(sym::GLIDE_SIZE)
                .and_then(Value::as_num),
            Some(0.0),
            "teleport must clear glide_size"
        );
        let old_turf = *fx.vm.grid.get(&(4, 5, 1)).unwrap();
        let new_turf = *fx.vm.grid.get(&(6, 6, 1)).unwrap();
        assert!(!fx.vm.obj(old_turf).unwrap().contents.contains(ObjId(npc_id)));
        assert!(fx.vm.obj(new_turf).unwrap().contents.contains(ObjId(npc_id)));
        let msgs: Vec<String> = rx.try_iter().collect();
        assert!(msgs.iter().any(|m| m.contains("\"t\":\"view\"")));

        // 7. Unknown ckey -> 404; invalid type_path (non-mob) -> 400; unknown type_path -> 404.
        assert_eq!(
            fx.call(MappingCmd::MapControl {
                action: "teleport".into(),
                ckey: Some("nobody".into()),
                x: Some(1),
                y: Some(1),
                z: Some(1),
                relative_z: false,
                type_path: None,
                mob_id: None,
                resume: false,
            })
            .0,
            404
        );
        assert_eq!(
            fx.call(MappingCmd::MapControl {
                action: "human".into(),
                ckey: None,
                x: Some(1),
                y: Some(1),
                z: Some(1),
                relative_z: false,
                type_path: Some("/obj/crate".into()),
                mob_id: None,
                resume: false,
            })
            .0,
            400
        );
        assert_eq!(
            fx.call(MappingCmd::MapControl {
                action: "human".into(),
                ckey: None,
                x: Some(1),
                y: Some(1),
                z: Some(1),
                relative_z: false,
                type_path: Some("/mob/does_not_exist".into()),
                mob_id: None,
                resume: false,
            })
            .0,
            404
        );
    }

    #[test]
    fn map_control_human_prefers_ss13_human_type_and_runs_new_and_login() {
        const HUMAN_DM: &str = r##"
/world
    maxx = 5
    maxy = 5
    maxz = 1
    mob = /mob/new_player

/mob/new_player
    name = "lobby"

/mob/living
    density = 1

/mob/living/carbon

/mob/living/carbon/human
    name = "Crewmember"
    var/initialized = 0
    var/logged_in = 0

/mob/living/carbon/human/New(loc)
    ..()
    initialized = 1

/mob/living/carbon/human/Login()
    ..()
    logged_in = 1
    loc = locate(1, 1, 1)
"##;
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("human_test.dme");
        std::fs::write(&dme, HUMAN_DM).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let fp = crate::replay::compute_world_fingerprint(&dme, ctx, tree, &[], &[]);
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let mut mapping = MappingState {
            paused: true,
            ..Default::default()
        };
        let mut conns = HashMap::default();
        let (tx, _rx) = mpsc::channel();
        let login = Login {
            key: "Mapper".into(),
            locale: "en".into(),
            token: String::new(),
            cid: "1".into(),
            address: "127.0.0.1".into(),
            view_delta: false,
        };
        let cid = vm.connect(&login, WsOut::from_channel(tx));
        conns.insert(1, cid);
        assert_eq!(
            vm.type_path(vm.obj(vm.client_mob(cid).unwrap()).unwrap().ty),
            "/mob/new_player"
        );

        let mctx = MappingContext {
            dme_path: &dme,
            dme_dir: dir.path(),
            maps: &[],
            defines: &[],
            world_fingerprint: fp,
        };
        let (st, resp) = handle_mapping_cmd(
            &mut vm,
            &mut mapping,
            &mut conns,
            &mctx,
            MappingCmd::MapControl {
                action: "human".into(),
                ckey: None,
                x: Some(4),
                y: Some(3),
                z: Some(1),
                relative_z: false,
                type_path: None,
                mob_id: None,
                resume: true,
            },
        );
        assert_eq!(st, 200, "{resp}");
        assert_eq!(resp["mob_path"], "/mob/living/carbon/human");
        assert_eq!(resp["x"], 4);
        assert_eq!(resp["y"], 3);
        assert_eq!(resp["z"], 1);
        assert_eq!(resp["paused"], false);
        let mid = ObjId(resp["mob_id"].as_u64().unwrap() as u32);
        assert_eq!(vm.get_var(&Value::Ref(mid), "initialized").unwrap().as_num(), Some(1.0));
        assert_eq!(vm.get_var(&Value::Ref(mid), "logged_in").unwrap().as_num(), Some(1.0));
        assert_eq!(vm.coords(mid), Some((4, 3, 1)));
    }

    #[test]
    fn world_subsystems_initializing_and_station_z_levels_and_relative_z() {
        const TG_STYLE_DM: &str = r##"
/world
    maxx = 6
    maxy = 6
    maxz = 5
    mob = /mob/new_player

/datum/ss_atoms
    var/initialized = 0

/datum/ss_mapping
    var/initialized = null
    var/list/z_trait_levels = list()

var/global/datum/ss_atoms/SSatoms
var/global/datum/ss_mapping/SSmapping

/mob/new_player
    name = "lobby"

/mob/living/carbon/human
    name = "Crew"

/mob/dead/observer
    name = "Ghost"

/world/New()
    ..()
    SSatoms = new /datum/ss_atoms()
    SSmapping = new /datum/ss_mapping()
    SSmapping.z_trait_levels["CentCom"] = list(1)
    SSmapping.z_trait_levels["Station"] = list(4, 2, 2, 99, 0)
"##;
        // 1. Classic world without SSmapping/SSatoms: not initializing, empty station_z_levels.
        let mut classic = Fixture::new();
        assert!(!world_subsystems_initializing(&classic.vm));
        assert!(station_z_levels(&classic.vm).is_empty());
        let (st, classic_status) = classic.call(MappingCmd::Status);
        assert_eq!(st, 200);
        assert_eq!(classic_status["initializing"], false);
        assert_eq!(classic_status["station_z_levels"], json!([]));

        // 2. TG-style world: SSatoms.initialized == 0 and SSmapping.initialized == null -> initializing == true.
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("tg_style.dme");
        std::fs::write(&dme, TG_STYLE_DM).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let fp = crate::replay::compute_world_fingerprint(&dme, ctx, tree, &[], &[]);
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        assert!(world_subsystems_initializing(&vm));
        assert_eq!(station_z_levels(&vm), vec![2, 4]);

        let mut mapping = MappingState {
            paused: true,
            ..Default::default()
        };
        let mut conns = HashMap::default();
        let mctx = MappingContext {
            dme_path: &dme,
            dme_dir: dir.path(),
            maps: &[],
            defines: &[],
            world_fingerprint: fp,
        };

        let (st, status_init) =
            handle_mapping_cmd(&mut vm, &mut mapping, &mut conns, &mctx, MappingCmd::Status);
        assert_eq!(st, 200);
        assert_eq!(status_init["initializing"], true);
        assert_eq!(status_init["station_z_levels"], json!([2, 4]));

        // Mark SSatoms initialized=2, SSmapping still null -> still initializing!
        let ssatoms = vm.get_var(&Value::Global, "SSatoms").unwrap();
        vm.set_var(&ssatoms, "initialized", Value::Num(2.0)).unwrap();
        assert!(world_subsystems_initializing(&vm));

        // Mark SSmapping initialized=1 -> no longer initializing!
        let ssmapping = vm.get_var(&Value::Global, "SSmapping").unwrap();
        vm.set_var(&ssmapping, "initialized", Value::Num(1.0)).unwrap();
        assert!(!world_subsystems_initializing(&vm));
        let (_, status_ready) =
            handle_mapping_cmd(&mut vm, &mut mapping, &mut conns, &mctx, MappingCmd::Status);
        assert_eq!(status_ready["initializing"], false);
        assert_eq!(status_ready["station_z_levels"], json!([2, 4]));

        // Connect client and test relative_z mapping on human/teleport/ghost!
        let (tx, _rx) = mpsc::channel();
        let login = Login {
            key: "StationMapper".into(),
            locale: "en".into(),
            token: String::new(),
            cid: "1".into(),
            address: "127.0.0.1".into(),
            view_delta: false,
        };
        let cid = vm.connect(&login, WsOut::from_channel(tx));
        conns.insert(1, cid);

        // Editor Z=1 with relative_z=true -> station_z_levels[0] = 2 (NOT CentCom Z=1!).
        let (st, resp_z1) = handle_mapping_cmd(
            &mut vm,
            &mut mapping,
            &mut conns,
            &mctx,
            MappingCmd::MapControl {
                action: "human".into(),
                ckey: None,
                x: Some(3),
                y: Some(3),
                z: Some(1),
                relative_z: true,
                type_path: None,
                mob_id: None,
                resume: false,
            },
        );
        assert_eq!(st, 200, "{resp_z1}");
        assert_eq!(resp_z1["z"], 2);

        // Editor Z=2 with relative_z=true -> station_z_levels[1] = 4.
        let (st, resp_z2) = handle_mapping_cmd(
            &mut vm,
            &mut mapping,
            &mut conns,
            &mctx,
            MappingCmd::MapControl {
                action: "teleport".into(),
                ckey: None,
                x: Some(4),
                y: Some(4),
                z: Some(2),
                relative_z: true,
                type_path: None,
                mob_id: None,
                resume: false,
            },
        );
        assert_eq!(st, 200, "{resp_z2}");
        assert_eq!(resp_z2["z"], 4);

        // Editor Z=9 with relative_z=true clamps to last station Z level (4).
        let (st, resp_clamped) = handle_mapping_cmd(
            &mut vm,
            &mut mapping,
            &mut conns,
            &mctx,
            MappingCmd::MapControl {
                action: "ghost".into(),
                ckey: None,
                x: Some(2),
                y: Some(2),
                z: Some(9),
                relative_z: true,
                type_path: None,
                mob_id: None,
                resume: false,
            },
        );
        assert_eq!(st, 200, "{resp_clamped}");
        assert_eq!(resp_clamped["z"], 4);

        // relative_z=false keeps absolute Z=1 (CentCom).
        let (st, resp_abs) = handle_mapping_cmd(
            &mut vm,
            &mut mapping,
            &mut conns,
            &mctx,
            MappingCmd::MapControl {
                action: "teleport".into(),
                ckey: None,
                x: Some(2),
                y: Some(2),
                z: Some(1),
                relative_z: false,
                type_path: None,
                mob_id: None,
                resume: false,
            },
        );
        assert_eq!(st, 200, "{resp_abs}");
        assert_eq!(resp_abs["z"], 1);
    }

    #[test]
    fn map_control_human_runs_initialize_and_hud_safety_guards() {
        const GUARD_DM: &str = r##"
/world
    maxx = 5
    maxy = 5
    maxz = 1
    mob = /mob/new_player

/datum/ss_atoms
    var/initialized = 0

var/global/datum/ss_atoms/SSatoms

/datum/hud
    var/shown_version = 0
    proc/show_hud(version = 0)
        shown_version = version

/mob/new_player
    name = "lobby"

/mob/living/carbon/human
    name = "Crew"
    var/flags_1 = 0
    var/init_calls = 0
    var/last_mapload = -1
    var/datum/hud/hud_used = null
    var/hud_created = 0

/mob/living/carbon/human/New(loc)
    ..()
    if(SSatoms && SSatoms.initialized)
        Initialize(0)

/mob/living/carbon/human/proc/Initialize(mapload)
    init_calls += 1
    last_mapload = mapload
    flags_1 |= 2

/mob/living/carbon/human/proc/create_mob_hud()
    hud_created += 1
    hud_used = new /datum/hud()

/mob/living/carbon/human/Login()
    ..()
    // Intentionally leave hud_used null to exercise the fallback HUD guard.

/world/New()
    ..()
    SSatoms = new /datum/ss_atoms()
"##;
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("guard_test.dme");
        std::fs::write(&dme, GUARD_DM).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let fp = crate::replay::compute_world_fingerprint(&dme, ctx, tree, &[], &[]);
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let mut mapping = MappingState {
            paused: true,
            ..Default::default()
        };
        let mut conns = HashMap::default();
        let (tx, _rx) = mpsc::channel();
        let login = Login {
            key: "HudTester".into(),
            locale: "en".into(),
            token: String::new(),
            cid: "1".into(),
            address: "127.0.0.1".into(),
            view_delta: false,
        };
        let cid = vm.connect(&login, WsOut::from_channel(tx));
        conns.insert(1, cid);

        let mctx = MappingContext {
            dme_path: &dme,
            dme_dir: dir.path(),
            maps: &[],
            defines: &[],
            world_fingerprint: fp,
        };

        // Case 1: SSatoms.initialized == 0 -> New() skipped Initialize, so safety guard runs Initialize(0) + create_mob_hud() + show_hud(1)!
        let (st, resp1) = handle_mapping_cmd(
            &mut vm,
            &mut mapping,
            &mut conns,
            &mctx,
            MappingCmd::MapControl {
                action: "human".into(),
                ckey: None,
                x: Some(3),
                y: Some(3),
                z: Some(1),
                relative_z: false,
                type_path: None,
                mob_id: None,
                resume: false,
            },
        );
        assert_eq!(st, 200, "{resp1}");
        let mid1 = ObjId(resp1["mob_id"].as_u64().unwrap() as u32);
        assert_eq!(vm.get_var(&Value::Ref(mid1), "init_calls").unwrap().as_num(), Some(1.0));
        assert_eq!(vm.get_var(&Value::Ref(mid1), "last_mapload").unwrap().as_num(), Some(0.0));
        assert_eq!(vm.get_var(&Value::Ref(mid1), "hud_created").unwrap().as_num(), Some(1.0));
        let hud1 = vm.get_var(&Value::Ref(mid1), "hud_used").unwrap();
        assert!(hud1.as_ref().is_some(), "expected hud_used to be created");
        assert_eq!(vm.get_var(&hud1, "shown_version").unwrap().as_num(), Some(1.0));

        // Case 2: SSatoms.initialized == 2 -> New() already ran Initialize(0) and set flags_1 |= 2 -> guard must NOT double-call Initialize!
        let ssatoms = vm.get_var(&Value::Global, "SSatoms").unwrap();
        vm.set_var(&ssatoms, "initialized", Value::Num(2.0)).unwrap();
        let (st, resp2) = handle_mapping_cmd(
            &mut vm,
            &mut mapping,
            &mut conns,
            &mctx,
            MappingCmd::MapControl {
                action: "human".into(),
                ckey: None,
                x: Some(4),
                y: Some(4),
                z: Some(1),
                relative_z: false,
                type_path: None,
                mob_id: None,
                resume: false,
            },
        );
        assert_eq!(st, 200, "{resp2}");
        let mid2 = ObjId(resp2["mob_id"].as_u64().unwrap() as u32);
        assert_eq!(
            vm.get_var(&Value::Ref(mid2), "init_calls").unwrap().as_num(),
            Some(1.0),
            "Initialize() must not be double-invoked when flags_1 & 2 is already set"
        );
        assert_eq!(vm.get_var(&Value::Ref(mid2), "hud_created").unwrap().as_num(), Some(1.0));
        let hud2 = vm.get_var(&Value::Ref(mid2), "hud_used").unwrap();
        assert_eq!(vm.get_var(&hud2, "shown_version").unwrap().as_num(), Some(1.0));
    }

    #[test]
    fn map_control_requires_explicit_ckey_when_multiple_clients_connected() {
        const MULTI_DM: &str = r#"
/world
    maxx = 10
    maxy = 10
    maxz = 1
    turf = /turf/open/floor
    mob = /mob/living/carbon/human

/turf/open/floor
    name = "floor"

/mob/living/carbon/human
    name = "Crew"

/mob/dead/observer
    name = "ghost"
"#;
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("multi_client.dme");
        std::fs::write(&dme, MULTI_DM).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let fp = crate::replay::compute_world_fingerprint(&dme, ctx, tree, &[], &[]);
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let mut mapping = MappingState::default();
        let mut conns = HashMap::default();
        let (tx1, _rx1) = mpsc::channel();
        let (tx2, _rx2) = mpsc::channel();
        let cid1 = vm.connect(
            &Login {
                key: "AlicePlayer".into(),
                locale: "en".into(),
                token: String::new(),
                cid: "1".into(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            WsOut::from_channel(tx1),
        );
        let cid2 = vm.connect(
            &Login {
                key: "AdminMapper".into(),
                locale: "en".into(),
                token: String::new(),
                cid: "2".into(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            WsOut::from_channel(tx2),
        );
        conns.insert(1, cid1);
        conns.insert(2, cid2);

        let alice_mob_before = vm.client_mob(cid1).unwrap();
        let mctx = MappingContext {
            dme_path: &dme,
            dme_dir: dir.path(),
            maps: &[],
            defines: &[],
            world_fingerprint: fp,
        };

        // Omitting ckey with 2 connected clients must be rejected with 400 and leave Alice untouched.
        let (st, resp) = handle_mapping_cmd(
            &mut vm,
            &mut mapping,
            &mut conns,
            &mctx,
            MappingCmd::MapControl {
                action: "ghost".into(),
                ckey: None,
                x: Some(5),
                y: Some(5),
                z: Some(1),
                relative_z: false,
                type_path: None,
                mob_id: None,
                resume: false,
            },
        );
        assert_eq!(st, 400, "{resp}");
        assert_eq!(resp["error"], "target_client_required");
        assert_eq!(vm.client_mob(cid1), Some(alice_mob_before));

        // Passing explicit ckey targets only AdminMapper and never touches AlicePlayer.
        let (st2, resp2) = handle_mapping_cmd(
            &mut vm,
            &mut mapping,
            &mut conns,
            &mctx,
            MappingCmd::MapControl {
                action: "ghost".into(),
                ckey: Some("AdminMapper".into()),
                x: Some(6),
                y: Some(7),
                z: Some(1),
                relative_z: false,
                type_path: None,
                mob_id: None,
                resume: false,
            },
        );
        assert_eq!(st2, 200, "{resp2}");
        assert_eq!(resp2["ckey"], "adminmapper");
        assert_eq!(vm.client_mob(cid1), Some(alice_mob_before));
        let admin_mob = vm.client_mob(cid2).unwrap();
        assert_eq!(vm.coords(admin_mob), Some((6, 7, 1)));
    }

    #[test]
    fn status_reports_current_map_z_levels_areas_and_capture_noise_filter() {
        let dir = tempfile::tempdir().unwrap();
        let map_dir = dir.path().join("_maps/map_files/Delta");
        std::fs::create_dir_all(&map_dir).unwrap();
        std::fs::write(map_dir.join("DeltaStation2.dmm"), "\"a\" = (/turf/floor,/area/space)\n(1,1,1) = {\"\na\n\"}\n").unwrap();

        let dme = dir.path().join("world.dme");
        std::fs::write(
            &dme,
            r#"
/datum/map_config
    var/map_name = "DeltaStation"
    var/map_path = "map_files/Delta"
    var/map_file = "DeltaStation2.dmm"
    var/config_filename = "_maps/deltastation.json"

/datum/space_level
    var/name = "Space"
    var/z_value = 1
    var/list/traits

/datum/controller/subsystem/mapping
    var/datum/map_config/current_map
    var/list/z_list
    var/list/z_trait_levels

var/global/datum/controller/subsystem/mapping/SSmapping

/turf/floor
/area/space
    name = "Space"
/area/ruin/space/comms_buoy
    name = "NT Comms Buoy"
/obj/structure/table
/obj/effect/decal/cleanable/blood
/obj/projectile/laser
/mob/living/simple_animal/corgi

/world
    maxx = 6
    maxy = 6
    maxz = 3
    turf = /turf/floor
    area = /area/space
    New()
        ..()
        SSmapping = new /datum/controller/subsystem/mapping()
        SSmapping.current_map = new /datum/map_config()
        SSmapping.z_trait_levels = list("Station" = list(2))
        var/datum/space_level/l1 = new()
        l1.name = "CentCom"
        l1.z_value = 1
        l1.traits = list("Admin Level" = 1)
        var/datum/space_level/l2 = new()
        l2.name = "Delta Station"
        l2.z_value = 2
        l2.traits = list("Station" = 1)
        var/datum/space_level/l3 = new()
        l3.name = "Lavaland"
        l3.z_value = 3
        l3.traits = list("Mining" = 1, "Badmin" = 0)
        SSmapping.z_list = list(l1, l2, l3)
        var/area/ruin/space/comms_buoy/ruin_area = new()
        for(var/x in 2 to 4)
            for(var/y in 3 to 5)
                var/turf/T = locate(x, y, 3)
                ruin_area.contents += T
        new /obj/structure/table(locate(3, 4, 3))
        new /obj/effect/decal/cleanable/blood(locate(3, 4, 3))
        new /obj/projectile/laser(locate(3, 4, 3))
        new /mob/living/simple_animal/corgi(locate(3, 4, 3))
"#,
        )
        .unwrap();

        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let fp = crate::replay::compute_world_fingerprint(&dme, ctx, tree, &[], &[]);
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();
        let mut mapping = MappingState::default();
        let mut conns: HashMap<u64, ObjId> = HashMap::default();
        let mctx = MappingContext {
            dme_path: &dme,
            dme_dir: dir.path(),
            maps: &[],
            defines: &[],
            world_fingerprint: fp,
        };

        // 1. Status exposes current_map and all 3 Z-levels with traits.
        let (st, status) = handle_mapping_cmd(&mut vm, &mut mapping, &mut conns, &mctx, MappingCmd::Status);
        assert_eq!(st, 200, "{status}");
        assert_eq!(status["current_map"]["name"], "DeltaStation");
        assert_eq!(
            status["current_map"]["map_files"],
            json!(["_maps/map_files/Delta/DeltaStation2.dmm"])
        );
        let z_levels = status["z_levels"].as_array().unwrap();
        assert_eq!(z_levels.len(), 3);
        assert_eq!(z_levels[0]["name"], "CentCom");
        assert_eq!(z_levels[1]["name"], "Delta Station");
        assert_eq!(z_levels[1]["is_station"], true);
        assert_eq!(z_levels[2]["name"], "Lavaland");
        assert_eq!(z_levels[2]["traits"], json!(["Mining"]));

        // 2. MapAreas returns the ruin area bounding box ahead of default /area/space.
        let (st, areas_resp) =
            handle_mapping_cmd(&mut vm, &mut mapping, &mut conns, &mctx, MappingCmd::MapAreas { z: 3 });
        assert_eq!(st, 200, "{areas_resp}");
        let areas = areas_resp["areas"].as_array().unwrap();
        assert!(!areas.is_empty());
        assert_eq!(areas[0]["path"], "/area/ruin/space/comms_buoy");
        assert_eq!(areas[0]["name"], "NT Comms Buoy");
        assert_eq!(areas[0]["min_x"], 2);
        assert_eq!(areas[0]["min_y"], 3);
        assert_eq!(areas[0]["max_x"], 4);
        assert_eq!(areas[0]["max_y"], 5);
        assert_eq!(areas[0]["tile_count"], 9);
        assert_eq!(areas[0]["is_ruin"], true);
        assert_eq!(areas[0]["is_default_space"], false);

        // 3. CaptureTiles with strip_runtime_noise=false keeps blood, laser, and corgi;
        //    with strip_runtime_noise=true keeps only the table, turf, and area.
        let (st_dbg, cap_dbg) = handle_mapping_cmd(
            &mut vm,
            &mut mapping,
            &mut conns,
            &mctx,
            MappingCmd::CaptureTiles {
                x: 3,
                y: 4,
                z: 3,
                width: 1,
                height: 1,
                strip_runtime_noise: false,
            },
        );
        assert_eq!(st_dbg, 200, "{cap_dbg}");
        let dbg_paths: Vec<String> = cap_dbg["tiles"][0]["stack"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["path"].as_str().unwrap().to_owned())
            .collect();
        assert!(dbg_paths.contains(&"/obj/structure/table".to_owned()), "{dbg_paths:?}");
        assert!(dbg_paths.contains(&"/obj/effect/decal/cleanable/blood".to_owned()), "{dbg_paths:?}");
        assert!(dbg_paths.contains(&"/obj/projectile/laser".to_owned()), "{dbg_paths:?}");
        assert!(dbg_paths.contains(&"/mob/living/simple_animal/corgi".to_owned()), "{dbg_paths:?}");

        let (st_clean, cap_clean) = handle_mapping_cmd(
            &mut vm,
            &mut mapping,
            &mut conns,
            &mctx,
            MappingCmd::CaptureTiles {
                x: 3,
                y: 4,
                z: 3,
                width: 1,
                height: 1,
                strip_runtime_noise: true,
            },
        );
        assert_eq!(st_clean, 200, "{cap_clean}");
        let clean_paths: Vec<String> = cap_clean["tiles"][0]["stack"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["path"].as_str().unwrap().to_owned())
            .collect();
        assert!(clean_paths.contains(&"/obj/structure/table".to_owned()), "{clean_paths:?}");
        assert!(!clean_paths.contains(&"/obj/effect/decal/cleanable/blood".to_owned()), "{clean_paths:?}");
        assert!(!clean_paths.contains(&"/obj/projectile/laser".to_owned()), "{clean_paths:?}");
        assert!(!clean_paths.contains(&"/mob/living/simple_animal/corgi".to_owned()), "{clean_paths:?}");
    }

    #[test]
    fn patch_tiles_preserves_turf_lighting_atmos_and_invokes_change_turf() {
        let src = r#"
/world
	maxx = 4
	maxy = 4
	maxz = 1
	turf = /turf/open/floor/wood
/datum/gas_mixture
	var/oxygen = 21.8
/atom/movable/lighting_object
	var/affected_turf
	plane = 10
/turf
	var/datum/gas_mixture/air
	var/atom/movable/lighting_object/lighting_object
	var/lighting_corners_initialised = 0
	var/change_turf_called = 0
/turf/proc/ChangeTurf(path)
	var/old_lo = lighting_object
	var/old_air = air
	var/turf/T = new path(src)
	T.lighting_object = old_lo
	T.air = old_air
	T.lighting_corners_initialised = 1
	T.change_turf_called = 1
	if(old_lo)
		T.vis_contents += old_lo
	return T
/turf/open/floor/wood
	name = "wood floor"
/turf/open/floor/plating
	name = "plating"
/obj/structure/table
	name = "table"
/obj/machinery/coffeemaker
	name = "coffeemaker"
/world/New()
	..()
	var/turf/T = locate(2, 2, 1)
	T.air = new /datum/gas_mixture()
	T.lighting_object = new /atom/movable/lighting_object()
	T.lighting_object.affected_turf = T
	T.lighting_corners_initialised = 1
	T.vis_contents += T.lighting_object
	new /obj/structure/table(T)
"#;
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("patch_preserve.dme");
        std::fs::write(&dme, src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();
        let mut mapping = MappingState::default();
        let mut conns = HashMap::default();
        let mctx = MappingContext {
            dme_path: &dme,
            dme_dir: dir.path(),
            maps: &[],
            defines: &[],
            world_fingerprint: [0u8; 32],
        };

        let turf_id = *vm.grid.get(&(2, 2, 1)).unwrap();
        let orig_air = vm
            .get_var(&Value::Ref(turf_id), "air")
            .unwrap()
            .as_ref()
            .expect("initial air");
        let orig_lo = vm
            .get_var(&Value::Ref(turf_id), "lighting_object")
            .unwrap()
            .as_ref()
            .expect("initial lighting_object");
        let orig_table = vm.obj(turf_id).unwrap().contents.iter().next().unwrap();

        // 1. Same-turf patch adding a coffeemaker on top of existing table:
        //    must keep air, lighting_object, vis_contents, AND the existing table ObjId!
        let (st, resp) = handle_mapping_cmd(
            &mut vm,
            &mut mapping,
            &mut conns,
            &mctx,
            MappingCmd::PatchTiles {
                edits: vec![LiveTilePatch {
                    x: 2,
                    y: 2,
                    z: 1,
                    stack: vec![
                        LivePrefab { kind: "obj".into(), path: "/obj/structure/table".into(), vars: vec![] },
                        LivePrefab { kind: "obj".into(), path: "/obj/machinery/coffeemaker".into(), vars: vec![] },
                        LivePrefab { kind: "turf".into(), path: "/turf/open/floor/wood".into(), vars: vec![] },
                    ],
                }],
            },
        );
        assert_eq!(st, 200, "{resp}");
        assert_eq!(vm.get_var(&Value::Ref(turf_id), "air").unwrap().as_ref(), Some(orig_air));
        assert_eq!(
            vm.get_var(&Value::Ref(turf_id), "lighting_object").unwrap().as_ref(),
            Some(orig_lo)
        );
        assert!(
            vm.vis_contents_lists
                .get(&turf_id)
                .is_some_and(|l| l.borrow().items.iter().any(|v| v.as_ref() == Some(orig_lo))),
            "lighting_object must remain linked in turf.vis_contents"
        );
        assert!(
            vm.obj(turf_id).unwrap().contents.iter().any(|c| c == orig_table),
            "unchanged table on same tile should be preserved without re-instantiation"
        );
        assert_eq!(vm.obj(turf_id).unwrap().contents.len(), 2);

        // 2. Different-turf patch changing /wood -> /plating:
        //    must invoke ChangeTurf so air, lighting_object, and vis_contents survive!
        let (st2, resp2) = handle_mapping_cmd(
            &mut vm,
            &mut mapping,
            &mut conns,
            &mctx,
            MappingCmd::PatchTiles {
                edits: vec![LiveTilePatch {
                    x: 2,
                    y: 2,
                    z: 1,
                    stack: vec![
                        LivePrefab { kind: "obj".into(), path: "/obj/structure/table".into(), vars: vec![] },
                        LivePrefab { kind: "turf".into(), path: "/turf/open/floor/plating".into(), vars: vec![] },
                    ],
                }],
            },
        );
        assert_eq!(st2, 200, "{resp2}");
        assert_eq!(vm.type_path(vm.obj(turf_id).unwrap().ty), "/turf/open/floor/plating");
        assert_eq!(vm.get_var(&Value::Ref(turf_id), "change_turf_called").unwrap().as_num(), Some(1.0));
        assert_eq!(vm.get_var(&Value::Ref(turf_id), "air").unwrap().as_ref(), Some(orig_air));
        assert_eq!(
            vm.get_var(&Value::Ref(turf_id), "lighting_object").unwrap().as_ref(),
            Some(orig_lo)
        );
        assert!(
            vm.vis_contents_lists
                .get(&turf_id)
                .is_some_and(|l| l.borrow().items.iter().any(|v| v.as_ref() == Some(orig_lo))),
            "lighting_object must remain in turf.vis_contents after ChangeTurf"
        );
    }

    #[test]
    fn format_vv_value_delegates_procref_display() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("vv_procs.dme");
        std::fs::write(&dme, r#"
/datum/a/proc/f()
/datum/a/b/f()
/mob/verb/mv()
/mob/kid/mv()
/proc/g()
/g()
/world/New()
    ..()
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let a = vm.find_type("/datum/a").unwrap();
        let mob = vm.find_type("/mob").unwrap();
        assert_eq!(format_vv_value(&vm, &vm.declared_proc_ref(Some(a), "f")), "/datum/a/proc/f");
        assert_eq!(format_vv_value(&vm, &vm.override_ref(["datum", "a", "b", "f"].into_iter()).unwrap()), "/datum/a/b/f");
        assert_eq!(format_vv_value(&vm, &vm.declared_proc_ref(Some(mob), "mv")), "/mob/verb/mv");
        assert_eq!(format_vv_value(&vm, &vm.override_ref(["mob", "kid", "mv"].into_iter()).unwrap()), "/mob/kid/mv");
        assert_eq!(format_vv_value(&vm, &vm.declared_proc_ref(None, "g")), "/proc/g");
        assert_eq!(format_vv_value(&vm, &vm.override_ref(["g"].into_iter()).unwrap()), "/g");
    }
}
