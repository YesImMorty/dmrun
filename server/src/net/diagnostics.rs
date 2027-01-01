//! Native live heap diagnostics: reference-path scanner (`refscan`) and
//! owner-attributed heap profiler with live snapshot diffing (`memprofile`).
//!
//! Runs synchronously on the VM thread with read-only `&Vm` access — zero
//! unsafe memory scanning, cycle-safe, and strictly bounded so even large
//! production worlds complete rapidly without stalling the tick loop.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::mem::size_of;
use std::rc::Rc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use dm::ast::{Block, Statement, VarStatement};
use dm::objtree::NodeIndex;
use serde::{Deserialize, Serialize};

use crate::fast::{HashMap, HashSet};
use crate::generator::Gen;
use crate::interp::{sym, Frame, Kind, Obj, Place, PointerTarget, Sym, Vm};
use crate::value::{DmList, Key, ListCell, ListRef, ObjId, Value};

pub(crate) const DEFAULT_REFSCAN_MAX_DEPTH: usize = 6;
pub(crate) const MAX_REFSCAN_MAX_DEPTH: usize = 16;
pub(crate) const DEFAULT_REFSCAN_MAX_PATHS: usize = 64;
pub(crate) const MAX_REFSCAN_MAX_PATHS: usize = 512;

pub(crate) const DEFAULT_MEMPROFILE_TOP: usize = 30;
pub(crate) const MAX_MEMPROFILE_TOP: usize = 500;
pub(crate) const MAX_MEM_SNAPSHOTS: usize = 8;

const MAX_LIST_OWNER_DEPTH: usize = 4;
const RC_HEADER: usize = size_of::<[usize; 2]>();
const MAX_REV_EDGES_PER_NON_TARGET: usize = 1024;
const NO_EDGE: u32 = u32::MAX;

// ===========================================================================
// Shared helpers
// ===========================================================================

fn kind_name(kind: Kind) -> &'static str {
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

fn is_virtual_proxy_list(list: &DmList) -> bool {
    list.global_vars
        || list.args_of().is_some()
        || list.contents_of().is_some()
        || list.vis_locs_of().is_some()
        || list.vars_of().is_some()
        || list.savedir_of().is_some()
        || list.list_vars_of().is_some()
}

fn value_obj_id(v: &Value) -> Option<ObjId> {
    match v {
        Value::Ref(id) | Value::Icon(id) | Value::DeletedSrc(id) => Some(*id),
        _ => None,
    }
}

fn walk_var_statements(block: &'static Block, visit: &mut impl FnMut(&'static VarStatement)) {
    for stmt in block.iter() {
        walk_var_statement(&stmt.elem, visit);
    }
}

fn walk_var_statement(stmt: &'static Statement, visit: &mut impl FnMut(&'static VarStatement)) {
    match stmt {
        Statement::Var(v) => {
            if v.var_type.flags.is_static() {
                visit(v);
            }
        }
        Statement::Vars(vs) => {
            for v in vs {
                if v.var_type.flags.is_static() {
                    visit(v);
                }
            }
        }
        Statement::If { arms, else_arm } => {
            for (_, b) in arms {
                walk_var_statements(b, visit);
            }
            if let Some(b) = else_arm {
                walk_var_statements(b, visit);
            }
        }
        Statement::ForLoop { init, inc, block, .. } => {
            if let Some(init) = init {
                walk_var_statement(init, visit);
            }
            walk_var_statements(block, visit);
            if let Some(inc) = inc {
                walk_var_statement(inc, visit);
            }
        }
        Statement::While { block, .. }
        | Statement::DoWhile { block, .. }
        | Statement::ForInfinite { block }
        | Statement::Spawn { block, .. }
        | Statement::Label { block, .. }
        | Statement::Block(block) => walk_var_statements(block, visit),
        Statement::Switch { cases, default, .. } => {
            for (_, b) in cases.iter() {
                walk_var_statements(b, visit);
            }
            if let Some(b) = default {
                walk_var_statements(b, visit);
            }
        }
        Statement::TryCatch {
            try_block,
            catch_block,
            ..
        } => {
            walk_var_statements(try_block, visit);
            walk_var_statements(catch_block, visit);
        }
        Statement::ForList(f) => walk_var_statements(&f.block, visit),
        Statement::ForRange(f) => walk_var_statements(&f.block, visit),
        Statement::ForKeyValue(f) => walk_var_statements(&f.block, visit),
        _ => {}
    }
}

/// Lazily build a lookup map from `vm.proc_statics` keys to human-readable
/// `<type>/<proc>::<var>` labels using compiled `CProc::static_vars`, active
/// frame static bindings, and any unpruned AST nodes in `vm.tree`.
fn build_proc_static_names(vm: &Vm) -> HashMap<usize, String> {
    let mut names: HashMap<usize, String> = HashMap::default();
    if vm.proc_statics.is_empty() {
        return names;
    }
    for entry in &vm.proc_entries {
        if let Some(cproc) = &entry.compiled {
            let prefix = vm.type_path(cproc.ty).trim_end_matches('/');
            for sv in cproc.static_vars.iter() {
                names.entry(sv.key).or_insert_with(|| {
                    format!("{prefix}/{}::{}", cproc.pname, vm.sym_str(sv.sym))
                });
            }
        }
    }
    for cproc in vm.compiled_procs.values().flatten() {
        let prefix = vm.type_path(cproc.ty).trim_end_matches('/');
        for sv in cproc.static_vars.iter() {
            names.entry(sv.key).or_insert_with(|| {
                format!("{prefix}/{}::{}", cproc.pname, vm.sym_str(sv.sym))
            });
        }
    }
    for live in &vm.frame_stack {
        // SAFETY: Registered frames remain at stable addresses until unregistered.
        let frame = unsafe { &*live.ptr };
        if let Some(cold) = frame.cold() {
            let proc_lbl = format_frame_proc(vm, frame);
            for (&sym, &key) in &cold.statics {
                names
                    .entry(key)
                    .or_insert_with(|| format!("{proc_lbl}::{}", vm.sym_str(sym)));
            }
        }
    }
    if names.len() < vm.proc_statics.len() {
        for ty in vm.tree.iter_types() {
            let prefix = vm.type_path(ty.index()).trim_end_matches('/');
            for (pname, p) in &ty.get().procs {
                for def in &p.value {
                    if let Some(code) = &def.code {
                        walk_var_statements(code, &mut |v| {
                            let key = v as *const VarStatement as usize;
                            if vm.proc_statics.contains_key(&key) {
                                names
                                    .entry(key)
                                    .or_insert_with(|| format!("{prefix}/{pname}::{}", v.name));
                            }
                        });
                    }
                }
            }
        }
    }
    names
}

fn format_frame_proc(vm: &Vm, frame: &Frame) -> String {
    if let Some((ty, _, pname)) = frame.proc {
        let prefix = vm.type_path(ty).trim_end_matches('/');
        if prefix.is_empty() {
            format!("/proc/{pname}")
        } else {
            format!("{prefix}/{pname}")
        }
    } else if let Some(cproc) = &frame.cproc {
        let prefix = vm.type_path(cproc.ty).trim_end_matches('/');
        if prefix.is_empty() {
            format!("/proc/{}", cproc.pname)
        } else {
            format!("{prefix}/{}", cproc.pname)
        }
    } else {
        "<proc>".to_owned()
    }
}

fn format_obj_label(vm: &Vm, id: ObjId) -> String {
    match vm.obj(id) {
        Some(o) => format!("{}#{}", vm.type_path(o.ty), id.0),
        None => format!("#{} (deleted)", id.0),
    }
}

fn format_assoc_key_value(vm: &Vm, val: &Value) -> String {
    match val {
        Value::Null => "null".to_owned(),
        Value::Num(n) => {
            if n.is_finite() && n.fract() == 0.0 && n.abs() < 16_777_216.0 {
                format!("{}", *n as i64)
            } else {
                format!("{n}")
            }
        }
        Value::Text(t) => format!("{:?}", t.flat().as_ref()),
        Value::Ref(id) | Value::DeletedSrc(id) => format_obj_label(vm, *id),
        Value::Icon(id) => format!("icon#{}", id.0),
        Value::Path(ni) => vm.type_path(*ni).to_owned(),
        Value::Resource(r) => format!("'{}'", r.as_ref().replace('\\', "/")),
        Value::List(_) => "list".to_owned(),
        Value::ProcRef(p) => match p.ty {
            Some(ty) => format!("{}/proc/{}", vm.type_path(ty).trim_end_matches('/'), p.name),
            None => format!("/proc/{}", p.name),
        },
        Value::WorldLog => "world.log".to_owned(),
        Value::Global => "global".to_owned(),
        Value::Pointer(_) => "pointer".to_owned(),
        Value::External(ext) => format!("ext({}:{})", ext.0, ext.1),
        Value::LazyEmptyList | Value::EmptyListInitializer(_) => "list()".to_owned(),
        Value::ListTemplate(_) => "list_template".to_owned(),
        Value::GlobalInitializer(id) => format!("global_init#{id}"),
    }
}

fn format_assoc_key_raw(vm: &Vm, key: &Key) -> String {
    match key {
        Key::Null => "null".to_owned(),
        Key::Num(bits) => {
            let n = f32::from_bits(*bits);
            if n.is_finite() && n.fract() == 0.0 && n.abs() < 16_777_216.0 {
                format!("{}", n as i64)
            } else {
                format!("{n}")
            }
        }
        Key::Text(t) => format!("{:?}", t.as_str()),
        Key::Ref(id) | Key::DeletedSrc(id) => format_obj_label(vm, *id),
        Key::Icon(id) => format!("icon#{}", id.0),
        Key::Path(idx) => {
            let ni = NodeIndex::new(*idx);
            if *idx < vm.total_type_count() {
                vm.type_path(ni).to_owned()
            } else {
                format!("path#{idx}")
            }
        }
        Key::Res(r) => format!("'{}'", r.as_ref().replace('\\', "/")),
        Key::List(_) => "list".to_owned(),
        Key::Proc(p) => match p.ty {
            Some(ty) => format!("{}/proc/{}", vm.type_path(ty).trim_end_matches('/'), p.name),
            None => format!("/proc/{}", p.name),
        },
        Key::External(_) => "external".to_owned(),
        Key::Log => "world.log".to_owned(),
        Key::Global => "global".to_owned(),
        Key::LazyEmptyList | Key::EmptyListInitializer(_) => "list()".to_owned(),
        Key::ListTemplate(_) => "list_template".to_owned(),
        Key::GlobalInitializer(id) => format!("global_init#{id}"),
    }
}

fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn fmt_bytes(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

// ===========================================================================
// 1. Live Reference-Path Scanner (`refscan`)
// ===========================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct RefPath {
    pub chain: Vec<String>,
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct RefScanReport {
    pub target_id: u32,
    pub alive: bool,
    pub type_path: Option<String>,
    pub kind: Option<String>,
    pub loc: Option<u32>,
    pub gc_refcount: Option<u32>,
    pub max_depth: usize,
    pub max_paths: usize,
    pub direct_holders_count: usize,
    pub truncated: bool,
    pub elapsed_ms: f64,
    pub paths: Vec<RefPath>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum GraphNode {
    Obj(ObjId),
    List(u32),
    Ptr(u32),
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum RevSource {
    // Terminal VM roots (no parent node)
    Global(Sym),
    Static(NodeIndex, Sym),
    ProcStatic(usize),
    FrameSrc(u32),
    FrameUsr(u32),
    FrameDot(u32),
    FrameLocal(u32, Sym),
    FrameArg(u32, u32),
    FrameAnim(u32),
    FrameArgsBacking(u32),
    SpawnSrc(u32),
    SpawnUsr(u32),
    SpawnDot(u32),
    SpawnLocal(u32, Sym),
    SpawnArg(u32, u32),
    SpawnAnim(u32),
    SpawnArgsBacking(u32),
    WorldTag(u32),
    GcRoot(u8),

    // Non-terminal heap parents
    ObjVar(ObjId, Sym),
    ObjLoc(ObjId),
    ObjContents(ObjId),
    ObjVisContents(ObjId),
    ListIdx(u32, u32),
    ListAssocValItem(u32, u32),
    ListAssocValDetached(u32, u32),
    ListAssocKey(u32),
    PtrVar(u32, Sym),
    PtrListIdx(u32),
    PtrListLen(u32),
    PtrDeref(u32),
    PtrOverloadIdx(u32),
}

impl RevSource {
    fn parent_node(self) -> Option<GraphNode> {
        match self {
            Self::Global(_)
            | Self::Static(_, _)
            | Self::ProcStatic(_)
            | Self::FrameSrc(_)
            | Self::FrameUsr(_)
            | Self::FrameDot(_)
            | Self::FrameLocal(_, _)
            | Self::FrameArg(_, _)
            | Self::FrameAnim(_)
            | Self::FrameArgsBacking(_)
            | Self::SpawnSrc(_)
            | Self::SpawnUsr(_)
            | Self::SpawnDot(_)
            | Self::SpawnLocal(_, _)
            | Self::SpawnArg(_, _)
            | Self::SpawnAnim(_)
            | Self::SpawnArgsBacking(_)
            | Self::WorldTag(_)
            | Self::GcRoot(_) => None,
            Self::ObjVar(id, _)
            | Self::ObjLoc(id)
            | Self::ObjContents(id)
            | Self::ObjVisContents(id) => Some(GraphNode::Obj(id)),
            Self::ListIdx(lid, _)
            | Self::ListAssocValItem(lid, _)
            | Self::ListAssocValDetached(lid, _)
            | Self::ListAssocKey(lid) => Some(GraphNode::List(lid)),
            Self::PtrVar(pid, _)
            | Self::PtrListIdx(pid)
            | Self::PtrListLen(pid)
            | Self::PtrDeref(pid)
            | Self::PtrOverloadIdx(pid) => Some(GraphNode::Ptr(pid)),
        }
    }

    fn is_spatial_backedge(self) -> bool {
        matches!(self, Self::ObjLoc(_) | Self::ObjContents(_))
    }
}

struct RevEdgeEntry {
    source: RevSource,
    next: u32,
}

struct RevGraphBuilder<'a> {
    vm: &'a Vm,
    target: ObjId,
    direct_holders_count: usize,
    head: HashMap<GraphNode, (u32, u32)>, // node -> (head_edge_idx, count)
    edges: Vec<RevEdgeEntry>,
    lists: Vec<ListRef>,
    list_ids: HashMap<usize, u32>,
    pending_lists: Vec<u32>,
    ptrs: Vec<Rc<PointerTarget>>,
    ptr_ids: HashMap<usize, u32>,
    pending_ptrs: Vec<u32>,
    detached_keys: Vec<String>,
    tag_names: Vec<String>,
    spawn_labels: Vec<String>,
}

impl<'a> RevGraphBuilder<'a> {
    fn new(vm: &'a Vm, target: ObjId) -> Self {
        let est_nodes = vm.objs.live_count().min(262_144);
        Self {
            vm,
            target,
            direct_holders_count: 0,
            head: HashMap::with_capacity_and_hasher(est_nodes, Default::default()),
            edges: Vec::with_capacity(est_nodes.saturating_mul(2)),
            lists: Vec::new(),
            list_ids: HashMap::default(),
            pending_lists: Vec::new(),
            ptrs: Vec::new(),
            ptr_ids: HashMap::default(),
            pending_ptrs: Vec::new(),
            detached_keys: Vec::new(),
            tag_names: Vec::new(),
            spawn_labels: Vec::new(),
        }
    }

    #[inline]
    fn add_edge(&mut self, child: GraphNode, source: RevSource) {
        let is_target = child == GraphNode::Obj(self.target);
        if is_target {
            self.direct_holders_count += 1;
        }
        let entry = self.head.entry(child).or_insert((NO_EDGE, 0));
        if !is_target && entry.1 as usize >= MAX_REV_EDGES_PER_NON_TARGET {
            return;
        }
        let idx = self.edges.len() as u32;
        self.edges.push(RevEdgeEntry {
            source,
            next: entry.0,
        });
        entry.0 = idx;
        entry.1 += 1;
    }

    fn intern_list(&mut self, list: &ListRef) -> u32 {
        let addr = Rc::as_ptr(list) as usize;
        if let Some(&id) = self.list_ids.get(&addr) {
            return id;
        }
        let id = self.lists.len() as u32;
        self.lists.push(list.clone());
        self.list_ids.insert(addr, id);
        self.pending_lists.push(id);
        id
    }

    fn intern_ptr(&mut self, ptr: &Rc<PointerTarget>) -> u32 {
        let addr = Rc::as_ptr(ptr) as usize;
        if let Some(&id) = self.ptr_ids.get(&addr) {
            return id;
        }
        let id = self.ptrs.len() as u32;
        self.ptrs.push(ptr.clone());
        self.ptr_ids.insert(addr, id);
        self.pending_ptrs.push(id);
        id
    }

    fn visit_value(&mut self, source: RevSource, val: &Value) {
        match val {
            Value::Ref(id) | Value::Icon(id) | Value::DeletedSrc(id) => {
                self.add_edge(GraphNode::Obj(*id), source);
            }
            Value::List(list) => {
                if let Ok(borrowed) = list.try_borrow() {
                    if borrowed.args_of().is_some() {
                        return;
                    }
                    if let Some(owner) = borrowed
                        .contents_of()
                        .or_else(|| borrowed.vis_contents_of())
                        .or_else(|| borrowed.vis_locs_of())
                    {
                        self.add_edge(GraphNode::Obj(owner), source);
                        return;
                    }
                }
                let lid = self.intern_list(list);
                self.add_edge(GraphNode::List(lid), source);
            }
            Value::Pointer(ptr) => {
                let pid = self.intern_ptr(ptr);
                self.add_edge(GraphNode::Ptr(pid), source);
            }
            _ => {}
        }
    }

    fn visit_frame(&mut self, frame: &Frame, idx: u32, is_spawn: bool) {
        let src_ev = if is_spawn {
            RevSource::SpawnSrc(idx)
        } else {
            RevSource::FrameSrc(idx)
        };
        let usr_ev = if is_spawn {
            RevSource::SpawnUsr(idx)
        } else {
            RevSource::FrameUsr(idx)
        };
        let dot_ev = if is_spawn {
            RevSource::SpawnDot(idx)
        } else {
            RevSource::FrameDot(idx)
        };
        self.visit_value(src_ev, &frame.src);
        self.visit_value(usr_ev, &frame.usr);
        self.visit_value(dot_ev, &frame.dot);

        if let Some(cproc) = &frame.cproc {
            for (slot_idx, val) in frame.slot_locals.iter().enumerate() {
                if let Some(&sym) = cproc.slot_syms.get(slot_idx) {
                    let ev = if is_spawn {
                        RevSource::SpawnLocal(idx, sym)
                    } else {
                        RevSource::FrameLocal(idx, sym)
                    };
                    self.visit_value(ev, val);
                }
            }
        }
        if let Some(cold) = frame.cold() {
            for (&sym, val) in &cold.locals {
                let ev = if is_spawn {
                    RevSource::SpawnLocal(idx, sym)
                } else {
                    RevSource::FrameLocal(idx, sym)
                };
                self.visit_value(ev, val);
            }
            let anim_ev = if is_spawn {
                RevSource::SpawnAnim(idx)
            } else {
                RevSource::FrameAnim(idx)
            };
            self.visit_value(anim_ev, &cold.last_animation);
            if let Some(backing) = &cold.args_backing {
                let back_ev = if is_spawn {
                    RevSource::SpawnArgsBacking(idx)
                } else {
                    RevSource::FrameArgsBacking(idx)
                };
                self.visit_value(back_ev, &Value::List(backing.clone()));
            }
        }
        for (arg_i, val) in frame.args.iter().enumerate().skip(frame.arg_params) {
            let ev = if is_spawn {
                RevSource::SpawnArg(idx, (arg_i + 1) as u32)
            } else {
                RevSource::FrameArg(idx, (arg_i + 1) as u32)
            };
            self.visit_value(ev, val);
        }
    }

    fn visit_generator(&mut self, generator: &Gen) {
        let mut inner = generator;
        loop {
            inner = match inner {
                Gen::Base { a, b, .. } => {
                    self.visit_value(RevSource::GcRoot(7), a);
                    self.visit_value(RevSource::GcRoot(7), b);
                    break;
                }
                Gen::Turn(next, _) => next,
                Gen::Op(next, _, operand) => {
                    self.visit_value(RevSource::GcRoot(7), operand);
                    next
                }
            };
        }
    }

    fn scan_obj(&mut self, oid: ObjId, obj: &Obj) {
        for (&sym, val) in &obj.vars.own {
            self.visit_value(RevSource::ObjVar(oid, sym), val);
        }
        if let Some(loc_id) = obj.loc {
            self.add_edge(GraphNode::Obj(loc_id), RevSource::ObjLoc(oid));
        }
        if oid != self.vm.world {
            for cid in obj.contents.iter() {
                self.add_edge(GraphNode::Obj(cid), RevSource::ObjContents(oid));
            }
        }
    }

    fn drain_worklists(&mut self) {
        while !self.pending_lists.is_empty() || !self.pending_ptrs.is_empty() {
            while let Some(lid) = self.pending_lists.pop() {
                let list_rc = self.lists[lid as usize].clone();
                let Ok(list) = list_rc.try_borrow() else {
                    continue;
                };
                let mut seen_assoc_keys: HashSet<Key> = HashSet::default();
                let mut target_seen_as_assoc_key = false;

                for (i, item) in list.items.iter().enumerate() {
                    let assoc_val = list.assoc.get_value(item);
                    let is_target_assoc_key =
                        assoc_val.is_some() && value_obj_id(item) == Some(self.target);
                    if is_target_assoc_key {
                        target_seen_as_assoc_key = true;
                        self.add_edge(GraphNode::Obj(self.target), RevSource::ListAssocKey(lid));
                    } else {
                        self.visit_value(RevSource::ListIdx(lid, (i + 1) as u32), item);
                    }
                    if let Some(val) = assoc_val {
                        if list.assoc.len() > 0 {
                            seen_assoc_keys.insert(item.key());
                        }
                        self.visit_value(RevSource::ListAssocValItem(lid, i as u32), val);
                    }
                }

                // Cover any associative keys/values not mirrored in `items`.
                if list.assoc.len() > seen_assoc_keys.len() {
                    for (k, val) in list.assoc.stored_pairs() {
                        if seen_assoc_keys.contains(k) {
                            continue;
                        }
                        match k {
                            Key::Ref(id) | Key::Icon(id) | Key::DeletedSrc(id) => {
                                if *id == self.target {
                                    target_seen_as_assoc_key = true;
                                }
                                self.add_edge(GraphNode::Obj(*id), RevSource::ListAssocKey(lid));
                            }
                            _ => {}
                        }
                        if val.is_gc() || matches!(val, Value::DeletedSrc(_)) {
                            let key_idx = self.detached_keys.len() as u32;
                            self.detached_keys.push(format_assoc_key_raw(self.vm, k));
                            self.visit_value(RevSource::ListAssocValDetached(lid, key_idx), val);
                        }
                    }
                    // `AssocStorage::Membership` stores scalar values and object/path keys;
                    // check O(1) membership for `target` in case it is detached from `items`.
                    if !target_seen_as_assoc_key
                        && list.assoc.contains_key(&Key::Ref(self.target))
                    {
                        self.add_edge(GraphNode::Obj(self.target), RevSource::ListAssocKey(lid));
                    }
                }
            }

            while let Some(pid) = self.pending_ptrs.pop() {
                let ptr_rc = self.ptrs[pid as usize].clone();
                match &ptr_rc.place {
                    Place::Var(target, sym) => {
                        self.visit_value(RevSource::PtrVar(pid, *sym), target);
                    }
                    Place::ListIdx(list, index) => {
                        self.visit_value(RevSource::PtrListIdx(pid), &Value::List(list.clone()));
                        self.visit_value(RevSource::PtrListIdx(pid), index);
                    }
                    Place::ListLen(list) => {
                        self.visit_value(RevSource::PtrListLen(pid), &Value::List(list.clone()));
                    }
                    Place::Deref(inner) => {
                        self.visit_value(RevSource::PtrDeref(pid), &Value::Pointer(inner.clone()));
                    }
                    Place::OverloadIdx(target, index) => {
                        self.visit_value(RevSource::PtrOverloadIdx(pid), target);
                        self.visit_value(RevSource::PtrOverloadIdx(pid), index);
                    }
                    _ => {}
                }
            }
        }
    }

    fn build(mut self) -> Self {
        let vm = self.vm;

        for (&sym, val) in &vm.globals {
            self.visit_value(RevSource::Global(sym), val);
        }
        for (&(ty, sym), val) in &vm.statics {
            self.visit_value(RevSource::Static(ty, sym), val);
        }
        for (&addr, val) in &vm.proc_statics {
            self.visit_value(RevSource::ProcStatic(addr), val);
        }

        for (i, live) in vm.frame_stack.iter().enumerate() {
            // SAFETY: Registered frames stay at stable addresses until unregistered.
            let frame = unsafe { &*live.ptr };
            self.visit_frame(frame, i as u32, false);
            if let Some(backing) = &live.args_backing {
                self.visit_value(
                    RevSource::FrameArgsBacking(i as u32),
                    &Value::List(backing.clone()),
                );
            }
        }

        for spawned in vm.spawns.iter().chain(vm.same_tick_spawns.iter()) {
            let sidx = self.spawn_labels.len() as u32;
            let proc_lbl = format_frame_proc(vm, &spawned.frame);
            self.spawn_labels.push(format!("SPAWN[{proc_lbl}#{}]", spawned.seq));
            self.visit_frame(&spawned.frame, sidx, true);
        }

        for (code, roots) in [(0u8, &vm.gc_roots), (1u8, &vm.active_roots)] {
            for val in roots.values.iter().chain(&roots.expression) {
                self.visit_value(RevSource::GcRoot(code), val);
            }
            for &id in &roots.ids {
                self.add_edge(GraphNode::Obj(id), RevSource::GcRoot(code));
            }
        }
        for roots in vm.gc_task_roots.values() {
            for val in roots.values.iter().chain(&roots.expression) {
                self.visit_value(RevSource::GcRoot(2), val);
            }
            for &id in &roots.ids {
                self.add_edge(GraphNode::Obj(id), RevSource::GcRoot(2));
            }
        }
        for (_, val) in &vm.prefab_overrides {
            self.visit_value(RevSource::GcRoot(3), val);
        }
        if let Some(dot) = &vm.suspend_dot {
            self.visit_value(RevSource::GcRoot(4), dot);
        }
        for (a, b, c) in vm.mouse_down.values() {
            self.visit_value(RevSource::GcRoot(5), a);
            self.visit_value(RevSource::GcRoot(5), b);
            self.visit_value(RevSource::GcRoot(5), c);
        }
        for walk in &vm.ext.walks {
            self.add_edge(GraphNode::Obj(walk.mover), RevSource::GcRoot(6));
            self.visit_value(RevSource::GcRoot(6), &walk.target);
        }
        for gen in vm.ext.generators.values() {
            self.visit_generator(gen);
        }
        for val in vm.ext.sf.read_values() {
            self.visit_value(RevSource::GcRoot(8), val);
        }
        for &id in vm.ext.sf.written_ids() {
            self.add_edge(GraphNode::Obj(id), RevSource::GcRoot(8));
        }
        vm.ext
            .byond_api
            .visit_roots(|val| self.visit_value(RevSource::GcRoot(9), val));
        if let Some(id) = vm.last_obstacle {
            self.add_edge(GraphNode::Obj(id), RevSource::GcRoot(10));
        }
        for (tag, &oid) in &vm.tags {
            let tid = self.tag_names.len() as u32;
            self.tag_names.push(tag.clone());
            self.add_edge(GraphNode::Obj(oid), RevSource::WorldTag(tid));
        }

        for (idx, obj) in vm.objs.iter_live() {
            self.scan_obj(ObjId(idx as u32), obj);
        }
        #[cfg(test)]
        for (&id, obj) in &vm.test_high_objs {
            self.scan_obj(id, obj);
        }

        for (&holder, vc_list) in &vm.vis_contents_lists {
            if vm.obj(holder).is_some() {
                if let Ok(vc) = vc_list.try_borrow() {
                    for item in &vc.items {
                        self.visit_value(RevSource::ObjVisContents(holder), item);
                    }
                }
            }
        }

        self.drain_worklists();

        // Also discover live cyclic / ref-tracked orphaned lists so dangling or
        // leaked references inside unowned list cycles are still reported.
        for weak in vm.gc_list_links.values() {
            if let Some(list) = weak.upgrade() {
                let addr = Rc::as_ptr(&list) as usize;
                if !self.list_ids.contains_key(&addr) {
                    let skip = list
                        .try_borrow()
                        .is_ok_and(|b| is_virtual_proxy_list(&b));
                    if !skip {
                        self.intern_list(&list);
                    }
                }
            }
        }
        for weak in vm.list_refs.borrow().lists().values() {
            if let Some(list) = weak.upgrade() {
                let addr = Rc::as_ptr(&list) as usize;
                if !self.list_ids.contains_key(&addr) {
                    let skip = list
                        .try_borrow()
                        .is_ok_and(|b| is_virtual_proxy_list(&b));
                    if !skip {
                        self.intern_list(&list);
                    }
                }
            }
        }
        self.drain_worklists();

        self
    }

    fn incoming_edges(&self, node: GraphNode) -> Vec<RevSource> {
        let Some(&(mut cursor, count)) = self.head.get(&node) else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(count as usize);
        while cursor != NO_EDGE {
            let entry = &self.edges[cursor as usize];
            out.push(entry.source);
            cursor = entry.next;
        }
        out.sort_unstable();
        out
    }

    fn format_source(
        &self,
        source: RevSource,
        proc_static_names: &mut Option<HashMap<usize, String>>,
    ) -> String {
        let vm = self.vm;
        match source {
            RevSource::Global(sym) => format!("GLOB.{}", vm.sym_str(sym)),
            RevSource::Static(ty, sym) => {
                format!("STATIC.{}::{}", vm.type_path(ty), vm.sym_str(sym))
            }
            RevSource::ProcStatic(addr) => {
                let map = proc_static_names.get_or_insert_with(|| build_proc_static_names(vm));
                match map.get(&addr) {
                    Some(lbl) => format!("STATIC.{lbl}"),
                    None => format!("STATIC.proc_static@0x{addr:x}"),
                }
            }
            RevSource::FrameSrc(i) => {
                let lbl = self.frame_label(i);
                format!("FRAME[{lbl}].src")
            }
            RevSource::FrameUsr(i) => {
                let lbl = self.frame_label(i);
                format!("FRAME[{lbl}].usr")
            }
            RevSource::FrameDot(i) => {
                let lbl = self.frame_label(i);
                format!("FRAME[{lbl}].dot")
            }
            RevSource::FrameLocal(i, sym) => {
                let lbl = self.frame_label(i);
                format!("FRAME[{lbl}].local::{}", vm.sym_str(sym))
            }
            RevSource::FrameArg(i, arg_idx) => {
                let lbl = self.frame_label(i);
                format!("FRAME[{lbl}].args[{arg_idx}]")
            }
            RevSource::FrameAnim(i) => {
                let lbl = self.frame_label(i);
                format!("FRAME[{lbl}].last_animation")
            }
            RevSource::FrameArgsBacking(i) => {
                let lbl = self.frame_label(i);
                format!("FRAME[{lbl}].args")
            }
            RevSource::SpawnSrc(i) => format!("{}.src", self.spawn_labels[i as usize]),
            RevSource::SpawnUsr(i) => format!("{}.usr", self.spawn_labels[i as usize]),
            RevSource::SpawnDot(i) => format!("{}.dot", self.spawn_labels[i as usize]),
            RevSource::SpawnLocal(i, sym) => {
                format!("{}.local::{}", self.spawn_labels[i as usize], vm.sym_str(sym))
            }
            RevSource::SpawnArg(i, arg_idx) => {
                format!("{}.args[{arg_idx}]", self.spawn_labels[i as usize])
            }
            RevSource::SpawnAnim(i) => {
                format!("{}.last_animation", self.spawn_labels[i as usize])
            }
            RevSource::SpawnArgsBacking(i) => format!("{}.args", self.spawn_labels[i as usize]),
            RevSource::WorldTag(tid) => format!("WORLD.tags[{:?}]", self.tag_names[tid as usize]),
            RevSource::GcRoot(code) => match code {
                0 => "VM_ROOT.gc_roots".to_owned(),
                1 => "VM_ROOT.active_roots".to_owned(),
                2 => "VM_ROOT.task_roots".to_owned(),
                3 => "VM_ROOT.prefab_overrides".to_owned(),
                4 => "VM_ROOT.suspend_dot".to_owned(),
                5 => "VM_ROOT.mouse_down".to_owned(),
                6 => "VM_ROOT.walks".to_owned(),
                7 => "VM_ROOT.generators".to_owned(),
                8 => "VM_ROOT.savefile".to_owned(),
                9 => "VM_ROOT.byond_api".to_owned(),
                10 => "VM_ROOT.last_obstacle".to_owned(),
                _ => "VM_ROOT".to_owned(),
            },
            RevSource::ObjVar(oid, sym) => {
                format!("{}::{}", format_obj_label(vm, oid), vm.sym_str(sym))
            }
            RevSource::ObjLoc(oid) => format!("{}.loc", format_obj_label(vm, oid)),
            RevSource::ObjContents(oid) => format!("{}.contents", format_obj_label(vm, oid)),
            RevSource::ObjVisContents(oid) => {
                format!("{}.vis_contents", format_obj_label(vm, oid))
            }
            RevSource::ListIdx(_, idx) => format!("[{idx}]"),
            RevSource::ListAssocValItem(lid, item_idx) => {
                let key_str = self.lists[lid as usize]
                    .try_borrow()
                    .ok()
                    .and_then(|l| {
                        l.items
                            .get(item_idx as usize)
                            .map(|k| format_assoc_key_value(vm, k))
                    })
                    .unwrap_or_else(|| format!("#{}", item_idx + 1));
                format!("assoc[{key_str}]")
            }
            RevSource::ListAssocValDetached(_, key_idx) => {
                format!("assoc[{}]", self.detached_keys[key_idx as usize])
            }
            RevSource::ListAssocKey(_) => "assoc_key".to_owned(),
            RevSource::PtrVar(_, sym) => format!("&(.{})", vm.sym_str(sym)),
            RevSource::PtrListIdx(_) => "&(list[])".to_owned(),
            RevSource::PtrListLen(_) => "&(list.len)".to_owned(),
            RevSource::PtrDeref(_) => "&(*ptr)".to_owned(),
            RevSource::PtrOverloadIdx(_) => "&(index[])".to_owned(),
        }
    }

    fn frame_label(&self, idx: u32) -> String {
        if let Some(live) = self.vm.frame_stack.get(idx as usize) {
            // SAFETY: Registered frames stay at stable addresses until unregistered.
            format_frame_proc(self.vm, unsafe { &*live.ptr })
        } else {
            format!("#{idx}")
        }
    }
}

struct BfsStep {
    node: GraphNode,
    edge: RevSource,
    child_step: u32,
    depth: usize,
}

fn path_contains_node(steps: &[BfsStep], target: ObjId, mut step_idx: u32, needle: GraphNode) -> bool {
    if needle == GraphNode::Obj(target) {
        return true;
    }
    while step_idx != NO_EDGE {
        let s = &steps[step_idx as usize];
        if s.node == needle {
            return true;
        }
        step_idx = s.child_step;
    }
    false
}

/// Scan the entire live VM heap and roots for reference paths pointing to
/// `target` (whether `target` is live or already deleted with dangling refs).
pub(crate) fn scan_references(
    vm: &Vm,
    target: ObjId,
    max_depth: usize,
    max_paths: usize,
) -> RefScanReport {
    let start = Instant::now();
    let max_depth = max_depth.clamp(1, MAX_REFSCAN_MAX_DEPTH);
    let max_paths = max_paths.clamp(1, MAX_REFSCAN_MAX_PATHS);

    let target_obj = vm.obj(target);
    let alive = target_obj.is_some();
    let type_path = target_obj.map(|o| vm.type_path(o.ty).to_owned());
    let kind = target_obj.map(|o| kind_name(o.kind).to_owned());
    let loc = target_obj.and_then(|o| o.loc.map(|l| l.0));
    let gc_refcount = vm.gc_counts.as_ref().map(|c| c.count(target));

    let graph = RevGraphBuilder::new(vm, target).build();
    let direct_holders_count = graph.direct_holders_count;
    let target_label = format_obj_label(vm, target);

    let mut proc_static_names: Option<HashMap<usize, String>> = None;
    let mut paths: Vec<RefPath> = Vec::new();
    let mut truncated = false;

    #[allow(clippy::too_many_arguments)]
    fn push_ref_chain(
        paths: &mut Vec<RefPath>,
        truncated: &mut bool,
        max_paths: usize,
        target_label: &str,
        prefix: Option<String>,
        steps: &[BfsStep],
        start_step: u32,
        graph: &RevGraphBuilder<'_>,
        proc_static_names: &mut Option<HashMap<usize, String>>,
    ) -> bool {
        if paths.len() >= max_paths {
            *truncated = true;
            return false;
        }
        let mut chain = Vec::new();
        if let Some(p) = prefix {
            chain.push(p);
        }
        let mut cur = start_step;
        while cur != NO_EDGE {
            let s = &steps[cur as usize];
            chain.push(graph.format_source(s.edge, proc_static_names));
            cur = s.child_step;
        }
        chain.push(target_label.to_owned());
        let path = chain.join(" -> ");
        paths.push(RefPath { chain, path });
        true
    }

    let mut steps: Vec<BfsStep> = Vec::new();
    let mut queue: VecDeque<u32> = VecDeque::new();
    let mut visited: HashSet<GraphNode> = HashSet::default();
    visited.insert(GraphNode::Obj(target));

    let max_bfs_steps = (max_paths.saturating_mul(64)).max(4096);

    // Depth 1: direct references to `target`.
    let direct_edges = graph.incoming_edges(GraphNode::Obj(target));
    for edge in direct_edges {
        if paths.len() >= max_paths {
            truncated = true;
            break;
        }
        match edge.parent_node() {
            None => {
                let root_lbl = graph.format_source(edge, &mut proc_static_names);
                push_ref_chain(
                    &mut paths,
                    &mut truncated,
                    max_paths,
                    &target_label,
                    Some(root_lbl),
                    &steps,
                    NO_EDGE,
                    &graph,
                    &mut proc_static_names,
                );
            }
            Some(parent_node) => {
                if parent_node == GraphNode::Obj(target) {
                    let edge_lbl = graph.format_source(edge, &mut proc_static_names);
                    push_ref_chain(
                        &mut paths,
                        &mut truncated,
                        max_paths,
                        &target_label,
                        Some(format!("(cycle) {edge_lbl}")),
                        &steps,
                        NO_EDGE,
                        &graph,
                        &mut proc_static_names,
                    );
                } else {
                    let step_idx = steps.len() as u32;
                    steps.push(BfsStep {
                        node: parent_node,
                        edge,
                        child_step: NO_EDGE,
                        depth: 1,
                    });
                    queue.push_back(step_idx);
                }
            }
        }
    }

    // Reverse BFS outward from direct holders toward VM roots.
    while let Some(step_idx) = queue.pop_front() {
        if paths.len() >= max_paths {
            truncated = true;
            break;
        }
        let cur_node = steps[step_idx as usize].node;
        let cur_depth = steps[step_idx as usize].depth;

        // Implicit GC-exempt world roots (`Turf`, `Area`, `World`, `Client`).
        let mut emitted_world_root = false;
        let mut skip_spatial = false;
        if let GraphNode::Obj(oid) = cur_node {
            if let Some(obj) = vm.obj(oid) {
                match obj.kind {
                    Kind::Turf => {
                        let (x, y, z) = obj.xyz;
                        let anchor = format!("WORLD.grid({x},{y},{z})");
                        if !push_ref_chain(
                            &mut paths,
                            &mut truncated,
                            max_paths,
                            &target_label,
                            Some(anchor),
                            &steps,
                            step_idx,
                            &graph,
                            &mut proc_static_names,
                        ) {
                            break;
                        }
                        emitted_world_root = true;
                        skip_spatial = true;
                    }
                    Kind::Area => {
                        if !push_ref_chain(
                            &mut paths,
                            &mut truncated,
                            max_paths,
                            &target_label,
                            Some("WORLD.areas".to_owned()),
                            &steps,
                            step_idx,
                            &graph,
                            &mut proc_static_names,
                        ) {
                            break;
                        }
                        emitted_world_root = true;
                        skip_spatial = true;
                    }
                    Kind::World => {
                        if !push_ref_chain(
                            &mut paths,
                            &mut truncated,
                            max_paths,
                            &target_label,
                            Some("WORLD".to_owned()),
                            &steps,
                            step_idx,
                            &graph,
                            &mut proc_static_names,
                        ) {
                            break;
                        }
                        continue;
                    }
                    Kind::Client => {
                        if !push_ref_chain(
                            &mut paths,
                            &mut truncated,
                            max_paths,
                            &target_label,
                            Some(format!("CLIENT#{}", oid.0)),
                            &steps,
                            step_idx,
                            &graph,
                            &mut proc_static_names,
                        ) {
                            break;
                        }
                        emitted_world_root = true;
                    }
                    _ => {}
                }
            }
        }

        let incoming: Vec<RevSource> = graph
            .incoming_edges(cur_node)
            .into_iter()
            .filter(|e| !(skip_spatial && e.is_spatial_backedge()))
            .collect();

        if incoming.is_empty() {
            if !emitted_world_root {
                let prefix = match cur_node {
                    GraphNode::List(_) => Some("<orphaned_list>".to_owned()),
                    GraphNode::Ptr(_) => Some("<orphaned_ptr>".to_owned()),
                    GraphNode::Obj(_) => None,
                };
                if !push_ref_chain(
                    &mut paths,
                    &mut truncated,
                    max_paths,
                    &target_label,
                    prefix,
                    &steps,
                    step_idx,
                    &graph,
                    &mut proc_static_names,
                ) {
                    break;
                }
            }
            continue;
        }

        if cur_depth >= max_depth {
            if !emitted_world_root {
                truncated = true;
                if !push_ref_chain(
                    &mut paths,
                    &mut truncated,
                    max_paths,
                    &target_label,
                    Some("...".to_owned()),
                    &steps,
                    step_idx,
                    &graph,
                    &mut proc_static_names,
                ) {
                    break;
                }
            }
            continue;
        }

        let mut emitted_any = emitted_world_root;
        let mut enqueued_any = false;
        let mut skipped_visited = false;
        let mut cycle_edge: Option<RevSource> = None;

        for parent_edge in incoming {
            if paths.len() >= max_paths {
                truncated = true;
                break;
            }
            match parent_edge.parent_node() {
                None => {
                    let root_lbl = graph.format_source(parent_edge, &mut proc_static_names);
                    if !push_ref_chain(
                        &mut paths,
                        &mut truncated,
                        max_paths,
                        &target_label,
                        Some(root_lbl),
                        &steps,
                        step_idx,
                        &graph,
                        &mut proc_static_names,
                    ) {
                        break;
                    }
                    emitted_any = true;
                }
                Some(parent_node) => {
                    if path_contains_node(&steps, target, step_idx, parent_node) {
                        if cycle_edge.is_none() {
                            cycle_edge = Some(parent_edge);
                        }
                        continue;
                    }
                    if !visited.insert(parent_node) {
                        skipped_visited = true;
                        continue;
                    }
                    if steps.len() >= max_bfs_steps {
                        truncated = true;
                        continue;
                    }
                    let next_idx = steps.len() as u32;
                    steps.push(BfsStep {
                        node: parent_node,
                        edge: parent_edge,
                        child_step: step_idx,
                        depth: cur_depth + 1,
                    });
                    queue.push_back(next_idx);
                    enqueued_any = true;
                }
            }
        }

        if !emitted_any && !enqueued_any && !skipped_visited {
            if let Some(cyc) = cycle_edge {
                let cyc_lbl = graph.format_source(cyc, &mut proc_static_names);
                let prefix = match cur_node {
                    GraphNode::List(_) => format!("(cycle) <orphaned_list> -> {cyc_lbl}"),
                    _ => format!("(cycle) {cyc_lbl}"),
                };
                if !push_ref_chain(
                    &mut paths,
                    &mut truncated,
                    max_paths,
                    &target_label,
                    Some(prefix),
                    &steps,
                    step_idx,
                    &graph,
                    &mut proc_static_names,
                ) {
                    break;
                }
            }
        }
    }

    paths.sort_by(|a, b| a.chain.len().cmp(&b.chain.len()).then_with(|| a.path.cmp(&b.path)));
    paths.dedup_by(|a, b| a.path == b.path);

    RefScanReport {
        target_id: target.0,
        alive,
        type_path,
        kind,
        loc,
        gc_refcount,
        max_depth,
        max_paths,
        direct_holders_count,
        truncated,
        elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
        paths,
    }
}

// ===========================================================================
// 2. Owner-Attributed Heap Profiler & Live Snapshot Diffing (`memprofile`)
// ===========================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct TypeInstanceStats {
    pub type_path: String,
    pub count: usize,
    pub approx_bytes: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct OwnerListStats {
    pub owner_key: String,
    pub list_count: usize,
    pub instance_count: usize,
    pub total_elems: usize,
    pub approx_bytes: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct EmptyListWaste {
    pub owner_key: String,
    pub empty_list_count: usize,
    pub spilled_empty_count: usize,
    pub wasted_capacity: usize,
    pub wasted_bytes: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct VarRowStats {
    pub var_name: String,
    pub instance_count: usize,
    pub approx_bytes: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct MemProfileReport {
    pub top_n: usize,
    pub tick_count: u64,
    pub world_time: f32,
    pub elapsed_ms: f64,
    pub total_instances: usize,
    pub total_instance_bytes: usize,
    pub total_types: usize,
    pub total_lists: usize,
    pub total_list_elems: usize,
    pub total_list_bytes: usize,
    pub shared_lists: usize,
    pub shared_list_bytes: usize,
    pub orphaned_lists: usize,
    pub orphaned_list_bytes: usize,
    pub total_empty_lists: usize,
    pub total_empty_list_wasted_capacity: usize,
    pub total_empty_list_wasted_bytes: usize,
    pub total_var_rows: usize,
    pub total_var_row_bytes: usize,
    pub total_approx_bytes: usize,
    pub instances_by_type: Vec<TypeInstanceStats>,
    pub lists_by_owner: Vec<OwnerListStats>,
    pub empty_lists_with_waste: Vec<EmptyListWaste>,
    pub overridden_var_rows: Vec<VarRowStats>,
}

impl MemProfileReport {
    pub(crate) fn format_text(&self) -> String {
        let mut out = String::with_capacity(4096);
        let _ = writeln!(
            out,
            "=== DMRun Memory Profile (tick={}, world_time={:.1}, elapsed={:.2} ms, top={}) ===",
            self.tick_count, self.world_time, self.elapsed_ms, self.top_n
        );
        let _ = writeln!(
            out,
            "Summary: approx_total={} | instances={} ({}, {} types) | lists={} ({}, elems={}, shared={}, orphaned={}) | empty_lists={} (wasted_cap={}, wasted={}) | var_rows={} ({})",
            fmt_bytes(self.total_approx_bytes),
            self.total_instances,
            fmt_bytes(self.total_instance_bytes),
            self.total_types,
            self.total_lists,
            fmt_bytes(self.total_list_bytes),
            self.total_list_elems,
            self.shared_lists,
            self.orphaned_lists,
            self.total_empty_lists,
            self.total_empty_list_wasted_capacity,
            fmt_bytes(self.total_empty_list_wasted_bytes),
            self.total_var_rows,
            fmt_bytes(self.total_var_row_bytes),
        );

        let _ = writeln!(out, "\n--- Top Instances by Type ---");
        let _ = writeln!(out, "{:>12} {:>10}  {}", "BYTES", "COUNT", "TYPE");
        for row in &self.instances_by_type {
            let _ = writeln!(
                out,
                "{:>12} {:>10}  {}",
                fmt_bytes(row.approx_bytes),
                row.count,
                row.type_path
            );
        }

        let _ = writeln!(out, "\n--- Top Lists by Owner ---");
        let _ = writeln!(
            out,
            "{:>12} {:>9} {:>9} {:>10}  {}",
            "BYTES", "LISTS", "INSTANCES", "ELEMS", "OWNER"
        );
        for row in &self.lists_by_owner {
            let _ = writeln!(
                out,
                "{:>12} {:>9} {:>9} {:>10}  {}",
                fmt_bytes(row.approx_bytes),
                row.list_count,
                row.instance_count,
                row.total_elems,
                row.owner_key
            );
        }

        let _ = writeln!(out, "\n--- Empty Lists with Wasted Capacity ---");
        let _ = writeln!(
            out,
            "{:>12} {:>9} {:>8} {:>10}  {}",
            "WASTED", "EMPTY", "SPILLED", "CAPACITY", "OWNER"
        );
        for row in &self.empty_lists_with_waste {
            let _ = writeln!(
                out,
                "{:>12} {:>9} {:>8} {:>10}  {}",
                fmt_bytes(row.wasted_bytes),
                row.empty_list_count,
                row.spilled_empty_count,
                row.wasted_capacity,
                row.owner_key
            );
        }

        let _ = writeln!(out, "\n--- Top Overridden Var Rows ---");
        let _ = writeln!(out, "{:>12} {:>10}  {}", "BYTES", "INSTANCES", "VAR");
        for row in &self.overridden_var_rows {
            let _ = writeln!(
                out,
                "{:>12} {:>10}  {}",
                fmt_bytes(row.approx_bytes),
                row.instance_count,
                row.var_name
            );
        }
        out
    }
}

#[derive(Clone, Copy, Default)]
struct OwnerListAgg {
    list_count: usize,
    instance_count: usize,
    total_elems: usize,
    approx_bytes: usize,
}

#[derive(Clone, Copy, Default)]
struct EmptyListAgg {
    empty_list_count: usize,
    spilled_empty_count: usize,
    wasted_capacity: usize,
    wasted_bytes: usize,
}

#[derive(Clone)]
pub(crate) struct MemProfileSnapshot {
    pub id: u64,
    pub label: Option<String>,
    pub captured_at: Instant,
    pub captured_unix_ms: u64,
    pub tick_count: u64,
    pub world_time: f32,
    pub elapsed_ms: f64,
    pub total_instances: usize,
    pub total_instance_bytes: usize,
    pub total_lists: usize,
    pub total_list_elems: usize,
    pub total_list_bytes: usize,
    pub shared_lists: usize,
    pub shared_list_bytes: usize,
    pub orphaned_lists: usize,
    pub orphaned_list_bytes: usize,
    pub total_empty_lists: usize,
    pub total_empty_list_wasted_capacity: usize,
    pub total_empty_list_wasted_bytes: usize,
    pub total_var_rows: usize,
    pub total_var_row_bytes: usize,
    instances_by_type: HashMap<String, (usize, usize)>,
    lists_by_owner: HashMap<String, OwnerListAgg>,
    empty_lists_by_owner: HashMap<String, EmptyListAgg>,
    var_rows_by_name: HashMap<String, (usize, usize)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct MemProfileSnapshotSummary {
    pub snapshot_id: u64,
    pub label: Option<String>,
    pub captured_unix_ms: u64,
    pub stored_snapshots: usize,
    pub tick_count: u64,
    pub world_time: f32,
    pub elapsed_ms: f64,
    pub total_instances: usize,
    pub total_instance_bytes: usize,
    pub total_lists: usize,
    pub total_list_bytes: usize,
    pub shared_lists: usize,
    pub orphaned_lists: usize,
    pub total_empty_lists: usize,
    pub total_var_rows: usize,
    pub total_approx_bytes: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct TypeInstanceDelta {
    pub type_path: String,
    pub before_count: usize,
    pub after_count: usize,
    pub delta_count: i64,
    pub before_bytes: usize,
    pub after_bytes: usize,
    pub delta_bytes: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct OwnerListDelta {
    pub owner_key: String,
    pub before_lists: usize,
    pub after_lists: usize,
    pub delta_lists: i64,
    pub before_instances: usize,
    pub after_instances: usize,
    pub delta_instances: i64,
    pub before_elems: usize,
    pub after_elems: usize,
    pub delta_elems: i64,
    pub before_bytes: usize,
    pub after_bytes: usize,
    pub delta_bytes: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct VarRowDelta {
    pub var_name: String,
    pub before_instances: usize,
    pub after_instances: usize,
    pub delta_instances: i64,
    pub before_bytes: usize,
    pub after_bytes: usize,
    pub delta_bytes: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct MemProfileDiff {
    pub top_n: usize,
    pub from_snapshot_id: Option<u64>,
    pub from_label: Option<String>,
    pub to_snapshot_id: Option<u64>,
    pub to_label: Option<String>,
    pub elapsed_secs: f64,
    pub delta_ticks: i64,
    pub delta_total_instances: i64,
    pub delta_total_instance_bytes: i64,
    pub delta_total_lists: i64,
    pub delta_total_list_elems: i64,
    pub delta_total_list_bytes: i64,
    pub delta_total_bytes: i64,
    pub delta_total_var_rows: i64,
    pub delta_total_var_row_bytes: i64,
    pub delta_shared_lists: i64,
    pub delta_shared_list_bytes: i64,
    pub delta_orphaned_lists: i64,
    pub delta_orphaned_list_bytes: i64,
    pub delta_empty_lists: i64,
    pub delta_empty_list_wasted_bytes: i64,
    pub delta_instances_by_type: Vec<TypeInstanceDelta>,
    pub delta_lists_by_owner: Vec<OwnerListDelta>,
    pub delta_var_rows: Vec<VarRowDelta>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum RootHolder {
    Global(Sym),
    Static(NodeIndex, Sym),
    ProcStatic(usize),
    ObjField(ObjId, Sym),
}

enum ListAttr {
    Single {
        holder: RootHolder,
        owner_key_idx: u32,
    },
    Shared,
    Orphaned,
}

enum AttrWork {
    Single {
        addr: usize,
        holder: RootHolder,
        owner_key_idx: u32,
        depth: u8,
    },
    PropagateShared {
        addr: usize,
    },
    Orphan {
        addr: usize,
    },
}

struct ListProfiler {
    owner_keys: Vec<String>,
    owner_key_ids: HashMap<String, u32>,
    child_key_cache: HashMap<u32, u32>,
    list_cells: HashMap<usize, ListRef>,
    list_attr: HashMap<usize, ListAttr>,
    shared_holders: HashSet<RootHolder>,
    queue: VecDeque<AttrWork>,
    seen_ptrs_named: HashSet<usize>,
    seen_ptrs_orphan: HashSet<usize>,
}

impl ListProfiler {
    fn new() -> Self {
        Self {
            owner_keys: Vec::new(),
            owner_key_ids: HashMap::default(),
            child_key_cache: HashMap::default(),
            list_cells: HashMap::default(),
            list_attr: HashMap::default(),
            shared_holders: HashSet::default(),
            queue: VecDeque::new(),
            seen_ptrs_named: HashSet::default(),
            seen_ptrs_orphan: HashSet::default(),
        }
    }

    fn intern_key(&mut self, key: String) -> u32 {
        if let Some(&id) = self.owner_key_ids.get(&key) {
            return id;
        }
        let id = self.owner_keys.len() as u32;
        self.owner_key_ids.insert(key.clone(), id);
        self.owner_keys.push(key);
        id
    }

    fn child_key_idx(&mut self, parent_key_idx: u32, parent_depth: u8) -> u32 {
        if parent_depth as usize >= MAX_LIST_OWNER_DEPTH {
            return parent_key_idx;
        }
        if let Some(&cached) = self.child_key_cache.get(&parent_key_idx) {
            return cached;
        }
        let nested = format!("{}[]", self.owner_keys[parent_key_idx as usize]);
        let child_id = self.intern_key(nested);
        self.child_key_cache.insert(parent_key_idx, child_id);
        child_id
    }

    fn claim_named_list(
        &mut self,
        list: &ListRef,
        holder: RootHolder,
        owner_key_idx: u32,
        depth: u8,
    ) {
        if let Ok(borrowed) = list.try_borrow() {
            if is_virtual_proxy_list(&borrowed) {
                return;
            }
        }
        let addr = Rc::as_ptr(list) as usize;
        self.list_cells.entry(addr).or_insert_with(|| list.clone());
        match self.list_attr.get_mut(&addr) {
            None => {
                self.list_attr.insert(
                    addr,
                    ListAttr::Single {
                        holder,
                        owner_key_idx,
                    },
                );
                self.queue.push_back(AttrWork::Single {
                    addr,
                    holder,
                    owner_key_idx,
                    depth,
                });
            }
            Some(ListAttr::Single {
                holder: existing_holder,
                ..
            }) => {
                if *existing_holder != holder {
                    self.shared_holders.insert(*existing_holder);
                    self.shared_holders.insert(holder);
                    self.list_attr.insert(addr, ListAttr::Shared);
                    self.queue.push_back(AttrWork::PropagateShared { addr });
                }
            }
            Some(ListAttr::Shared) => {
                self.shared_holders.insert(holder);
            }
            Some(ListAttr::Orphaned) => {}
        }
    }

    fn claim_named_value(
        &mut self,
        val: &Value,
        holder: RootHolder,
        owner_key_idx: u32,
        depth: u8,
    ) {
        match val {
            Value::List(list) => self.claim_named_list(list, holder, owner_key_idx, depth),
            Value::Pointer(ptr) => {
                let paddr = Rc::as_ptr(ptr) as usize;
                if self.seen_ptrs_named.insert(paddr) {
                    self.claim_named_place(&ptr.place, holder, owner_key_idx, depth);
                }
            }
            _ => {}
        }
    }

    fn claim_named_place(
        &mut self,
        place: &Place,
        holder: RootHolder,
        owner_key_idx: u32,
        depth: u8,
    ) {
        match place {
            Place::ListIdx(list, idx) => {
                self.claim_named_list(list, holder, owner_key_idx, depth);
                self.claim_named_value(idx, holder, owner_key_idx, depth);
            }
            Place::ListLen(list) => self.claim_named_list(list, holder, owner_key_idx, depth),
            Place::Deref(inner) => {
                let paddr = Rc::as_ptr(inner) as usize;
                if self.seen_ptrs_named.insert(paddr) {
                    self.claim_named_place(&inner.place, holder, owner_key_idx, depth);
                }
            }
            Place::Var(target, _) => self.claim_named_value(target, holder, owner_key_idx, depth),
            Place::OverloadIdx(target, idx) => {
                self.claim_named_value(target, holder, owner_key_idx, depth);
                self.claim_named_value(idx, holder, owner_key_idx, depth);
            }
            _ => {}
        }
    }

    fn mark_shared_value(&mut self, val: &Value) {
        match val {
            Value::List(list) => {
                if let Ok(borrowed) = list.try_borrow() {
                    if is_virtual_proxy_list(&borrowed) {
                        return;
                    }
                }
                let addr = Rc::as_ptr(list) as usize;
                self.list_cells.entry(addr).or_insert_with(|| list.clone());
                let needs_prop = !matches!(self.list_attr.get(&addr), Some(ListAttr::Shared));
                if needs_prop {
                    self.list_attr.insert(addr, ListAttr::Shared);
                    self.queue.push_back(AttrWork::PropagateShared { addr });
                }
            }
            Value::Pointer(ptr) => match &ptr.place {
                Place::ListIdx(list, idx) => {
                    self.mark_shared_value(&Value::List(list.clone()));
                    self.mark_shared_value(idx);
                }
                Place::ListLen(list) => self.mark_shared_value(&Value::List(list.clone())),
                Place::Deref(inner) => {
                    let paddr = Rc::as_ptr(inner) as usize;
                    if self.seen_ptrs_named.insert(paddr) {
                        self.mark_shared_value(&Value::Pointer(inner.clone()));
                    }
                }
                Place::Var(target, _) => self.mark_shared_value(target),
                Place::OverloadIdx(target, idx) => {
                    self.mark_shared_value(target);
                    self.mark_shared_value(idx);
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn claim_orphan_list(&mut self, list: &ListRef) {
        let addr = Rc::as_ptr(list) as usize;
        if self.list_attr.contains_key(&addr) {
            return;
        }
        if let Ok(borrowed) = list.try_borrow() {
            if is_virtual_proxy_list(&borrowed) {
                return;
            }
        }
        self.list_cells.entry(addr).or_insert_with(|| list.clone());
        self.list_attr.insert(addr, ListAttr::Orphaned);
        self.queue.push_back(AttrWork::Orphan { addr });
    }

    fn claim_orphan_value(&mut self, val: &Value) {
        match val {
            Value::List(list) => self.claim_orphan_list(list),
            Value::Pointer(ptr) => {
                let paddr = Rc::as_ptr(ptr) as usize;
                if self.seen_ptrs_orphan.insert(paddr) {
                    self.claim_orphan_place(&ptr.place);
                }
            }
            _ => {}
        }
    }

    fn claim_orphan_place(&mut self, place: &Place) {
        match place {
            Place::ListIdx(list, idx) => {
                self.claim_orphan_list(list);
                self.claim_orphan_value(idx);
            }
            Place::ListLen(list) => self.claim_orphan_list(list),
            Place::Deref(inner) => {
                let paddr = Rc::as_ptr(inner) as usize;
                if self.seen_ptrs_orphan.insert(paddr) {
                    self.claim_orphan_place(&inner.place);
                }
            }
            Place::Var(target, _) => self.claim_orphan_value(target),
            Place::OverloadIdx(target, idx) => {
                self.claim_orphan_value(target);
                self.claim_orphan_value(idx);
            }
            _ => {}
        }
    }

    fn claim_orphan_frame(&mut self, frame: &Frame) {
        for val in frame
            .slot_locals
            .iter()
            .chain(&frame.args)
            .chain([&frame.src, &frame.usr, &frame.dot])
        {
            self.claim_orphan_value(val);
        }
        if let Some(cold) = frame.cold() {
            for val in cold.locals.values() {
                self.claim_orphan_value(val);
            }
            self.claim_orphan_value(&cold.last_animation);
            if let Some(backing) = &cold.args_backing {
                self.claim_orphan_list(backing);
            }
        }
    }

    fn claim_orphan_generator(&mut self, generator: &Gen) {
        let mut inner = generator;
        loop {
            inner = match inner {
                Gen::Base { a, b, .. } => {
                    self.claim_orphan_value(a);
                    self.claim_orphan_value(b);
                    break;
                }
                Gen::Turn(next, _) => next,
                Gen::Op(next, _, operand) => {
                    self.claim_orphan_value(operand);
                    next
                }
            };
        }
    }

    fn drain(&mut self) {
        while let Some(work) = self.queue.pop_front() {
            match work {
                AttrWork::Single {
                    addr,
                    holder,
                    owner_key_idx,
                    depth,
                } => {
                    // If this list already transitioned to `Shared`, skip stale `Single` work.
                    if matches!(self.list_attr.get(&addr), Some(ListAttr::Shared)) {
                        continue;
                    }
                    let Some(list_rc) = self.list_cells.get(&addr).cloned() else {
                        continue;
                    };
                    let Ok(list) = list_rc.try_borrow() else {
                        continue;
                    };
                    let child_depth = depth.saturating_add(1).min(MAX_LIST_OWNER_DEPTH as u8);
                    let child_key = self.child_key_idx(owner_key_idx, depth);
                    for item in &list.items {
                        if matches!(item, Value::List(_) | Value::Pointer(_)) {
                            self.claim_named_value(item, holder, child_key, child_depth);
                        }
                    }
                    for (_, val) in list.assoc.stored_pairs() {
                        if matches!(val, Value::List(_) | Value::Pointer(_)) {
                            self.claim_named_value(val, holder, child_key, child_depth);
                        }
                    }
                }
                AttrWork::PropagateShared { addr } => {
                    let Some(list_rc) = self.list_cells.get(&addr).cloned() else {
                        continue;
                    };
                    let Ok(list) = list_rc.try_borrow() else {
                        continue;
                    };
                    for item in &list.items {
                        if matches!(item, Value::List(_) | Value::Pointer(_)) {
                            self.mark_shared_value(item);
                        }
                    }
                    for (_, val) in list.assoc.stored_pairs() {
                        if matches!(val, Value::List(_) | Value::Pointer(_)) {
                            self.mark_shared_value(val);
                        }
                    }
                }
                AttrWork::Orphan { addr } => {
                    let Some(list_rc) = self.list_cells.get(&addr).cloned() else {
                        continue;
                    };
                    let Ok(list) = list_rc.try_borrow() else {
                        continue;
                    };
                    for item in &list.items {
                        if matches!(item, Value::List(_) | Value::Pointer(_)) {
                            self.claim_orphan_value(item);
                        }
                    }
                    for (_, val) in list.assoc.stored_pairs() {
                        if matches!(val, Value::List(_) | Value::Pointer(_)) {
                            self.claim_orphan_value(val);
                        }
                    }
                }
            }
        }
    }
}

impl MemProfileSnapshot {
    /// Capture a complete untruncated owner-attributed memory snapshot of `vm`.
    pub(crate) fn capture(vm: &Vm, label: Option<String>) -> Self {
        let start = Instant::now();
        let mut instances_by_type_id: HashMap<NodeIndex, (usize, usize)> = HashMap::default();
        let mut var_rows_by_sym: HashMap<Sym, usize> = HashMap::default();
        let mut total_instances = 0usize;
        let mut total_instance_bytes = 0usize;
        let mut total_var_rows = 0usize;

        let mut lp = ListProfiler::new();

        // 1. Named global, type-static, and proc-static roots.
        for (&sym, val) in &vm.globals {
            if matches!(val, Value::List(_) | Value::Pointer(_)) {
                let key_idx = lp.intern_key(format!("GLOB.{}", vm.sym_str(sym)));
                lp.claim_named_value(val, RootHolder::Global(sym), key_idx, 1);
            }
        }
        for (&(ty, sym), val) in &vm.statics {
            if matches!(val, Value::List(_) | Value::Pointer(_)) {
                let key_idx = lp.intern_key(format!(
                    "STATIC.{}::{}",
                    vm.type_path(ty),
                    vm.sym_str(sym)
                ));
                lp.claim_named_value(val, RootHolder::Static(ty, sym), key_idx, 1);
            }
        }
        let mut proc_static_names: Option<HashMap<usize, String>> = None;
        for (&addr, val) in &vm.proc_statics {
            if matches!(val, Value::List(_) | Value::Pointer(_)) {
                let names = proc_static_names.get_or_insert_with(|| build_proc_static_names(vm));
                let key = match names.get(&addr) {
                    Some(lbl) => format!("STATIC.{lbl}"),
                    None => format!("STATIC.proc_static@0x{addr:x}"),
                };
                let key_idx = lp.intern_key(key);
                lp.claim_named_value(val, RootHolder::ProcStatic(addr), key_idx, 1);
            }
        }

        // 2. Live objects: instance counts/bytes, overridden var rows, and field-owned lists.
        let mut field_key_cache: HashMap<(NodeIndex, Sym), u32> = HashMap::default();
        let mut visit_obj = |oid: ObjId, obj: &Obj| {
            total_instances += 1;
            let obj_bytes = size_of::<Obj>()
                + obj.vars.own.approx_heap_bytes()
                + obj.contents.approx_bytes();
            total_instance_bytes += obj_bytes;
            let t_entry = instances_by_type_id.entry(obj.ty).or_default();
            t_entry.0 += 1;
            t_entry.1 += obj_bytes;

            for (&sym, val) in &obj.vars.own {
                total_var_rows += 1;
                *var_rows_by_sym.entry(sym).or_default() += 1;
                if matches!(val, Value::List(_) | Value::Pointer(_)) {
                    let key_idx = *field_key_cache.entry((obj.ty, sym)).or_insert_with(|| {
                        lp.intern_key(format!("{}::{}", vm.type_path(obj.ty), vm.sym_str(sym)))
                    });
                    lp.claim_named_value(val, RootHolder::ObjField(oid, sym), key_idx, 1);
                }
            }
        };

        for (idx, obj) in vm.objs.iter_live() {
            visit_obj(ObjId(idx as u32), obj);
        }
        #[cfg(test)]
        for (&id, obj) in &vm.test_high_objs {
            visit_obj(id, obj);
        }

        for (&holder, vc_list) in &vm.vis_contents_lists {
            if let Some(obj) = vm.obj(holder) {
                let key_idx = *field_key_cache
                    .entry((obj.ty, sym::VIS_CONTENTS))
                    .or_insert_with(|| {
                        lp.intern_key(format!("{}::vis_contents", vm.type_path(obj.ty)))
                    });
                lp.claim_named_list(
                    vc_list,
                    RootHolder::ObjField(holder, sym::VIS_CONTENTS),
                    key_idx,
                    1,
                );
            }
        }

        // Propagate named ownership through nested lists & handle `<shared>` propagation.
        lp.drain();

        // 3. Discover `<orphaned>` lists (frames, spawns, GC roots, list_refs, cyclic gc_list_links).
        for weak in vm.gc_list_links.values() {
            if let Some(list) = weak.upgrade() {
                lp.claim_orphan_list(&list);
            }
        }
        for weak in vm.list_refs.borrow().lists().values() {
            if let Some(list) = weak.upgrade() {
                lp.claim_orphan_list(&list);
            }
        }
        for live in &vm.frame_stack {
            // SAFETY: Registered frames stay at stable addresses until unregistered.
            lp.claim_orphan_frame(unsafe { &*live.ptr });
            if let Some(backing) = &live.args_backing {
                lp.claim_orphan_list(backing);
            }
        }
        for spawned in vm.spawns.iter().chain(vm.same_tick_spawns.iter()) {
            lp.claim_orphan_frame(&spawned.frame);
        }
        for roots in [&vm.gc_roots, &vm.active_roots]
            .into_iter()
            .chain(vm.gc_task_roots.values())
        {
            for val in roots.values.iter().chain(&roots.expression) {
                lp.claim_orphan_value(val);
            }
        }
        for (_, val) in &vm.prefab_overrides {
            lp.claim_orphan_value(val);
        }
        if let Some(dot) = &vm.suspend_dot {
            lp.claim_orphan_value(dot);
        }
        if let Some(cache) = &vm.float_fields_cache {
            for val in cache {
                lp.claim_orphan_value(val);
            }
        }
        for (a, b, c) in vm.mouse_down.values() {
            lp.claim_orphan_value(a);
            lp.claim_orphan_value(b);
            lp.claim_orphan_value(c);
        }
        for walk in &vm.ext.walks {
            lp.claim_orphan_value(&walk.target);
        }
        for gen in vm.ext.generators.values() {
            lp.claim_orphan_generator(gen);
        }
        for val in vm.ext.sf.read_values() {
            lp.claim_orphan_value(val);
        }
        vm.ext
            .byond_api
            .visit_roots(|val| lp.claim_orphan_value(val));

        lp.drain();

        // 4. Aggregate list metrics by owner key and empty-list wasted capacity.
        let mut lists_by_owner: HashMap<String, OwnerListAgg> = HashMap::default();
        let mut owner_instances: HashMap<u32, HashSet<RootHolder>> = HashMap::default();
        let mut empty_lists_by_owner: HashMap<String, EmptyListAgg> = HashMap::default();
        let mut seen_assoc_tables: HashSet<usize> = HashSet::default();

        let mut total_lists = 0usize;
        let mut total_list_elems = 0usize;
        let mut total_list_bytes = 0usize;
        let mut shared_lists = 0usize;
        let mut shared_list_bytes = 0usize;
        let mut orphaned_lists = 0usize;
        let mut orphaned_list_bytes = 0usize;
        let mut total_empty_lists = 0usize;
        let mut total_empty_list_wasted_capacity = 0usize;
        let mut total_empty_list_wasted_bytes = 0usize;

        for (&addr, list_rc) in &lp.list_cells {
            let Ok(list) = list_rc.try_borrow() else {
                continue;
            };
            let assoc_bytes = match list.assoc.heap_identity() {
                Some(id) if seen_assoc_tables.insert(id) => list.assoc.approx_heap_bytes(),
                _ => 0,
            };
            let list_bytes = RC_HEADER + size_of::<ListCell>() + list.approx_heap_bytes() + assoc_bytes;
            let elems = list.items.len();

            total_lists += 1;
            total_list_elems += elems;
            total_list_bytes += list_bytes;

            let owner_key: &str = match lp.list_attr.get(&addr) {
                Some(ListAttr::Single {
                    holder,
                    owner_key_idx,
                }) => {
                    owner_instances
                        .entry(*owner_key_idx)
                        .or_default()
                        .insert(*holder);
                    lp.owner_keys[*owner_key_idx as usize].as_str()
                }
                Some(ListAttr::Shared) => {
                    shared_lists += 1;
                    shared_list_bytes += list_bytes;
                    "<shared>"
                }
                Some(ListAttr::Orphaned) | None => {
                    orphaned_lists += 1;
                    orphaned_list_bytes += list_bytes;
                    "<orphaned>"
                }
            };

            let agg = lists_by_owner.entry(owner_key.to_owned()).or_default();
            agg.list_count += 1;
            agg.total_elems += elems;
            agg.approx_bytes += list_bytes;

            if list.items.is_empty() {
                let wasted_cap = list.items.capacity();
                total_empty_lists += 1;
                total_empty_list_wasted_capacity += wasted_cap;
                total_empty_list_wasted_bytes += list_bytes;
                let e_agg = empty_lists_by_owner
                    .entry(owner_key.to_owned())
                    .or_default();
                e_agg.empty_list_count += 1;
                e_agg.spilled_empty_count += usize::from(list.items.spilled());
                e_agg.wasted_capacity += wasted_cap;
                e_agg.wasted_bytes += list_bytes;
            }
        }

        // Fill distinct owner instance counts.
        for (key_idx, holders) in owner_instances {
            if let Some(agg) = lists_by_owner.get_mut(&lp.owner_keys[key_idx as usize]) {
                agg.instance_count = holders.len();
            }
        }
        if let Some(shared_agg) = lists_by_owner.get_mut("<shared>") {
            shared_agg.instance_count = lp.shared_holders.len();
        }

        // Materialize type-path and var-name string maps.
        let mut instances_by_type: HashMap<String, (usize, usize)> =
            HashMap::with_capacity_and_hasher(instances_by_type_id.len(), Default::default());
        for (ty, (count, bytes)) in instances_by_type_id {
            let entry = instances_by_type
                .entry(vm.type_path(ty).to_owned())
                .or_default();
            entry.0 += count;
            entry.1 += bytes;
        }

        let mut var_rows_by_name: HashMap<String, (usize, usize)> =
            HashMap::with_capacity_and_hasher(var_rows_by_sym.len(), Default::default());
        let mut total_var_row_bytes = 0usize;
        for (sym, count) in var_rows_by_sym {
            let bytes = count.saturating_mul(size_of::<Value>());
            total_var_row_bytes += bytes;
            var_rows_by_name.insert(vm.sym_str(sym).to_owned(), (count, bytes));
        }

        Self {
            id: 0,
            label,
            captured_at: start,
            captured_unix_ms: unix_now_ms(),
            tick_count: vm.tick_count,
            world_time: vm.time,
            elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
            total_instances,
            total_instance_bytes,
            total_lists,
            total_list_elems,
            total_list_bytes,
            shared_lists,
            shared_list_bytes,
            orphaned_lists,
            orphaned_list_bytes,
            total_empty_lists,
            total_empty_list_wasted_capacity,
            total_empty_list_wasted_bytes,
            total_var_rows,
            total_var_row_bytes,
            instances_by_type,
            lists_by_owner,
            empty_lists_by_owner,
            var_rows_by_name,
        }
    }

    pub(crate) fn total_approx_bytes(&self) -> usize {
        self.total_instance_bytes
            .saturating_add(self.total_list_bytes)
    }

    pub(crate) fn summary(&self, stored_snapshots: usize) -> MemProfileSnapshotSummary {
        MemProfileSnapshotSummary {
            snapshot_id: self.id,
            label: self.label.clone(),
            captured_unix_ms: self.captured_unix_ms,
            stored_snapshots,
            tick_count: self.tick_count,
            world_time: self.world_time,
            elapsed_ms: self.elapsed_ms,
            total_instances: self.total_instances,
            total_instance_bytes: self.total_instance_bytes,
            total_lists: self.total_lists,
            total_list_bytes: self.total_list_bytes,
            shared_lists: self.shared_lists,
            orphaned_lists: self.orphaned_lists,
            total_empty_lists: self.total_empty_lists,
            total_var_rows: self.total_var_rows,
            total_approx_bytes: self.total_approx_bytes(),
        }
    }

    pub(crate) fn to_report(&self, top_n: usize) -> MemProfileReport {
        let top_n = top_n.clamp(1, MAX_MEMPROFILE_TOP);

        let mut instances_by_type: Vec<TypeInstanceStats> = self
            .instances_by_type
            .iter()
            .map(|(type_path, &(count, approx_bytes))| TypeInstanceStats {
                type_path: type_path.clone(),
                count,
                approx_bytes,
            })
            .collect();
        instances_by_type.sort_by(|a, b| {
            b.approx_bytes
                .cmp(&a.approx_bytes)
                .then_with(|| b.count.cmp(&a.count))
                .then_with(|| a.type_path.cmp(&b.type_path))
        });
        let total_types = instances_by_type.len();
        instances_by_type.truncate(top_n);

        let mut lists_by_owner: Vec<OwnerListStats> = self
            .lists_by_owner
            .iter()
            .map(|(owner_key, agg)| OwnerListStats {
                owner_key: owner_key.clone(),
                list_count: agg.list_count,
                instance_count: agg.instance_count,
                total_elems: agg.total_elems,
                approx_bytes: agg.approx_bytes,
            })
            .collect();
        lists_by_owner.sort_by(|a, b| {
            b.approx_bytes
                .cmp(&a.approx_bytes)
                .then_with(|| b.list_count.cmp(&a.list_count))
                .then_with(|| a.owner_key.cmp(&b.owner_key))
        });
        lists_by_owner.truncate(top_n);

        let mut empty_lists_with_waste: Vec<EmptyListWaste> = self
            .empty_lists_by_owner
            .iter()
            .map(|(owner_key, agg)| EmptyListWaste {
                owner_key: owner_key.clone(),
                empty_list_count: agg.empty_list_count,
                spilled_empty_count: agg.spilled_empty_count,
                wasted_capacity: agg.wasted_capacity,
                wasted_bytes: agg.wasted_bytes,
            })
            .collect();
        empty_lists_with_waste.sort_by(|a, b| {
            b.wasted_bytes
                .cmp(&a.wasted_bytes)
                .then_with(|| b.wasted_capacity.cmp(&a.wasted_capacity))
                .then_with(|| b.empty_list_count.cmp(&a.empty_list_count))
                .then_with(|| a.owner_key.cmp(&b.owner_key))
        });
        empty_lists_with_waste.truncate(top_n);

        let mut overridden_var_rows: Vec<VarRowStats> = self
            .var_rows_by_name
            .iter()
            .map(|(var_name, &(instance_count, approx_bytes))| VarRowStats {
                var_name: var_name.clone(),
                instance_count,
                approx_bytes,
            })
            .collect();
        overridden_var_rows.sort_by(|a, b| {
            b.approx_bytes
                .cmp(&a.approx_bytes)
                .then_with(|| b.instance_count.cmp(&a.instance_count))
                .then_with(|| a.var_name.cmp(&b.var_name))
        });
        overridden_var_rows.truncate(top_n);

        MemProfileReport {
            top_n,
            tick_count: self.tick_count,
            world_time: self.world_time,
            elapsed_ms: self.elapsed_ms,
            total_instances: self.total_instances,
            total_instance_bytes: self.total_instance_bytes,
            total_types,
            total_lists: self.total_lists,
            total_list_elems: self.total_list_elems,
            total_list_bytes: self.total_list_bytes,
            shared_lists: self.shared_lists,
            shared_list_bytes: self.shared_list_bytes,
            orphaned_lists: self.orphaned_lists,
            orphaned_list_bytes: self.orphaned_list_bytes,
            total_empty_lists: self.total_empty_lists,
            total_empty_list_wasted_capacity: self.total_empty_list_wasted_capacity,
            total_empty_list_wasted_bytes: self.total_empty_list_wasted_bytes,
            total_var_rows: self.total_var_rows,
            total_var_row_bytes: self.total_var_row_bytes,
            total_approx_bytes: self.total_approx_bytes(),
            instances_by_type,
            lists_by_owner,
            empty_lists_with_waste,
            overridden_var_rows,
        }
    }

    /// Compute signed heap deltas from `self` (`before`) to `after`.
    pub(crate) fn diff(&self, after: &MemProfileSnapshot, top_n: usize) -> MemProfileDiff {
        let top_n = top_n.clamp(1, MAX_MEMPROFILE_TOP);
        let sdiff = |a: usize, b: usize| b as i64 - a as i64;

        let mut type_keys: HashSet<&str> = HashSet::default();
        type_keys.extend(self.instances_by_type.keys().map(String::as_str));
        type_keys.extend(after.instances_by_type.keys().map(String::as_str));
        let mut delta_instances_by_type: Vec<TypeInstanceDelta> = type_keys
            .into_iter()
            .filter_map(|ty| {
                let (bc, bb) = self.instances_by_type.get(ty).copied().unwrap_or((0, 0));
                let (ac, ab) = after.instances_by_type.get(ty).copied().unwrap_or((0, 0));
                let dc = sdiff(bc, ac);
                let db = sdiff(bb, ab);
                (dc != 0 || db != 0).then(|| TypeInstanceDelta {
                    type_path: ty.to_owned(),
                    before_count: bc,
                    after_count: ac,
                    delta_count: dc,
                    before_bytes: bb,
                    after_bytes: ab,
                    delta_bytes: db,
                })
            })
            .collect();
        delta_instances_by_type.sort_by(|a, b| {
            b.delta_bytes
                .unsigned_abs()
                .cmp(&a.delta_bytes.unsigned_abs())
                .then_with(|| {
                    b.delta_count
                        .unsigned_abs()
                        .cmp(&a.delta_count.unsigned_abs())
                })
                .then_with(|| a.type_path.cmp(&b.type_path))
        });
        delta_instances_by_type.truncate(top_n);

        let mut owner_keys: HashSet<&str> = HashSet::default();
        owner_keys.extend(self.lists_by_owner.keys().map(String::as_str));
        owner_keys.extend(after.lists_by_owner.keys().map(String::as_str));
        let mut delta_lists_by_owner: Vec<OwnerListDelta> = owner_keys
            .into_iter()
            .filter_map(|owner| {
                let b = self.lists_by_owner.get(owner).copied().unwrap_or_default();
                let a = after.lists_by_owner.get(owner).copied().unwrap_or_default();
                let dl = sdiff(b.list_count, a.list_count);
                let di = sdiff(b.instance_count, a.instance_count);
                let de = sdiff(b.total_elems, a.total_elems);
                let db = sdiff(b.approx_bytes, a.approx_bytes);
                (dl != 0 || di != 0 || de != 0 || db != 0).then(|| OwnerListDelta {
                    owner_key: owner.to_owned(),
                    before_lists: b.list_count,
                    after_lists: a.list_count,
                    delta_lists: dl,
                    before_instances: b.instance_count,
                    after_instances: a.instance_count,
                    delta_instances: di,
                    before_elems: b.total_elems,
                    after_elems: a.total_elems,
                    delta_elems: de,
                    before_bytes: b.approx_bytes,
                    after_bytes: a.approx_bytes,
                    delta_bytes: db,
                })
            })
            .collect();
        delta_lists_by_owner.sort_by(|a, b| {
            b.delta_bytes
                .unsigned_abs()
                .cmp(&a.delta_bytes.unsigned_abs())
                .then_with(|| {
                    b.delta_lists
                        .unsigned_abs()
                        .cmp(&a.delta_lists.unsigned_abs())
                })
                .then_with(|| a.owner_key.cmp(&b.owner_key))
        });
        delta_lists_by_owner.truncate(top_n);

        let mut var_keys: HashSet<&str> = HashSet::default();
        var_keys.extend(self.var_rows_by_name.keys().map(String::as_str));
        var_keys.extend(after.var_rows_by_name.keys().map(String::as_str));
        let mut delta_var_rows: Vec<VarRowDelta> = var_keys
            .into_iter()
            .filter_map(|var_name| {
                let (bc, bb) = self.var_rows_by_name.get(var_name).copied().unwrap_or((0, 0));
                let (ac, ab) = after.var_rows_by_name.get(var_name).copied().unwrap_or((0, 0));
                let dc = sdiff(bc, ac);
                let db = sdiff(bb, ab);
                (dc != 0 || db != 0).then(|| VarRowDelta {
                    var_name: var_name.to_owned(),
                    before_instances: bc,
                    after_instances: ac,
                    delta_instances: dc,
                    before_bytes: bb,
                    after_bytes: ab,
                    delta_bytes: db,
                })
            })
            .collect();
        delta_var_rows.sort_by(|a, b| {
            b.delta_bytes
                .unsigned_abs()
                .cmp(&a.delta_bytes.unsigned_abs())
                .then_with(|| {
                    b.delta_instances
                        .unsigned_abs()
                        .cmp(&a.delta_instances.unsigned_abs())
                })
                .then_with(|| a.var_name.cmp(&b.var_name))
        });
        delta_var_rows.truncate(top_n);

        let delta_total_instance_bytes = sdiff(self.total_instance_bytes, after.total_instance_bytes);
        let delta_total_list_bytes = sdiff(self.total_list_bytes, after.total_list_bytes);

        MemProfileDiff {
            top_n,
            from_snapshot_id: (self.id != 0).then_some(self.id),
            from_label: self.label.clone(),
            to_snapshot_id: (after.id != 0).then_some(after.id),
            to_label: after.label.clone(),
            elapsed_secs: after
                .captured_at
                .saturating_duration_since(self.captured_at)
                .as_secs_f64(),
            delta_ticks: after.tick_count as i64 - self.tick_count as i64,
            delta_total_instances: sdiff(self.total_instances, after.total_instances),
            delta_total_instance_bytes,
            delta_total_lists: sdiff(self.total_lists, after.total_lists),
            delta_total_list_elems: sdiff(self.total_list_elems, after.total_list_elems),
            delta_total_list_bytes,
            delta_total_bytes: delta_total_instance_bytes + delta_total_list_bytes,
            delta_total_var_rows: sdiff(self.total_var_rows, after.total_var_rows),
            delta_total_var_row_bytes: sdiff(self.total_var_row_bytes, after.total_var_row_bytes),
            delta_shared_lists: sdiff(self.shared_lists, after.shared_lists),
            delta_shared_list_bytes: sdiff(self.shared_list_bytes, after.shared_list_bytes),
            delta_orphaned_lists: sdiff(self.orphaned_lists, after.orphaned_lists),
            delta_orphaned_list_bytes: sdiff(self.orphaned_list_bytes, after.orphaned_list_bytes),
            delta_empty_lists: sdiff(self.total_empty_lists, after.total_empty_lists),
            delta_empty_list_wasted_bytes: sdiff(
                self.total_empty_list_wasted_bytes,
                after.total_empty_list_wasted_bytes,
            ),
            delta_instances_by_type,
            delta_lists_by_owner,
            delta_var_rows,
        }
    }
}

/// Build an owner-attributed heap profile report truncated to `top_n` entries per table.
pub(crate) fn build_mem_profile(vm: &Vm, top_n: usize) -> MemProfileReport {
    MemProfileSnapshot::capture(vm, None).to_report(top_n)
}

/// Bounded ring buffer of live `MemProfileSnapshot`s owned by VM mapping state.
pub(crate) struct MemProfileStore {
    next_id: u64,
    ring: VecDeque<MemProfileSnapshot>,
}

impl Default for MemProfileStore {
    fn default() -> Self {
        Self {
            next_id: 1,
            ring: VecDeque::with_capacity(MAX_MEM_SNAPSHOTS),
        }
    }
}

impl MemProfileStore {
    pub(crate) fn push(&mut self, mut snapshot: MemProfileSnapshot) -> MemProfileSnapshotSummary {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        snapshot.id = id;
        if self.ring.len() >= MAX_MEM_SNAPSHOTS {
            self.ring.pop_front();
        }
        let summary = snapshot.summary(self.ring.len() + 1);
        self.ring.push_back(snapshot);
        summary
    }

    pub(crate) fn latest(&self) -> Option<&MemProfileSnapshot> {
        self.ring.back()
    }

    pub(crate) fn get_by_ref(&self, query: &str) -> Option<&MemProfileSnapshot> {
        if let Ok(id) = query.parse::<u64>() {
            if let Some(found) = self.ring.iter().find(|s| s.id == id) {
                return Some(found);
            }
        }
        self.ring
            .iter()
            .rev()
            .find(|s| s.label.as_deref() == Some(query))
    }

    pub(crate) fn previous_before(&self, snapshot_id: u64) -> Option<&MemProfileSnapshot> {
        let pos = self.ring.iter().position(|s| s.id == snapshot_id)?;
        (pos > 0).then(|| &self.ring[pos - 1])
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.ring.len()
    }
}

// ===========================================================================
// Tests
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn boot_vm_from_dm(dm_src: &str) -> Vm {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("diag_test.dme");
        std::fs::write(&dme, dm_src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();
        vm
    }

    fn global_obj_id(vm: &Vm, name: &str) -> ObjId {
        let sym = vm.sym_opt(name).expect("global symbol missing");
        vm.globals
            .get(&sym)
            .and_then(Value::as_ref)
            .expect("global does not hold an ObjId")
    }

    #[test]
    fn refscan_finds_globals_nested_lists_assoc_object_chains_cycles_and_dangling_refs() {
        const SRC: &str = r##"
/datum/item
    var/name = "cell"

/datum/box
    var/datum/item/item
    var/static/datum/item/static_ref

/datum/cycle_node
    var/datum/cycle_node/other

var/global/datum/item/direct_ref
var/global/list/holder_list
var/global/list/assoc_val_list
var/global/list/assoc_key_list
var/global/datum/item/dangling_ref
var/global/list/dangling_list
var/global/obj/holder_atom
var/global/obj/vis_child_atom
var/global/cycle_a_id = 0
var/global/deleted_id = 0

/proc/spawn_ref_holder(datum/item/T)
    spawn(100)
        var/keep = T
        world.log << keep

/world/New()
    ..()
    var/datum/item/T = new()
    direct_ref = T

    var/datum/box/B = new()
    B.item = T
    B.static_ref = T
    holder_list = list(B)

    assoc_val_list = list("slot_a" = list(T))
    assoc_key_list = list()
    assoc_key_list[T] = 99

    spawn_ref_holder(T)

    holder_atom = new /obj()
    vis_child_atom = new /obj()
    holder_atom.vis_contents += vis_child_atom

    // Unrooted 2-cycle (no global holds A or B, only each other).
    var/datum/cycle_node/A = new()
    var/datum/cycle_node/C = new()
    A.other = C
    C.other = A
    cycle_a_id = text2num(copytext(ref(A), 4, length(ref(A))), 16)

    // Object that gets deleted while dangling refs remain in globals/lists.
    var/datum/item/Dead = new()
    dangling_ref = Dead
    dangling_list = list(Dead)
    deleted_id = text2num(copytext(ref(Dead), 4, length(ref(Dead))), 16)
    del(Dead)
"##;

        let vm = boot_vm_from_dm(SRC);
        let target = global_obj_id(&vm, "direct_ref");

        let report = scan_references(&vm, target, 6, 64);
        assert!(report.alive);
        assert_eq!(report.target_id, target.0);
        assert_eq!(report.type_path.as_deref(), Some("/datum/item"));
        assert_eq!(report.kind.as_deref(), Some("datum"));
        assert!(report.direct_holders_count >= 5, "report={report:?}");
        assert!(!report.truncated);

        let all_paths: Vec<&str> = report.paths.iter().map(|p| p.path.as_str()).collect();
        assert!(
            all_paths
                .iter()
                .any(|p| p.starts_with("GLOB.direct_ref -> /datum/item#")),
            "expected direct global ref, got: {all_paths:?}"
        );
        assert!(
            all_paths.iter().any(|p| {
                p.starts_with("GLOB.holder_list -> [1] -> /datum/box#")
                    && p.contains("::item -> /datum/item#")
            }),
            "expected list -> box::item chain, got: {all_paths:?}"
        );
        assert!(
            all_paths
                .iter()
                .any(|p| p.starts_with("STATIC./datum/box::static_ref -> /datum/item#")),
            "expected type static ref, got: {all_paths:?}"
        );
        assert!(
            all_paths.iter().any(|p| {
                p.starts_with("GLOB.assoc_val_list -> assoc[\"slot_a\"] -> [1] -> /datum/item#")
            }),
            "expected nested assoc value chain, got: {all_paths:?}"
        );
        assert!(
            all_paths
                .iter()
                .any(|p| p.starts_with("GLOB.assoc_key_list -> assoc_key -> /datum/item#")),
            "expected assoc_key chain, got: {all_paths:?}"
        );
        assert!(
            all_paths
                .iter()
                .any(|p| p.contains("SPAWN[/proc/spawn_ref_holder#") && p.contains("-> /datum/item#")),
            "expected pending spawn ref, got: {all_paths:?}"
        );

        // Verify vis_contents reference reporting.
        let vis_child = global_obj_id(&vm, "vis_child_atom");
        let vis_report = scan_references(&vm, vis_child, 6, 64);
        assert!(
            vis_report
                .paths
                .iter()
                .any(|p| p.path.contains(".vis_contents -> /obj#")),
            "expected vis_contents path, got: {:?}",
            vis_report.paths
        );

        // Verify cycle termination on unrooted 2-cycle (A <-> C).
        let cycle_id = vm
            .objs
            .iter_live()
            .find(|(_, o)| vm.type_path(o.ty) == "/datum/cycle_node")
            .map(|(i, _)| ObjId(i as u32))
            .expect("cycle_node must survive GC due to cycle");
        let cyc_report = scan_references(&vm, cycle_id, 6, 64);
        assert!(cyc_report.alive);
        assert_eq!(cyc_report.direct_holders_count, 1);
        assert!(
            cyc_report
                .paths
                .iter()
                .any(|p| p.path.contains("(cycle)") && p.path.contains("::other")),
            "expected cycle path, got: {:?}",
            cyc_report.paths
        );

        // Verify dangling references to a deleted object.
        let sym_dead = vm.sym_opt("dangling_ref").unwrap();
        let dead_id = match vm.globals.get(&sym_dead) {
            Some(Value::Ref(id)) => *id,
            other => panic!("expected dangling Value::Ref in GLOB.dangling_ref, got {other:?}"),
        };
        assert!(vm.obj(dead_id).is_none(), "object must be deleted");
        let dead_report = scan_references(&vm, dead_id, 6, 64);
        assert!(!dead_report.alive);
        assert_eq!(dead_report.type_path, None);
        assert_eq!(dead_report.direct_holders_count, 2);
        let dead_paths: Vec<&str> = dead_report.paths.iter().map(|p| p.path.as_str()).collect();
        assert!(
            dead_paths
                .iter()
                .any(|p| p.starts_with("GLOB.dangling_ref -> #") && p.contains("(deleted)")),
            "expected dangling global ref, got: {dead_paths:?}"
        );
        assert!(
            dead_paths
                .iter()
                .any(|p| p.starts_with("GLOB.dangling_list -> [1] -> #") && p.contains("(deleted)")),
            "expected dangling list ref, got: {dead_paths:?}"
        );

        // Verify max_depth truncation reports `truncated = true`.
        let shallow = scan_references(&vm, target, 1, 64);
        assert!(shallow.truncated, "depth=1 should truncate deeper chains");

        // Verify max_paths truncation reports `truncated = true` while preserving true direct_holders_count.
        let capped = scan_references(&vm, target, 6, 1);
        assert!(capped.truncated, "max_paths=1 should truncate");
        assert_eq!(capped.paths.len(), 1);
        assert_eq!(capped.direct_holders_count, report.direct_holders_count);

        // Verify nonexistent ObjId returns clean empty report without panicking.
        let missing = scan_references(&vm, ObjId(999_999), 6, 64);
        assert!(!missing.alive);
        assert_eq!(missing.type_path, None);
        assert_eq!(missing.direct_holders_count, 0);
        assert!(missing.paths.is_empty());
        assert!(!missing.truncated);
    }

    #[test]
    fn refscan_tracks_loc_contents_proc_statics_and_pointers() {
        const SRC: &str = r##"
/turf/floor
/area/station
/world
    maxx = 3
    maxy = 3
    maxz = 1
    turf = /turf/floor
    area = /area/station

/obj/crate
/obj/gadget

var/global/obj/crate/g_crate
var/global/obj/gadget/g_gadget
var/global/g_ptr

/proc/stash_in_proc_static(val)
    var/static/cached_ref
    cached_ref = val

/world/New()
    ..()
    g_crate = new /obj/crate(locate(2, 2, 1))
    g_gadget = new /obj/gadget(g_crate)
    stash_in_proc_static(g_gadget)
    g_ptr = &g_crate.name
"##;

        let vm = boot_vm_from_dm(SRC);
        let crate_id = global_obj_id(&vm, "g_crate");
        let gadget_id = global_obj_id(&vm, "g_gadget");

        let gadget_report = scan_references(&vm, gadget_id, 6, 64);
        let gadget_paths: Vec<&str> = gadget_report
            .paths
            .iter()
            .map(|p| p.path.as_str())
            .collect();
        assert!(
            gadget_paths
                .iter()
                .any(|p| p.contains(".contents -> /obj/gadget#")),
            "expected crate.contents path, got: {gadget_paths:?}"
        );
        assert!(
            gadget_paths
                .iter()
                .any(|p| p.starts_with("STATIC.") && p.contains("cached_ref")),
            "expected proc static path, got: {gadget_paths:?}"
        );

        let crate_report = scan_references(&vm, crate_id, 6, 64);
        let crate_paths: Vec<&str> = crate_report
            .paths
            .iter()
            .map(|p| p.path.as_str())
            .collect();
        assert!(
            crate_paths
                .iter()
                .any(|p| p.contains(".loc -> /obj/crate#")),
            "expected gadget.loc path, got: {crate_paths:?}"
        );
        assert!(
            crate_paths
                .iter()
                .any(|p| p.starts_with("GLOB.g_ptr -> &(.name) -> /obj/crate#")),
            "expected pointer path, got: {crate_paths:?}"
        );
    }

    #[test]
    fn memprofile_tracks_nested_lists_up_to_depth_4_and_clamps_deeper_without_orphaning() {
        const SRC: &str = r##"
var/global/list/deep_tree

/world/New()
    ..()
    var/list/l5 = list(5)
    var/list/l4 = list(l5)
    var/list/l3 = list(l4)
    var/list/l2 = list(l3)
    deep_tree = list(l2)
"##;

        let vm = boot_vm_from_dm(SRC);
        let report = build_mem_profile(&vm, 50);
        let find_owner = |key: &str| report.lists_by_owner.iter().find(|r| r.owner_key == key);

        assert_eq!(find_owner("GLOB.deep_tree").unwrap().list_count, 1);
        assert_eq!(find_owner("GLOB.deep_tree[]").unwrap().list_count, 1);
        assert_eq!(find_owner("GLOB.deep_tree[][]").unwrap().list_count, 1);
        // Depth 4 (`l4`) and depth 5 (`l5`) both clamp to depth-4 key `GLOB.deep_tree[][][]`.
        assert_eq!(find_owner("GLOB.deep_tree[][][]").unwrap().list_count, 2);
        assert!(
            find_owner("GLOB.deep_tree[][][][]").is_none(),
            "nesting depth must cap at 4"
        );
        assert_eq!(
            report.orphaned_lists, 0,
            "deeply nested lists beyond depth 4 must NOT be misclassified as orphaned"
        );
    }

    #[test]
    fn memprofile_attributes_owners_shared_orphaned_empty_waste_var_rows_and_diffs() {
        const SRC: &str = r##"
/datum/widget
    var/list/my_list
    var/list/empty_wasted
    var/tag_num = 1
    var/custom_label = "default"

/datum/widget/New(n)
    ..()
    my_list = list(1, 2, 3, 4)
    empty_wasted = new /list(64)
    empty_wasted.Cut()
    tag_num = n
    custom_label = "custom_[n]"

var/global/list/glob_items = list()
var/global/list/shared_a
var/global/list/shared_b
var/global/list/widgets = list()

/proc/make_orphaned_cycle()
    var/list/O1 = list(10, 20, 30)
    var/list/O2 = list(O1)
    O1 += list(O2)

/proc/spawn_more_widgets(count)
    for(var/i = 1 to count)
        var/datum/widget/W = new(100 + i)
        widgets += W
        glob_items += i

/proc/delete_some_widgets(count)
    for(var/i = 1 to count)
        if(!widgets.len)
            break
        var/datum/widget/W = widgets[widgets.len]
        widgets.len--
        del(W)

/world/New()
    ..()
    for(var/i = 1 to 3)
        widgets += new /datum/widget(i)
    glob_items = list("a", "b", "c")
    shared_a = list(1, 2, 3, 4, 5)
    shared_b = shared_a
    make_orphaned_cycle()
"##;

        let mut vm = boot_vm_from_dm(SRC);

        let before = MemProfileSnapshot::capture(&vm, Some("baseline".into()));
        let report = before.to_report(50);

        // 1. Instances by typepath includes `/datum/widget` with count == 3.
        let widget_stats = report
            .instances_by_type
            .iter()
            .find(|t| t.type_path == "/datum/widget")
            .expect("/datum/widget must appear in instances_by_type");
        assert_eq!(widget_stats.count, 3);
        assert!(widget_stats.approx_bytes >= 3 * size_of::<Obj>());

        // 2. Owner-attributed lists: GLOB.glob_items, /datum/widget::my_list, <shared>, <orphaned>.
        let glob_row = report
            .lists_by_owner
            .iter()
            .find(|l| l.owner_key == "GLOB.glob_items")
            .expect("GLOB.glob_items must be attributed");
        assert_eq!(glob_row.list_count, 1);
        assert_eq!(glob_row.instance_count, 1);
        assert_eq!(glob_row.total_elems, 3);

        let widget_list_row = report
            .lists_by_owner
            .iter()
            .find(|l| l.owner_key == "/datum/widget::my_list")
            .expect("/datum/widget::my_list must be attributed");
        assert_eq!(widget_list_row.list_count, 3);
        assert_eq!(widget_list_row.instance_count, 3);
        assert_eq!(widget_list_row.total_elems, 12);

        let shared_row = report
            .lists_by_owner
            .iter()
            .find(|l| l.owner_key == "<shared>")
            .expect("<shared> list must be detected");
        assert_eq!(shared_row.list_count, 1);
        assert_eq!(shared_row.total_elems, 5);
        assert_eq!(report.shared_lists, 1);

        let orphan_row = report
            .lists_by_owner
            .iter()
            .find(|l| l.owner_key == "<orphaned>")
            .expect("<orphaned> cyclic lists must be detected");
        assert!(
            orphan_row.list_count >= 2,
            "expected >= 2 orphaned cyclic lists, got: {orphan_row:?}"
        );
        assert!(report.orphaned_lists >= 2);

        // 3. Empty lists with wasted reserved capacity (`new /list(64); .Cut()`).
        let empty_row = report
            .empty_lists_with_waste
            .iter()
            .find(|e| e.owner_key == "/datum/widget::empty_wasted")
            .expect("/datum/widget::empty_wasted must be flagged for wasted capacity");
        assert_eq!(empty_row.empty_list_count, 3);
        assert_eq!(empty_row.spilled_empty_count, 3);
        assert!(
            empty_row.wasted_capacity >= 3 * 64,
            "expected >= 192 wasted slots, got: {}",
            empty_row.wasted_capacity
        );
        assert!(empty_row.wasted_bytes >= 3 * 64 * size_of::<Value>());

        // 4. Overridden var rows count `custom_label` on 3 instances (`tag_num` is also overridden on 2 because i=1 matches default 1!).
        let custom_label_row = report
            .overridden_var_rows
            .iter()
            .find(|v| v.var_name == "custom_label")
            .expect("custom_label overridden var row missing");
        assert_eq!(custom_label_row.instance_count, 3);
        assert_eq!(custom_label_row.approx_bytes, 3 * size_of::<Value>());

        // Text formatter produces readable output with all 4 sections.
        let txt = report.format_text();
        assert!(txt.contains("Top Instances by Type"));
        assert!(txt.contains("/datum/widget::my_list"));
        assert!(txt.contains("/datum/widget::empty_wasted"));

        // 5. Spawn 5 more widgets, grow GLOB.glob_items, and add another orphaned cycle -> positive deltas in diff!
        vm.run_task(|vm| {
            let mut f = vm.new_frame(Value::Null, Value::Null);
            vm.call_global_pub(
                &mut f,
                "spawn_more_widgets",
                vec![(None, Value::Num(5.0))],
            )?;
            let mut f2 = vm.new_frame(Value::Null, Value::Null);
            vm.call_global_pub(&mut f2, "make_orphaned_cycle", vec![])
        });
        let mid = MemProfileSnapshot::capture(&vm, Some("after_spawn".into()));
        let diff_grow = before.diff(&mid, 50);
        assert_eq!(diff_grow.delta_total_instances, 5);
        assert!(diff_grow.delta_total_instance_bytes > 0);
        assert!(diff_grow.delta_total_list_bytes > 0);
        assert!(diff_grow.delta_total_bytes > 0);
        assert_eq!(diff_grow.delta_orphaned_lists, 2);
        assert!(diff_grow.delta_orphaned_list_bytes > 0);

        let widget_delta = diff_grow
            .delta_instances_by_type
            .iter()
            .find(|d| d.type_path == "/datum/widget")
            .expect("/datum/widget delta missing");
        assert_eq!(widget_delta.before_count, 3);
        assert_eq!(widget_delta.after_count, 8);
        assert_eq!(widget_delta.delta_count, 5);

        let list_delta = diff_grow
            .delta_lists_by_owner
            .iter()
            .find(|d| d.owner_key == "/datum/widget::my_list")
            .expect("/datum/widget::my_list delta missing");
        assert_eq!(list_delta.delta_lists, 5);
        assert_eq!(list_delta.delta_elems, 20);
        assert!(list_delta.delta_bytes > 0);

        let glob_delta = diff_grow
            .delta_lists_by_owner
            .iter()
            .find(|d| d.owner_key == "GLOB.glob_items")
            .expect("GLOB.glob_items delta missing");
        assert_eq!(glob_delta.delta_elems, 5);

        let var_delta = diff_grow
            .delta_var_rows
            .iter()
            .find(|d| d.var_name == "custom_label")
            .expect("custom_label var delta missing");
        assert_eq!(var_delta.delta_instances, 5);

        // 6. Delete 6 widgets -> negative deltas from `mid` to `after_del`!
        vm.run_task(|vm| {
            let mut f = vm.new_frame(Value::Null, Value::Null);
            vm.call_global_pub(
                &mut f,
                "delete_some_widgets",
                vec![(None, Value::Num(6.0))],
            )
        });
        let after_del = MemProfileSnapshot::capture(&vm, Some("after_del".into()));
        let diff_shrink = mid.diff(&after_del, 50);
        assert_eq!(diff_shrink.delta_total_instances, -6);
        assert!(diff_shrink.delta_total_instance_bytes < 0);
        assert!(diff_shrink.delta_total_list_bytes < 0);
        let widget_shrink = diff_shrink
            .delta_instances_by_type
            .iter()
            .find(|d| d.type_path == "/datum/widget")
            .unwrap();
        assert_eq!(widget_shrink.delta_count, -6);

        // 7. Snapshot ring caps at MAX_MEM_SNAPSHOTS (8).
        let mut store = MemProfileStore::default();
        for i in 1..=10u64 {
            let s = store.push(MemProfileSnapshot::capture(&vm, Some(format!("s{i}"))));
            assert_eq!(s.snapshot_id, i);
        }
        assert_eq!(store.len(), MAX_MEM_SNAPSHOTS);
        assert!(store.get_by_ref("1").is_none());
        assert!(store.get_by_ref("2").is_none());
        assert!(store.get_by_ref("3").is_some());
        assert_eq!(store.get_by_ref("s10").unwrap().id, 10);
        assert_eq!(store.previous_before(10).unwrap().id, 9);
    }
}
