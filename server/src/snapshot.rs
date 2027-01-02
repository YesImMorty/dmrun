//! Structured world heap snapshot boot (`.dmsnap`).
//!
//! Captures the initialized post-`world/New()` `Vm` heap into a versioned,
//! zlib-compressed, SHA-256-verified binary image (`DMRSNAP1`) bound to the
//! compiled world's source/schema fingerprint so stale snapshots can never
//! silently load against modified DM code.
//!
//! On restore (`--load-snapshot`), validates magic, version, SHA-256 footer,
//! compiler schema, and world fingerprint, reconstructs the full `Vm` object
//! heap, shared/cyclic `DmList` graph, `TurfGrid`, `appearance_cache`,
//! proc/type statics, extensions, and GC caches cleanly in one pass, verifies
//! `verify_gc_snapshot()` passes with zero drift, and skips `world/New()` and
//! mapped atom `New()` constructors completely.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, ensure, Context, Result};
use bincode::Options;
use dm::ast::{Block, Statement, VarStatement};
use dm::objtree::{NodeIndex, ObjectTree};
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::appearance::AppearanceDir;
use crate::fast::{HashMap, HashSet};
use crate::generator::Gen;
use crate::icons::{Icon, IconObj, IconSrc, Sprite, RGBA};
use crate::interp::{
    sym, Frame, Kind, Obj, ObjContents, Place, PointerTarget, Spawned, Sym, TypeDefaults,
    VarStore, Vm,
};
use crate::natives::{AnimStep, AnimTrack, Flick, Walk};
use crate::tasks::TimerDeadline;
use crate::value::{
    DmList, EmptyListInitializer, Key, ListRef, ObjId, ProcRef, ResourceFile, ResourceName, SharedName, Value,
};

pub const SNAPSHOT_MAGIC: &[u8; 8] = b"DMRSNAP1";
pub const SNAPSHOT_VERSION: u32 = 1;
const COMPRESSION_NONE: u8 = 0;
const COMPRESSION_ZLIB: u8 = 1;
// The first reserved byte of DMRSNAP1 is a flag field. The optional trailer
// follows the single zlib member, inside both the payload length and SHA-256.
// Original v1 readers stop at that member. They can still load the heap and
// reproduce their seed-based behavior. Never change the v1 bincode layout.
const FLAG_RNG_CURSOR: u8 = 1;
const FLAG_GAGS_CONFIGS: u8 = 2;
const KNOWN_FLAGS: u8 = FLAG_RNG_CURSOR | FLAG_GAGS_CONFIGS;
const RNG_TRAILER: &[u8; 4] = b"RNG1";
const RNG_TRAILER_LEN: usize = RNG_TRAILER.len() + 8;
const GAGS_TRAILER: &[u8; 4] = b"GAG1";
const GAGS_TRAILER_OVERHEAD: usize = GAGS_TRAILER.len() + 8 + GAGS_TRAILER.len();
const MAX_HEADER_BYTES: u64 = 16 << 20;
const MAX_PAYLOAD_BYTES: u64 = 1024 << 20;
const MAX_GAGS_TRAILER_BYTES: u64 = 256 << 20;

// ---------------------------------------------------------------------------
// Public error & summary types

#[derive(Debug)]
pub enum SnapshotLoadError {
    NotFound(PathBuf),
    Stale { reason: String },
    Invalid(anyhow::Error),
}

impl std::fmt::Display for SnapshotLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound(p) => write!(f, "snapshot {} not found", p.display()),
            Self::Stale { reason } => write!(f, "stale snapshot: {reason}"),
            Self::Invalid(e) => write!(f, "invalid snapshot: {e:#}"),
        }
    }
}

impl std::error::Error for SnapshotLoadError {}

#[derive(Clone, Debug)]
pub struct SaveSummary {
    pub path: PathBuf,
    pub bytes_written: usize,
    pub uncompressed_bytes: usize,
    pub live_objs: u32,
    pub total_slots: u32,
    pub list_count: u32,
    pub appearance_count: u32,
    pub state_hash: [u8; 32],
    pub elapsed: Duration,
}

#[derive(Clone, Debug)]
pub struct RestoreSummary {
    pub path: PathBuf,
    pub file_bytes: usize,
    pub live_objs: u32,
    pub total_slots: u32,
    pub list_count: u32,
    pub appearance_count: u32,
    pub state_hash: [u8; 32],
    pub gc_verified: bool,
    pub elapsed: Duration,
}

