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

/// HTTP response `(status_code, json_body)` returned to the admin worker thread.
pub(crate) type MappingReply = (u16, JsonValue);

/// Mutable mapping-mode controller state owned by the VM main loop.
#[derive(Default)]
pub(crate) struct MappingState {
    pub paused: bool,
    pub step_budget: u32,
    pub snapshots: HashMap<String, PathBuf>,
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
pub(crate) struct LivePrefab {
    #[serde(default)]
    pub kind: String,
    pub path: String,
    #[serde(default)]
    pub vars: Vec<LiveVar>,
}

/// Complete tile stack (`[...objs/mobs, turf, area]`) for two-way live map sync.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LiveTilePatch {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    #[serde(default)]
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
        } => handle_capture_tiles(vm, x, y, z, width, height),
    }
}

// ---------------------------------------------------------------------------
// Status & Snapshot Time-Rewind

fn snapshot_dir(dme_dir: &Path) -> PathBuf {
    dme_dir.join(".dmrun-cache").join("mapping-snaps")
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
    vm.objs.iter().filter(|slot| slot.is_some()).count()
}

fn list_snapshot_names(mapping: &MappingState, dme_dir: &Path) -> Vec<String> {
    let mut names: BTreeSet<String> = mapping.snapshots.keys().cloned().collect();
    if let Ok(entries) = std::fs::read_dir(snapshot_dir(dme_dir)) {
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
    names.into_iter().collect()
}

fn handle_status(vm: &Vm, mapping: &MappingState, ctx: &MappingContext<'_>) -> MappingReply {
    let snapshots = list_snapshot_names(mapping, ctx.dme_dir);
    (
        200,
        json!({
            "ok": true,
            "paused": mapping.paused,
            "step_budget": mapping.step_budget,
            "ticks": vm.tick_count,
            "tick_count": vm.tick_count,
            "world_time": vm.time,
            "tick_lag": vm.tick_lag(),
            "maxx": vm.maxx,
            "maxy": vm.maxy,
            "maxz": vm.maxz,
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
    let dir = snapshot_dir(ctx.dme_dir);
    if let Err(err) = std::fs::create_dir_all(&dir) {
        return (
            500,
            json!({
                "ok": false,
                "error": format!("create snapshot directory {}: {err}", dir.display()),
            }),
        );
    }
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
        .unwrap_or_else(|| snapshot_dir(ctx.dme_dir).join(format!("{name}.dmsnap")));

    // Construct a completely fresh `Vm` first so a failed restore (missing,
    // corrupt, or stale snapshot) never mutates or corrupts the live world.
    let mut fresh_vm = Vm::new(vm.ctx, vm.tree, vm.rsc_root.clone(), Default::default());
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
    fresh_vm.hot_procs = std::mem::take(&mut vm.hot_procs);
    fresh_vm.hot_statics = std::mem::take(&mut vm.hot_statics);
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
            conn.view_ids.clear();
            conn.last_snapshot = None;
            conn.spare_snapshot = None;
            conn.last_stat.clear();
            conn.stat_ids.clear();
            conn.early_observer_view_tick = None;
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
            let _ = conn.out.send(crate::net::CLOSE.to_owned());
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

fn is_excluded_from_capture(vm: &Vm, id: ObjId) -> bool {
    if is_connected_client_mob(vm, id) {
        return true;
    }
    let Some(obj) = vm.obj(id) else {
        return true;
    };
    if obj.kind != Kind::Mob {
        return false;
    }
    vm.find_type("/mob/dead/observer")
        .is_some_and(|ty| vm.is_subtype(obj.ty, ty))
        || vm
            .find_type("/mob/new_player")
            .is_some_and(|ty| vm.is_subtype(obj.ty, ty))
}

fn mark_tile_dirty(vm: &mut Vm, xyz: Option<(i32, i32, i32)>, bump_opacity: bool) {
    if let Some(pos) = xyz {
        vm.grid.bump_chunk_rev(pos);
    }
    if bump_opacity {
        vm.opacity_rev = vm.opacity_rev.wrapping_add(1);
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
        Value::ProcRef(pr) => match pr.ty {
            Some(ty) => format!("{}/proc/{}", vm.type_path(ty), pr.name),
            None => format!("/proc/{}", pr.name),
        },
        Value::WorldLog => "world.log".to_owned(),
        Value::Global => "global".to_owned(),
        Value::External(ext) => format!("external({}:{})", ext.0, ext.1),
        Value::Pointer(_) => "pointer".to_owned(),
        Value::EmptyListInitializer(_) => "list()".to_owned(),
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
        .map(|v| vm.flat(v).to_string())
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
        .ty(obj.ty)
        .parent_type_index()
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
        .map(|v| vm.flat(v).to_string())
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
        vm.replace_turf(turf_id, fresh);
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
    if let Some(Err(err)) = vm.run_task(move |vm| vm.delete(oid).map(|()| Value::Null)) {
        if vm.obj(oid).is_some() {
            return (
                400,
                json!({
                    "ok": false,
                    "error": format!("delete #{id} failed in Del(): {}", err.msg),
                }),
            );
        }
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

        // 1. Replace turf in-place (preserves ObjId, xyz, loc, contents) and apply vars.
        if let Some((turf_ty, prefab)) = turf_prefab {
            match vm.instantiate(turf_ty) {
                Ok(fresh) => {
                    vm.replace_turf(turf_id, fresh);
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

        // 3. Remove existing non-client movables anchored on this tile.
        let existing: Vec<ObjId> = vm
            .obj(turf_id)
            .map(|t| t.contents.to_vec())
            .unwrap_or_default();
        for cid in existing {
            let should_remove = vm
                .obj(cid)
                .is_some_and(|o| o.kind.is_movable() && o.loc == Some(turf_id))
                && !is_connected_client_mob(vm, cid);
            if should_remove {
                if let Some(Err(err)) = vm.run_task(move |vm| vm.delete(cid).map(|()| Value::Null)) {
                    warnings.push(format!("delete #{} during patch: {}", cid.0, err.msg));
                }
                if vm.obj(cid).is_some() {
                    vm.relocate(cid, None);
                }
            }
        }

        // 4. Spawn new movables from the tile stack with their var overrides.
        for (ty, prefab) in movable_prefabs {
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

        vm.grid.bump_chunk_rev(pos);
        let (cx, _) = tile_to_chunk(edit.x);
        let (cy, _) = tile_to_chunk(edit.y);
        dirty_chunks.insert((edit.z, cx, cy));
        applied += 1;
    }

    if applied > 0 {
        vm.opacity_rev = vm.opacity_rev.wrapping_add(1);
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

fn handle_capture_tiles(vm: &Vm, x: i32, y: i32, z: i32, width: i32, height: i32) -> MappingReply {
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
                    if is_excluded_from_capture(vm, cid) {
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
            "tiles": tiles,
        }),
    )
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
}