// ---------------------------------------------------------------------------
// Wire schema

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SnapshotHeader {
    pub version: u32,
    pub compiler_schema: String,
    pub dme_path: String,
    pub world_fingerprint: [u8; 32],
    pub defines: Vec<(String, String)>,
    pub created_unix_ms: u64,
    pub rng_seed: u64,
    pub explicit_rng_seed: bool,
    /// Populated from the optional checksummed payload trailer.
    #[serde(skip)]
    pub rng_cursor: Option<std::num::NonZeroU64>,
    /// Populated from the optional checksummed GAGS payload trailer.
    #[serde(skip)]
    pub gags_configs_saved: bool,
    pub maxx: i32,
    pub maxy: i32,
    pub maxz: i32,
    pub world_time: f32,
    pub tick_count: u64,
    pub live_objs: u32,
    pub total_slots: u32,
    pub list_count: u32,
    pub appearance_count: u32,
    pub spawn_count: u32,
    pub state_hash: [u8; 32],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapshotHeapV1 {
    strings: Vec<String>,
    world: u32,
    hub_password_written: bool,
    maxx: i32,
    maxy: i32,
    maxz: i32,
    icon_size: (u16, u16),
    opacity_rev: u64,
    time_bits: u32,
    clock_tick: u64,
    clock_tick_lag_bits: u32,
    tick_count: u64,
    deleted_count: u64,
    interned_appearance_changes: u64,
    world_atom_count: u64,
    task_seq: u64,
    task_count: u64,
    prompt_seq: u64,
    last_obstacle: Option<u32>,
    total_slots: u32,
    objs: Vec<SnapObj>,
    world_by_kind: Vec<Vec<u32>>,
    lists: Vec<SnapList>,
    pointers: Vec<SnapPointer>,
    areas: Vec<(u32, u32)>,
    tags: Vec<(u32, u32)>,
    globals: Vec<(u32, SnapValue)>,
    statics: Vec<(u32, u32, SnapValue)>,
    proc_statics: Vec<(SnapProcStaticKey, SnapValue)>,
    contents_lists: Vec<(u32, u32)>,
    vis_contents_lists: Vec<(u32, u32)>,
    vis_locs_lists: Vec<(u32, u32)>,
    vis_image_holders: Vec<(u32, Vec<u32>)>,
    resource_refs: Vec<u32>,
    proc_refs: Vec<(Option<u32>, u32, bool)>,
    ext_walks: Vec<SnapWalk>,
    ext_generators: Vec<(u32, SnapGen)>,
    ext_bound_locs: Vec<(u32, Vec<u32>)>,
    ext_world_configs: Vec<(u32, Vec<(u32, Option<u32>)>)>,
    ext_regexes: Vec<(u32, bool)>,
    ext_icon_frames: Vec<Vec<u8>>,
    ext_icons: Vec<SnapIconObj>,
    ext_animations: Vec<(u32, Vec<SnapAnimTrack>)>,
    ext_flicks: Vec<(u32, SnapFlick)>,
    ext_client_exports: Vec<(String, String, Vec<u8>)>,
    spawns: Vec<SnapSpawned>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapObj {
    id: u32,
    birth: u32,
    ty: u32,
    kind: u8,
    /// bit 0: dir_mode.explicit, bit 1: dir_mode.overridden, bit 2: cell_step, bit 3: in_grid
    flags: u8,
    loc: u32,
    xyz: (i32, i32, i32),
    contents: Vec<u32>,
    initial_name: u32,
    own_vars: Vec<(u32, SnapValue)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
enum SnapValue {
    Null,
    Num(u32),
    Text(u32),
    Ref(u32),
    DeletedSrc(u32),
    List(u32),
    Path(u32),
    Resource { cached: bool, path: u32 },
    Icon(u32),
    WorldLog,
    Global,
    ProcRef { ty: Option<u32>, name: u32, global: bool },
    External(u32, u32),
    Pointer(u32),
    LazyEmptyList,
    EmptyListInitializer(u8),
    ProcRefAt { ty: Option<u32>, name: u32, global: bool, idx: u32 },
    GlobalInitializer(u32),
    ListTemplate(crate::value::ListTemplate),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapList {
    items: Vec<SnapValue>,
    assoc: Vec<(SnapAssocKey, SnapValue)>,
    meta: Option<Box<SnapListMeta>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapListMeta {
    alist: bool,
    global_vars: bool,
    appearances: Option<u32>,
    filters_of: Option<u32>,
    contents_of: Option<u32>,
    vis_contents_of: Option<u32>,
    vis_locs_of: Option<u32>,
    vars_of: Option<u32>,
    savedir_of: Option<u32>,
    args_of: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
enum SnapAssocKey {
    ItemIndex(u32),
    RawNull,
    RawNum(u32),
    RawText(u32),
    RawRef(u32),
    RawPath(u32),
    RawRes { cached: bool, path: u32 },
    RawIcon(u32),
    RawProc { ty: Option<u32>, name: u32, global: bool },
    RawLog,
    RawLazyEmptyList,
    RawEmptyListInit(u8),
    RawProcAt { ty: Option<u32>, name: u32, global: bool, idx: u32 },
    RawDeletedSrc(u32),
    RawGlobal,
    RawGlobalInitializer(u32),
    RawListTemplate(crate::value::ListTemplate),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
struct SnapProcStaticKey {
    ty: u32,
    proc_name: u32,
    def_idx: u32,
    site_ord: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapPointer {
    frame: u64,
    place: SnapPlace,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
enum SnapPlace {
    Void,
    ProcStatic(SnapProcStaticKey),
    Static(u32, u32),
    DeadLocal(u32),
    Var(SnapValue, u32),
    Global(u32),
    ListIdx(u32, SnapValue),
    ListLen(u32),
    Deref(u32),
    OverloadIdx(SnapValue, SnapValue),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapWalk {
    mover: u32,
    kind: u8,
    dir: i32,
    target: SnapValue,
    range_bits: u32,
    lag_bits: u32,
    due_bits: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
enum SnapGen {
    Base { kind: u8, a: SnapValue, b: SnapValue, rand: i32 },
    Turn(Box<SnapGen>, u32),
    Op(Box<SnapGen>, u8, SnapValue),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapIconObj {
    id: u32,
    src: SnapIconSrc,
    rendered: Option<SnapValue>,
    unresolved_size: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
enum SnapIconSrc {
    Lazy {
        cached: bool,
        file: u32,
        state: Option<u32>,
        dir: Option<u16>,
        frame: Option<u32>,
    },
    Data {
        w: u32,
        h: u32,
        states: Vec<SnapSprite>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapSprite {
    name: u32,
    w: u32,
    h: u32,
    dirs: u16,
    frames: u32,
    delays_bits: Vec<u32>,
    movement: bool,
    loop_count: u32,
    rewind: bool,
    frame_ids: Vec<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapAnimTrack {
    parallel: bool,
    start_bits: u32,
    loops: i32,
    steps: Vec<SnapAnimStep>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapAnimStep {
    time_bits: u32,
    easing: i32,
    vars: Vec<(u8, String, String)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
enum SnapFlick {
    State { state: u32, icon: Option<u32> },
    Icon(u32),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
enum SnapTimerDeadline {
    Time(u32),
    Tick(u64),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapSpawned {
    due: SnapTimerDeadline,
    seq: u64,
    compiled_spawn_idx: Option<u16>,
    ast_spawn_key: Option<SnapProcStaticKey>,
    frame: SnapFrame,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapFrame {
    src: SnapValue,
    usr: SnapValue,
    dot: SnapValue,
    last_animation: SnapValue,
    args: Vec<SnapValue>,
    arg_params: u32,
    locals: Vec<(u32, SnapValue)>,
    local_types: Vec<(u32, u32)>,
    slot_locals: Vec<SnapValue>,
    has_cproc: bool,
    declared_mask: u128,
    extra_declared: Vec<u64>,
    statics: Vec<(u32, SnapProcStaticKey)>,
    proc: (u32, u32, u32),
    implied: Option<u32>,
    dead_catch: Option<(u64, u64)>,
}

fn empty_spawn_block() -> &'static Block {
    static EMPTY: OnceLock<Block> = OnceLock::new();
    EMPTY.get_or_init(|| Vec::new().into_boxed_slice())
}

// ---------------------------------------------------------------------------
// Static lookup tables for `&'static str` enums

const WALK_KINDS: [&str; 5] = ["walk", "walk_to", "walk_towards", "walk_away", "walk_rand"];
const GEN_KINDS: [&str; 8] = ["num", "vector", "box", "color", "circle", "sphere", "square", "cube"];
const GEN_OPS: [&str; 4] = ["+", "-", "*", "/"];
const ANIM_KEYS: [&str; 9] = ["a", "x", "y", "w", "z", "c", "tr", "mx", "my"];

fn encode_static(table: &[&'static str], s: &str) -> Result<u8> {
    table
        .iter()
        .position(|&k| k == s)
        .map(|i| i as u8)
        .with_context(|| format!("unknown static tag {s:?}"))
}

fn decode_static(table: &[&'static str], idx: u8) -> Result<&'static str> {
    table
        .get(idx as usize)
        .copied()
        .with_context(|| format!("invalid static tag index {idx}"))
}

fn kind_to_u8(k: Kind) -> u8 {
    match k {
        Kind::Datum => 0,
        Kind::Atom => 1,
        Kind::Movable => 2,
        Kind::Area => 3,
        Kind::Turf => 4,
        Kind::Obj => 5,
        Kind::Mob => 6,
        Kind::Client => 7,
        Kind::World => 8,
        Kind::Appearance => 9,
    }
}

fn kind_from_u8(b: u8) -> Result<Kind> {
    Ok(match b {
        0 => Kind::Datum,
        1 => Kind::Atom,
        2 => Kind::Movable,
        3 => Kind::Area,
        4 => Kind::Turf,
        5 => Kind::Obj,
        6 => Kind::Mob,
        7 => Kind::Client,
        8 => Kind::World,
        9 => Kind::Appearance,
        _ => bail!("invalid object kind byte {b}"),
    })
}

// ---------------------------------------------------------------------------
// Deterministic AST proc-static site walker (maps AST pointer <-> logical key)

fn walk_static_block<'a>(block: &'a Block, visit: &mut impl FnMut(&'a VarStatement)) {
    for stmt in block.iter() {
        walk_static_statement(&stmt.elem, visit);
    }
}

fn walk_static_statement<'a>(stmt: &'a Statement, visit: &mut impl FnMut(&'a VarStatement)) {
    match stmt {
        Statement::Var(v) if v.var_type.flags.is_static() => visit(v),
        Statement::Vars(vs) => {
            for v in vs.iter().filter(|v| v.var_type.flags.is_static()) {
                visit(v);
            }
        }
        Statement::If { arms, else_arm } => {
            for (_, b) in arms {
                walk_static_block(b, visit);
            }
            if let Some(b) = else_arm {
                walk_static_block(b, visit);
            }
        }
        Statement::ForLoop { init, inc, block, .. } => {
            if let Some(init) = init {
                walk_static_statement(init, visit);
            }
            walk_static_block(block, visit);
            if let Some(inc) = inc {
                walk_static_statement(inc, visit);
            }
        }
        Statement::While { block, .. }
        | Statement::DoWhile { block, .. }
        | Statement::ForInfinite { block }
        | Statement::Spawn { block, .. }
        | Statement::Label { block, .. }
        | Statement::Block(block) => walk_static_block(block, visit),
        Statement::Switch { cases, default, .. } => {
            for (_, b) in cases.iter() {
                walk_static_block(b, visit);
            }
            if let Some(b) = default {
                walk_static_block(b, visit);
            }
        }
        Statement::TryCatch { try_block, catch_block, .. } => {
            walk_static_block(try_block, visit);
            walk_static_block(catch_block, visit);
        }
        Statement::ForList(f) => walk_static_block(&f.block, visit),
        Statement::ForRange(f) => walk_static_block(&f.block, visit),
        Statement::ForKeyValue(f) => walk_static_block(&f.block, visit),
        _ => {}
    }
}

type ProcStaticSite = (u32, &'static str, u32, u32, usize);

#[derive(Clone)]
struct TreeSiteIndex {
    proc_statics: Vec<ProcStaticSite>,
    spawn_blocks: Vec<ProcStaticSite>,
}

static TREE_SITE_CACHE: OnceLock<Mutex<HashMap<usize, TreeSiteIndex>>> = OnceLock::new();

fn walk_spawn_block(block: &'static Block, visit: &mut impl FnMut(&'static Block)) {
    for stmt in block.iter() {
        walk_spawn_statement(&stmt.elem, visit);
    }
}

fn walk_spawn_statement(stmt: &'static Statement, visit: &mut impl FnMut(&'static Block)) {
    match stmt {
        Statement::Spawn { block, .. } => {
            visit(block);
            walk_spawn_block(block, visit);
        }
        Statement::If { arms, else_arm } => {
            for (_, b) in arms {
                walk_spawn_block(b, visit);
            }
            if let Some(b) = else_arm {
                walk_spawn_block(b, visit);
            }
        }
        Statement::ForLoop { init, inc, block, .. } => {
            if let Some(init) = init {
                walk_spawn_statement(init, visit);
            }
            walk_spawn_block(block, visit);
            if let Some(inc) = inc {
                walk_spawn_statement(inc, visit);
            }
        }
        Statement::While { block, .. }
        | Statement::DoWhile { block, .. }
        | Statement::ForInfinite { block }
        | Statement::Label { block, .. }
        | Statement::Block(block) => walk_spawn_block(block, visit),
        Statement::Switch { cases, default, .. } => {
            for (_, b) in cases.iter() {
                walk_spawn_block(b, visit);
            }
            if let Some(b) = default {
                walk_spawn_block(b, visit);
            }
        }
        Statement::TryCatch { try_block, catch_block, .. } => {
            walk_spawn_block(try_block, visit);
            walk_spawn_block(catch_block, visit);
        }
        Statement::ForList(f) => walk_spawn_block(&f.block, visit),
        Statement::ForRange(f) => walk_spawn_block(&f.block, visit),
        Statement::ForKeyValue(f) => walk_spawn_block(&f.block, visit),
        _ => {}
    }
}

fn collect_tree_sites(tree: &'static ObjectTree) -> TreeSiteIndex {
    let mut proc_statics = Vec::new();
    let mut spawn_blocks = Vec::new();
    for ty_idx in 0..tree.type_count() {
        let ty = &tree[NodeIndex::new(ty_idx)];
        let mut proc_names: Vec<&'static str> = ty.procs.keys().map(String::as_str).collect();
        proc_names.sort_unstable();
        for pname in proc_names {
            let p = &ty.procs[pname];
            for (def_idx, def) in p.value.iter().enumerate() {
                if let Some(code) = &def.code {
                    let mut static_ord = 0u32;
                    walk_static_block(code, &mut |v| {
                        proc_statics.push((ty_idx as u32, pname, def_idx as u32, static_ord, v as *const VarStatement as usize));
                        static_ord += 1;
                    });
                    let mut spawn_ord = 0u32;
                    walk_spawn_block(code, &mut |b| {
                        spawn_blocks.push((ty_idx as u32, pname, def_idx as u32, spawn_ord, b as *const Block as usize));
                        spawn_ord += 1;
                    });
                }
            }
        }
    }
    TreeSiteIndex { proc_statics, spawn_blocks }
}

fn collect_live_spawn_blocks(tree: &'static ObjectTree) -> HashMap<(u32, String, u32, u32), &'static Block> {
    let mut out = HashMap::default();
    for ty_idx in 0..tree.type_count() {
        let ty = &tree[NodeIndex::new(ty_idx)];
        let mut proc_names: Vec<&'static str> = ty.procs.keys().map(String::as_str).collect();
        proc_names.sort_unstable();
        for pname in proc_names {
            let p = &ty.procs[pname];
            for (def_idx, def) in p.value.iter().enumerate() {
                if let Some(code) = &def.code {
                    let mut spawn_ord = 0u32;
                    walk_spawn_block(code, &mut |b| {
                        out.insert((ty_idx as u32, pname.to_owned(), def_idx as u32, spawn_ord), b);
                        spawn_ord += 1;
                    });
                }
            }
        }
    }
    out
}

/// Capture all `var/static` and `spawn()` AST node addresses on `tree` before
/// `Vm::boot` compiles and prunes proc AST bodies. Call once after loading
/// `tree` whenever `--save-snapshot` or `--load-snapshot` is enabled.
pub fn capture_proc_static_index(tree: &'static ObjectTree) {
    let key = tree as *const ObjectTree as usize;
    let map = TREE_SITE_CACHE.get_or_init(|| Mutex::new(HashMap::default()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    guard.entry(key).or_insert_with(|| collect_tree_sites(tree));
}

fn tree_sites_for(tree: &'static ObjectTree) -> TreeSiteIndex {
    let key = tree as *const ObjectTree as usize;
    let map = TREE_SITE_CACHE.get_or_init(|| Mutex::new(HashMap::default()));
    {
        let guard = map.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = guard.get(&key) {
            return cached.clone();
        }
    }
    collect_tree_sites(tree)
}

// ---------------------------------------------------------------------------
// Safety validation (prevents corrupting live stackful coroutines or OS handles)

/// Verify that `vm` is in a clean, quiescent state suitable for heap snapshotting.
/// Rejects live `corosensei` coroutines, pending `spawn()` AST frames, active
/// client sockets, open SQLite connections, pending `rust_g` worker threads,
/// and open `/savefile` handles with actionable diagnostics.
pub fn validate_quiescent(vm: &Vm) -> Result<()> {
    if !vm.hot_types.is_empty() || !vm.removed_types.is_empty() || vm.type_tree_epoch != 0 {
        bail!(
            "cannot snapshot VM after dynamic type-tree hot-reload ({} hot type(s), {} removed type(s), epoch {})",
            vm.hot_types.len(),
            vm.removed_types.len(),
            vm.type_tree_epoch
        );
    }
    if !vm.yielders.is_empty() {
        bail!("cannot snapshot VM while executing inside an active coroutine");
    }
    if !vm.tasks.is_empty() {
        let mut stacks: Vec<String> = vm
            .parked
            .values()
            .take(8)
            .map(|(due, frames)| {
                let s: Vec<String> = frames
                    .iter()
                    .rev()
                    .take(5)
                    .map(|(t, n)| format!("{}/{n}", vm.type_path(*t).trim_end_matches('/')))
                    .collect();
                format!("due={due}: {}", s.join(" <- "))
            })
            .collect();
        stacks.sort();
        bail!(
            "cannot snapshot VM with {} suspended corosensei coroutine(s) (native stack frames cannot be serialized safely): [{}]",
            vm.tasks.len(),
            stacks.join("; ")
        );
    }
    if !vm.frame_stack.is_empty() {
        bail!(
            "cannot snapshot VM with {} live DM call frame(s)",
            vm.frame_stack.len()
        );
    }
    for s in &vm.spawns {
        if s.rebases.is_some() {
            bail!("cannot snapshot VM with pending spawn() carrying immediate-spawn pointer rebases");
        }
        if s.frame.proc.is_none() {
            bail!("cannot snapshot VM with anonymous pending spawn() block");
        }
        if s.frame.args_list.borrow().is_some() || s.frame.args_backing().is_some() {
            bail!("cannot snapshot VM with pending spawn() holding live args-list identity");
        }
    }
    if !vm.clients.is_empty() {
        bail!(
            "cannot snapshot VM with {} connected client session(s) (save cold world snapshots before players connect)",
            vm.clients.len()
        );
    }
    if !vm.ext.db.open.is_empty() {
        bail!(
            "cannot snapshot VM with {} open SQLite /database connection(s)",
            vm.ext.db.open.len()
        );
    }
    if !vm.ext.jobs.is_empty() {
        bail!(
            "cannot snapshot VM with {} active background rust_g job(s)",
            vm.ext.jobs.len()
        );
    }
    if vm.ext.sf.busy() || !vm.ext.sf.handles.is_empty() {
        bail!(
            "cannot snapshot VM with {} open /savefile handle(s)",
            vm.ext.sf.handles.len()
        );
    }
    if !vm.prompts.is_empty() || !vm.wingets.is_empty() {
        bail!("cannot snapshot VM with pending client prompts/wingets");
    }
    if !vm.gc_roots.is_empty() || !vm.active_roots.is_empty() || !vm.gc_task_roots.is_empty() {
        bail!("cannot snapshot VM with non-empty temporary GC roots");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Serializer (Vm -> SnapshotHeapV1)

struct Serializer<'a> {
    vm: &'a Vm,
    string_map: HashMap<String, u32>,
    strings: Vec<String>,
    list_map: HashMap<usize, u32>,
    lists: Vec<Option<SnapList>>,
    pending_lists: Vec<(u32, ListRef)>,
    ptr_map: HashMap<usize, u32>,
    pointers: Vec<Option<SnapPointer>>,
    pending_ptrs: Vec<(u32, Rc<PointerTarget>)>,
    proc_static_addr_to_key: HashMap<usize, SnapProcStaticKey>,
    spawn_block_addr_to_key: HashMap<usize, SnapProcStaticKey>,
    frame_map: HashMap<usize, u32>,
    icon_frames: Vec<Vec<u8>>,
    unresolved_icons: HashSet<ObjId>,
}

impl<'a> Serializer<'a> {
    fn new(vm: &'a Vm, unresolved_icons: HashSet<ObjId>) -> Self {
        let mut s = Self {
            vm,
            string_map: HashMap::default(),
            strings: Vec::new(),
            list_map: HashMap::default(),
            lists: Vec::new(),
            pending_lists: Vec::new(),
            ptr_map: HashMap::default(),
            pointers: Vec::new(),
            pending_ptrs: Vec::new(),
            proc_static_addr_to_key: HashMap::default(),
            spawn_block_addr_to_key: HashMap::default(),
            frame_map: HashMap::default(),
            icon_frames: Vec::new(),
            unresolved_icons,
        };
        let sites = tree_sites_for(vm.tree);
        for (ty, pname, def_idx, site_ord, addr) in sites.proc_statics {
            let proc_name = s.intern_str(pname);
            s.proc_static_addr_to_key.insert(
                addr,
                SnapProcStaticKey { ty, proc_name, def_idx, site_ord },
            );
        }
        for (ty, pname, def_idx, site_ord, addr) in sites.spawn_blocks {
            let proc_name = s.intern_str(pname);
            s.spawn_block_addr_to_key.insert(
                addr,
                SnapProcStaticKey { ty, proc_name, def_idx, site_ord },
            );
        }
        s
    }

    fn intern_str(&mut self, s: &str) -> u32 {
        if let Some(&idx) = self.string_map.get(s) {
            return idx;
        }
        let idx = self.strings.len() as u32;
        self.strings.push(s.to_owned());
        self.string_map.insert(s.to_owned(), idx);
        idx
    }

    fn intern_list(&mut self, list: &ListRef) -> u32 {
        let ptr = Rc::as_ptr(list) as usize;
        if let Some(&id) = self.list_map.get(&ptr) {
            return id;
        }
        let id = self.lists.len() as u32;
        self.list_map.insert(ptr, id);
        self.lists.push(None);
        self.pending_lists.push((id, list.clone()));
        id
    }

    fn intern_ptr(&mut self, ptr: &Rc<PointerTarget>) -> u32 {
        let addr = Rc::as_ptr(ptr) as usize;
        if let Some(&id) = self.ptr_map.get(&addr) {
            return id;
        }
        let id = self.pointers.len() as u32;
        self.ptr_map.insert(addr, id);
        self.pointers.push(None);
        self.pending_ptrs.push((id, ptr.clone()));
        id
    }

    fn encode_value(&mut self, value: &Value) -> SnapValue {
        match value {
            Value::Null => SnapValue::Null,
            Value::Num(n) => SnapValue::Num(n.to_bits()),
            Value::Text(t) => SnapValue::Text(self.intern_str(t.as_str())),
            Value::Ref(id) => SnapValue::Ref(id.0),
            Value::DeletedSrc(id) => SnapValue::DeletedSrc(id.0),
            Value::List(list) => SnapValue::List(self.intern_list(list)),
            Value::Path(ty) => SnapValue::Path(ty.index() as u32),
            Value::Resource(res) => match res {
                ResourceFile::Cached(path) => SnapValue::Resource {
                    cached: true,
                    path: self.intern_str(path.as_ref()),
                },
                ResourceFile::Filesystem(path) => SnapValue::Resource {
                    cached: false,
                    path: self.intern_str(path.as_ref()),
                },
            },
            Value::Icon(id) => SnapValue::Icon(id.0),
            Value::WorldLog => SnapValue::WorldLog,
            Value::Global => SnapValue::Global,
            Value::ProcRef(pr) => match pr.idx {
                Some(idx) => SnapValue::ProcRefAt {
                    ty: pr.ty.map(|t| t.index() as u32),
                    name: self.intern_str(pr.name.as_ref()),
                    global: pr.global,
                    idx: idx as u32,
                },
                None => SnapValue::ProcRef {
                    ty: pr.ty.map(|t| t.index() as u32),
                    name: self.intern_str(pr.name.as_ref()),
                    global: pr.global,
                },
            },
            Value::External(ext) => {
                let a = self.intern_str(&ext.0);
                let b = self.intern_str(&ext.1);
                SnapValue::External(a, b)
            }
            Value::Pointer(ptr) => SnapValue::Pointer(self.intern_ptr(ptr)),
            Value::LazyEmptyList => SnapValue::LazyEmptyList,
            Value::EmptyListInitializer(init) => SnapValue::EmptyListInitializer(*init as u8),
            Value::GlobalInitializer(id) => SnapValue::GlobalInitializer(*id),
            Value::ListTemplate(t) => SnapValue::ListTemplate((**t).clone()),
        }
    }

    fn encode_raw_key(&mut self, key: &Key) -> Option<SnapAssocKey> {
        Some(match key {
            Key::Null => SnapAssocKey::RawNull,
            Key::Num(bits) => SnapAssocKey::RawNum(*bits),
            Key::Text(tk) => SnapAssocKey::RawText(self.intern_str(tk.as_str())),
            Key::Ref(id) => SnapAssocKey::RawRef(id.0),
            Key::DeletedSrc(id) => SnapAssocKey::RawDeletedSrc(id.0),
            Key::Path(idx) => SnapAssocKey::RawPath(*idx as u32),
            Key::Res(ResourceFile::Cached(p)) => SnapAssocKey::RawRes {
                cached: true,
                path: self.intern_str(p.as_ref()),
            },
            Key::Res(ResourceFile::Filesystem(p)) => SnapAssocKey::RawRes {
                cached: false,
                path: self.intern_str(p.as_ref()),
            },
            Key::Icon(id) => SnapAssocKey::RawIcon(id.0),
            Key::Proc(pr) => match pr.idx {
                Some(idx) => SnapAssocKey::RawProcAt {
                    ty: pr.ty.map(|t| t.index() as u32),
                    name: self.intern_str(pr.name.as_ref()),
                    global: pr.global,
                    idx: idx as u32,
                },
                None => SnapAssocKey::RawProc {
                    ty: pr.ty.map(|t| t.index() as u32),
                    name: self.intern_str(pr.name.as_ref()),
                    global: pr.global,
                },
            },
            Key::Log => SnapAssocKey::RawLog,
            Key::Global => SnapAssocKey::RawGlobal,
            Key::LazyEmptyList => SnapAssocKey::RawLazyEmptyList,
            Key::EmptyListInitializer(init) => SnapAssocKey::RawEmptyListInit(*init as u8),
            Key::GlobalInitializer(id) => SnapAssocKey::RawGlobalInitializer(*id),
            Key::ListTemplate(t) => SnapAssocKey::RawListTemplate((**t).clone()),
            // Key::List / Key::External orphan keys (absent from items) have no recoverable identity.
            Key::List(_) | Key::External(_) => return None,
        })
    }

    fn encode_list_body(&mut self, list: &DmList) -> SnapList {
        let items: Vec<SnapValue> = list.items.iter().map(|v| self.encode_value(v)).collect();
        let mut assoc = Vec::new();
        if !list.assoc.is_empty() {
            let mut seen_keys = HashSet::default();
            for (idx, item) in list.items.iter().enumerate() {
                let k = item.key();
                if seen_keys.insert(k.clone()) {
                    if let Some(val) = list.assoc.get(&k) {
                        let enc_val = self.encode_value(val);
                        assoc.push((SnapAssocKey::ItemIndex(idx as u32), enc_val));
                    }
                }
            }
            // Capture any orphan association keys not represented in `items`.
            if seen_keys.len() < list.assoc.len() {
                for (k, val) in list.assoc.stored_pairs() {
                    if !seen_keys.contains(k) {
                        if let Some(raw_k) = self.encode_raw_key(k) {
                            let enc_val = self.encode_value(val);
                            assoc.push((raw_k, enc_val));
                        }
                    }
                }
            }
        }
        let has_meta = list.alist
            || list.global_vars
            || list.appearances().is_some()
            || list.filters_of().is_some()
            || list.contents_of().is_some()
            || list.vis_contents_of().is_some()
            || list.vis_locs_of().is_some()
            || list.vars_of().is_some()
            || list.savedir_of().is_some()
            || list.args_of().is_some();
        let meta = has_meta.then(|| {
            Box::new(SnapListMeta {
                alist: list.alist,
                global_vars: list.global_vars,
                appearances: list.appearances().map(|id| id.0),
                filters_of: list.filters_of().map(|id| id.0),
                contents_of: list.contents_of().map(|id| id.0),
                vis_contents_of: list.vis_contents_of().map(|id| id.0),
                vis_locs_of: list.vis_locs_of().map(|id| id.0),
                vars_of: list.vars_of().map(|id| id.0),
                savedir_of: list.savedir_of().map(|id| id.0),
                args_of: list.args_of(),
            })
        });
        SnapList { items, assoc, meta }
    }

    fn encode_pointer_body(&mut self, ptr: &PointerTarget) -> Result<SnapPointer> {
        let place = match &ptr.place {
            Place::Void => SnapPlace::Void,
            Place::ProcStatic(addr) => {
                let key = self
                    .proc_static_addr_to_key
                    .get(addr)
                    .cloned()
                    .context("pointer references unknown proc static site")?;
                SnapPlace::ProcStatic(key)
            }
            Place::Static(ty, s) => SnapPlace::Static(ty.index() as u32, self.intern_str(self.vm.sym_str(*s))),
            Place::Local(s) | Place::LocalSlot(_, s) => {
                ensure!(
                    !self.vm.has_live_frame(ptr.frame),
                    "cannot snapshot pointer to live local frame"
                );
                SnapPlace::DeadLocal(self.intern_str(self.vm.sym_str(*s)))
            }
            Place::Special(_) | Place::Dot => {
                ensure!(
                    !self.vm.has_live_frame(ptr.frame),
                    "cannot snapshot pointer to live special frame place"
                );
                SnapPlace::Void
            }
            Place::Var(target, s) => {
                let t = self.encode_value(target);
                let name = self.intern_str(self.vm.sym_str(*s));
                SnapPlace::Var(t, name)
            }
            Place::Global(s) => SnapPlace::Global(self.intern_str(self.vm.sym_str(*s))),
            Place::ListIdx(list, idx) => {
                let lid = self.intern_list(list);
                let iv = self.encode_value(idx);
                SnapPlace::ListIdx(lid, iv)
            }
            Place::ListLen(list) => SnapPlace::ListLen(self.intern_list(list)),
            Place::Deref(inner) => SnapPlace::Deref(self.intern_ptr(inner)),
            Place::OverloadIdx(target, idx) => {
                let t = self.encode_value(target);
                let i = self.encode_value(idx);
                SnapPlace::OverloadIdx(t, i)
            }
        };
        Ok(SnapPointer { frame: 0, place })
    }

    fn drain_worklists(&mut self) -> Result<()> {
        while !self.pending_lists.is_empty() || !self.pending_ptrs.is_empty() {
            while let Some((id, list)) = self.pending_lists.pop() {
                let borrowed = list.borrow();
                let snap = self.encode_list_body(&borrowed);
                self.lists[id as usize] = Some(snap);
            }
            while let Some((id, ptr)) = self.pending_ptrs.pop() {
                let snap = self.encode_pointer_body(&ptr)?;
                self.pointers[id as usize] = Some(snap);
            }
        }
        Ok(())
    }

    fn encode_gen(&mut self, g: &Gen) -> Result<SnapGen> {
        Ok(match g {
            Gen::Base { kind, a, b, rand } => SnapGen::Base {
                kind: encode_static(&GEN_KINDS, kind)?,
                a: self.encode_value(a),
                b: self.encode_value(b),
                rand: *rand,
            },
            Gen::Turn(inner, angle) => SnapGen::Turn(Box::new(self.encode_gen(inner)?), angle.to_bits()),
            Gen::Op(inner, op, operand) => SnapGen::Op(
                Box::new(self.encode_gen(inner)?),
                encode_static(&GEN_OPS, op)?,
                self.encode_value(operand),
            ),
        })
    }

    fn intern_icon_frame(&mut self, frame: &Rc<Vec<RGBA>>) -> u32 {
        let ptr = Rc::as_ptr(frame) as usize;
        if let Some(&id) = self.frame_map.get(&ptr) {
            return id;
        }
        let id = self.icon_frames.len() as u32;
        let bytes = lodepng::bytemuck::cast_slice::<RGBA, u8>(frame.as_slice()).to_vec();
        self.icon_frames.push(bytes);
        self.frame_map.insert(ptr, id);
        id
    }

    fn encode_icon_obj(&mut self, id: ObjId, icon: &IconObj) -> SnapIconObj {
        let rendered = icon.rendered.as_ref().map(|v| self.encode_value(v));
        let (src, unresolved_size) = match &icon.src {
            IconSrc::Lazy { file, state, dir, frame } => {
                let (cached, path) = match file {
                    ResourceFile::Cached(p) => (true, self.intern_str(p.as_ref())),
                    ResourceFile::Filesystem(p) => (false, self.intern_str(p.as_ref())),
                };
                let state = state.as_deref().map(|s| self.intern_str(s));
                (
                    SnapIconSrc::Lazy {
                        cached,
                        file: path,
                        state,
                        dir: dir.map(|d| d as u16),
                        frame: frame.map(|f| f as u32),
                    },
                    false,
                )
            }
            IconSrc::Data(data) => {
                let mut states = Vec::with_capacity(data.states.len());
                for (name, sp) in &data.states {
                    let name_idx = self.intern_str(name);
                    let frame_ids = sp.images.iter().map(|f| self.intern_icon_frame(f)).collect();
                    states.push(SnapSprite {
                        name: name_idx,
                        w: sp.w,
                        h: sp.h,
                        dirs: sp.dirs as u16,
                        frames: sp.frames as u32,
                        delays_bits: sp.delays.iter().map(|d| d.to_bits()).collect(),
                        movement: sp.movement,
                        loop_count: sp.loop_count,
                        rewind: sp.rewind,
                        frame_ids,
                    });
                }
                let unresolved = self.unresolved_icons.contains(&id);
                (SnapIconSrc::Data { w: data.w, h: data.h, states }, unresolved)
            }
        };
        SnapIconObj { id: id.0, src, rendered, unresolved_size }
    }

    fn capture(mut self) -> Result<(SnapshotHeapV1, u32, u32)> {
        let vm = self.vm;
        let mut live_objs = 0u32;
        let mut appearance_count = 0u32;
        let mut objs = Vec::with_capacity(vm.objs.len().saturating_sub(vm.deleted_count));

        for (idx, obj) in vm.objs.iter_live() {
            live_objs += 1;
            if obj.kind == Kind::Appearance {
                appearance_count += 1;
            }
            let id = ObjId(idx as u32);
            let in_grid = obj.kind == Kind::Turf && vm.grid.get(&obj.xyz) == Some(&id);
            let flags = u8::from(obj.dir_mode.explicit())
                | (u8::from(obj.dir_mode.overridden()) << 1)
                | (u8::from(obj.cell_step) << 2)
                | (u8::from(in_grid) << 3);
            let contents: Vec<u32> = obj.contents.iter().map(|c| c.0).collect();
            let initial_name = self.intern_str(obj.initial_name.as_str());
            let mut own_vars = Vec::with_capacity(obj.vars.own.len());
            for (s, v) in obj.vars.own.iter() {
                let s_idx = self.intern_str(vm.sym_str(*s));
                let val = self.encode_value(v);
                own_vars.push((s_idx, val));
            }
            objs.push(SnapObj {
                id: id.0,
                birth: obj.birth.0,
                ty: obj.ty.index() as u32,
                kind: kind_to_u8(obj.kind),
                flags,
                loc: obj.loc.map_or(0, |l| l.0),
                xyz: obj.xyz,
                contents,
                initial_name,
                own_vars,
            });
        }

        let world_by_kind: Vec<Vec<u32>> = vm
            .world_by_kind
            .iter()
            .map(|c| c.iter().map(|id| id.0).collect())
            .collect();

        let areas: Vec<(u32, u32)> = vm
            .areas
            .iter()
            .map(|(ty, id)| (ty.index() as u32, id.0))
            .collect();

        let tags: Vec<(u32, u32)> = vm
            .tags
            .iter()
            .map(|(t, id)| (self.intern_str(t), id.0))
            .collect();

        let globals: Vec<(u32, SnapValue)> = vm
            .globals
            .iter()
            .map(|(s, v)| {
                let si = self.intern_str(vm.sym_str(*s));
                let sv = self.encode_value(v);
                (si, sv)
            })
            .collect();

        let statics: Vec<(u32, u32, SnapValue)> = vm
            .statics
            .iter()
            .map(|((ty, s), v)| {
                let si = self.intern_str(vm.sym_str(*s));
                let sv = self.encode_value(v);
                (ty.index() as u32, si, sv)
            })
            .collect();

        let mut proc_statics = Vec::with_capacity(vm.proc_statics.len());
        for (&addr, v) in &vm.proc_statics {
            if let Some(key) = self.proc_static_addr_to_key.get(&addr).cloned() {
                let sv = self.encode_value(v);
                proc_statics.push((key, sv));
            }
        }

        let contents_lists: Vec<(u32, u32)> = vm
            .contents_lists
            .iter()
            .map(|(owner, l)| (owner.0, self.intern_list(l)))
            .collect();
        let vis_contents_lists: Vec<(u32, u32)> = vm
            .vis_contents_lists
            .iter()
            .map(|(owner, l)| (owner.0, self.intern_list(l)))
            .collect();
        let vis_locs_lists: Vec<(u32, u32)> = vm
            .vis_locs_lists
            .iter()
            .map(|(owner, l)| (owner.0, self.intern_list(l)))
            .collect();
        let vis_image_holders: Vec<(u32, Vec<u32>)> = vm
            .vis_image_holders
            .iter()
            .map(|(img, holders)| (img.0, holders.iter().map(|h| h.0).collect()))
            .collect();

        let resource_refs: Vec<u32> = vm
            .resource_refs
            .borrow()
            .values_by_id()
            .map(|s| self.intern_str(s.as_ref()))
            .collect();
        let proc_refs: Vec<(Option<u32>, u32, bool)> = vm
            .proc_refs
            .borrow()
            .values_by_id()
            .map(|pr| {
                let name = match pr.idx {
                    Some(idx) => self.intern_str(&format!("{}\0{idx}", pr.name)),
                    None => self.intern_str(pr.name.as_ref()),
                };
                (pr.ty.map(|t| t.index() as u32), name, pr.global)
            })
            .collect();

        let mut ext_walks = Vec::with_capacity(vm.ext.walks.len());
        for w in &vm.ext.walks {
            ext_walks.push(SnapWalk {
                mover: w.mover.0,
                kind: encode_static(&WALK_KINDS, w.kind)?,
                dir: w.dir,
                target: self.encode_value(&w.target),
                range_bits: w.range.to_bits(),
                lag_bits: w.lag.to_bits(),
                due_bits: w.due.to_bits(),
            });
        }

        let mut ext_generators = Vec::with_capacity(vm.ext.generators.len());
        for (&id, g) in &vm.ext.generators {
            ext_generators.push((id.0, self.encode_gen(g)?));
        }

        let ext_bound_locs: Vec<(u32, Vec<u32>)> = vm
            .ext
            .bound_locs
            .iter()
            .map(|(id, turfs)| (id.0, turfs.iter().map(|t| t.0).collect()))
            .collect();

        let ext_world_configs: Vec<(u32, Vec<(u32, Option<u32>)>)> = vm
            .ext
            .world_configs
            .iter()
            .map(|(section, entries)| {
                let sec = self.intern_str(section);
                let items = entries
                    .iter()
                    .map(|(k, v)| (self.intern_str(k), v.as_deref().map(|s| self.intern_str(s))))
                    .collect();
                (sec, items)
            })
            .collect();

        let ext_regexes: Vec<(u32, bool)> = vm
            .ext
            .regexes
            .iter()
            .map(|(id, st)| (id.0, st.is_global()))
            .collect();

        let ext_icons: Vec<SnapIconObj> = vm
            .ext
            .icons
            .iter()
            .map(|(&id, icon)| self.encode_icon_obj(id, icon))
            .collect();

        let mut ext_animations = Vec::with_capacity(vm.ext.animations.len());
        for (&id, tracks) in &vm.ext.animations {
            let mut snap_tracks = Vec::with_capacity(tracks.len());
            for tr in tracks {
                let mut snap_steps = Vec::with_capacity(tr.steps.len());
                for st in &tr.steps {
                    let mut vars = Vec::with_capacity(st.vars.len());
                    for (k, from, to) in &st.vars {
                        vars.push((encode_static(&ANIM_KEYS, k)?, from.to_string(), to.to_string()));
                    }
                    snap_steps.push(SnapAnimStep {
                        time_bits: st.time.to_bits(),
                        easing: st.easing,
                        vars,
                    });
                }
                snap_tracks.push(SnapAnimTrack {
                    parallel: tr.parallel,
                    start_bits: tr.start.to_bits(),
                    loops: tr.loops,
                    steps: snap_steps,
                });
            }
            ext_animations.push((id.0, snap_tracks));
        }

        let ext_flicks: Vec<(u32, SnapFlick)> = vm
            .ext
            .flicks
            .iter()
            .map(|(id, fl)| {
                let sf = match fl {
                    Flick::State { state, icon } => SnapFlick::State {
                        state: self.intern_str(state),
                        icon: icon.as_deref().map(|i| self.intern_str(i)),
                    },
                    Flick::Icon(path) => SnapFlick::Icon(self.intern_str(path)),
                };
                (id.0, sf)
            })
            .collect();

        let ext_client_exports: Vec<(String, String, Vec<u8>)> = vm
            .ext
            .client_exports
            .iter()
            .map(|(k, (fname, data))| (k.clone(), fname.clone(), data.clone()))
            .collect();

        let mut spawns = Vec::with_capacity(vm.spawns.len());
        for s in &vm.spawns {
            let due = match s.due {
                TimerDeadline::Time(t) => SnapTimerDeadline::Time(t.to_bits()),
                TimerDeadline::Tick(t) => SnapTimerDeadline::Tick(t),
            };
            let compiled_spawn_idx = s.compiled.as_ref().map(|(_, idx)| *idx);
            let ast_spawn_key = self
                .spawn_block_addr_to_key
                .get(&(s.block as *const Block as usize))
                .cloned();
            let (proc_ty, proc_def_idx, proc_name_str) = s
                .frame
                .proc
                .context("pending spawn missing owning proc identity")?;
            let proc_name_idx = self.intern_str(proc_name_str);
            let src = self.encode_value(&s.frame.src);
            let usr = self.encode_value(&s.frame.usr);
            let dot = self.encode_value(&s.frame.dot);
            let last_animation = s
                .frame
                .last_animation()
                .map_or(SnapValue::Null, |v| self.encode_value(v));
            let args: Vec<SnapValue> = s.frame.args.iter().map(|v| self.encode_value(v)).collect();
            let (locals, local_types, statics, extra_declared, dead_catch) = if let Some(cold) = s.frame.cold() {
                let locals: Vec<(u32, SnapValue)> = cold
                    .locals
                    .iter()
                    .map(|(sym, v)| (self.intern_str(vm.sym_str(*sym)), self.encode_value(v)))
                    .collect();
                let local_types: Vec<(u32, u32)> = cold
                    .local_types
                    .iter()
                    .map(|(sym, ty)| (self.intern_str(vm.sym_str(*sym)), ty.index() as u32))
                    .collect();
                let mut statics = Vec::with_capacity(cold.statics.len());
                for (sym, addr) in &cold.statics {
                    let key = self
                        .proc_static_addr_to_key
                        .get(addr)
                        .cloned()
                        .context("pending spawn frame references unknown proc static site")?;
                    statics.push((self.intern_str(vm.sym_str(*sym)), key));
                }
                (locals, local_types, statics, cold.extra_declared.clone(), cold.dead_catch)
            } else {
                (Vec::new(), Vec::new(), Vec::new(), Vec::new(), None)
            };
            let slot_locals: Vec<SnapValue> = s
                .frame
                .slot_locals
                .iter()
                .map(|v| self.encode_value(v))
                .collect();
            spawns.push(SnapSpawned {
                due,
                seq: s.seq,
                compiled_spawn_idx,
                ast_spawn_key,
                frame: SnapFrame {
                    src,
                    usr,
                    dot,
                    last_animation,
                    args,
                    arg_params: s.frame.arg_params as u32,
                    locals,
                    local_types,
                    slot_locals,
                    has_cproc: s.frame.cproc.is_some(),
                    declared_mask: s.frame.declared_mask,
                    extra_declared,
                    statics,
                    proc: (proc_ty.index() as u32, proc_def_idx as u32, proc_name_idx),
                    implied: s.frame.implied.map(|t| t.index() as u32),
                    dead_catch,
                },
            });
        }

        // Drain nested lists & pointers iteratively until closure.
        self.drain_worklists()?;

        let lists: Vec<SnapList> = self
            .lists
            .into_iter()
            .map(|slot| slot.expect("all queued lists serialized"))
            .collect();
        let pointers: Vec<SnapPointer> = self
            .pointers
            .into_iter()
            .map(|slot| slot.expect("all queued pointers serialized"))
            .collect();

        let heap = SnapshotHeapV1 {
            strings: self.strings,
            world: vm.world.0,
            hub_password_written: vm.hub_password_written,
            maxx: vm.maxx,
            maxy: vm.maxy,
            maxz: vm.maxz,
            icon_size: vm.icon_size,
            opacity_rev: vm.opacity_rev,
            time_bits: vm.time.to_bits(),
            clock_tick: vm.clock_tick,
            clock_tick_lag_bits: vm.clock_tick_lag.to_bits(),
            tick_count: vm.tick_count,
            deleted_count: vm.deleted_count as u64,
            interned_appearance_changes: vm.interned_appearance_changes,
            world_atom_count: vm.world_atom_count as u64,
            task_seq: vm.task_seq,
            task_count: vm.task_count,
            prompt_seq: vm.prompt_seq,
            last_obstacle: vm.last_obstacle.map(|id| id.0),
            total_slots: vm.objs.len() as u32,
            objs,
            world_by_kind,
            lists,
            pointers,
            areas,
            tags,
            globals,
            statics,
            proc_statics,
            contents_lists,
            vis_contents_lists,
            vis_locs_lists,
            vis_image_holders,
            resource_refs,
            proc_refs,
            ext_walks,
            ext_generators,
            ext_bound_locs,
            ext_world_configs,
            ext_regexes,
            ext_icon_frames: self.icon_frames,
            ext_icons,
            ext_animations,
            ext_flicks,
            ext_client_exports,
            spawns,
        };
        Ok((heap, live_objs, appearance_count))
    }
}

// ---------------------------------------------------------------------------
// Save & Load API

/// Save the initialized `Vm` heap into a versioned, compressed, SHA-256-verified `.dmsnap` file.
pub fn save_snapshot(
    vm: &mut Vm,
    path: &Path,
    dme_path: &str,
    world_fingerprint: [u8; 32],
    defines: Vec<(String, String)>,
) -> Result<SaveSummary> {
    let start = Instant::now();
    // Flush any buffered savefiles and finish any pending soft-deletions first.
    vm.flush_savefiles_at_exit().map_err(|e| anyhow::anyhow!(e.msg))?;
    vm.collect_garbage().map_err(|e| anyhow::anyhow!(e.msg))?;
    validate_quiescent(vm)?;

    let seed = crate::replay::active_rng_seed();
    let state_hash = crate::replay::snapshot_state_hash(vm, seed);
    let cursor = std::num::NonZeroU64::new(crate::natives::rng_cursor())
        .context("cannot save a zero random generator state")?;
    let (rng_seed, explicit_rng_seed) = match seed {
        Some(seed) => (seed, true),
        None => {
            let derived = u64::from_le_bytes(state_hash[..8].try_into().unwrap());
            (if derived == 0 { 1 } else { derived }, false)
        }
    };

    // Detect exact `unresolved_size` on `/icon` datums without mutating state.
    let mut unresolved_icons = HashSet::default();
    let data_icon_ids: Vec<ObjId> = vm
        .ext
        .icons
        .iter()
        .filter_map(|(&id, obj)| match &obj.src {
            IconSrc::Data(data) if data.w > 0 => Some(id),
            _ => None,
        })
        .collect();
    for id in data_icon_ids {
        if matches!(vm.icon_method(id, "Width", &[]), Ok(Value::Num(w)) if w == 0.0) {
            unresolved_icons.insert(id);
        }
    }

    let (heap, live_objs, appearance_count) = Serializer::new(vm, unresolved_icons).capture()?;
    let list_count = heap.lists.len() as u32;
    let total_slots = heap.total_slots;
    let spawn_count = heap.spawns.len() as u32;

    let created_unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    let gags_snap = vm.ext.gags.capture_snapshot();
    let gags_configs_saved = !gags_snap.is_empty();

    let header = SnapshotHeader {
        version: SNAPSHOT_VERSION,
        compiler_schema: dm::COMPILER_SCHEMA.to_owned(),
        dme_path: dme_path.to_owned(),
        world_fingerprint,
        defines,
        created_unix_ms,
        rng_seed,
        explicit_rng_seed,
        rng_cursor: Some(cursor),
        gags_configs_saved,
        maxx: vm.maxx,
        maxy: vm.maxy,
        maxz: vm.maxz,
        world_time: vm.time,
        tick_count: vm.tick_count,
        live_objs,
        total_slots,
        list_count,
        appearance_count,
        spawn_count,
        state_hash,
    };

    let bincode_opts = bincode::DefaultOptions::new().with_varint_encoding();
    let header_bytes = bincode_opts
        .with_limit(MAX_HEADER_BYTES)
        .serialize(&header)
        .context("serialize snapshot header")?;
    let payload_raw = bincode_opts
        .with_limit(MAX_PAYLOAD_BYTES)
        .serialize(&heap)
        .context("serialize snapshot heap")?;
    let uncompressed_bytes = payload_raw.len();

    let mut enc = ZlibEncoder::new(Vec::with_capacity(payload_raw.len() / 3 + 64), Compression::fast());
    enc.write_all(&payload_raw).context("compress snapshot heap")?;
    let payload_compressed = enc.finish().context("finish snapshot compression")?;

    let gags_compressed = if gags_configs_saved {
        let gags_raw = bincode_opts
            .with_limit(MAX_GAGS_TRAILER_BYTES)
            .serialize(&gags_snap)
            .context("serialize snapshot GAGS configs")?;
        let mut gags_enc = ZlibEncoder::new(
            Vec::with_capacity(gags_raw.len() / 2 + 64),
            Compression::fast(),
        );
        gags_enc
            .write_all(&gags_raw)
            .context("compress snapshot GAGS configs")?;
        Some(gags_enc.finish().context("finish snapshot GAGS compression")?)
    } else {
        None
    };

    let mut flags = FLAG_RNG_CURSOR;
    let mut payload_len = payload_compressed.len() + RNG_TRAILER_LEN;
    if let Some(ref gags_bytes) = gags_compressed {
        flags |= FLAG_GAGS_CONFIGS;
        payload_len += GAGS_TRAILER_OVERHEAD + gags_bytes.len();
    }
    let total_len = 16 + 4 + header_bytes.len() + 8 + payload_len + 32;
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(SNAPSHOT_MAGIC);
    out.extend_from_slice(&SNAPSHOT_VERSION.to_le_bytes());
    out.push(COMPRESSION_ZLIB);
    out.extend_from_slice(&[flags, 0, 0]);
    out.extend_from_slice(&(header_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&header_bytes);
    out.extend_from_slice(&(payload_len as u64).to_le_bytes());
    out.extend_from_slice(&payload_compressed);
    if let Some(ref gags_bytes) = gags_compressed {
        out.extend_from_slice(GAGS_TRAILER);
        out.extend_from_slice(gags_bytes);
        out.extend_from_slice(&(gags_bytes.len() as u64).to_le_bytes());
        out.extend_from_slice(GAGS_TRAILER);
    }
    out.extend_from_slice(RNG_TRAILER);
    out.extend_from_slice(&cursor.get().to_le_bytes());
    let digest: [u8; 32] = Sha256::digest(&out).into();
    out.extend_from_slice(&digest);

    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("create snapshot directory {}", parent.display()))?;
    }
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("create temp snapshot in {}", parent.display()))?;
    tmp.write_all(&out).context("write snapshot file")?;
    tmp.flush().context("flush snapshot file")?;
    tmp.as_file().sync_all().context("sync snapshot before replacement")?;
    tmp.persist(path)
        .map_err(|e| anyhow::anyhow!("persist snapshot {}: {}", path.display(), e.error))?;
    #[cfg(unix)]
    std::fs::File::open(parent).and_then(|dir| dir.sync_all())
        .context("snapshot replaced but could not sync its directory")?;

    Ok(SaveSummary {
        path: path.to_path_buf(),
        bytes_written: out.len(),
        uncompressed_bytes,
        live_objs,
        total_slots,
        list_count,
        appearance_count,
        state_hash,
        elapsed: start.elapsed(),
    })
}

/// Read and verify only the `.dmsnap` preamble, SHA-256 footer, and metadata header.
pub fn read_header(path: &Path) -> std::result::Result<(SnapshotHeader, usize), SnapshotLoadError> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(SnapshotLoadError::NotFound(path.to_path_buf()));
        }
        Err(e) => {
            return Err(SnapshotLoadError::Invalid(
                anyhow::Error::new(e).context(format!("read snapshot {}", path.display())),
            ));
        }
    };
    let (header, _, _, _) = parse_and_verify_bytes(&bytes)?;
    Ok((header, bytes.len()))
}

fn parse_and_verify_bytes(
    bytes: &[u8],
) -> std::result::Result<(SnapshotHeader, u8, &[u8], Option<&[u8]>), SnapshotLoadError> {
    let invalid = |msg: String| SnapshotLoadError::Invalid(anyhow::anyhow!(msg));
    if bytes.len() < 16 + 4 + 8 + 32 {
        return Err(invalid(format!("truncated snapshot ({} bytes)", bytes.len())));
    }
    if &bytes[..8] != SNAPSHOT_MAGIC {
        return Err(invalid("invalid snapshot magic (expected DMRSNAP1)".into()));
    }
    let version = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    if version != SNAPSHOT_VERSION {
        return Err(SnapshotLoadError::Stale {
            reason: format!("snapshot version {version} != runtime version {SNAPSHOT_VERSION}"),
        });
    }
    let compression = bytes[12];
    if compression != COMPRESSION_NONE && compression != COMPRESSION_ZLIB {
        return Err(invalid(format!("unsupported snapshot compression {compression}")));
    }

    let footer_offset = bytes.len() - 32;
    let actual_digest: [u8; 32] = Sha256::digest(&bytes[..footer_offset]).into();
    if actual_digest.as_slice() != &bytes[footer_offset..] {
        return Err(invalid("snapshot SHA-256 integrity check failed".into()));
    }

    let header_len = u32::from_le_bytes(bytes[16..20].try_into().unwrap()) as usize;
    let header_end = 20usize.checked_add(header_len).ok_or_else(|| invalid("header length overflow".into()))?;
    if header_end + 8 > footer_offset {
        return Err(invalid("truncated snapshot header".into()));
    }
    let mut header: SnapshotHeader = bincode::DefaultOptions::new()
        .with_varint_encoding()
        .with_limit(MAX_HEADER_BYTES)
        .deserialize(&bytes[20..header_end])
        .map_err(|e| SnapshotLoadError::Invalid(anyhow::Error::new(e).context("decode snapshot header")))?;

    if header.version != version {
        return Err(invalid("inconsistent snapshot header version".into()));
    }
    let flags = bytes[13];
    if flags & !KNOWN_FLAGS != 0 || bytes[14..16] != [0, 0] {
        return Err(invalid("unsupported snapshot extension flags".into()));
    }
    let payload_len = usize::try_from(u64::from_le_bytes(bytes[header_end..header_end + 8].try_into().unwrap()))
        .map_err(|_| invalid("snapshot payload length overflow".into()))?;
    let payload_start = header_end + 8;
    let payload_end = payload_start
        .checked_add(payload_len)
        .ok_or_else(|| invalid("payload length overflow".into()))?;
    if payload_end != footer_offset {
        return Err(invalid("snapshot payload length mismatch".into()));
    }
    let mut payload = &bytes[payload_start..payload_end];
    if flags & FLAG_RNG_CURSOR != 0 {
        if compression != COMPRESSION_ZLIB || payload.len() <= RNG_TRAILER_LEN {
            return Err(invalid("invalid snapshot RNG extension".into()));
        }
        let (compressed, trailer) = payload.split_at(payload.len() - RNG_TRAILER_LEN);
        if !trailer.starts_with(RNG_TRAILER) {
            return Err(invalid("missing snapshot RNG trailer".into()));
        }
        let raw = u64::from_le_bytes(trailer[RNG_TRAILER.len()..].try_into().unwrap());
        header.rng_cursor = Some(std::num::NonZeroU64::new(raw)
            .ok_or_else(|| invalid("invalid zero snapshot RNG cursor".into()))?);
        payload = compressed;
    }
    let mut gags_payload = None;
    if flags & FLAG_GAGS_CONFIGS != 0 {
        if compression != COMPRESSION_ZLIB || payload.len() <= GAGS_TRAILER_OVERHEAD {
            return Err(invalid("invalid snapshot GAGS extension".into()));
        }
        let tail_start = payload.len() - (8 + GAGS_TRAILER.len());
        let tail = &payload[tail_start..];
        if &tail[8..] != GAGS_TRAILER {
            return Err(invalid("missing snapshot GAGS trailer footer".into()));
        }
        let body_len_u64 = u64::from_le_bytes(tail[..8].try_into().unwrap());
        if body_len_u64 > MAX_GAGS_TRAILER_BYTES {
            return Err(invalid("snapshot GAGS trailer exceeds limit".into()));
        }
        let body_len = usize::try_from(body_len_u64)
            .map_err(|_| invalid("snapshot GAGS trailer length overflow".into()))?;
        let trailer_len = GAGS_TRAILER_OVERHEAD
            .checked_add(body_len)
            .ok_or_else(|| invalid("snapshot GAGS trailer size overflow".into()))?;
        if trailer_len >= payload.len() {
            return Err(invalid("truncated snapshot GAGS trailer".into()));
        }
        let (compressed, trailer) = payload.split_at(payload.len() - trailer_len);
        if !trailer.starts_with(GAGS_TRAILER) {
            return Err(invalid("missing snapshot GAGS trailer header".into()));
        }
        gags_payload = Some(&trailer[GAGS_TRAILER.len()..GAGS_TRAILER.len() + body_len]);
        header.gags_configs_saved = true;
        payload = compressed;
    }
    Ok((header, compression, payload, gags_payload))
}

/// Inspect a `.dmsnap` file and return a JSON summary string.
pub fn inspect_file_json(path: &Path) -> Result<String> {
    let (h, file_bytes) = read_header(path).map_err(|e| anyhow::anyhow!("{e}"))?;
    let val = serde_json::json!({
        "format": "DMRSNAP1",
        "version": h.version,
        "compiler_schema": h.compiler_schema,
        "dme_path": h.dme_path,
        "world_fingerprint": crate::replay::hex32(&h.world_fingerprint),
        "defines": h.defines,
        "created_unix_ms": h.created_unix_ms,
        "rng_seed": h.rng_seed,
        "explicit_rng_seed": h.explicit_rng_seed,
        "rng_cursor_saved": h.rng_cursor.is_some(),
        "gags_configs_saved": h.gags_configs_saved,
        "dimensions": [h.maxx, h.maxy, h.maxz],
        "world_time": h.world_time,
        "tick_count": h.tick_count,
        "live_objs": h.live_objs,
        "total_slots": h.total_slots,
        "list_count": h.list_count,
        "appearance_count": h.appearance_count,
        "spawn_count": h.spawn_count,
        "state_hash": crate::replay::hex32(&h.state_hash),
        "file_bytes": file_bytes,
    });
    serde_json::to_string_pretty(&val).context("format snapshot inspection JSON")
}

// ---------------------------------------------------------------------------
// Restorer (SnapshotHeapV1 -> Vm)

struct Restorer {
    strings: Vec<String>,
    sym_cache: Vec<Option<Sym>>,
    text_cache: Vec<Option<crate::text::Text>>,
    shared_cache: Vec<Option<ResourceName>>,
    lists: Vec<ListRef>,
    pointers: Vec<Option<Rc<PointerTarget>>>,
    proc_static_key_to_addr: HashMap<(u32, String, u32, u32), usize>,
}

impl Restorer {
    fn new(tree: &'static ObjectTree, strings: Vec<String>, list_count: usize, ptr_count: usize) -> Self {
        let n_str = strings.len();
        let mut proc_static_key_to_addr = HashMap::default();
        let sites = tree_sites_for(tree);
        for (ty, pname, def_idx, site_ord, addr) in sites.proc_statics {
            proc_static_key_to_addr.insert((ty, pname.to_owned(), def_idx, site_ord), addr);
        }
        let lists = (0..list_count)
            .map(|_| crate::value::ListCell::new_rc(DmList::default()))
            .collect();
        Self {
            strings,
            sym_cache: vec![None; n_str],
            text_cache: vec![None; n_str],
            shared_cache: vec![None; n_str],
            lists,
            pointers: vec![None; ptr_count],
            proc_static_key_to_addr,
        }
    }

    fn get_str(&self, idx: u32) -> Result<&str> {
        self.strings
            .get(idx as usize)
            .map(String::as_str)
            .with_context(|| format!("string pool index {idx} out of bounds"))
    }

    fn sym(&mut self, vm: &mut Vm, idx: u32) -> Result<Sym> {
        let i = idx as usize;
        if let Some(Some(s)) = self.sym_cache.get(i) {
            return Ok(*s);
        }
        let name = self
            .strings
            .get(i)
            .with_context(|| format!("string pool index {idx} out of bounds"))?;
        let s = vm.intern(name);
        self.sym_cache[i] = Some(s);
        Ok(s)
    }

    fn text(&mut self, idx: u32) -> Result<crate::text::Text> {
        let i = idx as usize;
        if let Some(Some(t)) = self.text_cache.get(i) {
            return Ok(t.clone());
        }
        let s = self
            .strings
            .get(i)
            .with_context(|| format!("string pool index {idx} out of bounds"))?;
        let t = crate::text::Text::plain(s);
        self.text_cache[i] = Some(t.clone());
        Ok(t)
    }

    fn shared_name(&mut self, idx: u32) -> Result<ResourceName> {
        let i = idx as usize;
        if let Some(Some(s)) = self.shared_cache.get(i) {
            return Ok(s.clone());
        }
        let s = self
            .strings
            .get(i)
            .with_context(|| format!("string pool index {idx} out of bounds"))?;
        let sn = ResourceName::from(s.as_str());
        self.shared_cache[i] = Some(sn.clone());
        Ok(sn)
    }

    fn list(&self, idx: u32) -> Result<ListRef> {
        self.lists
            .get(idx as usize)
            .cloned()
            .with_context(|| format!("list index {idx} out of bounds"))
    }

    fn node_idx(&self, tree: &ObjectTree, raw: u32) -> Result<NodeIndex> {
        ensure!(
            (raw as usize) < tree.type_count(),
            "type index {raw} out of bounds (tree has {} types)",
            tree.type_count()
        );
        Ok(NodeIndex::new(raw as usize))
    }

    fn resolve_pointer(
        &mut self,
        vm: &mut Vm,
        raw_ptrs: &[SnapPointer],
        idx: u32,
        visiting: &mut Vec<bool>,
    ) -> Result<Rc<PointerTarget>> {
        let i = idx as usize;
        ensure!(i < raw_ptrs.len(), "pointer index {idx} out of bounds");
        if let Some(p) = &self.pointers[i] {
            return Ok(p.clone());
        }
        ensure!(!visiting[i], "cyclic pointer dereference in snapshot");
        visiting[i] = true;
        let sp = &raw_ptrs[i];
        let place = match &sp.place {
            SnapPlace::Void => Place::Void,
            SnapPlace::ProcStatic(k) => {
                let pname = self.get_str(k.proc_name)?.to_owned();
                let addr = *self
                    .proc_static_key_to_addr
                    .get(&(k.ty, pname, k.def_idx, k.site_ord))
                    .context("missing proc static site on restore")?;
                Place::ProcStatic(addr)
            }
            SnapPlace::Static(ty, s_idx) => {
                let ni = self.node_idx(vm.tree, *ty)?;
                let s = self.sym(vm, *s_idx)?;
                Place::Static(ni, s)
            }
            SnapPlace::DeadLocal(s_idx) => {
                let s = self.sym(vm, *s_idx)?;
                Place::Local(s)
            }
            SnapPlace::Var(target, s_idx) => {
                let tv = self.decode_value(vm, raw_ptrs, target, visiting)?;
                let s = self.sym(vm, *s_idx)?;
                Place::Var(tv, s)
            }
            SnapPlace::Global(s_idx) => Place::Global(self.sym(vm, *s_idx)?),
            SnapPlace::ListIdx(lid, iv) => {
                let l = self.list(*lid)?;
                let v = self.decode_value(vm, raw_ptrs, iv, visiting)?;
                Place::ListIdx(l, v)
            }
            SnapPlace::ListLen(lid) => Place::ListLen(self.list(*lid)?),
            SnapPlace::Deref(inner) => {
                let p = self.resolve_pointer(vm, raw_ptrs, *inner, visiting)?;
                Place::Deref(p)
            }
            SnapPlace::OverloadIdx(target, idx_v) => {
                let tv = self.decode_value(vm, raw_ptrs, target, visiting)?;
                let iv = self.decode_value(vm, raw_ptrs, idx_v, visiting)?;
                Place::OverloadIdx(tv, iv)
            }
        };
        visiting[i] = false;
        let rc = Rc::new(PointerTarget { place, frame: sp.frame });
        self.pointers[i] = Some(rc.clone());
        Ok(rc)
    }

    fn decode_value(
        &mut self,
        vm: &mut Vm,
        raw_ptrs: &[SnapPointer],
        val: &SnapValue,
        visiting: &mut Vec<bool>,
    ) -> Result<Value> {
        Ok(match val {
            SnapValue::Null => Value::Null,
            SnapValue::Num(bits) => Value::Num(f32::from_bits(*bits)),
            SnapValue::Text(idx) => Value::Text(self.text(*idx)?),
            SnapValue::Ref(id) => Value::Ref(ObjId(*id)),
            SnapValue::DeletedSrc(id) => Value::DeletedSrc(ObjId(*id)),
            SnapValue::List(lid) => Value::List(self.list(*lid)?),
            SnapValue::Path(ty) => Value::Path(self.node_idx(vm.tree, *ty)?),
            SnapValue::Resource { cached, path } => {
                let sn = self.shared_name(*path)?;
                if *cached {
                    Value::Resource(ResourceFile::Cached(sn))
                } else {
                    Value::Resource(ResourceFile::Filesystem(sn))
                }
            }
            SnapValue::Icon(id) => Value::Icon(ObjId(*id)),
            SnapValue::WorldLog => Value::WorldLog,
            SnapValue::Global => Value::Global,
            SnapValue::ProcRef { ty, name, global } => {
                let ty = match ty {
                    Some(t) => Some(self.node_idx(vm.tree, *t)?),
                    None => None,
                };
                let name = SharedName::from(self.get_str(*name)?);
                Value::ProcRef(Rc::new(ProcRef { ty, name, global: *global, idx: None }))
            }
            SnapValue::ProcRefAt { ty, name, global, idx } => {
                let ty = match ty {
                    Some(t) => Some(self.node_idx(vm.tree, *t)?),
                    None => None,
                };
                let name = SharedName::from(self.get_str(*name)?);
                Value::ProcRef(Rc::new(ProcRef { ty, name, global: *global, idx: Some(*idx as usize) }))
            }
            SnapValue::External(a, b) => {
                let sa = self.get_str(*a)?.to_owned();
                let sb = self.get_str(*b)?.to_owned();
                Value::External(Rc::new((sa, sb)))
            }
            SnapValue::Pointer(pid) => Value::Pointer(self.resolve_pointer(vm, raw_ptrs, *pid, visiting)?),
            SnapValue::LazyEmptyList => Value::LazyEmptyList,
            SnapValue::EmptyListInitializer(b) => Value::EmptyListInitializer(match b {
                0 => EmptyListInitializer::Literal,
                1 => EmptyListInitializer::Constructor,
                _ => bail!("invalid EmptyListInitializer tag {b}"),
            }),
            SnapValue::GlobalInitializer(id) => Value::GlobalInitializer(*id),
            SnapValue::ListTemplate(t) => Value::ListTemplate(Rc::new(t.clone())),
        })
    }

    fn decode_gen(
        &mut self,
        vm: &mut Vm,
        raw_ptrs: &[SnapPointer],
        g: &SnapGen,
        visiting: &mut Vec<bool>,
    ) -> Result<Gen> {
        Ok(match g {
            SnapGen::Base { kind, a, b, rand } => Gen::Base {
                kind: decode_static(&GEN_KINDS, *kind)?,
                a: self.decode_value(vm, raw_ptrs, a, visiting)?,
                b: self.decode_value(vm, raw_ptrs, b, visiting)?,
                rand: *rand,
            },
            SnapGen::Turn(inner, angle_bits) => {
                Gen::Turn(Box::new(self.decode_gen(vm, raw_ptrs, inner, visiting)?), f32::from_bits(*angle_bits))
            }
            SnapGen::Op(inner, op, operand) => Gen::Op(
                Box::new(self.decode_gen(vm, raw_ptrs, inner, visiting)?),
                decode_static(&GEN_OPS, *op)?,
                self.decode_value(vm, raw_ptrs, operand, visiting)?,
            ),
        })
    }
}

/// Load a `.dmsnap` snapshot and restore it directly into a freshly constructed `Vm`,
/// skipping `world/New()` and mapped atom constructors.
///
/// Validates magic, version, SHA-256 footer, `compiler_schema`, and `world_fingerprint`,
/// reconstructs the entire runtime heap, `TurfGrid`, `appearance_cache`, and GC census,
/// and verifies `verify_gc_snapshot()` passes with zero inconsistencies.
pub fn load_and_restore(
    vm: &mut Vm,
    path: &Path,
    expected_fingerprint: &[u8; 32],
    maps: &[PathBuf],
) -> std::result::Result<RestoreSummary, SnapshotLoadError> {
    let start = Instant::now();
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(SnapshotLoadError::NotFound(path.to_path_buf()));
        }
        Err(e) => {
            return Err(SnapshotLoadError::Invalid(
                anyhow::Error::new(e).context(format!("read snapshot {}", path.display())),
            ));
        }
    };
    let file_bytes = bytes.len();
    let (header, compression, payload_slice, gags_slice) = parse_and_verify_bytes(&bytes)?;

    if header.compiler_schema != dm::COMPILER_SCHEMA {
        return Err(SnapshotLoadError::Stale {
            reason: format!(
                "compiler schema mismatch (snapshot={}, runtime={})",
                header.compiler_schema,
                dm::COMPILER_SCHEMA
            ),
        });
    }
    if &header.world_fingerprint != expected_fingerprint {
        return Err(SnapshotLoadError::Stale {
            reason: format!(
                "world source/map/define fingerprint mismatch (snapshot={}, current={})",
                crate::replay::hex32(&header.world_fingerprint),
                crate::replay::hex32(expected_fingerprint)
            ),
        });
    }

    let raw_payload: std::borrow::Cow<'_, [u8]> = match compression {
        COMPRESSION_NONE => std::borrow::Cow::Borrowed(payload_slice),
        COMPRESSION_ZLIB => {
            let mut dec = ZlibDecoder::new(payload_slice).take(MAX_PAYLOAD_BYTES + 1);
            let mut out = Vec::new();
            dec.read_to_end(&mut out)
                .map_err(|e| SnapshotLoadError::Invalid(anyhow::Error::new(e).context("decompress snapshot")))?;
            if (out.len() as u64) > MAX_PAYLOAD_BYTES {
                return Err(SnapshotLoadError::Invalid(anyhow::anyhow!(
                    "decompressed snapshot exceeds limit"
                )));
            }
            if dec.into_inner().total_in() != payload_slice.len() as u64 {
                return Err(SnapshotLoadError::Invalid(anyhow::anyhow!(
                    "unexpected bytes after compressed snapshot heap"
                )));
            }
            std::borrow::Cow::Owned(out)
        }
        _ => unreachable!(),
    };

    let gags_snap: Option<crate::gags::GagsSnapshot> = match gags_slice {
        Some(slice) => {
            let mut dec = ZlibDecoder::new(slice).take(MAX_GAGS_TRAILER_BYTES + 1);
            let mut out = Vec::new();
            dec.read_to_end(&mut out)
                .map_err(|e| SnapshotLoadError::Invalid(anyhow::Error::new(e).context("decompress snapshot GAGS trailer")))?;
            if (out.len() as u64) > MAX_GAGS_TRAILER_BYTES {
                return Err(SnapshotLoadError::Invalid(anyhow::anyhow!(
                    "decompressed snapshot GAGS trailer exceeds limit"
                )));
            }
            if dec.into_inner().total_in() != slice.len() as u64 {
                return Err(SnapshotLoadError::Invalid(anyhow::anyhow!(
                    "unexpected bytes after compressed snapshot GAGS trailer"
                )));
            }
            let snap = bincode::DefaultOptions::new()
                .with_varint_encoding()
                .with_limit(MAX_GAGS_TRAILER_BYTES)
                .deserialize(&out)
                .map_err(|e| SnapshotLoadError::Invalid(anyhow::Error::new(e).context("deserialize snapshot GAGS configs")))?;
            Some(snap)
        }
        None => None,
    };

    let heap: SnapshotHeapV1 = bincode::DefaultOptions::new()
        .with_varint_encoding()
        .with_limit(MAX_PAYLOAD_BYTES)
        .deserialize(&raw_payload)
        .map_err(|e| SnapshotLoadError::Invalid(anyhow::Error::new(e).context("deserialize snapshot heap")))?;
    drop(raw_payload);
    drop(bytes);

    restore_heap_into_vm(vm, header.appearance_count, heap, Some(maps))
        .map_err(SnapshotLoadError::Invalid)?;

    let gc_verified = verify_restored_gc(vm)
        .map_err(SnapshotLoadError::Invalid)?;

    let seed = header.explicit_rng_seed.then_some(header.rng_seed);
    let actual_hash = crate::replay::snapshot_state_hash(vm, seed);
    if actual_hash != header.state_hash {
        return Err(SnapshotLoadError::Invalid(anyhow::anyhow!(
            "restored heap state hash mismatch (expected {}, got {})",
            crate::replay::hex32(&header.state_hash),
            crate::replay::hex32(&actual_hash),
        )));
    }

    if let Some(gags) = gags_snap {
        vm.ext
            .gags
            .restore_snapshot(&gags)
            .map_err(|e| SnapshotLoadError::Invalid(anyhow::anyhow!("restore snapshot GAGS configs: {e}")))?;
    }

    if header.rng_cursor.is_none() {
        eprintln!("[snapshot] legacy snapshot has no RNG cursor; restarting its random stream from the saved seed");
    }
    crate::replay::restore_snapshot_rng(header.rng_seed, header.explicit_rng_seed, header.rng_cursor);

    Ok(RestoreSummary {
        path: path.to_path_buf(),
        file_bytes,
        live_objs: header.live_objs,
        total_slots: header.total_slots,
        list_count: header.list_count,
        appearance_count: header.appearance_count,
        state_hash: actual_hash,
        gc_verified,
        elapsed: start.elapsed(),
    })
}

pub(crate) struct Golden {
    pub bytes: Vec<u8>,
    appearances: u32,
    pub(crate) seed: Option<u64>,
    cursor: Option<std::num::NonZeroU64>,
    gags: crate::gags::GagsSnapshot,
}

pub(crate) fn capture_in_memory(vm: &Vm) -> Result<Golden> {
    validate_quiescent(vm)?;
    let (heap, _, appearances) = Serializer::new(vm, HashSet::default()).capture()?;
    let gags = vm.ext.gags.capture_snapshot();
    let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
    bincode::DefaultOptions::new()
        .with_varint_encoding()
        .with_limit(MAX_PAYLOAD_BYTES)
        .serialize_into(&mut z, &heap)?;
    let bytes = z.finish()?;
    let max = crate::settings::env_var("DMRUN_WARM_STANDBY_MAX_MB")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(128);
    ensure!(
        bytes.len() <= max.saturating_mul(1 << 20),
        "standby image exceeds {max} MiB"
    );
    Ok(Golden {
        bytes,
        appearances,
        seed: crate::replay::active_rng_seed(),
        cursor: std::num::NonZeroU64::new(crate::natives::rng_cursor()),
        gags,
    })
}
pub(crate) fn restore_in_memory(
    vm: &mut Vm,
    snap: &Golden,
    shared_resources: Option<std::sync::Arc<crate::interp::resources::CompiledResources>>,
    fresh_rng: bool,
) -> Result<()> {
    let mut z = ZlibDecoder::new(snap.bytes.as_slice());
    let heap = bincode::DefaultOptions::new()
        .with_varint_encoding()
        .with_limit(MAX_PAYLOAD_BYTES)
        .deserialize_from(&mut z)?;
    vm.compiled_resources = shared_resources;
    restore_heap_into_vm(vm, snap.appearances, heap, None)?;
    vm.ext
        .gags
        .restore_snapshot(&snap.gags)
        .map_err(|e| anyhow::anyhow!("restore in-memory snapshot GAGS configs: {e}"))?;
    if fresh_rng {
        crate::replay::seed_rng(crate::replay::generate_seed());
    } else {
        crate::replay::restore_snapshot_rng(snap.seed.unwrap_or(1), snap.seed.is_some(), snap.cursor);
    }
    Ok(())
}

fn restore_heap_into_vm(
    vm: &mut Vm,
    appearance_count:u32,
    heap: SnapshotHeapV1,
    maps: Option<&[PathBuf]>,
) -> Result<()> {
    let mut restorer = Restorer::new(vm.tree, heap.strings, heap.lists.len(), heap.pointers.len());
    let mut visiting = vec![false; heap.pointers.len()];

    // 1. Restore resource_refs & proc_refs before snapshotting declared resources.
    {
        let mut rrefs = vm.resource_refs.borrow_mut();
        for &s_idx in &heap.resource_refs {
            let name = restorer.shared_name(s_idx)?;
            rrefs.intern(&name);
        }
    }
    {
        let mut prefs = vm.proc_refs.borrow_mut();
        for &(ty, name_idx, global) in &heap.proc_refs {
            let ty = match ty {
                Some(t) => Some(restorer.node_idx(vm.tree, t)?),
                None => None,
            };
            let raw = restorer.get_str(name_idx)?;
            let (name, idx) = match raw.split_once('\0') {
                Some((n, i)) => (
                    SharedName::from(n),
                    Some(i.parse::<usize>().with_context(|| format!("invalid proc_ref slot {i}"))?),
                ),
                None => (SharedName::from(raw), None),
            };
            prefs.intern(&Rc::new(ProcRef { ty, name, global, idx }));
        }
    }
    if let Some(maps)=maps {vm.snapshot_declared_resources(maps)?;}

    // 2. Restore list metadata flags first (pass 1), then items & assoc (pass 2).
    for (idx, snap_list) in heap.lists.iter().enumerate() {
        if let Some(meta) = &snap_list.meta {
            let mut l = restorer.lists[idx].borrow_mut();
            if meta.alist { l.alist = true; }
            if meta.global_vars { l.global_vars = true; }
            if let Some(id) = meta.appearances {
                l.set_appearances(ObjId(id));
                restorer.lists[idx].mark_atom_view();
            }
            if let Some(id) = meta.filters_of { l.set_filters_of(ObjId(id)); }
            if let Some(id) = meta.contents_of {
                l.set_contents_of(ObjId(id));
                restorer.lists[idx].mark_atom_view();
            }
            if let Some(id) = meta.vis_contents_of {
                l.set_vis_contents_of(ObjId(id));
                restorer.lists[idx].mark_atom_view();
            }
            if let Some(id) = meta.vis_locs_of {
                l.set_vis_locs_of(ObjId(id));
                restorer.lists[idx].mark_atom_view();
            }
            if let Some(id) = meta.vars_of {
                l.set_vars_of(ObjId(id));
                restorer.lists[idx].mark_atom_view();
            }
            if let Some(id) = meta.savedir_of {
                l.set_savedir_of(ObjId(id));
                restorer.lists[idx].mark_atom_view();
            }
            if let Some(frame) = meta.args_of { l.set_args_of(frame); }
        }
    }

    for (idx, snap_list) in heap.lists.iter().enumerate() {
        let mut items = Vec::with_capacity(snap_list.items.len());
        let mut has_child_list = false;
        for sv in &snap_list.items {
            let v = restorer.decode_value(vm, &heap.pointers, sv, &mut visiting)?;
            if matches!(v, Value::List(_)) {
                has_child_list = true;
            }
            items.push(v);
        }
        let mut assoc_pairs: Vec<(Key, Value)> = Vec::with_capacity(snap_list.assoc.len());
        for (ak, sv) in &snap_list.assoc {
            let val = restorer.decode_value(vm, &heap.pointers, sv, &mut visiting)?;
            if matches!(val, Value::List(_)) {
                has_child_list = true;
            }
            let key = match ak {
                SnapAssocKey::ItemIndex(i) => items
                    .get(*i as usize)
                    .with_context(|| format!("assoc item index {i} out of bounds"))?
                    .key(),
                SnapAssocKey::RawNull => Key::Null,
                SnapAssocKey::RawNum(bits) => Key::Num(*bits),
                SnapAssocKey::RawText(si) => Value::Text(restorer.text(*si)?).key(),
                SnapAssocKey::RawRef(id) => Key::Ref(ObjId(*id)),
                SnapAssocKey::RawDeletedSrc(id) => Key::DeletedSrc(ObjId(*id)),
                SnapAssocKey::RawPath(ty) => Key::Path(*ty as usize),
                SnapAssocKey::RawRes { cached, path } => {
                    let sn = restorer.shared_name(*path)?;
                    Key::Res(if *cached {
                        ResourceFile::Cached(sn)
                    } else {
                        ResourceFile::Filesystem(sn)
                    })
                }
                SnapAssocKey::RawIcon(id) => Key::Icon(ObjId(*id)),
                SnapAssocKey::RawProc { ty, name, global } => {
                    let ty = match ty {
                        Some(t) => Some(restorer.node_idx(vm.tree, *t)?),
                        None => None,
                    };
                    let name = SharedName::from(restorer.get_str(*name)?);
                    Key::Proc(Rc::new(ProcRef { ty, name, global: *global, idx: None }))
                }
                SnapAssocKey::RawProcAt { ty, name, global, idx } => {
                    let ty = match ty {
                        Some(t) => Some(restorer.node_idx(vm.tree, *t)?),
                        None => None,
                    };
                    let name = SharedName::from(restorer.get_str(*name)?);
                    Key::Proc(Rc::new(ProcRef { ty, name, global: *global, idx: Some(*idx as usize) }))
                }
                SnapAssocKey::RawLog => Key::Log,
                SnapAssocKey::RawGlobal => Key::Global,
                SnapAssocKey::RawLazyEmptyList => Key::LazyEmptyList,
                SnapAssocKey::RawEmptyListInit(b) => Key::EmptyListInitializer(match b {
                    0 => EmptyListInitializer::Literal,
                    1 => EmptyListInitializer::Constructor,
                    _ => bail!("invalid assoc EmptyListInitializer {b}"),
                }),
                SnapAssocKey::RawGlobalInitializer(id) => Key::GlobalInitializer(*id),
                SnapAssocKey::RawListTemplate(t) => Key::ListTemplate(Rc::new(t.clone())),
            };
            assoc_pairs.push((key, val));
        }

        let lr = &restorer.lists[idx];
        {
            let mut l = lr.borrow_mut();
            l.items = items.into();
            for (k, v) in assoc_pairs {
                l.assoc.insert(k, v);
            }
        }
        if has_child_list {
            let key = Rc::as_ptr(lr) as usize;
            vm.gc_list_links.insert(key, Rc::downgrade(lr));
        }
    }

    // 3. Reconstruct Vm scalar metadata & empty object table.
    vm.clear_vm_vars_caches();
    vm.caches.native_mirror.clear();
    if !vm.clients.values().any(|c| c.native.is_some()) {
        crate::interp::Changed::stop();
    }
    vm.gc_invalidate();
    vm.world = ObjId(heap.world);
    vm.hub_password_written = heap.hub_password_written;
    vm.maxx = heap.maxx;
    vm.maxy = heap.maxy;
    vm.maxz = heap.maxz;
    vm.icon_size = heap.icon_size;
    vm.opacity_rev = heap.opacity_rev;
    vm.time = f32::from_bits(heap.time_bits);
    vm.clock_tick = heap.clock_tick;
    vm.clock_tick_lag = f32::from_bits(heap.clock_tick_lag_bits);
    vm.tick_count = heap.tick_count;
    vm.deleted_count = heap.deleted_count as usize;
    vm.interned_appearance_changes = heap.interned_appearance_changes;
    vm.world_atom_count = heap.world_atom_count as usize;
    vm.task_seq = heap.task_seq;
    vm.task_count = heap.task_count;
    vm.prompt_seq = heap.prompt_seq;
    vm.last_obstacle = heap.last_obstacle.map(ObjId);

    // 4. Reconstruct all live Obj slots + TurfGrid.
    let total_slots = heap.total_slots as usize;
    ensure!(total_slots >= 1, "snapshot has 0 object slots");
    if let Some(counts) = &mut vm.flight_counts {
        *counts = Default::default();
    }
    vm.objs.resize_none(total_slots);
    vm.grid = Default::default();

    let mut defaults_cache: HashMap<u32, Rc<TypeDefaults>> = HashMap::default();
    let mut appearance_ids: Vec<ObjId> = Vec::with_capacity(appearance_count as usize);

    for snap_obj in &heap.objs {
        let id = ObjId(snap_obj.id);
        ensure!(
            snap_obj.id > 0 && (snap_obj.id as usize) < total_slots,
            "object id {} out of bounds (total_slots={total_slots})",
            snap_obj.id
        );
        let ty = restorer.node_idx(vm.tree, snap_obj.ty)?;
        let kind = kind_from_u8(snap_obj.kind)?;
        let defaults = if let Some(d) = defaults_cache.get(&snap_obj.ty) {
            d.clone()
        } else {
            let (_, d) = vm.var_inits(ty);
            defaults_cache.insert(snap_obj.ty, d.clone());
            d
        };
        let mut vars = VarStore::empty(defaults);
        for &(s_idx, ref sv) in &snap_obj.own_vars {
            let s = restorer.sym(vm, s_idx)?;
            let val = restorer.decode_value(vm, &heap.pointers, sv, &mut visiting)?;
            if s == sym::VERBS && (kind.is_atom() || kind == Kind::Client) {
                if let Value::List(list) = &val {
                    list.borrow_mut().set_verbs_of(id);
                }
            }
            vars.insert_sym(s, val);
        }
        if kind.is_atom()
            || kind == Kind::Appearance
            || vm.has_type_flag(ty, crate::interp::tflags::IMAGE)
        {
            vars.rev |= 1;
        }
        let mut contents = ObjContents::default();
        for &cid in &snap_obj.contents {
            contents.push(ObjId(cid));
        }
        let dir_mode = AppearanceDir::new(
            (snap_obj.flags & 1) != 0,
            (snap_obj.flags & 2) != 0,
        );
        let cell_step = (snap_obj.flags & 4) != 0;
        let in_grid = (snap_obj.flags & 8) != 0;
        let initial_name = restorer.text(snap_obj.initial_name)?;
        let obj = Obj {
            birth: ObjId(snap_obj.birth),
            ty,
            kind,
            dir_mode,
            vars,
            loc: (snap_obj.loc != 0).then_some(ObjId(snap_obj.loc)),
            cell_step,
            has_vis_locs: false,
            contents,
            xyz: snap_obj.xyz,
            initial_name,
        };
        if in_grid {
            vm.grid.insert(obj.xyz, id);
        }
        if kind == Kind::Appearance {
            appearance_ids.push(id);
        }
        if let Some(counts) = &mut vm.flight_counts {
            counts.add(obj.ty.index());
        }
        let iterable_datum = kind == Kind::Datum && vm.is_iterable_datum_type(obj.ty);
        vm.objs.set_with_datum(snap_obj.id as usize, Box::new(obj), iterable_datum);
    }

    // 5. Restore world_by_kind in exact allocation order.
    vm.world_by_kind = Default::default();
    for (k_idx, ids) in heap.world_by_kind.iter().enumerate() {
        if let Some(bucket) = vm.world_by_kind.get_mut(k_idx) {
            for &id in ids {
                bucket.push(ObjId(id));
            }
        }
    }

    // 6. Restore areas, tags, globals, type statics, proc statics.
    vm.areas.clear();
    for &(ty_raw, id) in &heap.areas {
        vm.areas.insert(restorer.node_idx(vm.tree, ty_raw)?, ObjId(id));
    }
    vm.tags.clear();
    for &(s_idx, id) in &heap.tags {
        vm.tags.insert(restorer.get_str(s_idx)?.to_owned(), ObjId(id));
    }
    vm.globals.clear();
    for (s_idx, sv) in &heap.globals {
        let s = restorer.sym(vm, *s_idx)?;
        let v = restorer.decode_value(vm, &heap.pointers, sv, &mut visiting)?;
        vm.globals.insert(s, v);
    }
    vm.statics.clear();
    for (ty_raw, s_idx, sv) in &heap.statics {
        let ty = restorer.node_idx(vm.tree, *ty_raw)?;
        let s = restorer.sym(vm, *s_idx)?;
        let v = restorer.decode_value(vm, &heap.pointers, sv, &mut visiting)?;
        vm.statics.insert((ty, s), v);
    }
    vm.proc_statics.clear();
    vm.init_proc_statics();
    for (key, sv) in &heap.proc_statics {
        let pname = restorer.get_str(key.proc_name)?.to_owned();
        if let Some(&addr) = restorer
            .proc_static_key_to_addr
            .get(&(key.ty, pname, key.def_idx, key.site_ord))
        {
            let v = restorer.decode_value(vm, &heap.pointers, sv, &mut visiting)?;
            vm.proc_statics.insert(addr, v);
        }
    }

    // 7. Restore canonical proxy lists (contents, vis_contents, vis_locs, vis_image_holders).
    vm.contents_lists.clear();
    for &(owner, lid) in &heap.contents_lists {
        vm.contents_lists.insert(ObjId(owner), restorer.list(lid)?);
    }
    vm.vis_contents_lists.clear();
    vm.vis_contents_rev = vm.vis_contents_rev.wrapping_add(1);
    for &(owner, lid) in &heap.vis_contents_lists {
        vm.vis_contents_lists.insert(ObjId(owner), restorer.list(lid)?);
    }
    vm.vis_locs_lists.clear();
    for &(owner, lid) in &heap.vis_locs_lists {
        vm.vis_locs_lists.insert(ObjId(owner), restorer.list(lid)?);
        if let Some(o) = vm.objs.get_mut(owner as usize) {
            o.has_vis_locs = true;
        }
    }
    crate::interp::bump_light_rev();
    vm.vis_image_holders.clear();
    for (img, holders) in &heap.vis_image_holders {
        vm.vis_image_holders
            .insert(ObjId(*img), holders.iter().copied().map(ObjId).collect());
    }

    // 8. Restore ExtState tables (walks, generators, bound_locs, configs, regexes, icons, animations, flicks).
    vm.ext.walks.clear();
    for w in &heap.ext_walks {
        let target = restorer.decode_value(vm, &heap.pointers, &w.target, &mut visiting)?;
        vm.ext.walks.push(Walk {
            mover: ObjId(w.mover),
            kind: decode_static(&WALK_KINDS, w.kind)?,
            dir: w.dir,
            target,
            range: f32::from_bits(w.range_bits),
            lag: f32::from_bits(w.lag_bits),
            due: f32::from_bits(w.due_bits),
        });
    }

    vm.ext.generators.clear();
    for (id, g) in &heap.ext_generators {
        let gen = restorer.decode_gen(vm, &heap.pointers, g, &mut visiting)?;
        vm.ext.generators.insert(ObjId(*id), gen);
    }

    vm.ext.bound_locs.clear();
    for (id, turfs) in &heap.ext_bound_locs {
        vm.ext
            .bound_locs
            .insert(ObjId(*id), turfs.iter().copied().map(ObjId).collect());
    }
    vm.clear_oversized_entries();
    vm.non_default_bounds.clear();
    vm.area_var_coords_cache.borrow_mut().clear();
    let mut oversized_to_index = Vec::new();
    for (idx, obj) in vm.objs.iter_live() {
        if !obj.kind.is_movable() { continue; }
        let id = ObjId(idx as u32);
        if obj.loc.is_some() && !vm.has_default_bounds(obj) {
            vm.non_default_bounds.insert(id);
        }
        if let Some(loc_id) = obj.loc {
            if let Some(loc) = vm.obj(loc_id) {
                if loc.kind == Kind::Turf {
                    if let Some(reach_tiles) = vm.oversized_reach_tiles(id) {
                        let (x, y, z) = loc.xyz;
                        oversized_to_index.push((id, z, x, y, reach_tiles));
                    }
                }
            }
        }
    }
    for (id, z, x, y, reach_tiles) in oversized_to_index {
        vm.upsert_oversized_entry(id, z, x, y, reach_tiles);
    }

    vm.ext.world_configs.clear();
    for (sec_idx, entries) in &heap.ext_world_configs {
        let sec = restorer.get_str(*sec_idx)?.to_owned();
        let mut map = HashMap::default();
        for &(k_idx, v_idx) in entries {
            let k = restorer.get_str(k_idx)?.to_owned();
            let v = match v_idx {
                Some(vi) => Some(restorer.get_str(vi)?.to_owned()),
                None => None,
            };
            map.insert(k, v);
        }
        vm.ext.world_configs.insert(sec, map);
    }

    vm.ext.regexes.clear();
    for &(id, is_global) in &heap.ext_regexes {
        let oid = ObjId(id);
        let (pat, flags) = {
            let obj = vm.obj(oid).with_context(|| format!("missing /regex object #{id}"))?;
            let p = obj
                .vars
                .get_sym(sym::NAME)
                .map(|v| vm.flat(v).to_string())
                .unwrap_or_default();
            let fl = obj
                .vars
                .get_sym(sym::FLAGS)
                .map(|v| vm.flat(v).to_string())
                .unwrap_or_default();
            (p, fl)
        };
        vm.compile_regex(oid, &pat, &flags)
            .map_err(|e| anyhow::anyhow!("recompile regex #{id}: {}", e.msg))?;
        if let Some(st) = vm.ext.regexes.get_mut(&oid) {
            st.set_global(is_global);
        }
    }

    // Reconstruct icon frame buffers and `/icon` datums.
    let decoded_frames: Vec<Rc<Vec<RGBA>>> = heap
        .ext_icon_frames
        .iter()
        .map(|raw| {
            ensure!(raw.len() % 4 == 0, "icon frame byte length not divisible by 4");
            let pixels: Vec<RGBA> = raw
                .chunks_exact(4)
                .map(|c| RGBA::new(c[0], c[1], c[2], c[3]))
                .collect();
            Ok(Rc::new(pixels))
        })
        .collect::<Result<Vec<_>>>()?;

    vm.ext.icons.clear();
    vm.ext.icon_file_refs.clear();
    for snap_icon in &heap.ext_icons {
        let oid = ObjId(snap_icon.id);
        let rendered = match &snap_icon.rendered {
            Some(sv) => Some(restorer.decode_value(vm, &heap.pointers, sv, &mut visiting)?),
            None => None,
        };
        let src = match &snap_icon.src {
            SnapIconSrc::Lazy { cached, file, state, dir, frame } => {
                let sn = restorer.shared_name(*file)?;
                let rf = if *cached {
                    ResourceFile::Cached(sn)
                } else {
                    vm.ext
                        .icon_file_refs
                        .entry(sn.to_string())
                        .or_default()
                        .insert(oid);
                    ResourceFile::Filesystem(sn)
                };
                let st = match state {
                    Some(si) => Some(restorer.get_str(*si)?.to_owned()),
                    None => None,
                };
                IconSrc::Lazy {
                    file: rf,
                    state: st,
                    dir: dir.map(usize::from),
                    frame: frame.map(|f| f as usize),
                }
            }
            SnapIconSrc::Data { w, h, states } => {
                let mut out_states = Vec::with_capacity(states.len());
                for sp in states {
                    let name = restorer.get_str(sp.name)?.to_owned();
                    let mut images = Vec::with_capacity(sp.frame_ids.len());
                    for &fid in &sp.frame_ids {
                        let f = decoded_frames
                            .get(fid as usize)
                            .with_context(|| format!("icon frame index {fid} out of bounds"))?
                            .clone();
                        images.push(f);
                    }
                    out_states.push((
                        name,
                        Sprite {
                            w: sp.w,
                            h: sp.h,
                            dirs: usize::from(sp.dirs),
                            frames: sp.frames as usize,
                            delays: sp.delays_bits.iter().map(|b| f32::from_bits(*b)).collect(),
                            movement: sp.movement,
                            loop_count: sp.loop_count,
                            rewind: sp.rewind,
                            images,
                        },
                    ));
                }
                IconSrc::Data(Rc::new(Icon { w: *w, h: *h, states: out_states }))
            }
        };
        // Initialize slot via `icon_init` without touching disk (sets `unresolved_size` cleanly),
        // then install the exact `src` and `rendered` fields without mutating object vars.
        let saved_icon_var = vm.obj(oid).and_then(|o| o.vars.get_own_sym(sym::ICON).cloned());
        let saved_state_var = vm.obj(oid).and_then(|o| o.vars.get_own_sym(sym::ICON_STATE).cloned());
        if snap_icon.unresolved_size {
            vm.icon_init(oid, &[]).map_err(|e| anyhow::anyhow!(e.msg))?;
        } else {
            vm.icon_init(oid, &[Value::cached_resource("__snap_placeholder__.dmi")])
                .map_err(|e| anyhow::anyhow!(e.msg))?;
        }
        if let Some(obj) = vm.obj_mut(oid) {
            if let Some(v) = saved_icon_var {
                obj.vars.insert_sym(sym::ICON, v);
            }
            if let Some(v) = saved_state_var {
                obj.vars.insert_sym(sym::ICON_STATE, v);
            }
        }
        if let Some(entry) = vm.ext.icons.get_mut(&oid) {
            entry.src = src;
            entry.rendered = rendered;
        }
    }

    vm.ext.animations.clear();
    vm.ext.chains.clear();
    for (id, tracks) in &heap.ext_animations {
        let mut out_tracks = Vec::with_capacity(tracks.len());
        for tr in tracks {
            let mut steps = Vec::with_capacity(tr.steps.len());
            for st in &tr.steps {
                let mut vars = Vec::with_capacity(st.vars.len());
                for (k, from_s, to_s) in &st.vars {
                    let key = decode_static(&ANIM_KEYS, *k)?;
                    let from: serde_json::Value = serde_json::from_str(from_s)?;
                    let to: serde_json::Value = serde_json::from_str(to_s)?;
                    vars.push((key, from, to));
                }
                steps.push(AnimStep {
                    time: f32::from_bits(st.time_bits),
                    easing: st.easing,
                    vars,
                });
            }
            out_tracks.push(AnimTrack {
                parallel: tr.parallel,
                start: f32::from_bits(tr.start_bits),
                loops: tr.loops,
                steps,
            });
        }
        vm.ext.animations.insert(ObjId(*id), out_tracks.into());
    }

    vm.ext.flicks.clear();
    for (id, fl) in &heap.ext_flicks {
        let f = match fl {
            SnapFlick::State { state, icon } => Flick::State {
                state: restorer.get_str(*state)?.to_owned(),
                icon: match icon {
                    Some(i) => Some(restorer.get_str(*i)?.to_owned()),
                    None => None,
                },
            },
            SnapFlick::Icon(p) => Flick::Icon(restorer.get_str(*p)?.to_owned()),
        };
        vm.ext.flicks.push((ObjId(*id), f));
    }

    vm.ext.client_exports.clear();
    for (k, fname, data) in heap.ext_client_exports {
        vm.ext.client_exports.insert(k, (fname, data));
    }

    // 8b. Restore pending delayed `spawn()` blocks (compiled or tree-walk).
    vm.spawns.clear();
    vm.caches.sleeping_spawns = Default::default();
    if !heap.spawns.is_empty() {
        let need_ast_blocks = heap
            .spawns
            .iter()
            .any(|s| !vm.vm_enabled || s.compiled_spawn_idx.is_none());
        let live_spawn_blocks = if need_ast_blocks {
            collect_live_spawn_blocks(vm.tree)
        } else {
            HashMap::default()
        };
        for snap_sp in &heap.spawns {
            let due = match snap_sp.due {
                SnapTimerDeadline::Time(bits) => TimerDeadline::Time(f32::from_bits(bits)),
                SnapTimerDeadline::Tick(t) => TimerDeadline::Tick(t),
            };
            let (ty_raw, def_idx_raw, pname_idx) = snap_sp.frame.proc;
            let ty = restorer.node_idx(vm.tree, ty_raw)?;
            let def_idx = def_idx_raw as usize;
            let pname_owned = restorer.get_str(pname_idx)?.to_owned();
            let (pname_static, proc_entry) = vm.ty(ty)
                .procs
                .get_key_value(pname_owned.as_str())
                .with_context(|| format!("pending spawn proc {pname_owned} not found on type #{ty_raw}"))?;
            let proc_version = proc_entry
                .value
                .get(def_idx)
                .with_context(|| format!("pending spawn proc def #{def_idx} out of bounds"))?;
            let pname_static: &'static str = pname_static.as_str();

            let (compiled, block): (Option<(Rc<crate::vm_code::CProc>, u16)>, &'static Block) =
                if vm.vm_enabled {
                    if let Some(spawn_idx) = snap_sp.compiled_spawn_idx {
                        let cp = vm
                            .get_or_compile_proc(ty, def_idx, pname_static)
                            .with_context(|| format!("failed to recompile proc {pname_static} for pending spawn"))?;
                        (Some((cp, spawn_idx)), empty_spawn_block())
                    } else {
                        let key = snap_sp
                            .ast_spawn_key
                            .as_ref()
                            .context("tree-walk pending spawn missing AST spawn key")?;
                        let k_pname = restorer.get_str(key.proc_name)?.to_owned();
                        let blk = *live_spawn_blocks
                            .get(&(key.ty, k_pname, key.def_idx, key.site_ord))
                            .context("pending spawn AST block not found in object tree")?;
                        (None, blk)
                    }
                } else {
                    let key = snap_sp
                        .ast_spawn_key
                        .as_ref()
                        .context("pending spawn missing AST spawn key for tree-walk mode")?;
                    let k_pname = restorer.get_str(key.proc_name)?.to_owned();
                    let blk = *live_spawn_blocks
                        .get(&(key.ty, k_pname, key.def_idx, key.site_ord))
                        .context("pending spawn AST block not found in object tree")?;
                    (None, blk)
                };

            let src = restorer.decode_value(vm, &heap.pointers, &snap_sp.frame.src, &mut visiting)?;
            let usr = restorer.decode_value(vm, &heap.pointers, &snap_sp.frame.usr, &mut visiting)?;
            let mut frame = Frame::new(src, usr);
            frame.dot = restorer.decode_value(vm, &heap.pointers, &snap_sp.frame.dot, &mut visiting)?;
            let last_animation =
                restorer.decode_value(vm, &heap.pointers, &snap_sp.frame.last_animation, &mut visiting)?;
            if !matches!(last_animation, Value::Null) {
                frame.cold_mut().last_animation = last_animation;
            }
            frame.args = Vec::with_capacity(snap_sp.frame.args.len());
            for sv in &snap_sp.frame.args {
                frame
                    .args
                    .push(restorer.decode_value(vm, &heap.pointers, sv, &mut visiting)?);
            }
            frame.arg_params = snap_sp.frame.arg_params as usize;
            for (s_idx, sv) in &snap_sp.frame.locals {
                let sym = restorer.sym(vm, *s_idx)?;
                let val = restorer.decode_value(vm, &heap.pointers, sv, &mut visiting)?;
                frame.insert_local(sym, val);
            }
            for (s_idx, lty) in &snap_sp.frame.local_types {
                let sym = restorer.sym(vm, *s_idx)?;
                let node = restorer.node_idx(vm.tree, *lty)?;
                frame.insert_local_type(sym, node);
            }
            frame.slot_locals = Vec::with_capacity(snap_sp.frame.slot_locals.len());
            for sv in &snap_sp.frame.slot_locals {
                frame
                    .slot_locals
                    .push(restorer.decode_value(vm, &heap.pointers, sv, &mut visiting)?);
            }
            if snap_sp.frame.has_cproc {
                frame.cproc = compiled.as_ref().map(|(cp, _)| cp.clone());
            }
            frame.declared_mask = snap_sp.frame.declared_mask;
            if !snap_sp.frame.extra_declared.is_empty() {
                frame.cold_mut().extra_declared = snap_sp.frame.extra_declared.clone();
            }
            for (s_idx, key) in &snap_sp.frame.statics {
                let sym = restorer.sym(vm, *s_idx)?;
                let k_pname = restorer.get_str(key.proc_name)?.to_owned();
                let addr = *restorer
                    .proc_static_key_to_addr
                    .get(&(key.ty, k_pname, key.def_idx, key.site_ord))
                    .context("pending spawn frame references missing proc static site")?;
                frame.insert_static(sym, addr);
            }
            frame.proc = Some((ty, def_idx, pname_static));
            frame.set_proc_version(Some(proc_version));
            frame.implied = match snap_sp.frame.implied {
                Some(t) => Some(restorer.node_idx(vm.tree, t)?),
                None => None,
            };
            frame.set_dead_catch(snap_sp.frame.dead_catch);

            vm.spawns.push(Spawned {
                due,
                seq: snap_sp.seq,
                block,
                compiled,
                frame,
                rebases: None,
            });
        }
    }

    // 9. Rebuild `vm.appearance_cache` for all restored `Kind::Appearance` objects so
    //    subsequent `x.appearance` interning reuses the exact pre-snapshot `ObjId`s!
    rebuild_appearance_cache(vm, &appearance_ids)?;

    Ok(())
}

/// Re-index every restored `Kind::Appearance` object in `vm.appearance_cache` in O(1)
/// per appearance without shifting `vm.objs.len()` or changing any `ObjId`.
fn rebuild_appearance_cache(vm: &mut Vm, appearance_ids: &[ObjId]) -> Result<()> {
    vm.appearance_cache.clear();
    if appearance_ids.is_empty() {
        return Ok(());
    }
    let saved_objs_len = vm.objs.len();
    let saved_changes = vm.interned_appearance_changes;
    let mut rebuilt = HashMap::with_capacity_and_hasher(appearance_ids.len(), Default::default());

    for &id in appearance_ids {
        // Temporarily mark as `Kind::Datum` so `appearance_snapshot` computes the exact
        // `AppearanceKey` through `appearance.rs`'s canonical key builder.
        if let Some(obj) = vm.objs.get_mut(id.0 as usize) {
            obj.kind = Kind::Datum;
        } else {
            continue;
        }
        vm.appearance_cache.clear();
        let res = vm.appearance_snapshot(&Value::Ref(id), false);
        // Always restore `Kind::Appearance` and discard any temporary allocation >= saved_objs_len.
        if let Some(obj) = vm.objs.get_mut(id.0 as usize) {
            obj.kind = Kind::Appearance;
        }
        if let Ok(_) = res {
            for (key, _temp_id) in vm.appearance_cache.drain() {
                rebuilt.insert(key, id);
            }
        }
        if let Some(counts) = &mut vm.flight_counts {
            for (_, obj) in vm.objs.iter_range_live(saved_objs_len) {
                counts.remove(obj.ty.index());
            }
        }
        vm.objs.truncate(saved_objs_len);
        vm.obj_del_epoch = vm.obj_del_epoch.wrapping_add(1).max(1);
        vm.note_atom_or_image_deleted(None);
    }

    vm.appearance_cache = rebuilt;
    let remaining = vm.appearance_cache.len();
    vm.appearance_cache_sweep_at = (remaining + (remaining / 2)).max(crate::appearance::APPEARANCE_CACHE_HIGH_WATER);
    vm.interned_appearance_changes = saved_changes;
    Ok(())
}

/// Build the VM's GC census cleanly in one pass and verify zero drift via `verify_gc_snapshot()`.
fn verify_restored_gc(vm: &mut Vm) -> Result<bool> {
    vm.gc_pending.clear();
    vm.gc_heap.clear();
    vm.gc_exhausted_tick = 0;
    vm.gc_invalidate();

    // Find any GC-eligible object to populate `gc_counts` / `gc_lists` / `gc_pointers`
    // in one single `Census::new(vm)` pass.
    let eligible = vm.objs.iter_live().find_map(|(i, obj)| {
        (!matches!(obj.kind, Kind::Client | Kind::World | Kind::Area | Kind::Turf | Kind::Appearance))
            .then_some(ObjId(i as u32))
    });
    if let Some(id) = eligible {
        let _ = vm.reference_count(id);
        let prev_override = vm.gc_verify_override.replace((1, true));
        let prev_seq = std::mem::replace(&mut vm.gc_verify_seq, 0);
        // With empty `gc_pending` & `gc_heap`, `collect_garbage()` executes
        // `verify_gc_snapshot()` and immediately returns Ok(()).
        let res = vm.collect_garbage();
        vm.gc_verify_override = prev_override;
        vm.gc_verify_seq = prev_seq;
        res.map_err(|e| anyhow::anyhow!("post-restore GC verification failed: {}", e.msg))?;
        return Ok(true);
    }
    Ok(true)
}

// ---------------------------------------------------------------------------
// Tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fast::HashMap as FastHashMap;

    const RICH_HEAP_WORLD_DM: &str = r#"
/world
    maxx = 8
    maxy = 8
    maxz = 1
    tick_lag = 0.5

/var/global/counter = 100
/var/global/list/shared_a = list()
/var/global/list/shared_b
/var/global/list/cyclic = list()
/var/global/list/assoc_map = list("alpha" = 10, "beta" = "two")
/var/global/alist/sorted_al = alist("z" = 1, "a" = 2, 5 = "five")
/var/global/saved_appearance
/var/global/regex/word_re
/var/global/generator/roll_gen
/var/global/datum/widget/main_widget

/proc/next_serial()
    var/static/seq = 40
    seq += 1
    return seq

/datum/widget
    var/static/total_created = 0
    var/label = "default"
    var/list/items = list()
    var/list/aliased
    New(lbl)
        total_created += 1
        if(lbl)
            label = lbl
        items += "serial-[next_serial()]"

/obj/crate
    name = "steel crate"
    var/weight = 25
    var/list/tags_list = list("cargo")
    New()
        ..()
        var/obj/item/coin/C = new(src)
        C.value = 7

/obj/item/coin
    name = "gold coin"
    var/value = 1

/mob/walker
    name = "bot"
    var/steps = 0
    Move(newloc, dir)
        . = ..()
        if(.)
            steps += 1

/world/New()
    ..()
    // Shared list identity & list-keyed association + cyclic list
    shared_a += "elem1"
    shared_a += 42
    shared_b = shared_a
    cyclic += list(cyclic)
    cyclic["self"] = cyclic
    assoc_map[shared_a] = "pointed_by_list"

    // Widget with proc static + type static
    main_widget = new /datum/widget("core")
    main_widget.aliased = shared_a
    var/datum/widget/w2 = new /datum/widget("aux")
    main_widget.items += w2

    // Tagged crate with nested contents & vis_contents & appearance interning
    var/turf/T = locate(3, 4, 1)
    var/obj/crate/CR = new(T)
    CR.tag = "hero_crate"
    CR.overlays += "sparkle"
    saved_appearance = CR.appearance
    var/obj/item/coin/V = new(locate(4, 4, 1))
    V.tag = "vis_coin"
    T.vis_contents += V

    // Regex & generator & mob
    word_re = regex("\[a-z\]+", "gi")
    roll_gen = generator("num", 1, 10)
    var/mob/walker/M = new(locate(2, 2, 1))
    M.tag = "hero_mob"
    M.key = "PersistentBot"

/proc/post_boot_probe()
    var/out = ""
    // Check shared list aliasing survives snapshot!
    shared_a += "mutated"
    var/self_ref = cyclic["self"]
    var/cycle_ok = (cyclic[1] == cyclic && self_ref == cyclic)
    var/al_a = sorted_al["a"]
    var/al_5 = sorted_al[5]
    out += "alias_len=[length(shared_b)]|"
    out += "list_key=[assoc_map[shared_b]]|"
    out += "cycle=[cycle_ok]|"
    out += "alist=[al_a],[al_5]|"
    out += "proc_static=[next_serial()]|"
    out += "type_static=[main_widget.total_created]|"

    // Check tagged object, nested contents, vis_contents, appearance interning
    var/obj/crate/CR = locate("hero_crate")
    var/obj/item/coin/C = CR.contents[1]
    var/same_app = (CR.appearance == saved_appearance)
    var/turf/T = CR.loc
    var/obj/vis_obj = T.vis_contents[1]
    var/vis_ok = (length(T.vis_contents) == 1 && vis_obj.tag == "vis_coin")
    out += "crate=[CR.x],[CR.y],[C.value],app=[same_app],vis=[vis_ok]|"

    // Check regex & mob movement & GC allocation/deletion
    var/found = word_re.Find("123 Hello 456")
    out += "re=[found]:[word_re.match]|"
    var/mob/walker/M = locate("hero_mob")
    step(M, EAST)
    step(M, NORTH)
    out += "mob=[M.x],[M.y],steps=[M.steps]|"

    // Exercise GC allocate & release under DMRUN_VERIFY_GC_FATAL
    var/datum/widget/temp = new /datum/widget("ephemeral")
    var/s = temp.label
    temp = null
    out += "temp=[s],total=[main_widget.total_created]"
    return out
"#;

    struct SnapFixture {
        _dir: tempfile::TempDir,
        dme: PathBuf,
        fingerprint: [u8; 32],
    }

    impl SnapFixture {
        fn build(source: &str) -> Self {
            Self::build_with_setup(source, |_| {})
        }

        fn build_with_setup(source: &str, setup: impl FnOnce(&Path)) -> Self {
            let dir = tempfile::tempdir().unwrap();
            setup(dir.path());
            let dme = dir.path().join("snap_test.dme");
            std::fs::write(&dme, "#include \"main.dm\"\n").unwrap();
            std::fs::write(dir.path().join("main.dm"), source).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let fingerprint = crate::replay::compute_world_fingerprint(&dme, ctx, tree, &[], &[]);
            Self { _dir: dir, dme, fingerprint }
        }

        fn fresh_vm(&self) -> Vm {
            // Load a fresh ObjectTree per VM so each simulates an independent
            // process with its own AST heap addresses and post-compile pruning.
            let mut declared = Vec::new();
            let (ctx, tree, _) = crate::load(&self.dme, false, Some(&mut declared)).unwrap();
            capture_proc_static_index(tree);
            let mut vm = Vm::new(
                ctx,
                tree,
                self._dir.path().to_path_buf(),
                FastHashMap::default(),
            );
            for path in &declared {
                let name = ResourceName::from(path.as_str());
                vm.resource_refs.get_mut().intern(&name);
            }
            vm.headless = true;
            vm.log_sink = Some(std::cell::RefCell::new(Vec::new()));
            vm
        }
    }

    #[test]
    fn snapshot_round_trip_matches_cold_boot_with_fatal_gc_verify() {
        let fixture = SnapFixture::build(RICH_HEAP_WORLD_DM);
        let tmp = tempfile::tempdir().unwrap();
        let snap_path = tmp.path().join("rich.dmsnap");

        // 1. Cold boot #1 + save snapshot.
        crate::replay::seed_rng(4242);
        let mut cold_save_vm = fixture.fresh_vm();
        cold_save_vm.boot(&[]).expect("cold boot");
        let saved = save_snapshot(
            &mut cold_save_vm,
            &snap_path,
            &fixture.dme.to_string_lossy(),
            fixture.fingerprint,
            Vec::new(),
        )
        .expect("save snapshot");
        assert!(saved.live_objs >= 64);
        assert!(saved.bytes_written > 64);

        // Run post-boot probe on cold boot #1 with fatal GC verification enabled!
        cold_save_vm.gc_verify_override = Some((1, true));
        let mut f_cold = crate::interp::Frame::new(Value::Null, Value::Null);
        let cold_out = cold_save_vm
            .call_global_pub(&mut f_cold, "post_boot_probe", Vec::new())
            .expect("cold probe");
        let cold_str = cold_save_vm.flat(&cold_out).to_string();
        assert!(cold_str.contains("alias_len=3|"), "unexpected cold output: {cold_str}");
        assert!(cold_str.contains("list_key=pointed_by_list|"), "{cold_str}");
        assert!(cold_str.contains("cycle=1|"), "{cold_str}");
        assert!(cold_str.contains("alist=2,five|"), "{cold_str}");
        assert!(cold_str.contains("proc_static=43|"), "{cold_str}");
        assert!(cold_str.contains("app=1,vis=1|"), "{cold_str}");
        assert!(cold_str.contains("re=5:Hello|"), "{cold_str}");
        assert!(cold_str.contains("mob=3,3,steps=2|"), "{cold_str}");

        // 2. Restore snapshot into a brand-new Vm (NO `boot()` call!), verify GC, run identical probe!
        let mut restored_vm = fixture.fresh_vm();
        let restored = load_and_restore(&mut restored_vm, &snap_path, &fixture.fingerprint, &[])
            .expect("restore snapshot");
        assert!(restored.gc_verified);
        assert_eq!(restored.state_hash, saved.state_hash);
        assert_eq!(restored.live_objs, saved.live_objs);

        // Enable strict per-statement GC drift checking on the restored VM!
        restored_vm.gc_verify_override = Some((1, true));
        let mut f_snap = crate::interp::Frame::new(Value::Null, Value::Null);
        let snap_out = restored_vm
            .call_global_pub(&mut f_snap, "post_boot_probe", Vec::new())
            .expect("restored probe");
        let snap_str = restored_vm.flat(&snap_out).to_string();
        assert_eq!(snap_str, cold_str, "snapshot-restored VM must produce identical post-boot output");

        // Post-probe state hashes must also match!
        assert_eq!(
            crate::replay::compute_world_state_hash(&restored_vm),
            crate::replay::compute_world_state_hash(&cold_save_vm),
            "post-probe VM heap state hashes must be bit-identical"
        );

        // Inspect JSON works cleanly.
        let json_str = inspect_file_json(&snap_path).expect("inspect snapshot");
        let parsed: serde_json::Value = serde_json::from_str(&json_str).unwrap();
        assert_eq!(parsed["format"], "DMRSNAP1");
        assert_eq!(parsed["live_objs"], saved.live_objs);
    }

    #[test]
    fn snapshot_rejects_stale_fingerprint_corruption_and_live_coroutines() {
        let fixture = SnapFixture::build(r#"
/world
    maxx = 4
    maxy = 4
    maxz = 1
/var/global/ready = 0
/world/New()
    ..()
    ready = 1
"#);
        let tmp = tempfile::tempdir().unwrap();
        let snap_path = tmp.path().join("clean.dmsnap");

        let mut vm = fixture.fresh_vm();
        vm.boot(&[]).unwrap();
        save_snapshot(&mut vm, &snap_path, "clean.dme", fixture.fingerprint, Vec::new()).unwrap();

        // 1. Stale fingerprint must return SnapshotLoadError::Stale.
        let mut bad_fp = fixture.fingerprint;
        bad_fp[0] ^= 0xff;
        let mut vm2 = fixture.fresh_vm();
        match load_and_restore(&mut vm2, &snap_path, &bad_fp, &[]) {
            Err(SnapshotLoadError::Stale { .. }) => {}
            other => panic!("expected Stale error, got {other:?}"),
        }

        // 2. Corrupted byte must fail SHA-256 check.
        let mut raw = std::fs::read(&snap_path).unwrap();
        let idx = raw.len() / 2;
        raw[idx] ^= 0x80;
        let bad_path = tmp.path().join("corrupt.dmsnap");
        std::fs::write(&bad_path, &raw).unwrap();
        let mut vm3 = fixture.fresh_vm();
        assert!(matches!(
            load_and_restore(&mut vm3, &bad_path, &fixture.fingerprint, &[]),
            Err(SnapshotLoadError::Invalid(_))
        ));

        // 3. Missing file must return NotFound.
        let mut vm4 = fixture.fresh_vm();
        assert!(matches!(
            load_and_restore(&mut vm4, &tmp.path().join("missing.dmsnap"), &fixture.fingerprint, &[]),
            Err(SnapshotLoadError::NotFound(_))
        ));

        // 4. World with suspended coroutine in world/New() must be rejected safely!
        let sleeping = SnapFixture::build(r#"
/world
    maxx = 3
    maxy = 3
    maxz = 1
/world/New()
    ..()
    sleep(100)
"#);
        let mut sleep_vm = sleeping.fresh_vm();
        sleep_vm.boot(&[]).unwrap();
        assert!(!sleep_vm.tasks.is_empty());
        let err = save_snapshot(
            &mut sleep_vm,
            &tmp.path().join("sleeping.dmsnap"),
            "sleeping.dme",
            sleeping.fingerprint,
            Vec::new(),
        )
        .expect_err("must reject suspended corosensei coroutines");
        assert!(
            err.to_string().contains("corosensei"),
            "expected clear coroutine diagnostic, got: {err}"
        );
    }

    #[test]
    fn snapshot_preserves_icon_data_and_walks() {
        let fixture = SnapFixture::build_with_setup(r##"
/world
    maxx = 6
    maxy = 6
    maxz = 1
/var/global/icon/painted
/var/global/icon/blank_ic
/mob/bot
    name = "bot"
/world/New()
    ..()
    painted = icon('base.dmi')
    painted.DrawBox("#ff0000", 1, 1, 4, 4)
    blank_ic = icon()
    var/mob/bot/B = new(locate(1, 1, 1))
    B.tag = "walker"
    walk(B, EAST, 1)
/proc/check_icon_and_walk()
    var/mob/bot/B = locate("walker")
    return "[painted.Width()]x[painted.Height()]:[painted.GetPixel(2,2)]:[blank_ic.Width()]:[B.x],[B.y]"
"##, |dir| {
            let base = Icon {
                w: 4,
                h: 4,
                states: vec![(
                    String::new(),
                    Sprite {
                        w: 4,
                        h: 4,
                        dirs: 1,
                        frames: 1,
                        delays: vec![1.0],
                        movement: false,
                        loop_count: 0,
                        rewind: false,
                        images: vec![Rc::new(vec![RGBA { r: 0, g: 0, b: 255, a: 255 }; 16])],
                    },
                )],
            };
            crate::icons::write_dmi(&dir.join("base.dmi"), &base).unwrap();
        });
        let tmp = tempfile::tempdir().unwrap();
        let snap_path = tmp.path().join("icon_walk.dmsnap");

        let mut vm = fixture.fresh_vm();
        vm.boot(&[]).unwrap();
        save_snapshot(&mut vm, &snap_path, "iw.dme", fixture.fingerprint, Vec::new()).unwrap();

        let mut restored = fixture.fresh_vm();
        load_and_restore(&mut restored, &snap_path, &fixture.fingerprint, &[]).unwrap();
        restored.gc_verify_override = Some((1, true));

        // Step both worlds 3 ticks so `walk(B, EAST, 1)` advances identically!
        for _ in 0..3 {
            vm.tick();
            restored.tick();
        }
        let mut fa = crate::interp::Frame::new(Value::Null, Value::Null);
        let mut fb = crate::interp::Frame::new(Value::Null, Value::Null);
        let a = vm.call_global_pub(&mut fa, "check_icon_and_walk", Vec::new()).unwrap();
        let b = restored.call_global_pub(&mut fb, "check_icon_and_walk", Vec::new()).unwrap();
        assert_eq!(vm.flat(&a), restored.flat(&b));
        assert_eq!(restored.flat(&b).as_ref(), "4x4:#ff0000:0:3,1");
    }

    #[test]
    fn snapshot_preserves_transformed_appearances_pointers_and_filters() {
        let fixture = SnapFixture::build(r##"
/world
    maxx = 5
    maxy = 5
    maxz = 1

/var/global/g_num = 10
/var/global/list/g_list = list(100, 200)
/var/global/ptr_global
/var/global/ptr_list_elem
/var/global/ptr_dead_local
/var/global/saved_trans_app

/obj/sign
    name = "neon sign"
    icon_state = "on"

/proc/make_dead_ptr()
    var/ephemeral = 999
    return &ephemeral

/world/New()
    ..()
    ptr_global = &g_num
    ptr_list_elem = &g_list[2]
    ptr_dead_local = make_dead_ptr()

    var/obj/sign/S = new(locate(2, 2, 1))
    S.tag = "neon"
    S.transform = matrix().Turn(45)
    S.filters += filter(type = "outline", size = 2, color = "#00ff00")
    var/mutable_appearance/MA = new /mutable_appearance()
    MA.icon_state = "glow"
    MA.transform = matrix().Scale(2)
    S.overlays += MA
    saved_trans_app = S.appearance

/proc/verify_advanced()
    *ptr_global += 5
    *ptr_list_elem += 7
    var/dead_read = isnull(*ptr_dead_local)
    var/obj/sign/S = locate("neon")
    var/app_same = (S.appearance == saved_trans_app)
    var/flt_cnt = length(S.filters)
    var/ov_cnt = length(S.overlays)
    return "[g_num]:[g_list[2]]:[dead_read]:[app_same]:[flt_cnt]:[ov_cnt]"
"##);
        let tmp = tempfile::tempdir().unwrap();
        let snap_path = tmp.path().join("adv.dmsnap");

        let mut vm = fixture.fresh_vm();
        vm.boot(&[]).unwrap();
        save_snapshot(&mut vm, &snap_path, "adv.dme", fixture.fingerprint, Vec::new()).unwrap();

        let mut restored = fixture.fresh_vm();
        load_and_restore(&mut restored, &snap_path, &fixture.fingerprint, &[]).unwrap();
        restored.gc_verify_override = Some((1, true));
        vm.gc_verify_override = Some((1, true));

        let mut fa = crate::interp::Frame::new(Value::Null, Value::Null);
        let mut fb = crate::interp::Frame::new(Value::Null, Value::Null);
        let a = vm.call_global_pub(&mut fa, "verify_advanced", Vec::new()).unwrap();
        let b = restored.call_global_pub(&mut fb, "verify_advanced", Vec::new()).unwrap();
        assert_eq!(vm.flat(&a), restored.flat(&b));
        assert_eq!(restored.flat(&b).as_ref(), "15:207:1:1:1:1");
    }

    #[test]
    fn snapshot_preserves_pending_delayed_spawns() {
        let fixture = SnapFixture::build(r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
    tick_lag = 1

/var/global/list/fired = list()

/obj/timer
    var/label = ""
    New(loc, lbl, delay)
        ..()
        label = lbl
        var/captured = "[lbl]:ok"
        spawn(delay)
            fired += "[captured]@[world.time]"

/world/New()
    ..()
    new /obj/timer(locate(1, 1, 1), "alpha", 2)
    new /obj/timer(locate(2, 2, 1), "beta", 4)

/proc/report_fired()
    return jointext(fired, "|")
"#);
        let tmp = tempfile::tempdir().unwrap();
        let snap_path = tmp.path().join("spawns.dmsnap");

        let mut vm = fixture.fresh_vm();
        vm.boot(&[]).unwrap();
        assert_eq!(vm.spawns.len(), 2);
        save_snapshot(&mut vm, &snap_path, "spawns.dme", fixture.fingerprint, Vec::new()).unwrap();

        let mut restored = fixture.fresh_vm();
        let summary = load_and_restore(&mut restored, &snap_path, &fixture.fingerprint, &[]).unwrap();
        assert!(summary.gc_verified);
        assert_eq!(restored.spawns.len(), 2);
        restored.gc_verify_override = Some((1, true));
        vm.gc_verify_override = Some((1, true));

        // Advance both VMs 5 ticks so both delayed spawns execute and clean up!
        for _ in 0..5 {
            vm.tick();
            restored.tick();
        }
        assert!(vm.spawns.is_empty());
        assert!(restored.spawns.is_empty());

        let mut fa = crate::interp::Frame::new(Value::Null, Value::Null);
        let mut fb = crate::interp::Frame::new(Value::Null, Value::Null);
        let a = vm.call_global_pub(&mut fa, "report_fired", Vec::new()).unwrap();
        let b = restored.call_global_pub(&mut fb, "report_fired", Vec::new()).unwrap();
        assert_eq!(vm.flat(&a), restored.flat(&b));
        assert_eq!(restored.flat(&b).as_ref(), "alpha:ok@2|beta:ok@4");
        assert_eq!(
            crate::replay::compute_world_state_hash(&vm),
            crate::replay::compute_world_state_hash(&restored)
        );
    }

    #[test]
    fn snapshot_rebuilds_turf_only_oversized_spatial_index() {
        let fixture = SnapFixture::build(r##"
/world
    maxx = 40
    maxy = 40
    maxz = 1
/obj/locker
/obj/giant
/world/New()
    ..()
    var/obj/giant/G = new(locate(20, 20, 1))
    G.tag = "giant_on_turf"
    G.transform = matrix().Scale(4)
    var/obj/locker/L = new(locate(5, 5, 1))
    var/obj/giant/H = new(L)
    H.tag = "giant_in_locker"
    H.transform = matrix().Scale(4)
/proc/query_counts()
    var/list/all_z = dmrun_native_oversized_atoms(1)
    var/list/near_g = dmrun_native_oversized_atoms(1, 18, 18, 22, 22)
    var/list/near_l = dmrun_native_oversized_atoms(1, 4, 4, 6, 6)
    return "[all_z.len]:[near_g.len]:[near_l.len]"
"##);
        let tmp = tempfile::tempdir().unwrap();
        let snap_path = tmp.path().join("oversized.dmsnap");

        let mut vm = fixture.fresh_vm();
        vm.boot(&[]).unwrap();
        assert_eq!(vm.ext.oversized_entries.len(), 1);
        save_snapshot(&mut vm, &snap_path, "oversized.dme", fixture.fingerprint, Vec::new()).unwrap();

        let mut restored = fixture.fresh_vm();
        load_and_restore(&mut restored, &snap_path, &fixture.fingerprint, &[]).unwrap();
        assert_eq!(restored.ext.oversized_entries.len(), 1);

        let mut fa = crate::interp::Frame::new(Value::Null, Value::Null);
        let mut fb = crate::interp::Frame::new(Value::Null, Value::Null);
        let a = vm.call_global_pub(&mut fa, "query_counts", Vec::new()).unwrap();
        let b = restored.call_global_pub(&mut fb, "query_counts", Vec::new()).unwrap();
        assert_eq!(vm.flat(&a).as_ref(), "1:1:0");
        assert_eq!(restored.flat(&b).as_ref(), "1:1:0");
    }

    #[test]
    fn list_initializers_survive_snapshots_as_values_and_keys() {
        let fixture = SnapFixture::build(r#"
/datum/holder
    var/list/items = list("key" = list(1, 2))
    var/list/other = list("key" = list(2, 1))
var/saved
var/list/lookup
/world/New()
    var/datum/holder/H = new
    saved = initial(H.items)
    lookup = list()
    lookup[saved] = "ok"
/proc/check()
    var/datum/holder/H = new
    return "[saved == initial(H.items)] [saved == initial(H.other)] [lookup[initial(H.items)]]"
"#);
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("lists.dmsnap");
        for bytecode in [false, true] {
            let mut vm = fixture.fresh_vm();
            vm.vm_enabled = bytecode;
            vm.boot(&[]).unwrap();
            save_snapshot(&mut vm, &path, "lists.dme", fixture.fingerprint, Vec::new()).unwrap();
            let mut restored = fixture.fresh_vm();
            restored.vm_enabled = bytecode;
            load_and_restore(&mut restored, &path, &fixture.fingerprint, &[]).unwrap();
            assert_eq!(
                crate::replay::compute_world_state_hash(&vm),
                crate::replay::compute_world_state_hash(&restored)
            );
            for world in [&mut vm, &mut restored] {
                let mut frame = crate::interp::Frame::new(Value::Null, Value::Null);
                let result = world.call_global_pub(&mut frame, "check", Vec::new()).unwrap();
                assert_eq!(world.flat(&result).as_ref(), "1 0 ok");
            }
        }
    }

    #[test]
    fn list_template_skips_nested_assignment_expressions_and_constructor_assigns() {
        let fixture = SnapFixture::build(r#"
var/side_a = 0
var/side_b = 0
/datum/side_effects
    var/list/nested_rhs = list("k" = (side_a = 7))
    var/list/paren_item = list((side_b = 9))
/proc/check()
    var/datum/side_effects/H = new
    side_a = 0
    side_b = 0
    var/v1 = initial(H.nested_rhs)
    var/v2 = initial(H.paren_item)
    return "[islist(v1)] [side_a] [islist(v2)] [side_b]"
"#);
        for bytecode in [false, true] {
            let mut vm = fixture.fresh_vm();
            vm.vm_enabled = bytecode;
            vm.boot(&[]).unwrap();
            let mut frame = crate::interp::Frame::new(Value::Null, Value::Null);
            let result = vm.call_global_pub(&mut frame, "check", Vec::new()).unwrap();
            assert_eq!(vm.flat(&result).as_ref(), "1 7 1 9");
        }
    }

    #[test]
    fn snapshot_preserves_procref_slots_and_interned_refs() {
        let fixture = SnapFixture::build(r#"
/datum/redef/proc/g()
    return "r1"
/datum/redef/g()
    return "r2([..()])"

/datum/a/proc/f(x)
    return "a[x]"
/datum/a/b2/f(x)
    return "b1:[x]"
/datum/a/b2/f(x)
    return "b2([..()])"

/proc/gp()
    return "gp1"
/gp()
    return "gp2"

var/global/p_decl
var/global/p_ov
var/global/b_first
var/global/b_last
var/global/g_decl
var/global/g_ov
var/global/list/assoc_map
var/global/ref_p_decl
var/global/ref_p_ov
var/global/ref_g_ov

/world/New()
    ..()
    p_decl = /datum/redef/proc/g
    p_ov = /datum/redef/g
    b_first = /datum/a/b2/f
    b_last = /datum/a/b2::f()
    g_decl = /proc/gp
    g_ov = /gp
    assoc_map = list()
    assoc_map[p_decl] = "decl"
    assoc_map[p_ov] = "ov"
    assoc_map[b_first] = "first"
    assoc_map[b_last] = "last"
    assoc_map[g_decl] = "gdecl"
    assoc_map[g_ov] = "gov"
    ref_p_decl = ref(p_decl)
    ref_p_ov = ref(p_ov)
    ref_g_ov = ref(g_ov)

/proc/verify_procrefs()
    var/datum/redef/R = new
    var/datum/a/b2/B = new
    var/list/parts = list(
        "[p_decl]|[p_ov]|[p_decl == p_ov]|[call(R, p_decl)()]|[call(R, p_ov)()]",
        "[b_first]|[b_last]|[b_first == b_last]|[call(B, b_first)(1)]|[call(B, b_last)(1)]",
        "[g_decl]|[g_ov]|[g_decl == g_ov]|[call(g_decl)()]|[call(g_ov)()]",
        "[assoc_map[p_decl]]|[assoc_map[p_ov]]|[assoc_map[b_first]]|[assoc_map[b_last]]|[assoc_map[g_decl]]|[assoc_map[g_ov]]",
        "[locate(ref_p_decl) == p_decl]|[locate(ref_p_ov) == p_ov]|[locate(ref_g_ov) == g_ov]|[ref_p_decl == ref_p_ov]"
    )
    return jointext(parts, " || ")
"#);
        let tmp = tempfile::tempdir().unwrap();
        let snap_path = tmp.path().join("procrefs.dmsnap");

        let mut vm = fixture.fresh_vm();
        vm.boot(&[]).unwrap();
        save_snapshot(&mut vm, &snap_path, "procrefs.dme", fixture.fingerprint, Vec::new()).unwrap();

        let mut restored = fixture.fresh_vm();
        let summary = load_and_restore(&mut restored, &snap_path, &fixture.fingerprint, &[]).unwrap();
        assert!(summary.gc_verified);
        assert_eq!(
            crate::replay::compute_world_state_hash(&vm),
            crate::replay::compute_world_state_hash(&restored)
        );

        let mut fa = crate::interp::Frame::new(Value::Null, Value::Null);
        let mut fb = crate::interp::Frame::new(Value::Null, Value::Null);
        let a = vm.call_global_pub(&mut fa, "verify_procrefs", Vec::new()).unwrap();
        let b = restored.call_global_pub(&mut fb, "verify_procrefs", Vec::new()).unwrap();
        assert_eq!(vm.flat(&a), restored.flat(&b));
        assert_eq!(
            restored.flat(&b).as_ref(),
            "/datum/redef/proc/g|/datum/redef/g|0|r1|r2(r1) || /datum/a/b2/f|/datum/a/b2/f|0|b1:1|b2(b1:1) || /proc/gp|/gp|0|gp1|gp2 || decl|ov|first|last|gdecl|gov || 1|1|1|0"
        );
    }

    #[test]
    fn snapshot_round_trip_restores_gags_configs_and_renders_uncached_colors() {
        use crate::gags::{Gags, TEST_CONFIG};
        use crate::icons::{self, Blend};

        let fixture = SnapFixture::build(r#"
/world
    maxx = 4
    maxy = 4
    maxz = 1
/var/global/ready = 0
/world/New()
    ..()
    ready = 1
"#);
        let tmp = tempfile::tempdir().unwrap();
        let snap_path = tmp.path().join("gags_world.dmsnap");
        let cache_dir = tmp.path().join("gags-cache");
        let src_icon = tmp.path().join("base.dmi");
        crate::gags::write_test_icon(&src_icon);
        let base_loaded = icons::load(src_icon.to_str().unwrap()).unwrap();

        let child_cfg = format!("{}/child_cfg", tmp.path().display());
        let parent_cfg = format!("{}/parent_cfg", tmp.path().display());
        let parent_json = serde_json::json!({
            "ref_painted": [{
                "type": "reference",
                "reference_type": child_cfg,
                "icon_state": "painted",
                "blend_mode": "overlay",
            }]
        })
        .to_string();

        // 1. Cold boot VM, register child + parent GAGS configs, and save `.dmsnap`.
        let mut vm = fixture.fresh_vm();
        vm.ext.gags.cache_dir = Some(cache_dir.clone().into());
        vm.boot(&[]).unwrap();
        assert_eq!(
            vm.ext.gags.load_config(&child_cfg, TEST_CONFIG, src_icon.to_str().unwrap()),
            "OK"
        );
        assert_eq!(
            vm.ext.gags.load_config(&parent_cfg, &parent_json, src_icon.to_str().unwrap()),
            "OK"
        );
        let pre_out = tmp.path().join("pre.dmi");
        assert_eq!(
            vm.ext.gags.render_to_dmi(&parent_cfg, "#6080a0", pre_out.to_str().unwrap()),
            "OK"
        );

        save_snapshot(&mut vm, &snap_path, "gags.dme", fixture.fingerprint, Vec::new()).unwrap();
        let inspected: serde_json::Value =
            serde_json::from_str(&inspect_file_json(&snap_path).unwrap()).unwrap();
        assert_eq!(inspected["gags_configs_saved"], true);

        // 2. Evict from iconforge cache, forget from CONFIGS, AND delete the original source DMI!
        vm.ext.gags.evict_and_forget_for_test(&child_cfg);
        vm.ext.gags.evict_and_forget_for_test(&parent_cfg);
        std::fs::remove_file(&src_icon).unwrap();
        assert_eq!(Gags::recipe_resident_for_test(&child_cfg), None);
        assert_eq!(Gags::recipe_resident_for_test(&parent_cfg), None);

        // 3. Restore `.dmsnap` into a fresh VM; configs must come back parked (`accessed == None`).
        let mut restored = fixture.fresh_vm();
        restored.ext.gags.cache_dir = Some(cache_dir.into());
        let summary = load_and_restore(&mut restored, &snap_path, &fixture.fingerprint, &[]).unwrap();
        assert!(summary.gc_verified);
        assert_eq!(Gags::recipe_resident_for_test(&child_cfg), Some(false));
        assert_eq!(Gags::recipe_resident_for_test(&parent_cfg), Some(false));

        // 4. Render a BRAND-NEW uncached color pair -> must activate on demand & produce valid DMI!
        let uncached_out = tmp.path().join("post_uncached.dmi");
        assert_eq!(
            restored
                .ext
                .gags
                .render_to_dmi(&parent_cfg, "#30b050", uncached_out.to_str().unwrap()),
            "OK"
        );
        let rendered = icons::load(uncached_out.to_str().unwrap()).unwrap();
        let expected = icons::blend_color(
            base_loaded.state("white").unwrap().at(0, 0)[0],
            icons::parse_color("#30b050").unwrap(),
            Blend::from_name("multiply").unwrap(),
        );
        assert_eq!(rendered.state("ref_painted").unwrap().at(0, 0)[0], expected);
    }

    #[test]
    fn snapshot_restore_preserves_visual_tracking_and_mirror_stays_quiet() {
        let code = format!(
            "{RICH_HEAP_WORLD_DM}\n/var/global/image/marker_img\n/proc/setup_marker_img()\n    marker_img = image('equipment.dmi', icon_state = \"badge\")\n/obj/crate/icon = 'equipment.dmi'\n/obj/crate/icon_state = \"body\"\n/turf/icon = 'equipment.dmi'\n/turf/icon_state = \"floor\"\n/mob/Login()\n    ..()\n    loc = locate(3, 4, 1)\n"
        );
        let fixture = SnapFixture::build_with_setup(&code, |dir| {
            std::fs::write(
                dir.join("equipment.dmi"),
                include_bytes!("../../tests/native/equipment.dmi"),
            )
            .unwrap();
        });

        let mut vm = fixture.fresh_vm();
        vm.boot(&[]).unwrap();
        let mut frame = crate::interp::Frame::new(Value::Null, Value::Null);
        vm.call_global_pub(&mut frame, "setup_marker_img", Vec::new()).unwrap();

        let snap_path = fixture._dir.path().join("visual_track.dmsnap");
        save_snapshot(&mut vm, &snap_path, "visual.dme", fixture.fingerprint, Vec::new()).unwrap();

        let mut restored = fixture.fresh_vm();
        restored.ext.native_resources = Some(
            crate::byond_resources::Resources::load(
                fixture._dir.path(),
                vec!["equipment.dmi".into()],
                &fixture._dir.path().join("visual.rsc"),
                false,
            )
            .unwrap()
            .into(),
        );
        let summary = load_and_restore(&mut restored, &snap_path, &fixture.fingerprint, &[]).unwrap();
        assert!(summary.gc_verified);

        let mut atoms_checked = 0usize;
        let mut appearances_checked = 0usize;
        let mut images_checked = 0usize;
        let mut plain_datums_checked = 0usize;
        for idx in 1..restored.objs.len() {
            let Some(obj) = restored.objs.get(idx) else { continue };
            let should_track = obj.kind.is_atom()
                || obj.kind == Kind::Appearance
                || restored.has_type_flag(obj.ty, crate::interp::tflags::IMAGE);
            assert_eq!(
                obj.vars.is_visual_tracked(),
                should_track,
                "slot {idx} ({:?} {}) rev & 1 mismatch",
                obj.kind,
                restored.type_path(obj.ty)
            );
            if obj.kind.is_atom() {
                atoms_checked += 1;
            } else if obj.kind == Kind::Appearance {
                appearances_checked += 1;
            } else if restored.has_type_flag(obj.ty, crate::interp::tflags::IMAGE) {
                images_checked += 1;
            } else if obj.kind == Kind::Datum {
                plain_datums_checked += 1;
            }
        }
        assert!(atoms_checked > 0);
        assert!(appearances_checked > 0);
        assert!(images_checked > 0);
        assert!(plain_datums_checked > 0);

        // Connect a native client and verify Mirror watches restored atoms via Changed (`Watch::Told`)
        // with zero polled fallback and zero look_again rescans on quiet ticks.
        let (tx, rx) = std::sync::mpsc::channel();
        let _client = restored.connect(
            &crate::net::Login {
                key: "restored_native".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_native_channel(tx),
        );
        let next_frames = |vm: &mut Vm| -> Vec<(u16, Vec<u8>)> {
            vm.send_views();
            rx.try_iter()
                .filter_map(|p| match p {
                    crate::net::WsPayload::Native(k, b) => Some((k, b)),
                    _ => None,
                })
                .collect()
        };
        let initial = next_frames(&mut restored);
        assert!(!initial.is_empty());
        assert_eq!(
            restored.caches.native_mirror.polled_len(),
            0,
            "restored atoms/overlays must register as Watch::Told, not Watch::Unknown/Polled"
        );
        let scans_after_first = restored.caches.native_mirror.look_again_count();

        let idle = next_frames(&mut restored);
        assert!(idle.is_empty(), "idle tick after snapshot restore must emit no frames");
        assert_eq!(
            restored.caches.native_mirror.look_again_count(),
            scans_after_first,
            "Mirror must stay completely quiet (0 look_again rescans) on restored atoms"
        );

        // Mutating a restored atom's appearance must still fire Changed and reach the client.
        let crate_id = *restored.tags.get("hero_crate").expect("hero_crate tag restored");
        restored
            .set_var(&Value::Ref(crate_id), "name", Value::str("titanium crate"))
            .unwrap();
        let mutated = next_frames(&mut restored);
        assert!(
            mutated.iter().any(|(k, _)| *k == 38),
            "mutated restored atom must emit T_APPEARANCE"
        );
        assert!(next_frames(&mut restored).is_empty());
    }
}
