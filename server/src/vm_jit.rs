//! Pure-Rust Cranelift hot-proc JIT & natural-loop OSR compiler (`--features jit`).
//!
//! Targets hot DM procedures and natural loops dominated by numeric arithmetic,
//! bitwise math, branches, switches, `for(var/i in a to b)` range loops,
//! `for(var/T in list)` field-scanning loops, scalar math builtins, nullable
//! `Obj`/`List` operations, plain field/coord reads, read-only type/list
//! predicates, side-effect-safe pure-data numeric field writes (A1), speculative
//! compile-time inlining of small callees up to depth 2 (B1), and natural-loop
//! On-Stack Replacement with statement-boundary cold-branch side-exits (C).
//!
//! ## Deopt / Bailout & Zero-Double-Write Safety Guarantee
//! - Whole-proc JIT only allows A1 field writes once all bailout-capable
//!   operations have already succeeded (no bailout-capable op is reachable after
//!   the first write, and `max_budget >= straight_line_budget` is guarded at
//!   entry). Therefore `JIT_BAILOUT` (`0`) leaves the VM completely unmodified.
//! - Loop OSR commits completed statements' dirty `Num | Null` slots and range
//!   state on statement-boundary exits (`JIT_OSR_EXIT`, `JIT_OSR_COLD_EXIT`,
//!   `JIT_OSR_GUARD_EXIT`) and forbids any bailout-capable op after a mutation
//!   within the same statement, making double-writes mathematically impossible.

use std::cell::{RefCell, UnsafeCell};
use std::collections::VecDeque;
use std::mem::{ManuallyDrop, MaybeUninit};
use std::rc::Rc;

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{
    types, AbiParam, Block, FuncRef, InstBuilder, MemFlagsData, StackSlot, StackSlotData,
    StackSlotKind, Value as ClifVal,
};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{FuncId, Linkage, Module};
use dm::ast::{AssignOp, Expression, Follow, Term};
use dm::objtree::NodeIndex;

use crate::interp::{
    sym, tflags, Frame, Kind, Obj, ObjPage, OwnVars, Place, PointerTarget, Sym, TypeDefaults,
    VarLayout, VarStore, Vm,
};
use crate::value::{
    value_num_jit_layout, value_num_write_jit_layout, DmList, EmptyListInitializer, ListCell,
    ObjId, ProcRef, ResourceFile, Value, ValueNumJitLayout,
};
use crate::vm_code::*;
use crate::vm_exec::RangeState;

const _: () = assert!(std::mem::size_of::<Option<Box<ObjPage>>>() == std::mem::size_of::<usize>());
const _: () = assert!(std::mem::size_of::<Option<Box<Obj>>>() == std::mem::size_of::<usize>());
const _: () = assert!(std::mem::size_of::<Rc<VarLayout>>() == std::mem::size_of::<usize>());
const _: () = assert!(std::mem::size_of::<Rc<TypeDefaults>>() == std::mem::size_of::<usize>());
const _: () = assert!(std::mem::size_of::<dm::objtree::NodeIndex>() == 4);
const _: () = assert!(std::mem::size_of::<Kind>() == 1);

const OBJ_PAGE_SHIFT: i64 = 12;
const OBJ_PAGE_MASK: i64 = (1 << 12) - 1;

/// Sentinel `ObjId` value representing `Value::Null` in nullable `ValKind::Obj`.
/// Guaranteed never to collide with a valid `ObjId` (`Vm::alloc` reserves `u32::MAX`).
const NULL_OBJ_ID: u32 = u32::MAX;
/// Sentinel `ObjId` representing an unallocated identity `/matrix` in non-escaping
/// `ValKind::Transform`. Never collides with `NULL_OBJ_ID` or valid `ObjId`s.
const IDENTITY_TRANSFORM_ID: u32 = u32::MAX - 1;

const MONO_MODE_EMPTY: u8 = 0;
const MONO_MODE_OWN: u8 = 1;
const MONO_MODE_DEFAULT_NUM: u8 = 2;
const MONO_MODE_DEFAULT_NULL: u8 = 3;

#[repr(C)]
#[derive(Clone, Copy)]
struct JitMonoFieldCache {
    /// Raw `Rc<VarLayout>` handle word (`0` = empty), pinned in `JitCompiled::pinned_layouts`.
    layout_word: usize,
    /// Raw `Rc<TypeDefaults>` handle word (used when `mode == MONO_MODE_DEFAULT_*`),
    /// pinned in `JitCompiled::pinned_defaults`.
    defaults_word: usize,
    /// Byte offset into `obj.vars.own.vals` (`mode == MONO_MODE_OWN`),
    /// `f32::to_bits()` (`mode == MONO_MODE_DEFAULT_NUM`), or `0` (`MONO_MODE_DEFAULT_NULL`).
    val_offset_or_bits: u32,
    /// Expected `obj.ty.index() as u32`.
    ty_idx: u32,
    /// Expected `obj.kind as u8`.
    kind: u8,
    /// `MONO_MODE_*`.
    mode: u8,
    _pad: [u8; 6],
}

impl JitMonoFieldCache {
    const fn empty() -> Self {
        Self {
            layout_word: 0,
            defaults_word: 0,
            val_offset_or_bits: 0,
            ty_idx: 0,
            kind: 0,
            mode: MONO_MODE_EMPTY,
            _pad: [0; 6],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct JitFieldICCache {
    entries: [JitMonoFieldCache; 2],
}

impl JitFieldICCache {
    const fn empty() -> Self {
        Self {
            entries: [JitMonoFieldCache::empty(); 2],
        }
    }
}

const MAX_JIT_SLOTS: usize = 64;
const MAX_JIT_PARAMS: usize = 16;
const MAX_JIT_STACK: usize = 32;
const MAX_JIT_RANGES: usize = 8;
const MAX_JIT_ITERS: usize = 4;
const MAX_JIT_SWITCHES: usize = 8;
const MAX_JIT_SWITCH_TABLE_ARMS: usize = 64;
const MAX_JIT_OPS: usize = 2048;
const MAX_JIT_PROCS_PER_THREAD: usize = 4096;
const MAX_CONSECUTIVE_JIT_BAILOUTS: u8 = 8;

const MAX_INLINE_DEPTH: usize = 2;
const MAX_INLINE_OPS: usize = 96;
const MAX_INLINE_SLOTS: usize = 16;

const MAX_OSR_LOOPS_PER_PROC: usize = 8;
const MAX_OSR_UNITS_PER_THREAD: usize = 4096;
const MAX_CONSECUTIVE_OSR_GUARD_EXITS: u8 = 8;
const OSR_STATE_READY: u8 = 1;
const OSR_STATE_REJECTED: u8 = 2;

pub(super) const JIT_BAILOUT: i32 = 0;
pub(super) const JIT_OK_NUM: i32 = 1;
pub(super) const JIT_OK_NULL: i32 = 2;
pub(super) const JIT_OK_OBJ: i32 = 3;
pub(super) const JIT_OSR_EXIT: i32 = 4;
pub(super) const JIT_OSR_COLD_EXIT: i32 = 5;
pub(super) const JIT_OSR_GUARD_EXIT: i32 = 6;

const SLOT_KIND_UNUSED: u8 = 0;
const SLOT_KIND_NUM: u8 = 1;
const SLOT_KIND_OBJ: u8 = 2;
const SLOT_KIND_LIST: u8 = 3;
const SLOT_KIND_TRANSFORM: u8 = 4;

const FIELD_KIND_NONE: u8 = 0;
const FIELD_KIND_NUM: u8 = 1;
const FIELD_KIND_OBJ: u8 = 2;
const FIELD_KIND_LIST: u8 = 3;
const FIELD_KIND_TRANSFORM: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ValKind {
    /// Statically known `Value::Null`. Widens cleanly to `NumOrNull`, `Obj`, `List`, or `Transform` on CFG joins.
    Null,
    /// Unboxed `f32` value paired with `I8` tag (`1 = Num`, `0 = Null`).
    /// Invariant: whenever `tag == 0`, `val == 0.0`.
    NumOrNull,
    /// Nullable live `ObjId(u32)` handle (`I32`), where `NULL_OBJ_ID` (`u32::MAX`) means `Value::Null`.
    Obj,
    /// Nullable live `*const ListCell` pointer (`ptr_ty`), where `0` means `Value::Null`.
    List,
    /// Compile-time constant DM type path (`NodeIndex::index() as u32`).
    Path(u32),
    /// Non-escaping read-only `/matrix` handle from `atom.transform`: `IDENTITY_TRANSFORM_ID`
    /// (zero-alloc identity), a live `/matrix` `ObjId`, or `NULL_OBJ_ID` (`Value::Null`).
    Transform,
}

#[inline]
fn matrix_component_default(sym: Sym) -> Option<f32> {
    match sym {
        sym::A | sym::E => Some(1.0),
        sym::B | sym::C | sym::D | sym::F => Some(0.0),
        _ => None,
    }
}

#[inline]
fn join_val_kind(a: ValKind, b: ValKind) -> Option<ValKind> {
    if a == b {
        Some(a)
    } else {
        match (a, b) {
            (
                ValKind::Null,
                k @ (ValKind::NumOrNull | ValKind::Obj | ValKind::List | ValKind::Transform),
            )
            | (
                k @ (ValKind::NumOrNull | ValKind::Obj | ValKind::List | ValKind::Transform),
                ValKind::Null,
            ) => Some(k),
            _ => None,
        }
    }
}

/// Discover `(tag_off, num_tag, f32_off, Option<null_tag>)` for inline `VarStore::own` reads.
fn value_num_null_jit_layout() -> Option<(usize, u8, usize, Option<u8>)> {
    static CACHED: std::sync::OnceLock<Option<(usize, u8, usize, Option<u8>)>> =
        std::sync::OnceLock::new();
    *CACHED.get_or_init(|| {
        let (tag_off, num_tag, f32_off) = value_num_jit_layout()?;
        fn sample_tag(v: Value, fill: u8, off: usize) -> u8 {
            let mut slot = MaybeUninit::<Value>::uninit();
            let ptr = slot.as_mut_ptr().cast::<u8>();
            // SAFETY: `size_of::<Value>() == 16`; prefill raw bytes before writing `v`,
            // read via volatile, then drop `v`.
            unsafe {
                std::ptr::write_bytes(ptr, fill, std::mem::size_of::<Value>());
                std::ptr::write(slot.as_mut_ptr(), v);
                let byte = std::ptr::read_volatile(ptr.add(off));
                std::ptr::drop_in_place(slot.as_mut_ptr());
                byte
            }
        }
        let null_aa = sample_tag(Value::Null, 0xAA, tag_off);
        let null_55 = sample_tag(Value::Null, 0x55, tag_off);
        let null_tag = if null_aa == null_55 && null_aa != num_tag {
            let make_non_null = || {
                vec![
                    Value::Num(0.0),
                    Value::Num(1.25),
                    Value::Text(crate::text::Text::plain("a")),
                    Value::Ref(ObjId(0)),
                    Value::Ref(ObjId(u32::MAX)),
                    Value::DeletedSrc(ObjId(0)),
                    Value::List(ListCell::new_rc(DmList::default())),
                    Value::Path(NodeIndex::new(0)),
                    Value::Resource(ResourceFile::Cached("a".into())),
                    Value::Resource(ResourceFile::Filesystem("a".into())),
                    Value::Icon(ObjId(0)),
                    Value::WorldLog,
                    Value::Global,
                    Value::ProcRef(Rc::new(ProcRef {
                        ty: None,
                        name: "p".into(),
                        global: true,
                        idx: None,
                    })),
                    Value::External(Rc::new(("l".into(), "f".into()))),
                    Value::Pointer(Rc::new(PointerTarget {
                        place: Place::Void,
                        frame: 0,
                    })),
                    Value::LazyEmptyList,
                    Value::EmptyListInitializer(EmptyListInitializer::Literal),
                    Value::EmptyListInitializer(EmptyListInitializer::Constructor),
                    Value::ListTemplate(Rc::default()),
                    Value::GlobalInitializer(0),
                ]
            };
            let distinct = make_non_null()
                .into_iter()
                .zip(make_non_null())
                .all(|(v1, v2)| {
                    let t1 = sample_tag(v1, 0xAA, tag_off);
                    let t2 = sample_tag(v2, 0x55, tag_off);
                    t1 == t2 && t1 != null_aa
                });
            distinct.then_some(null_aa)
        } else {
            None
        };
        Some((tag_off, num_tag, f32_off, null_tag))
    })
}

// Move the buffers out during execution so a nested call cannot alias them.
thread_local! {
    static JIT_ITERS: std::cell::Cell<[Vec<u32>; MAX_JIT_ITERS]> =
        const { std::cell::Cell::new([const { Vec::new() }; MAX_JIT_ITERS]) };
    static JIT_VAL_ITERS: std::cell::Cell<[Vec<Value>; MAX_JIT_ITERS]> =
        const { std::cell::Cell::new([const { Vec::new() }; MAX_JIT_ITERS]) };
}

/// Checked-out plain `DmList::items` backing buffer for zero-FFI inline Cranelift IR
/// push/read/write/len operations. Always flushed back into `ListCell` before any
/// helper reads `ListCell` and unconditionally on JIT/OSR exit or `JitCtx::drop`.
#[repr(C)]
struct JitActiveList {
    list_ptr: *const ListCell,
    data_ptr: *mut Value,
    len: usize,
    cap: usize,
    writable: u8,
    assoc_empty: u8,
    _pad: [u8; 6],
}

impl JitActiveList {
    const fn empty() -> Self {
        Self {
            list_ptr: std::ptr::null(),
            data_ptr: std::ptr::null_mut(),
            len: 0,
            cap: 0,
            writable: 0,
            assoc_empty: 0,
            _pad: [0; 6],
        }
    }
}

struct JitPins {
    pinned_layouts: RefCell<Vec<Rc<VarLayout>>>,
    pinned_defaults: RefCell<Vec<Rc<TypeDefaults>>>,
}

impl JitPins {
    fn new() -> Self {
        Self {
            pinned_layouts: RefCell::new(Vec::new()),
            pinned_defaults: RefCell::new(Vec::new()),
        }
    }
}

#[repr(C)]
struct JitCtx {
    vm: *mut Vm,
    cp: *const CProc,
    obj_pages_ptr: *const *const ObjPage,
    obj_pages_len: usize,
    mono_caches_ptr: *mut JitFieldICCache,
    compiled_pins: *const JitPins,
    num_args: *mut f32,
    num_arg_tags: *mut u8,
    obj_args: *const u32,
    list_args: *const *const ListCell,
    iter_ptrs: MaybeUninit<[*const u8; MAX_JIT_ITERS]>,
    iter_lens: MaybeUninit<[u64; MAX_JIT_ITERS]>,
    active_list: JitActiveList,
    max_budget: u64,
    budget_used: u64,
    inlined_calls: u64,
    dirty_slots: u64,
    src_obj: u32,
    out_num: f32,
    out_obj: u32,
    range_cur: f32,
    range_end: f32,
    range_step: f32,
    osr_exit_pc: u32,
    osr_loc_idx: u32,
    hud_watchers_empty: u8,
    // Rust-only storage, never accessed directly by JIT IR.
    iter_storage: Option<[Vec<u32>; MAX_JIT_ITERS]>,
    iter_val_storage: Option<[Vec<Value>; MAX_JIT_ITERS]>,
    local_lists: Vec<Rc<ListCell>>,
}

impl JitCtx {
    #[inline]
    unsafe fn flush_active_list(&mut self) {
        let lp = self.active_list.list_ptr;
        if lp.is_null() {
            return;
        }
        let vec = Vec::from_raw_parts(
            self.active_list.data_ptr,
            self.active_list.len,
            self.active_list.cap,
        );
        self.active_list = JitActiveList::empty();
        (*lp).borrow_mut().jit_restore_items_raw(vec);
    }

    #[inline]
    unsafe fn flush_active_list_if(&mut self, lp: *const ListCell) {
        if !self.active_list.list_ptr.is_null() && self.active_list.list_ptr == lp {
            self.flush_active_list();
        }
    }
}

impl Drop for JitCtx {
    fn drop(&mut self) {
        // SAFETY: Any still-checked-out `Vec<Value>` belongs to a live `ListCell` held
        // by caller frame/params or `self.local_lists` (which drops after `JitCtx::drop`).
        unsafe {
            self.flush_active_list();
        }
    }
}

type JitEntryFn = unsafe extern "C" fn(*mut JitCtx) -> i32;

struct JitCompiled {
    entry: JitEntryFn,
    epoch: u32,
    param_kinds: [u8; MAX_JIT_PARAMS],
    fixed_params: usize,
    needs_src_obj: bool,
    has_writes: bool,
    straight_line_budget: u64,
    max_inline_depth: usize,
    has_num_params: bool,
    has_obj_params: bool,
    has_list_params: bool,
    has_iters: bool,
    has_val_iters: bool,
    mono_caches: UnsafeCell<Box<[JitFieldICCache]>>,
    pins: JitPins,
}

struct OsrCompiled {
    entry: JitEntryFn,
    epoch: u32,
    num_import_slots: Box<[u16]>,
    obj_import_slots: Box<[u16]>,
    list_import_slots: Box<[u16]>,
    needs_src_obj: bool,
    needs_outer_range: bool,
    has_writes: bool,
    max_inline_depth: usize,
    mono_caches: UnsafeCell<Box<[JitFieldICCache]>>,
    pins: JitPins,
}

struct OsrSlotEntry {
    header_pc: u32,
    state: u8,
    guard_exits: u8,
    compiled: Option<Box<OsrCompiled>>,
}

struct OsrProcTable {
    epoch: u32,
    entries: Vec<OsrSlotEntry>,
}

#[inline]
fn is_plain_field_obj(vm: &Vm, obj: &Obj) -> bool {
    obj.kind.is_atom()
        || obj.kind == Kind::Client
        || (obj.kind == Kind::Datum
            && (vm.type_flags.get(obj.ty.index()).copied().unwrap_or(0)
                & (tflags::PIXLOC | tflags::SAVEFILE | tflags::VECTOR | tflags::DM_FILTER))
                == 0)
}

#[inline]
unsafe fn populate_mono_cache(
    ctx: &JitCtx,
    cache_idx: usize,
    obj: &Obj,
    sym: Sym,
    num_or_null: Option<f32>,
) {
    if ctx.mono_caches_ptr.is_null() {
        return;
    }
    let site = &mut *ctx.mono_caches_ptr.add(cache_idx);
    let slot = if site.entries[0].mode == MONO_MODE_EMPTY {
        Some(0)
    } else if site.entries[1].mode == MONO_MODE_EMPTY {
        Some(1)
    } else {
        None
    };
    let Some(slot) = slot else {
        return;
    };
    let layout_word = obj.vars.own.layout_raw_word();
    let ty_idx = obj.ty.index() as u32;
    let kind = obj.kind as u8;
    let dup = slot == 1
        && site.entries[0].layout_word == layout_word
        && site.entries[0].ty_idx == ty_idx
        && site.entries[0].kind == kind;
    if dup {
        return;
    }
    let pins = &*ctx.compiled_pins;
    let cache = &mut site.entries[slot];
    if let Some(own_slot) = obj.vars.lookup_own_slot(sym) {
        let Ok(byte_off) = u32::try_from(own_slot * std::mem::size_of::<Value>()) else {
            return;
        };
        pins.pinned_layouts
            .borrow_mut()
            .push(obj.vars.own.layout().clone());
        cache.layout_word = layout_word;
        cache.defaults_word = 0;
        cache.val_offset_or_bits = byte_off;
        cache.ty_idx = ty_idx;
        cache.kind = kind;
        cache.mode = MONO_MODE_OWN;
    } else {
        pins.pinned_layouts
            .borrow_mut()
            .push(obj.vars.own.layout().clone());
        pins.pinned_defaults
            .borrow_mut()
            .push(obj.vars.defaults.clone());
        cache.layout_word = layout_word;
        cache.defaults_word = obj.vars.defaults_raw_word();
        cache.ty_idx = ty_idx;
        cache.kind = kind;
        match num_or_null {
            Some(n) => {
                cache.val_offset_or_bits = n.to_bits();
                cache.mode = MONO_MODE_DEFAULT_NUM;
            }
            None => {
                cache.val_offset_or_bits = 0;
                cache.mode = MONO_MODE_DEFAULT_NULL;
            }
        }
    }
}

#[inline]
unsafe fn populate_mono_write_cache(
    ctx: &JitCtx,
    cache_idx: usize,
    obj: &Obj,
    own_slot: usize,
) {
    if ctx.mono_caches_ptr.is_null() {
        return;
    }
    let Ok(byte_off) = u32::try_from(own_slot * std::mem::size_of::<Value>()) else {
        return;
    };
    let site = &mut *ctx.mono_caches_ptr.add(cache_idx);
    let slot = if site.entries[0].mode == MONO_MODE_EMPTY {
        Some(0)
    } else if site.entries[1].mode == MONO_MODE_EMPTY {
        Some(1)
    } else {
        None
    };
    let Some(slot) = slot else {
        return;
    };
    let layout_word = obj.vars.own.layout_raw_word();
    let ty_idx = obj.ty.index() as u32;
    let kind = obj.kind as u8;
    let dup = slot == 1
        && site.entries[0].layout_word == layout_word
        && site.entries[0].ty_idx == ty_idx
        && site.entries[0].kind == kind;
    if dup {
        return;
    }
    let pins = &*ctx.compiled_pins;
    pins.pinned_layouts
        .borrow_mut()
        .push(obj.vars.own.layout().clone());
    let cache = &mut site.entries[slot];
    cache.layout_word = layout_word;
    cache.defaults_word = 0;
    cache.val_offset_or_bits = byte_off;
    cache.ty_idx = ty_idx;
    cache.kind = kind;
    cache.mode = MONO_MODE_OWN;
}

#[inline]
fn live_list_ptr(vm: &Vm, list: &Rc<ListCell>) -> Option<*const ListCell> {
    if !list.is_atom_view() {
        return Some(Rc::as_ptr(list));
    }
    let borrowed = list.try_borrow().ok()?;
    if borrowed.view_owner().is_some_and(|id| vm.obj(id).is_none()) {
        Some(std::ptr::null())
    } else {
        Some(Rc::as_ptr(list))
    }
}

// ---------------------------------------------------------------------------
// Extern "C" runtime helpers called from Cranelift native code
// ---------------------------------------------------------------------------

/// Slow path for plain numeric/null field reads (`FieldIC` or `LoadInstanceVar`,
/// root proc or inlined callee). Returns `1` (Num), `2` (Null), or `0` (bail).
unsafe extern "C" fn jit_read_num_field(
    ctx: *mut JitCtx,
    obj_id: u32,
    sym_raw: u32,
    cache_idx: u32,
    out_num: *mut f32,
) -> i32 {
    if obj_id == NULL_OBJ_ID {
        return 0;
    }
    let ctx = &*ctx;
    let vm = &*ctx.vm;
    let Some(obj) = vm.obj(ObjId(obj_id)) else {
        return 0;
    };
    if !is_plain_field_obj(vm, obj) {
        return 0;
    }
    let name = Sym(sym_raw);
    let Some(val) = obj.vars.get_sym(name) else {
        return 0;
    };
    match val {
        Value::Num(n) => {
            *out_num = *n;
            populate_mono_cache(ctx, cache_idx as usize, obj, name, Some(*n));
            1
        }
        Value::Null => {
            *out_num = 0.0;
            populate_mono_cache(ctx, cache_idx as usize, obj, name, None);
            2
        }
        _ => 0,
    }
}

/// Cold path for side-effect-safe pure-data numeric field writes and compound writes.
/// Validates ALL preconditions BEFORE mutating, promotes default->own when needed,
/// populates the 2-way write `JitFieldICCache` (`MONO_MODE_OWN`), and returns `1` on
/// success or `0` on bailout/side-exit (guaranteed zero mutations on `0`!).
unsafe extern "C" fn jit_write_num_field(
    ctx: *mut JitCtx,
    obj_id: u32,
    sym_raw: u32,
    cache_idx: u32,
    aop_byte: u32,
    rhs: f32,
    out_num: *mut f32,
) -> i32 {
    if obj_id == NULL_OBJ_ID || crate::interp::trace_write_active() {
        return 0;
    }
    let ctx = &*ctx;
    let vm = &mut *ctx.vm;
    let name = Sym(sym_raw);
    let type_flags_ptr = vm.type_flags.as_ptr();
    let type_flags_len = vm.type_flags.len();
    let obj_opt = {
        let o = vm.objs.get_mut(obj_id as usize);
        #[cfg(test)]
        let o = o.or_else(|| vm.test_high_objs.get_mut(&ObjId(obj_id)).map(|b| b.as_mut()));
        o
    };
    let Some(obj) = obj_opt else {
        return 0;
    };
    let ty_flags = if obj.ty.index() < type_flags_len {
        *type_flags_ptr.add(obj.ty.index())
    } else {
        0
    };
    let plain_obj = obj.kind.is_atom()
        || (obj.kind == Kind::Datum && (ty_flags & crate::vm_exec::PLAIN_DATUM_DISALLOWED_FLAGS) == 0);
    if !plain_obj {
        return 0;
    }
    // Plain datums (`rev & 1 == 0`) must bail before mutating if HUD watchers are active.
    if (obj.vars.rev & 1) == 0 && !crate::interp::hud_watchers_empty() {
        return 0;
    }
    let Some(cur_val) = obj.vars.get_sym(name) else {
        return 0;
    };
    let aop = unpack_assign_op(aop_byte as u8);
    let new_val = match (aop, cur_val) {
        (AssignOp::Assign, Value::Num(_) | Value::Null) => rhs,
        (AssignOp::AddAssign, Value::Num(cur)) => *cur + rhs,
        (AssignOp::SubAssign, Value::Num(cur)) => *cur - rhs,
        (AssignOp::MulAssign, Value::Num(cur)) => *cur * rhs,
        (AssignOp::DivAssign, Value::Num(cur)) => {
            if rhs == 0.0 {
                return 0;
            }
            *cur / rhs
        }
        (AssignOp::ModAssign, Value::Num(cur)) => {
            if !(cur.abs() < 2147483648.0 && rhs.abs() < 2147483648.0) {
                return 0;
            }
            let (ia, ib) = (*cur as i32, rhs as i32);
            if ib == 0 {
                return 0;
            }
            (ia % ib) as f32
        }
        _ => return 0,
    };
    if let Some(own_slot) = obj.vars.lookup_own_slot(name) {
        // SAFETY: `own_slot < obj.vars.own.len()` and `cur_val` was `Num | Null` (non-GC).
        *obj.vars.own.vals.add(own_slot) = Value::Num(new_val);
        if (obj.vars.rev & 1) == 0 {
            obj.vars.rev = obj.vars.rev.saturating_add(2);
        }
        populate_mono_write_cache(ctx, cache_idx as usize, obj, own_slot);
    } else {
        // First write promotes from TypeDefaults -> OwnVars safely (`FIELD_IC_PURE_DATA`
        // guarantees non-light, non-visual, non-const, non-converting).
        let old = obj.vars.insert_sym_inner(name, Value::Num(new_val), false);
        debug_assert!(old.is_none());
        if let Some(own_slot) = obj.vars.lookup_own_slot(name) {
            populate_mono_write_cache(ctx, cache_idx as usize, obj, own_slot);
        }
    }
    *out_num = new_val;
    1
}

/// Slow path for `x`/`y`/`z` coordinate reads (`coord_idx`: 0 = x, 1 = y, 2 = z).
/// Returns `1` (Num), `2` (Null — e.g. empty Area), or `0` (bail).
unsafe extern "C" fn jit_read_coord_field(
    ctx: *mut JitCtx,
    obj_id: u32,
    coord_idx: u32,
    out_num: *mut f32,
) -> i32 {
    if obj_id == NULL_OBJ_ID {
        return 0;
    }
    let ctx = &*ctx;
    let vm = &*ctx.vm;
    let Some(obj) = vm.obj(ObjId(obj_id)) else {
        return 0;
    };
    if obj.kind.is_atom() {
        let (x, y, z) = match obj.kind {
            Kind::Turf => obj.xyz,
            Kind::Area => {
                let xyz = vm.atom_var_coords(ObjId(obj_id));
                if xyz.2 == 0 {
                    *out_num = 0.0;
                    return 2;
                }
                xyz
            }
            _ => obj
                .loc
                .and_then(|loc| vm.obj(loc))
                .filter(|lo| lo.kind == Kind::Turf)
                .map(|lo| lo.xyz)
                .unwrap_or((0, 0, 0)),
        };
        let c = match coord_idx {
            0 => x,
            1 => y,
            _ => z,
        };
        *out_num = c as f32;
        return 1;
    }
    if obj.kind == Kind::Datum && is_plain_field_obj(vm, obj) {
        let s = match coord_idx {
            0 => sym::X,
            1 => sym::Y,
            _ => sym::Z,
        };
        if let Some(val) = obj.vars.get_sym(s) {
            return match val {
                Value::Num(n) => {
                    *out_num = *n;
                    1
                }
                Value::Null => {
                    *out_num = 0.0;
                    2
                }
                _ => 0,
            };
        }
    }
    0
}

/// Read an `Obj`-typed (or `Null`) field by `Sym` (supports plain fields and `sym::LOC`).
/// Returns `1` (ok, `out_obj` = live id or `NULL_OBJ_ID`), or `0` (bail).
unsafe extern "C" fn jit_read_obj_field(
    ctx: *mut JitCtx,
    obj_id: u32,
    sym_raw: u32,
    out_obj: *mut u32,
) -> i32 {
    if obj_id == NULL_OBJ_ID {
        return 0;
    }
    let ctx = &*ctx;
    let vm = &*ctx.vm;
    let Some(obj) = vm.obj(ObjId(obj_id)) else {
        return 0;
    };
    let name = Sym(sym_raw);
    if name == sym::LOC {
        if obj.kind.is_atom() {
            let target = match obj.loc {
                Some(l) if l.0 == NULL_OBJ_ID => return 0,
                Some(l) if vm.obj(l).is_some() => l.0,
                _ => NULL_OBJ_ID,
            };
            *out_obj = target;
            return 1;
        }
        if obj.kind == Kind::Datum && is_plain_field_obj(vm, obj) {
            if let Some(v) = obj.vars.get_sym(sym::LOC) {
                return match v {
                    Value::Null => {
                        *out_obj = NULL_OBJ_ID;
                        1
                    }
                    Value::Ref(id) => {
                        if id.0 == NULL_OBJ_ID {
                            return 0;
                        }
                        *out_obj = if vm.obj(*id).is_some() {
                            id.0
                        } else {
                            NULL_OBJ_ID
                        };
                        1
                    }
                    _ => 0,
                };
            }
            let target = match obj.loc {
                Some(l) if l.0 == NULL_OBJ_ID => return 0,
                Some(l) if vm.obj(l).is_some() => l.0,
                _ => NULL_OBJ_ID,
            };
            *out_obj = target;
            return 1;
        }
        return 0;
    }
    if !is_plain_field_obj(vm, obj) {
        return 0;
    }
    let Some(val) = obj.vars.get_sym(name) else {
        return 0;
    };
    match val {
        Value::Null => {
            *out_obj = NULL_OBJ_ID;
            1
        }
        Value::Ref(id) => {
            if id.0 == NULL_OBJ_ID {
                return 0;
            }
            *out_obj = if vm.obj(*id).is_some() {
                id.0
            } else {
                NULL_OBJ_ID
            };
            1
        }
        _ => 0,
    }
}

/// Read a `List`-typed (or `Null`) plain field by `Sym`.
unsafe extern "C" fn jit_read_list_field(
    ctx: *mut JitCtx,
    obj_id: u32,
    sym_raw: u32,
    out_list: *mut *const ListCell,
) -> i32 {
    if obj_id == NULL_OBJ_ID {
        return 0;
    }
    let ctx = &*ctx;
    let vm = &*ctx.vm;
    let Some(obj) = vm.obj(ObjId(obj_id)) else {
        return 0;
    };
    if !is_plain_field_obj(vm, obj) {
        return 0;
    }
    let name = Sym(sym_raw);
    let Some(val) = obj.vars.get_sym(name) else {
        return 0;
    };
    match val {
        Value::Null => {
            *out_list = std::ptr::null();
            1
        }
        Value::List(rc) => {
            let Some(ptr) = live_list_ptr(vm, rc) else {
                return 0;
            };
            *out_list = ptr;
            1
        }
        _ => 0,
    }
}

/// Zero-alloc read-only `atom.transform` lookup for non-escaping `ValKind::Transform`.
/// Returns `1` (setting `*out_mat_id` to `IDENTITY_TRANSFORM_ID` or a live `/matrix` `ObjId`),
/// or `0` (bail — e.g. null/deleted obj, custom datum, or 6-element list transform).
unsafe extern "C" fn jit_read_transform_ro(
    ctx: *mut JitCtx,
    obj_id: u32,
    out_mat_id: *mut u32,
) -> i32 {
    if obj_id == NULL_OBJ_ID {
        return 0;
    }
    let vm = &*(*ctx).vm;
    let Some(obj) = vm.obj(ObjId(obj_id)) else {
        return 0;
    };
    if !(obj.kind.is_atom()
        || obj.kind == Kind::Appearance
        || vm.has_type_flag(obj.ty, tflags::IMAGE))
    {
        return 0;
    }
    match obj.vars.get_sym(sym::TRANSFORM) {
        None | Some(Value::Null) => {
            *out_mat_id = IDENTITY_TRANSFORM_ID;
            1
        }
        Some(Value::Ref(mid)) => {
            if let Some(mobj) = vm.obj(*mid) {
                if vm.has_type_flag(mobj.ty, tflags::MATRIX) {
                    if mid.0 >= IDENTITY_TRANSFORM_ID {
                        return 0;
                    }
                    *out_mat_id = mid.0;
                    return 1;
                }
            }
            *out_mat_id = IDENTITY_TRANSFORM_ID;
            1
        }
        Some(Value::List(_)) => 0,
        Some(_) => {
            *out_mat_id = IDENTITY_TRANSFORM_ID;
            1
        }
    }
}

/// `get_step(A, dir)` (including `get_turf(A)` = `get_step(A, 0)`). Never bails.
unsafe extern "C" fn jit_get_step(ctx: *mut JitCtx, obj_id: u32, dir: f32) -> u32 {
    if obj_id == NULL_OBJ_ID {
        return NULL_OBJ_ID;
    }
    let vm = &*(*ctx).vm;
    let Some(p) = vm.coords(ObjId(obj_id)) else {
        return NULL_OBJ_ID;
    };
    match vm.step_turf(p, dir as i32) {
        Some(id) if id.0 != NULL_OBJ_ID => id.0,
        _ => NULL_OBJ_ID,
    }
}

/// `get_dist(A, B)` — bails cleanly to the interpreter when either argument is a `/pixloc`.
unsafe extern "C" fn jit_get_dist(
    ctx: *mut JitCtx,
    id_a: u32,
    id_b: u32,
    out_num: *mut f32,
) -> i32 {
    let vm = &*(*ctx).vm;
    let va = if id_a == NULL_OBJ_ID {
        Value::Null
    } else if let Some(o) = vm.obj(ObjId(id_a)) {
        if vm.has_type_flag(o.ty, tflags::PIXLOC) {
            return 0;
        }
        Value::Ref(ObjId(id_a))
    } else {
        Value::Null
    };
    let vb = if id_b == NULL_OBJ_ID {
        Value::Null
    } else if let Some(o) = vm.obj(ObjId(id_b)) {
        if vm.has_type_flag(o.ty, tflags::PIXLOC) {
            return 0;
        }
        Value::Ref(ObjId(id_b))
    } else {
        Value::Null
    };
    let args = [va, vb];
    match vm.native_get_dist(&args) {
        Value::Num(n) => {
            *out_num = n;
            1
        }
        _ => 0,
    }
}

/// `get_dir(A, B)` — bails cleanly to the interpreter when either argument is a `/pixloc`.
unsafe extern "C" fn jit_get_dir(
    ctx: *mut JitCtx,
    id_a: u32,
    id_b: u32,
    out_num: *mut f32,
) -> i32 {
    let vm = &*(*ctx).vm;
    let va = if id_a == NULL_OBJ_ID {
        Value::Null
    } else if let Some(o) = vm.obj(ObjId(id_a)) {
        if vm.has_type_flag(o.ty, tflags::PIXLOC) {
            return 0;
        }
        Value::Ref(ObjId(id_a))
    } else {
        Value::Null
    };
    let vb = if id_b == NULL_OBJ_ID {
        Value::Null
    } else if let Some(o) = vm.obj(ObjId(id_b)) {
        if vm.has_type_flag(o.ty, tflags::PIXLOC) {
            return 0;
        }
        Value::Ref(ObjId(id_b))
    } else {
        Value::Null
    };
    let args = [va, vb];
    match vm.native_get_dir(&args) {
        Value::Num(n) => {
            *out_num = n;
            1
        }
        _ => 0,
    }
}

unsafe extern "C" fn jit_read_global_num(
    ctx: *mut JitCtx,
    sym_raw: u32,
    out_num: *mut f32,
) -> i32 {
    let ctx = &*ctx;
    let vm = &*ctx.vm;
    let sym = Sym(sym_raw);
    match vm.globals.get(&sym) {
        Some(Value::Num(n)) => {
            *out_num = *n;
            1
        }
        Some(Value::Null) => 2,
        _ => 0,
    }
}

unsafe extern "C" fn jit_iter_start(
    ctx: *mut JitCtx,
    list_ptr: *const ListCell,
    spec_idx: u32,
    depth: u32,
) -> i32 {
    let depth = depth as usize;
    if depth >= MAX_JIT_ITERS {
        return 0;
    }
    let ctx = &mut *ctx;
    ctx.flush_active_list();
    let vm = &*ctx.vm;
    let cp = &*ctx.cp;
    let spec = &cp.iter_lists[spec_idx as usize];
    if !spec.has_in_list {
        return 0;
    }
    if list_ptr.is_null() {
        ctx.iter_ptrs.as_mut_ptr().cast::<*const u8>().add(depth).write(std::ptr::null());
        ctx.iter_lens.as_mut_ptr().cast::<u64>().add(depth).write(0);
        return 1;
    }
    let Ok(borrowed) = (*list_ptr).try_borrow() else {
        return 0;
    };
    if borrowed.contents_of().is_some()
        || borrowed.args_of().is_some()
        || borrowed.has_index_hooks()
        || !borrowed.is_plain()
    {
        return 0;
    }
    let Some(storage) = ctx.iter_storage.as_mut() else {
        return 0;
    };
    let buf = &mut storage[depth];
    buf.clear();
    let filter_ty = spec.filter_ty;
    let input_type = spec.input_type;
    buf.reserve(borrowed.items.len());
    if input_type.is_none() {
        if let Some(ty) = filter_ty {
            for item in &borrowed.items {
                if let Value::Ref(id) = item {
                    if id.0 == NULL_OBJ_ID {
                        return 0;
                    }
                    if let Some(o) = vm.obj(*id) {
                        if o.kind != Kind::Appearance
                            && vm.ty_dm_filter != Some(o.ty)
                            && (o.ty == ty || vm.is_subtype(o.ty, ty))
                        {
                            buf.push(id.0);
                        }
                    }
                }
            }
        } else {
            for item in &borrowed.items {
                match item {
                    Value::Ref(id) if id.0 != NULL_OBJ_ID && vm.obj(*id).is_some() => {
                        buf.push(id.0)
                    }
                    _ => return 0,
                }
            }
        }
    } else {
        for item in &borrowed.items {
            if let Some(ty) = filter_ty {
                if !vm.istype(item, ty) {
                    continue;
                }
            }
            if let Some(it) = input_type {
                if !vm.matches_input_type(item, it) {
                    continue;
                }
            }
            match item {
                Value::Ref(id) if id.0 != NULL_OBJ_ID && vm.obj(*id).is_some() => buf.push(id.0),
                _ => return 0,
            }
        }
    }
    ctx.iter_ptrs.as_mut_ptr().cast::<*const u8>().add(depth).write(buf.as_ptr().cast::<u8>());
    ctx.iter_lens.as_mut_ptr().cast::<u64>().add(depth).write(buf.len() as u64);
    1
}

/// Allocate an empty local `DmList` owned by `ctx.local_lists` for `Op::MakeListPos(0)`.
/// Caps per-call allocations at 64 so pathological loops bail cleanly without unbounded growth.
unsafe extern "C" fn jit_make_list_empty(ctx: *mut JitCtx) -> *const ListCell {
    let ctx = &mut *ctx;
    if ctx.local_lists.len() >= 64 {
        return std::ptr::null();
    }
    let rc = ListCell::new_rc(DmList::default());
    let ptr = Rc::as_ptr(&rc);
    ctx.local_lists.push(rc);
    ptr
}

/// Start an unfiltered plain-list value iteration (`for(var/x in L)` with `SLOT_KIND_NUM`).
/// When `need_snapshot == 0`, reads directly from `DmList::items` with zero copy;
/// when `need_snapshot != 0`, clones into `ctx.iter_val_storage[depth]` for mutation safety.
unsafe extern "C" fn jit_iter_start_val(
    ctx: *mut JitCtx,
    list_ptr: *const ListCell,
    depth: u32,
    need_snapshot: u32,
) -> i32 {
    let depth = depth as usize;
    if depth >= MAX_JIT_ITERS {
        return 0;
    }
    let ctx = &mut *ctx;
    ctx.flush_active_list();
    if list_ptr.is_null() {
        ctx.iter_ptrs.as_mut_ptr().cast::<*const u8>().add(depth).write(std::ptr::null());
        ctx.iter_lens.as_mut_ptr().cast::<u64>().add(depth).write(0);
        return 1;
    }
    {
        let Ok(borrowed) = (*list_ptr).try_borrow() else {
            return 0;
        };
        if !borrowed.is_plain() {
            return 0;
        }
        if need_snapshot != 0 {
            let Some(storage) = ctx.iter_val_storage.as_mut() else {
                return 0;
            };
            let buf = &mut storage[depth];
            buf.clear();
            buf.extend(borrowed.items.iter().cloned());
            ctx.iter_ptrs
                .as_mut_ptr()
                .cast::<*const u8>()
                .add(depth)
                .write(buf.as_ptr().cast::<u8>());
            ctx.iter_lens
                .as_mut_ptr()
                .cast::<u64>()
                .add(depth)
                .write(buf.len() as u64);
            return 1;
        }
    }
    // SAFETY: `try_borrow()` succeeded above and was dropped; caller guarantees no list
    // mutation occurs while `need_snapshot == 0`, so `as_ptr()`'s items slice is immutable.
    let raw_dm: *const DmList = (*list_ptr).as_ptr();
    let dm_ref: &DmList = &*raw_dm;
    let slice: &[Value] = &dm_ref.items;
    ctx.iter_ptrs
        .as_mut_ptr()
        .cast::<*const u8>()
        .add(depth)
        .write(slice.as_ptr().cast::<u8>());
    ctx.iter_lens
        .as_mut_ptr()
        .cast::<u64>()
        .add(depth)
        .write(slice.len() as u64);
    1
}

/// Slow path for plain list numeric/null append (`L += v`).
/// Checks out `list_ptr` into `ctx.active_list` (firing `DerefMut` invalidation once) or grows
/// capacity in place when already checked out, so subsequent pushes execute inline with zero FFI.
unsafe extern "C" fn jit_list_push_num_slow(
    ctx: *mut JitCtx,
    list_ptr: *const ListCell,
    val: f32,
    tag: u8,
) -> i32 {
    if list_ptr.is_null() {
        return 0;
    }
    let ctx = &mut *ctx;
    let v = if tag != 0 { Value::Num(val) } else { Value::Null };
    if ctx.active_list.list_ptr == list_ptr && ctx.active_list.writable != 0 {
        let mut vec = Vec::from_raw_parts(
            ctx.active_list.data_ptr,
            ctx.active_list.len,
            ctx.active_list.cap,
        );
        vec.push(v);
        let mut md = ManuallyDrop::new(vec);
        ctx.active_list.data_ptr = md.as_mut_ptr();
        ctx.active_list.len = md.len();
        ctx.active_list.cap = md.capacity();
        return 1;
    }
    ctx.flush_active_list();
    let Ok(mut borrowed) = (*list_ptr).try_borrow_mut() else {
        return 0;
    };
    let Some((mut vec, assoc_empty)) = borrowed.jit_take_items_for_write() else {
        return 0;
    };
    drop(borrowed);
    vec.push(v);
    let mut md = ManuallyDrop::new(vec);
    ctx.active_list.list_ptr = list_ptr;
    ctx.active_list.data_ptr = md.as_mut_ptr();
    ctx.active_list.len = md.len();
    ctx.active_list.cap = md.capacity();
    ctx.active_list.writable = 1;
    ctx.active_list.assoc_empty = u8::from(assoc_empty);
    1
}

/// Plain list `Obj`/null append (`L += obj`), retaining in `gc_list_mode` when tracked.
unsafe extern "C" fn jit_list_push_obj_slow(
    ctx: *mut JitCtx,
    list_ptr: *const ListCell,
    obj_id: u32,
) -> i32 {
    if list_ptr.is_null() {
        return 0;
    }
    let ctx = &mut *ctx;
    let vm = &mut *ctx.vm;
    let val = if obj_id == NULL_OBJ_ID || vm.obj(ObjId(obj_id)).is_none() {
        Value::Null
    } else {
        Value::Ref(ObjId(obj_id))
    };
    if ctx.active_list.list_ptr == list_ptr && ctx.active_list.writable != 0 {
        if val.is_gc() {
            let fake_rc = ManuallyDrop::new(Rc::from_raw(list_ptr));
            vm.gc_list_retain_item(&fake_rc, &val);
        }
        let mut vec = Vec::from_raw_parts(
            ctx.active_list.data_ptr,
            ctx.active_list.len,
            ctx.active_list.cap,
        );
        vec.push(val);
        let mut md = ManuallyDrop::new(vec);
        ctx.active_list.data_ptr = md.as_mut_ptr();
        ctx.active_list.len = md.len();
        ctx.active_list.cap = md.capacity();
        return 1;
    }
    ctx.flush_active_list();
    let Ok(mut borrowed) = (*list_ptr).try_borrow_mut() else {
        return 0;
    };
    let Some((mut vec, assoc_empty)) = borrowed.jit_take_items_for_write() else {
        return 0;
    };
    drop(borrowed);
    if val.is_gc() {
        let fake_rc = ManuallyDrop::new(Rc::from_raw(list_ptr));
        vm.gc_list_retain_item(&fake_rc, &val);
    }
    vec.push(val);
    let mut md = ManuallyDrop::new(vec);
    ctx.active_list.list_ptr = list_ptr;
    ctx.active_list.data_ptr = md.as_mut_ptr();
    ctx.active_list.len = md.len();
    ctx.active_list.cap = md.capacity();
    ctx.active_list.writable = 1;
    ctx.active_list.assoc_empty = u8::from(assoc_empty);
    1
}

/// Slow path for plain list numeric/null index read (`L[idx]`).
/// Checks out `list_ptr` into `ctx.active_list` for read so subsequent reads run inline.
/// Returns `1` (Num), `2` (Null), or `0` (bail).
unsafe extern "C" fn jit_list_get_num(
    ctx: *mut JitCtx,
    list_ptr: *const ListCell,
    idx: f32,
    out_num: *mut f32,
) -> i32 {
    if list_ptr.is_null() || !(idx >= 1.0) {
        return 0;
    }
    let ctx = &mut *ctx;
    if ctx.active_list.list_ptr != list_ptr {
        ctx.flush_active_list();
        let Ok(mut borrowed) = (*list_ptr).try_borrow_mut() else {
            return 0;
        };
        let Some((vec, assoc_empty)) = borrowed.jit_take_items_for_read() else {
            return 0;
        };
        drop(borrowed);
        let mut md = ManuallyDrop::new(vec);
        ctx.active_list.list_ptr = list_ptr;
        ctx.active_list.data_ptr = md.as_mut_ptr();
        ctx.active_list.len = md.len();
        ctx.active_list.cap = md.capacity();
        ctx.active_list.writable = 0;
        ctx.active_list.assoc_empty = u8::from(assoc_empty);
    }
    let i = idx as usize;
    if i == 0 || i > ctx.active_list.len {
        return 0;
    }
    match &*ctx.active_list.data_ptr.add(i - 1) {
        Value::Num(n) => {
            *out_num = *n;
            1
        }
        Value::Null => {
            *out_num = 0.0;
            2
        }
        _ => 0,
    }
}

/// Slow path for plain list numeric/null index write (`L[idx] = v`).
/// Validates bounds, plainness, and empty `assoc` BEFORE mutating. Checks out `list_ptr`
/// for write so subsequent overwrites execute inline with zero FFI.
unsafe extern "C" fn jit_list_set_num_slow(
    ctx: *mut JitCtx,
    list_ptr: *const ListCell,
    idx: f32,
    val: f32,
    tag: u8,
) -> i32 {
    if list_ptr.is_null() || !(idx >= 1.0) {
        return 0;
    }
    let ctx = &mut *ctx;
    if ctx.active_list.list_ptr != list_ptr || ctx.active_list.writable == 0 {
        ctx.flush_active_list();
        {
            let Ok(borrowed) = (*list_ptr).try_borrow() else {
                return 0;
            };
            let i = idx as usize;
            if !borrowed.is_plain() || !borrowed.assoc.is_empty() || i == 0 || i > borrowed.items.len() {
                return 0;
            }
        }
        let Ok(mut borrowed) = (*list_ptr).try_borrow_mut() else {
            return 0;
        };
        let Some((vec, assoc_empty)) = borrowed.jit_take_items_for_write() else {
            return 0;
        };
        drop(borrowed);
        let mut md = ManuallyDrop::new(vec);
        ctx.active_list.list_ptr = list_ptr;
        ctx.active_list.data_ptr = md.as_mut_ptr();
        ctx.active_list.len = md.len();
        ctx.active_list.cap = md.capacity();
        ctx.active_list.writable = 1;
        ctx.active_list.assoc_empty = u8::from(assoc_empty);
    }
    if ctx.active_list.assoc_empty == 0 {
        return 0;
    }
    let i = idx as usize;
    if i == 0 || i > ctx.active_list.len {
        return 0;
    }
    let new_v = if tag != 0 { Value::Num(val) } else { Value::Null };
    let old = std::mem::replace(&mut *ctx.active_list.data_ptr.add(i - 1), new_v);
    if old.is_gc() {
        let vm = &mut *ctx.vm;
        let fake_rc = ManuallyDrop::new(Rc::from_raw(list_ptr));
        vm.gc_list_release_item(&fake_rc, &old);
    }
    1
}

/// Plain list `Obj`/null index read (`L[idx]`). Returns `1` (ok) or `0` (bail).
unsafe extern "C" fn jit_list_get_obj(
    ctx: *mut JitCtx,
    list_ptr: *const ListCell,
    idx: f32,
    out_obj: *mut u32,
) -> i32 {
    if list_ptr.is_null() {
        return 0;
    }
    (*ctx).flush_active_list_if(list_ptr);
    let Ok(borrowed) = (*list_ptr).try_borrow() else {
        return 0;
    };
    if !borrowed.is_plain() || !(idx >= 1.0) {
        return 0;
    }
    let i = idx as usize;
    if i == 0 || i > borrowed.items.len() {
        return 0;
    }
    let vm = &*(*ctx).vm;
    match borrowed.items[i - 1] {
        Value::Null => {
            *out_obj = NULL_OBJ_ID;
            1
        }
        Value::Ref(id) => {
            if id.0 == NULL_OBJ_ID {
                return 0;
            }
            *out_obj = if vm.obj(id).is_some() {
                id.0
            } else {
                NULL_OBJ_ID
            };
            1
        }
        _ => 0,
    }
}

/// `L.len` field read on a plain list. Null list bails so DM raises `"Cannot read null.len"`.
unsafe extern "C" fn jit_list_len(
    ctx: *mut JitCtx,
    list_ptr: *const ListCell,
    out_num: *mut f32,
) -> i32 {
    if list_ptr.is_null() {
        return 0;
    }
    let ctx = &mut *ctx;
    if ctx.active_list.list_ptr == list_ptr {
        *out_num = ctx.active_list.len as f32;
        return 1;
    }
    let Ok(borrowed) = (*list_ptr).try_borrow() else {
        return 0;
    };
    if !borrowed.is_plain() {
        return 0;
    }
    *out_num = borrowed.items.len() as f32;
    1
}

/// `length(L)` builtin on a nullable list. `length(null) == 0`. Supports plain lists and alists.
unsafe extern "C" fn jit_length_list(
    ctx: *mut JitCtx,
    list_ptr: *const ListCell,
    out_num: *mut f32,
) -> i32 {
    if list_ptr.is_null() {
        *out_num = 0.0;
        return 1;
    }
    let ctx = &mut *ctx;
    if ctx.active_list.list_ptr == list_ptr {
        *out_num = ctx.active_list.len as f32;
        return 1;
    }
    let Ok(borrowed) = (*list_ptr).try_borrow() else {
        return 0;
    };
    if borrowed.has_index_hooks() {
        return 0;
    }
    *out_num = borrowed.items.len() as f32;
    1
}

/// `length(obj)` guard: returns `1` (result `0.0`) for non-vector objects, `0` (bail) for `/vector`.
unsafe extern "C" fn jit_length_obj_ok(ctx: *mut JitCtx, obj_id: u32) -> i32 {
    if obj_id == NULL_OBJ_ID {
        return 1;
    }
    let vm = &*(*ctx).vm;
    match vm.obj(ObjId(obj_id)) {
        Some(obj) if vm.has_type_flag(obj.ty, tflags::VECTOR) => 0,
        _ => 1,
    }
}

/// `values_sum(L)` builtin on a nullable list (plain list or alist). `values_sum(null) == 0`.
unsafe extern "C" fn jit_values_sum(
    ctx: *mut JitCtx,
    list_ptr: *const ListCell,
    out_num: *mut f32,
) -> i32 {
    if list_ptr.is_null() {
        *out_num = 0.0;
        return 1;
    }
    (*ctx).flush_active_list_if(list_ptr);
    {
        let Ok(borrowed) = (*list_ptr).try_borrow() else {
            return 0;
        };
        if borrowed.has_index_hooks() {
            return 0;
        }
    }
    // SAFETY: `list_ptr` comes from a live `Rc<ListCell>` held by the caller/heap for the
    // duration of this read-only JIT call. `ManuallyDrop` ensures the strong count is neither
    // incremented nor decremented, and `try_borrow()` above guaranteed no active RefMut borrow.
    let fake_val = ManuallyDrop::new(Value::List(Rc::from_raw(list_ptr)));
    *out_num = fake_val.values_sum();
    1
}

/// Slow fallback for `Kind` lookup (e.g., `test_high_objs`). Returns `Kind as i32` or `-1`.
unsafe extern "C" fn jit_obj_kind(ctx: *mut JitCtx, obj_id: u32) -> i32 {
    if obj_id == NULL_OBJ_ID {
        return -1;
    }
    let vm = &*(*ctx).vm;
    vm.obj(ObjId(obj_id)).map_or(-1, |o| o.kind as i32)
}

/// `istype(obj, /path)` subtype check matching `Vm::istype` (excludes Appearance and `/dm_filter`).
unsafe extern "C" fn jit_istype_obj(ctx: *mut JitCtx, obj_id: u32, expected_ty: u32) -> i32 {
    if obj_id == NULL_OBJ_ID {
        return 0;
    }
    let vm = &*(*ctx).vm;
    let target = NodeIndex::new(expected_ty as usize);
    vm.reflected_type(ObjId(obj_id))
        .is_some_and(|ty| vm.is_subtype(ty, target)) as i32
}

/// `istype(obj, target_obj)` matching `Vm::istype_against`.
unsafe extern "C" fn jit_istype_obj_obj(ctx: *mut JitCtx, obj_id: u32, target_id: u32) -> i32 {
    if obj_id == NULL_OBJ_ID || target_id == NULL_OBJ_ID {
        return 0;
    }
    let vm = &*(*ctx).vm;
    let Some(target) = vm.obj(ObjId(target_id)) else {
        return 0;
    };
    vm.istype(&Value::Ref(ObjId(obj_id)), target.ty) as i32
}

/// `istype(list, /path)` matching `Vm::istype` for `/list` vs `/alist` vs filters.
/// Returns `0` (false), `1` (true), or `-1` (bail on borrow conflict).
unsafe extern "C" fn jit_istype_list(
    ctx: *mut JitCtx,
    list_ptr: *const ListCell,
    expected_ty: u32,
) -> i32 {
    if list_ptr.is_null() {
        return 0;
    }
    (*ctx).flush_active_list_if(list_ptr);
    let Ok(borrowed) = (*list_ptr).try_borrow() else {
        return -1;
    };
    let vm = &*(*ctx).vm;
    match vm.type_path(NodeIndex::new(expected_ty as usize)) {
        "/list" => (!borrowed.alist && borrowed.filters_of().is_none()) as i32,
        "/alist" => borrowed.alist as i32,
        _ => 0,
    }
}

/// `Obj ~= Obj` / `Obj ~= Null` / `Null ~= Obj` matching `Vm::binop(Equiv)` + `Vm::equiv`.
/// Returns `1` (equiv), `0` (not equiv), or `-1` (bail when LHS has `operator~=`/`~!`/`<=>`).
unsafe extern "C" fn jit_equiv_obj(ctx: *mut JitCtx, id_a: u32, id_b: u32) -> i32 {
    let vm = &*(*ctx).vm;
    let va = if id_a == NULL_OBJ_ID || vm.obj(ObjId(id_a)).is_none() {
        Value::Null
    } else {
        Value::Ref(ObjId(id_a))
    };
    let vb = if id_b == NULL_OBJ_ID || vm.obj(ObjId(id_b)).is_none() {
        Value::Null
    } else {
        Value::Ref(ObjId(id_b))
    };
    if matches!(va, Value::Ref(_))
        && (vm.overload(&va, "operator~=")
            || vm.overload(&va, "operator~!")
            || vm.overload(&va, "operator<=>"))
    {
        return -1;
    }
    vm.equiv(&va, &vb) as i32
}

unsafe extern "C" fn jit_fmodf(a: f32, b: f32) -> f32 {
    a % b
}

unsafe extern "C" fn jit_powf(a: f32, b: f32) -> f32 {
    a.powf(b)
}

unsafe extern "C" fn jit_clamp(v: f32, first: f32, second: f32) -> f32 {
    crate::natives::math::clamp_number(v, first, second)
}

unsafe extern "C" fn jit_sin(deg: f32) -> f32 {
    crate::natives::math::deg_sin_cos(deg).0
}

unsafe extern "C" fn jit_cos(deg: f32) -> f32 {
    crate::natives::math::deg_sin_cos(deg).1
}

unsafe extern "C" fn jit_tan(deg: f32) -> f32 {
    crate::natives::math::dm_tan(deg)
}

unsafe extern "C" fn jit_arctan1(x: f32) -> f32 {
    crate::natives::math::dm_arctan(x)
}

unsafe extern "C" fn jit_arctan2(x: f32, y: f32) -> f32 {
    crate::natives::math::dm_arctan2(x, y)
}

unsafe extern "C" fn jit_log1(x: f32, out: *mut f32) -> i32 {
    if x <= 0.0 {
        return 0;
    }
    *out = x.ln();
    1
}

unsafe extern "C" fn jit_log2(base: f32, x: f32, out: *mut f32) -> i32 {
    if base <= 0.0 || base == 1.0 || x <= 0.0 {
        return 0;
    }
    *out = x.ln() / base.ln();
    1
}

unsafe extern "C" fn jit_assign_shl(a: f32, b: f32) -> f32 {
    dm::bits::assign_shl(a, b)
}

unsafe extern "C" fn jit_assign_shr(a: f32, b: f32) -> f32 {
    dm::bits::assign_shr(a, b)
}

// ---------------------------------------------------------------------------
// Thread-local Cranelift JIT engine
// ---------------------------------------------------------------------------

struct HelperIds {
    read_num_field: FuncId,
    write_num_field: FuncId,
    read_coord_field: FuncId,
    read_obj_field: FuncId,
    read_list_field: FuncId,
    read_transform_ro: FuncId,
    get_step: FuncId,
    get_dist: FuncId,
    get_dir: FuncId,
    read_global_num: FuncId,
    make_list_empty: FuncId,
    iter_start: FuncId,
    iter_start_val: FuncId,
    list_push_num_slow: FuncId,
    list_push_obj_slow: FuncId,
    list_get_num: FuncId,
    list_set_num_slow: FuncId,
    list_get_obj: FuncId,
    list_len: FuncId,
    length_list: FuncId,
    length_obj_ok: FuncId,
    values_sum: FuncId,
    obj_kind: FuncId,
    istype_obj: FuncId,
    istype_obj_obj: FuncId,
    istype_list: FuncId,
    equiv_obj: FuncId,
    fmodf: FuncId,
    powf: FuncId,
    clamp: FuncId,
    sin: FuncId,
    cos: FuncId,
    tan: FuncId,
    arctan1: FuncId,
    arctan2: FuncId,
    log1: FuncId,
    log2: FuncId,
    assign_shl: FuncId,
    assign_shr: FuncId,
}

struct LocalHelpers {
    read_num_field: FuncRef,
    write_num_field: FuncRef,
    read_coord_field: FuncRef,
    read_obj_field: FuncRef,
    read_list_field: FuncRef,
    read_transform_ro: FuncRef,
    get_step: FuncRef,
    get_dist: FuncRef,
    get_dir: FuncRef,
    read_global_num: FuncRef,
    make_list_empty: FuncRef,
    iter_start: FuncRef,
    iter_start_val: FuncRef,
    list_push_num_slow: FuncRef,
    list_push_obj_slow: FuncRef,
    list_get_num: FuncRef,
    list_set_num_slow: FuncRef,
    list_get_obj: FuncRef,
    list_len: FuncRef,
    length_list: FuncRef,
    length_obj_ok: FuncRef,
    values_sum: FuncRef,
    obj_kind: FuncRef,
    istype_obj: FuncRef,
    istype_obj_obj: FuncRef,
    istype_list: FuncRef,
    equiv_obj: FuncRef,
    fmodf: FuncRef,
    powf: FuncRef,
    clamp: FuncRef,
    sin: FuncRef,
    cos: FuncRef,
    tan: FuncRef,
    arctan1: FuncRef,
    arctan2: FuncRef,
    log1: FuncRef,
    log2: FuncRef,
    assign_shl: FuncRef,
    assign_shr: FuncRef,
}

impl LocalHelpers {
    fn declare(module: &mut JITModule, ids: &HelperIds, func: &mut cranelift_codegen::ir::Function) -> Self {
        Self {
            read_num_field: module.declare_func_in_func(ids.read_num_field, func),
            write_num_field: module.declare_func_in_func(ids.write_num_field, func),
            read_coord_field: module.declare_func_in_func(ids.read_coord_field, func),
            read_obj_field: module.declare_func_in_func(ids.read_obj_field, func),
            read_list_field: module.declare_func_in_func(ids.read_list_field, func),
            read_transform_ro: module.declare_func_in_func(ids.read_transform_ro, func),
            get_step: module.declare_func_in_func(ids.get_step, func),
            get_dist: module.declare_func_in_func(ids.get_dist, func),
            get_dir: module.declare_func_in_func(ids.get_dir, func),
            read_global_num: module.declare_func_in_func(ids.read_global_num, func),
            make_list_empty: module.declare_func_in_func(ids.make_list_empty, func),
            iter_start: module.declare_func_in_func(ids.iter_start, func),
            iter_start_val: module.declare_func_in_func(ids.iter_start_val, func),
            list_push_num_slow: module.declare_func_in_func(ids.list_push_num_slow, func),
            list_push_obj_slow: module.declare_func_in_func(ids.list_push_obj_slow, func),
            list_get_num: module.declare_func_in_func(ids.list_get_num, func),
            list_set_num_slow: module.declare_func_in_func(ids.list_set_num_slow, func),
            list_get_obj: module.declare_func_in_func(ids.list_get_obj, func),
            list_len: module.declare_func_in_func(ids.list_len, func),
            length_list: module.declare_func_in_func(ids.length_list, func),
            length_obj_ok: module.declare_func_in_func(ids.length_obj_ok, func),
            values_sum: module.declare_func_in_func(ids.values_sum, func),
            obj_kind: module.declare_func_in_func(ids.obj_kind, func),
            istype_obj: module.declare_func_in_func(ids.istype_obj, func),
            istype_obj_obj: module.declare_func_in_func(ids.istype_obj_obj, func),
            istype_list: module.declare_func_in_func(ids.istype_list, func),
            equiv_obj: module.declare_func_in_func(ids.equiv_obj, func),
            fmodf: module.declare_func_in_func(ids.fmodf, func),
            powf: module.declare_func_in_func(ids.powf, func),
            clamp: module.declare_func_in_func(ids.clamp, func),
            sin: module.declare_func_in_func(ids.sin, func),
            cos: module.declare_func_in_func(ids.cos, func),
            tan: module.declare_func_in_func(ids.tan, func),
            arctan1: module.declare_func_in_func(ids.arctan1, func),
            arctan2: module.declare_func_in_func(ids.arctan2, func),
            log1: module.declare_func_in_func(ids.log1, func),
            log2: module.declare_func_in_func(ids.log2, func),
            assign_shl: module.declare_func_in_func(ids.assign_shl, func),
            assign_shr: module.declare_func_in_func(ids.assign_shr, func),
        }
    }
}

struct JitEngine {
    module: JITModule,
    fbx: FunctionBuilderContext,
    helpers: HelperIds,
    next_id: u64,
    compiled: Vec<Box<JitCompiled>>,
    osr_tables: Vec<Box<OsrProcTable>>,
    osr_unit_count: usize,
}

impl JitEngine {
    fn new() -> Option<Self> {
        let mut flag_builder = settings::builder();
        flag_builder.set("opt_level", "speed").ok()?;
        flag_builder.set("use_colocated_libcalls", "false").ok()?;
        let is_pic = if cfg!(target_arch = "x86_64") {
            "true"
        } else {
            "false"
        };
        flag_builder.set("is_pic", is_pic).ok()?;
        let isa_builder = cranelift_native::builder().ok()?;
        let isa = isa_builder
            .finish(settings::Flags::new(flag_builder))
            .ok()?;
        let mut builder = JITBuilder::with_isa(isa, cranelift_module::default_libcall_names());
        builder.symbol("dmrun_jit_read_num_field", jit_read_num_field as *const u8);
        builder.symbol("dmrun_jit_write_num_field", jit_write_num_field as *const u8);
        builder.symbol("dmrun_jit_read_coord_field", jit_read_coord_field as *const u8);
        builder.symbol("dmrun_jit_read_obj_field", jit_read_obj_field as *const u8);
        builder.symbol("dmrun_jit_read_list_field", jit_read_list_field as *const u8);
        builder.symbol("dmrun_jit_read_transform_ro", jit_read_transform_ro as *const u8);
        builder.symbol("dmrun_jit_get_step", jit_get_step as *const u8);
        builder.symbol("dmrun_jit_get_dist", jit_get_dist as *const u8);
        builder.symbol("dmrun_jit_get_dir", jit_get_dir as *const u8);
        builder.symbol("dmrun_jit_read_global_num", jit_read_global_num as *const u8);
        builder.symbol("dmrun_jit_make_list_empty", jit_make_list_empty as *const u8);
        builder.symbol("dmrun_jit_iter_start", jit_iter_start as *const u8);
        builder.symbol("dmrun_jit_iter_start_val", jit_iter_start_val as *const u8);
        builder.symbol("dmrun_jit_list_push_num_slow", jit_list_push_num_slow as *const u8);
        builder.symbol("dmrun_jit_list_push_obj_slow", jit_list_push_obj_slow as *const u8);
        builder.symbol("dmrun_jit_list_get_num", jit_list_get_num as *const u8);
        builder.symbol("dmrun_jit_list_set_num_slow", jit_list_set_num_slow as *const u8);
        builder.symbol("dmrun_jit_list_get_obj", jit_list_get_obj as *const u8);
        builder.symbol("dmrun_jit_list_len", jit_list_len as *const u8);
        builder.symbol("dmrun_jit_length_list", jit_length_list as *const u8);
        builder.symbol("dmrun_jit_length_obj_ok", jit_length_obj_ok as *const u8);
        builder.symbol("dmrun_jit_values_sum", jit_values_sum as *const u8);
        builder.symbol("dmrun_jit_obj_kind", jit_obj_kind as *const u8);
        builder.symbol("dmrun_jit_istype_obj", jit_istype_obj as *const u8);
        builder.symbol("dmrun_jit_istype_obj_obj", jit_istype_obj_obj as *const u8);
        builder.symbol("dmrun_jit_istype_list", jit_istype_list as *const u8);
        builder.symbol("dmrun_jit_equiv_obj", jit_equiv_obj as *const u8);
        builder.symbol("dmrun_jit_fmodf", jit_fmodf as *const u8);
        builder.symbol("dmrun_jit_powf", jit_powf as *const u8);
        builder.symbol("dmrun_jit_clamp", jit_clamp as *const u8);
        builder.symbol("dmrun_jit_sin", jit_sin as *const u8);
        builder.symbol("dmrun_jit_cos", jit_cos as *const u8);
        builder.symbol("dmrun_jit_tan", jit_tan as *const u8);
        builder.symbol("dmrun_jit_arctan1", jit_arctan1 as *const u8);
        builder.symbol("dmrun_jit_arctan2", jit_arctan2 as *const u8);
        builder.symbol("dmrun_jit_log1", jit_log1 as *const u8);
        builder.symbol("dmrun_jit_log2", jit_log2 as *const u8);
        builder.symbol("dmrun_jit_assign_shl", jit_assign_shl as *const u8);
        builder.symbol("dmrun_jit_assign_shr", jit_assign_shr as *const u8);
        let mut module = JITModule::new(builder);
        let ptr_ty = module.target_config().pointer_type();

        let decl = |module: &mut JITModule,
                    name: &str,
                    params: &[types::Type],
                    ret: types::Type|
         -> Option<FuncId> {
            let mut sig = module.make_signature();
            for &p in params {
                sig.params.push(AbiParam::new(p));
            }
            sig.returns.push(AbiParam::new(ret));
            module.declare_function(name, Linkage::Import, &sig).ok()
        };

        let helpers = HelperIds {
            read_num_field: decl(
                &mut module,
                "dmrun_jit_read_num_field",
                &[ptr_ty, types::I32, types::I32, types::I32, ptr_ty],
                types::I32,
            )?,
            write_num_field: decl(
                &mut module,
                "dmrun_jit_write_num_field",
                &[ptr_ty, types::I32, types::I32, types::I32, types::I32, types::F32, ptr_ty],
                types::I32,
            )?,
            read_coord_field: decl(
                &mut module,
                "dmrun_jit_read_coord_field",
                &[ptr_ty, types::I32, types::I32, ptr_ty],
                types::I32,
            )?,
            read_obj_field: decl(
                &mut module,
                "dmrun_jit_read_obj_field",
                &[ptr_ty, types::I32, types::I32, ptr_ty],
                types::I32,
            )?,
            read_list_field: decl(
                &mut module,
                "dmrun_jit_read_list_field",
                &[ptr_ty, types::I32, types::I32, ptr_ty],
                types::I32,
            )?,
            read_transform_ro: decl(
                &mut module,
                "dmrun_jit_read_transform_ro",
                &[ptr_ty, types::I32, ptr_ty],
                types::I32,
            )?,
            get_step: decl(
                &mut module,
                "dmrun_jit_get_step",
                &[ptr_ty, types::I32, types::F32],
                types::I32,
            )?,
            get_dist: decl(
                &mut module,
                "dmrun_jit_get_dist",
                &[ptr_ty, types::I32, types::I32, ptr_ty],
                types::I32,
            )?,
            get_dir: decl(
                &mut module,
                "dmrun_jit_get_dir",
                &[ptr_ty, types::I32, types::I32, ptr_ty],
                types::I32,
            )?,
            read_global_num: decl(
                &mut module,
                "dmrun_jit_read_global_num",
                &[ptr_ty, types::I32, ptr_ty],
                types::I32,
            )?,
            make_list_empty: decl(
                &mut module,
                "dmrun_jit_make_list_empty",
                &[ptr_ty],
                ptr_ty,
            )?,
            iter_start: decl(
                &mut module,
                "dmrun_jit_iter_start",
                &[ptr_ty, ptr_ty, types::I32, types::I32],
                types::I32,
            )?,
            iter_start_val: decl(
                &mut module,
                "dmrun_jit_iter_start_val",
                &[ptr_ty, ptr_ty, types::I32, types::I32],
                types::I32,
            )?,
            list_push_num_slow: decl(
                &mut module,
                "dmrun_jit_list_push_num_slow",
                &[ptr_ty, ptr_ty, types::F32, types::I8],
                types::I32,
            )?,
            list_push_obj_slow: decl(
                &mut module,
                "dmrun_jit_list_push_obj_slow",
                &[ptr_ty, ptr_ty, types::I32],
                types::I32,
            )?,
            list_get_num: decl(
                &mut module,
                "dmrun_jit_list_get_num",
                &[ptr_ty, ptr_ty, types::F32, ptr_ty],
                types::I32,
            )?,
            list_set_num_slow: decl(
                &mut module,
                "dmrun_jit_list_set_num_slow",
                &[ptr_ty, ptr_ty, types::F32, types::F32, types::I8],
                types::I32,
            )?,
            list_get_obj: decl(
                &mut module,
                "dmrun_jit_list_get_obj",
                &[ptr_ty, ptr_ty, types::F32, ptr_ty],
                types::I32,
            )?,
            list_len: decl(
                &mut module,
                "dmrun_jit_list_len",
                &[ptr_ty, ptr_ty, ptr_ty],
                types::I32,
            )?,
            length_list: decl(
                &mut module,
                "dmrun_jit_length_list",
                &[ptr_ty, ptr_ty, ptr_ty],
                types::I32,
            )?,
            length_obj_ok: decl(
                &mut module,
                "dmrun_jit_length_obj_ok",
                &[ptr_ty, types::I32],
                types::I32,
            )?,
            values_sum: decl(
                &mut module,
                "dmrun_jit_values_sum",
                &[ptr_ty, ptr_ty, ptr_ty],
                types::I32,
            )?,
            obj_kind: decl(
                &mut module,
                "dmrun_jit_obj_kind",
                &[ptr_ty, types::I32],
                types::I32,
            )?,
            istype_obj: decl(
                &mut module,
                "dmrun_jit_istype_obj",
                &[ptr_ty, types::I32, types::I32],
                types::I32,
            )?,
            istype_obj_obj: decl(
                &mut module,
                "dmrun_jit_istype_obj_obj",
                &[ptr_ty, types::I32, types::I32],
                types::I32,
            )?,
            istype_list: decl(
                &mut module,
                "dmrun_jit_istype_list",
                &[ptr_ty, ptr_ty, types::I32],
                types::I32,
            )?,
            equiv_obj: decl(
                &mut module,
                "dmrun_jit_equiv_obj",
                &[ptr_ty, types::I32, types::I32],
                types::I32,
            )?,
            fmodf: decl(
                &mut module,
                "dmrun_jit_fmodf",
                &[types::F32, types::F32],
                types::F32,
            )?,
            powf: decl(
                &mut module,
                "dmrun_jit_powf",
                &[types::F32, types::F32],
                types::F32,
            )?,
            clamp: decl(
                &mut module,
                "dmrun_jit_clamp",
                &[types::F32, types::F32, types::F32],
                types::F32,
            )?,
            sin: decl(&mut module, "dmrun_jit_sin", &[types::F32], types::F32)?,
            cos: decl(&mut module, "dmrun_jit_cos", &[types::F32], types::F32)?,
            tan: decl(&mut module, "dmrun_jit_tan", &[types::F32], types::F32)?,
            arctan1: decl(&mut module, "dmrun_jit_arctan1", &[types::F32], types::F32)?,
            arctan2: decl(
                &mut module,
                "dmrun_jit_arctan2",
                &[types::F32, types::F32],
                types::F32,
            )?,
            log1: decl(
                &mut module,
                "dmrun_jit_log1",
                &[types::F32, ptr_ty],
                types::I32,
            )?,
            log2: decl(
                &mut module,
                "dmrun_jit_log2",
                &[types::F32, types::F32, ptr_ty],
                types::I32,
            )?,
            assign_shl: decl(
                &mut module,
                "dmrun_jit_assign_shl",
                &[types::F32, types::F32],
                types::F32,
            )?,
            assign_shr: decl(
                &mut module,
                "dmrun_jit_assign_shr",
                &[types::F32, types::F32],
                types::F32,
            )?,
        };

        Some(Self {
            module,
            fbx: FunctionBuilderContext::new(),
            helpers,
            next_id: 0,
            compiled: Vec::new(),
            osr_tables: Vec::new(),
            osr_unit_count: 0,
        })
    }
}

thread_local! {
    static JIT_ENGINE: RefCell<Option<Option<JitEngine>>> = const { RefCell::new(None) };
}

// ---------------------------------------------------------------------------
// Static Bytecode Analysis & Abstract Stack/Type Verification
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BodyMode {
    WholeProc,
    Inlined {
        depth: usize,
    },
    Osr {
        header_pc: usize,
        latch_pc: usize,
        entry_rdepth: usize,
    },
}

#[derive(Clone, Copy, Debug)]
enum ReceiverGuard {
    NoneGlobal,
    CallerSrcNull,
    CallerSrcTypeGlobal(u32),
    RecvObjType(u32),
}

struct InlinedCallPlan {
    callee: Rc<CProc>,
    callee_ops: Vec<Op>,
    analyzed: Box<AnalyzedBody>,
    argc: usize,
    guard: ReceiverGuard,
    ret_kind: ValKind,
}

enum InlineLookup {
    Ready(InlinedCallPlan),
    Unwarmed,
    NotInlinable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PcState {
    stack: Vec<ValKind>,
    switch_stack: Vec<ValKind>,
    range_depth: usize,
    iter_depth: usize,
    /// WholeProc/Inlined: true once ANY heap write has occurred on any path to this PC.
    /// Osr: true once ANY heap/slot/range mutation has occurred since `clean_pc`
    /// (resets to `false` at every `sp == 0, sw == 0, rdepth == entry_rdepth` PC).
    written: bool,
    /// Osr only: latest clean `sp == 0, sw == 0, rdepth == entry_rdepth` PC.
    clean_pc: usize,
}

struct AnalyzedBody {
    slot_kinds: Vec<u8>,
    param_kinds: [u8; MAX_JIT_PARAMS],
    /// Output kind (`FIELD_KIND_*`) for each field/index-reading PC.
    field_kinds: Vec<u8>,
    /// Dedicated `JitFieldICCache` slot index inside root `mono_caches` for numeric field
    /// reads and A1 field writes (`u32::MAX` if unused).
    mono_cache_slots: Vec<u32>,
    total_mono_caches: usize,
    /// Statically resolved declared type for each `Op::IsTypeDeclared` PC (`Some(ty)` or `None`).
    declared_types: Vec<Option<Option<NodeIndex>>>,
    /// Speculatively inlined callees indexed by PC.
    inlined_calls: Vec<Option<InlinedCallPlan>>,
    /// For OSR: true for PCs that are cold-branch side-exit targets.
    cold_exits: Vec<bool>,
    /// Joined return `ValKind` across all reachable `Ret`/`RetVoid` (used by B1 inlining).
    ret_kind: ValKind,
    needs_src_obj: bool,
    needs_outer_range: bool,
    has_writes: bool,
    /// True iff any list-mutating opcode is reachable inside an active `for(... in ...)` loop.
    list_mutated_during_iter: bool,
    /// True iff at least one `for(var/x in L)` iterates `SLOT_KIND_NUM` values.
    has_val_iters: bool,
    /// Upper bound on straight-line `Stmt` count (including inlined callees) for tail-write budget guard.
    straight_line_budget: u64,
    max_inline_depth: usize,
    max_stack: usize,
    max_ranges: usize,
    max_iters: usize,
    max_switches: usize,
    leaders: Vec<bool>,
    entry_states: Vec<Option<PcState>>,
    num_import_slots: Vec<u16>,
    obj_import_slots: Vec<u16>,
    list_import_slots: Vec<u16>,
}

enum AnalyzeOutcome<T> {
    Ready(T),
    DeferForWarmIC,
    Reject,
}

enum SinglePassOutcome {
    Ready(AnalyzedBody),
    DeferForWarmIC,
    PruneAt(usize),
    Reject,
}

#[inline]
fn is_supported_write_aop(aop: AssignOp) -> bool {
    matches!(
        aop,
        AssignOp::Assign
            | AssignOp::AddAssign
            | AssignOp::SubAssign
            | AssignOp::MulAssign
            | AssignOp::DivAssign
            | AssignOp::ModAssign
    )
}

#[inline]
fn assign_op_byte(aop: AssignOp) -> u8 {
    match aop {
        AssignOp::Assign => 0,
        AssignOp::AddAssign => 1,
        AssignOp::SubAssign => 2,
        AssignOp::MulAssign => 3,
        AssignOp::DivAssign => 4,
        AssignOp::ModAssign => 5,
        _ => 0,
    }
}

const RT_SLOT_UNSUPPORTED: u8 = 255;

#[inline]
fn runtime_slot_kind(v: &Value) -> u8 {
    match v {
        Value::Num(_) => SLOT_KIND_NUM,
        Value::Ref(_) => SLOT_KIND_OBJ,
        Value::List(_) => SLOT_KIND_LIST,
        Value::Null => SLOT_KIND_UNUSED,
        _ => RT_SLOT_UNSUPPORTED,
    }
}

#[inline]
fn val_kind_to_infer(vk: ValKind) -> InferSrc {
    match vk {
        ValKind::Null => InferSrc::Null,
        ValKind::NumOrNull => InferSrc::Num,
        ValKind::Obj => InferSrc::Obj,
        ValKind::List | ValKind::Path(_) | ValKind::Transform => InferSrc::Unknown,
    }
}

#[inline]
fn val_kind_matches_slot_kind(vk: ValKind, sk: u8) -> bool {
    match sk {
        SLOT_KIND_UNUSED => true,
        SLOT_KIND_NUM => matches!(vk, ValKind::NumOrNull | ValKind::Null),
        SLOT_KIND_OBJ => matches!(vk, ValKind::Obj | ValKind::Null),
        SLOT_KIND_LIST => matches!(vk, ValKind::List | ValKind::Null),
        _ => false,
    }
}

/// True iff `op` at `pc` can branch to `bailout_block` / `fail_blk` at runtime.
/// Used to enforce zero-double-write safety: no bailout-capable op may follow a
/// heap write in WholeProc/Inlined, or any mutation before the next `sp == 0`
/// commit point in Loop OSR.
fn op_can_bail(
    op: Op,
    pc: usize,
    entry_st: &PcState,
    slot_kinds: &[u8],
    declared_ty: Option<Option<NodeIndex>>,
    mode: BodyMode,
) -> bool {
    let sp = entry_st.stack.len();
    match op {
        Op::Add
        | Op::Div
        | Op::Mod
        | Op::FloatMod
        | Op::Pow
        | Op::BitAnd
        | Op::BitOr
        | Op::BitXor
        | Op::LShift
        | Op::RShift
        | Op::BitNot
        | Op::IncrSlot(_, _)
        | Op::IncrSlotPop(_, _)
        | Op::SlotAddNum(_)
        | Op::SlotSubNum(_)
        | Op::SlotAddSlot(_, _)
        | Op::SlotCompound(_)
        | Op::LoadGlobal(_)
        | Op::LoadSlotField(_, _)
        | Op::AddSlotField(_, _)
        | Op::LoadSelfField(_)
        | Op::LoadInstanceVar(_)
        | Op::GetField(_)
        | Op::GetIndex
        | Op::LoadSlotIndex(_, _)
        | Op::SetIndex
        | Op::SetIndexPop
        | Op::SetSlotIndexPop(_, _)
        | Op::MakeListPos(_)
        | Op::StoreSelfField(_)
        | Op::SelfFieldCompound(_, _)
        | Op::SelfFieldCompoundPop(_, _)
        | Op::SetField(_)
        | Op::SetFieldPop(_)
        | Op::FieldCompound(_)
        | Op::CallGlobalPos(_)
        | Op::CallUnscopedPos(_)
        | Op::CallProcPos(_)
        | Op::SelfMethod0(_)
        | Op::SlotMethod0(_, _)
        | Op::RangeInit
        | Op::IterStart(_) => true,
        Op::SlotAddConst(s, _) => slot_kinds.get(s as usize).copied() == Some(SLOT_KIND_LIST),
        Op::IterNextSlot(s, _) => slot_kinds.get(s as usize).copied() == Some(SLOT_KIND_NUM),
        Op::Equiv | Op::NotEquiv => {
            matches!(entry_st.stack.get(sp.wrapping_sub(1)), Some(ValKind::Obj))
                || matches!(entry_st.stack.get(sp.wrapping_sub(2)), Some(ValKind::Obj))
        }
        Op::IsTypeDeclared(_) => {
            matches!(entry_st.stack.get(sp.wrapping_sub(1)), Some(ValKind::List))
                && matches!(declared_ty, Some(Some(_)))
        }
        Op::CallNative(nop, argc) => match nop {
            NativeOp::Sqrt | NativeOp::Log | NativeOp::Clamp | NativeOp::GetDist | NativeOp::GetDir => {
                true
            }
            NativeOp::Round => argc == 2,
            NativeOp::Length => {
                matches!(
                    entry_st.stack.get(sp.wrapping_sub(1)),
                    Some(ValKind::List | ValKind::Obj)
                )
            }
            NativeOp::ValuesSum => {
                matches!(entry_st.stack.get(sp.wrapping_sub(1)), Some(ValKind::List))
            }
            NativeOp::IsType => {
                matches!(entry_st.stack.get(sp.wrapping_sub(2)), Some(ValKind::List))
            }
            _ => false,
        },
        Op::Jump(t)
        | Op::JumpIfFalse(t)
        | Op::NotJumpIfFalse(t)
        | Op::SlotJumpIfFalse(_, t)
        | Op::JumpIfFalseKeep(t)
        | Op::JumpIfTrueKeep(t)
        | Op::JumpIfNullKeep(t)
        | Op::JumpIfEq(t)
        | Op::JumpIfNotEq(t)
        | Op::JumpIfNotLess(t)
        | Op::JumpIfNotLessEq(t)
        | Op::JumpIfNotGreater(t)
        | Op::JumpIfNotGreaterEq(t) => {
            let target = t as usize;
            if target <= pc {
                // In OSR, jumping back to `header_pc` with empty stack exits cleanly to
                // `header_pc` on budget exhaustion (committing all preceding writes).
                !matches!(
                    mode,
                    BodyMode::Osr { header_pc, .. }
                        if target == header_pc
                            && matches!(op, Op::Jump(_))
                            && entry_st.stack.is_empty()
                            && entry_st.switch_stack.is_empty()
                )
            } else {
                false
            }
        }
        _ => false,
    }
}

/// Resolve and recursively analyze a small warmed callee for B1 compile-time inlining.
fn resolve_inline_candidate(
    vm: &Vm,
    cp: &CProc,
    op: Op,
    cur_depth: usize,
    inline_stack: &[usize],
) -> InlineLookup {
    if cur_depth >= MAX_INLINE_DEPTH {
        return InlineLookup::NotInlinable;
    }
    let root = vm.tree.root().index();
    let (proc_id, argc, guard) = match op {
        Op::CallGlobalPos(packed) => {
            let (ic_idx, argc) = unpack_u24_u8(packed);
            let (sym, mut pid) = cp.global_call_ics.read(ic_idx, |ic| (ic.sym, ic.proc_id));
            if pid == GLOBAL_IC_EMPTY {
                if let Some(&(_, _, known_pid)) = vm.root_user_procs.get(&sym) {
                    if known_pid != u32::MAX {
                        pid = known_pid;
                    } else {
                        return InlineLookup::Unwarmed;
                    }
                } else {
                    return InlineLookup::Unwarmed;
                }
            }
            if pid >= GLOBAL_IC_NATIVE {
                return InlineLookup::NotInlinable;
            }
            (pid, argc, ReceiverGuard::NoneGlobal)
        }
        Op::CallUnscopedPos(packed) => {
            let (ic_idx, argc) = unpack_u24_u8(packed);
            let entries = cp.unscoped_call_ics.read(ic_idx, |ic| ic.entries);
            let entry = if entries[0].proc_id != UNSCOPED_IC_EMPTY {
                entries[0]
            } else {
                return InlineLookup::Unwarmed;
            };
            if entries[1].proc_id != UNSCOPED_IC_EMPTY && entries[1].proc_id != entry.proc_id {
                return InlineLookup::NotInlinable;
            }
            if entry.proc_id >= UNSCOPED_IC_NATIVE {
                return InlineLookup::NotInlinable;
            }
            if entry.cached_ty != root {
                let flags = vm
                    .type_flags
                    .get(entry.cached_ty.index())
                    .copied()
                    .unwrap_or(0);
                if (flags & (tflags::VECTOR | tflags::SAVEFILE)) != 0 {
                    return InlineLookup::NotInlinable;
                }
            }
            let guard = if entry.is_global {
                if entry.cached_ty == root {
                    ReceiverGuard::CallerSrcNull
                } else {
                    ReceiverGuard::CallerSrcTypeGlobal(entry.cached_ty.index() as u32)
                }
            } else {
                if entry.cached_ty == root {
                    return InlineLookup::NotInlinable;
                }
                ReceiverGuard::RecvObjType(entry.cached_ty.index() as u32)
            };
            (entry.proc_id, argc, guard)
        }
        Op::CallProcPos(packed) => {
            let (ic_idx, argc) = unpack_u24_u8(packed);
            let entry = cp.call_ics.read(ic_idx, |ic| ic.entries[0]);
            if entry.cached_ty == NodeIndex::end() {
                return InlineLookup::Unwarmed;
            }
            if entry.proc_id == u32::MAX {
                return InlineLookup::NotInlinable;
            }
            let flags = vm
                .type_flags
                .get(entry.cached_ty.index())
                .copied()
                .unwrap_or(0);
            if (flags & (tflags::VECTOR | tflags::SAVEFILE)) != 0 {
                return InlineLookup::NotInlinable;
            }
            (
                entry.proc_id,
                argc,
                ReceiverGuard::RecvObjType(entry.cached_ty.index() as u32),
            )
        }
        Op::SelfMethod0(ic) | Op::SlotMethod0(_, ic) => {
            let entry = cp.call_ics.read(ic as usize, |ic| ic.entries[0]);
            if entry.cached_ty == NodeIndex::end() {
                return InlineLookup::Unwarmed;
            }
            if entry.proc_id == u32::MAX {
                return InlineLookup::NotInlinable;
            }
            let flags = vm
                .type_flags
                .get(entry.cached_ty.index())
                .copied()
                .unwrap_or(0);
            if (flags & (tflags::VECTOR | tflags::SAVEFILE)) != 0 {
                return InlineLookup::NotInlinable;
            }
            (
                entry.proc_id,
                0,
                ReceiverGuard::RecvObjType(entry.cached_ty.index() as u32),
            )
        }
        _ => return InlineLookup::NotInlinable,
    };

    let Some(entry) = vm.proc_entries.get(proc_id as usize) else {
        return InlineLookup::NotInlinable;
    };
    if entry.stale || !entry.has_code || entry.has_override || entry.no_wait {
        return InlineLookup::NotInlinable;
    }
    let Some(callee_rc) = entry.compiled.clone() else {
        return InlineLookup::Unwarmed;
    };
    let callee = callee_rc.as_ref();
    let callee_ptr = Rc::as_ptr(&callee_rc) as usize;
    if inline_stack.contains(&callee_ptr)
        || callee.param_has_code
        || callee.is_operator_dot_src
        || !callee.spawns.is_empty()
        || !callee.try_handlers.is_empty()
        || !callee.static_vars.is_empty()
        || callee.num_slots as usize > MAX_INLINE_SLOTS
        || callee.fixed_params > MAX_JIT_PARAMS
        || argc > callee.fixed_params
    {
        return InlineLookup::NotInlinable;
    }
    for i in 0..callee.fixed_params {
        match callee.param_defaults.get(i).and_then(|d| d.as_ref()) {
            None
            | Some(ParamDefault::Literal(Value::Null))
            | Some(ParamDefault::Literal(Value::Num(_))) => {}
            _ => return InlineLookup::NotInlinable,
        }
    }
    let callee_ops: Vec<Op> = callee.main.code.read_slice(|s| s.to_vec());
    if callee_ops.is_empty() || callee_ops.len() > MAX_INLINE_OPS {
        return InlineLookup::NotInlinable;
    }

    let mut next_stack = Vec::with_capacity(inline_stack.len() + 1);
    next_stack.extend_from_slice(inline_stack);
    next_stack.push(callee_ptr);
    let analyzed = match analyze_body_single_pass(
        vm,
        callee,
        &callee_ops,
        BodyMode::Inlined {
            depth: cur_depth + 1,
        },
        &next_stack,
        None,
        None,
    ) {
        SinglePassOutcome::Ready(a) => a,
        SinglePassOutcome::DeferForWarmIC => return InlineLookup::Unwarmed,
        SinglePassOutcome::PruneAt(_) | SinglePassOutcome::Reject => {
            // Read-only cold-branch pruning fallback for small callees (e.g. lazy-init guards).
            let cn = callee_ops.len();
            let mut cold_exits = vec![false; cn];
            let mut pruned = None;
            for _round in 0..4 {
                match analyze_body_single_pass(
                    vm,
                    callee,
                    &callee_ops,
                    BodyMode::Inlined {
                        depth: cur_depth + 1,
                    },
                    &next_stack,
                    Some(&cold_exits),
                    None,
                ) {
                    SinglePassOutcome::Ready(a) if !a.has_writes => {
                        pruned = Some(a);
                        break;
                    }
                    SinglePassOutcome::PruneAt(boundary)
                        if boundary > 0 && boundary < cn && !cold_exits[boundary] =>
                    {
                        cold_exits[boundary] = true;
                        if boundary >= 2
                            && matches!(canonical_op(callee_ops[boundary - 1]), Op::Stmt(_))
                        {
                            cold_exits[boundary - 1] = true;
                        }
                    }
                    _ => break,
                }
            }
            let Some(a) = pruned else {
                return InlineLookup::NotInlinable;
            };
            a
        }
    };
    if analyzed.max_iters > 0 {
        return InlineLookup::NotInlinable;
    }
    for i in 0..callee.fixed_params {
        if matches!(
            callee.param_defaults.get(i).and_then(|d| d.as_ref()),
            Some(ParamDefault::Literal(Value::Num(_)))
        ) && !matches!(
            analyzed.param_kinds[i],
            SLOT_KIND_NUM | SLOT_KIND_UNUSED
        ) {
            return InlineLookup::NotInlinable;
        }
    }
    let ret_kind = analyzed.ret_kind;
    InlineLookup::Ready(InlinedCallPlan {
        callee: callee_rc,
        callee_ops,
        analyzed: Box::new(analyzed),
        argc,
        guard,
        ret_kind,
    })
}

/// Assign disjoint `JitFieldICCache` indices for every numeric field read and every A1
/// field write across a root body and all of its transitively inlined callees.
/// Read caches and write caches NEVER share slots (preserving read vs write type-flag
/// safety, e.g. `/matrix` is readable as plain data but excluded by `PLAIN_DATUM_DISALLOWED_FLAGS`).
fn assign_mono_caches(
    analyzed: &mut AnalyzedBody,
    cp: &CProc,
    ops: &[Op],
    next_cache: &mut u32,
) {
    let mut read_sym_to_cache: Vec<(u32, u32)> = Vec::new();
    let mut write_sym_to_cache: Vec<(u32, u32)> = Vec::new();
    let alloc_cache = |map: &mut Vec<(u32, u32)>, sym_raw: u32, next_cache: &mut u32| -> u32 {
        if let Some(&(_, slot)) = map.iter().find(|&&(s, _)| s == sym_raw) {
            slot
        } else {
            let slot = *next_cache;
            *next_cache += 1;
            map.push((sym_raw, slot));
            slot
        }
    };
    for (pc, &raw_op) in ops.iter().enumerate() {
        if analyzed.entry_states[pc].is_none() {
            continue;
        }
        let op = canonical_op(raw_op);
        match op {
            Op::LoadSlotField(_, ic)
            | Op::AddSlotField(_, ic)
            | Op::LoadSelfField(ic)
            | Op::GetField(ic)
                if analyzed.field_kinds[pc] == FIELD_KIND_NUM =>
            {
                let sym = cp.field_ics.read(ic as usize, |x| x.sym);
                if sym != sym::LEN && coord_index_for_sym(sym).is_none() {
                    analyzed.mono_cache_slots[pc] =
                        alloc_cache(&mut read_sym_to_cache, sym.0, next_cache);
                }
            }
            Op::LoadInstanceVar(si) if analyzed.field_kinds[pc] == FIELD_KIND_NUM => {
                let sym = cp.syms[si as usize].0;
                analyzed.mono_cache_slots[pc] =
                    alloc_cache(&mut read_sym_to_cache, sym.0, next_cache);
            }
            Op::StoreSelfField(ic) | Op::SetField(ic) | Op::SetFieldPop(ic) => {
                let sym = cp.field_ics.read(ic as usize, |x| x.sym);
                analyzed.mono_cache_slots[pc] =
                    alloc_cache(&mut write_sym_to_cache, sym.0, next_cache);
            }
            Op::SelfFieldCompound(ic16, _) | Op::SelfFieldCompoundPop(ic16, _) => {
                let sym = cp.field_ics.read(ic16 as usize, |x| x.sym);
                analyzed.mono_cache_slots[pc] =
                    alloc_cache(&mut write_sym_to_cache, sym.0, next_cache);
            }
            Op::FieldCompound(packed) => {
                let (ic_idx, _) = unpack_slot_op(packed);
                let sym = cp.field_ics.read(ic_idx, |x| x.sym);
                analyzed.mono_cache_slots[pc] =
                    alloc_cache(&mut write_sym_to_cache, sym.0, next_cache);
            }
            Op::CallGlobalPos(_)
            | Op::CallUnscopedPos(_)
            | Op::CallProcPos(_)
            | Op::SelfMethod0(_)
            | Op::SlotMethod0(_, _) => {
                if let Some(plan) = analyzed.inlined_calls[pc].as_mut() {
                    assign_mono_caches(&mut plan.analyzed, &plan.callee, &plan.callee_ops, next_cache);
                }
            }
            _ => {}
        }
    }
    analyzed.total_mono_caches = *next_cache as usize;
}

fn analyze_proc(vm: &Vm, cp: &CProc, ops: &[Op]) -> AnalyzeOutcome<AnalyzedBody> {
    let inline_stack = [cp as *const CProc as usize];
    match analyze_body_single_pass(
        vm,
        cp,
        ops,
        BodyMode::WholeProc,
        &inline_stack,
        None,
        None,
    ) {
        SinglePassOutcome::Ready(mut analyzed) => {
            let mut next_cache = 0u32;
            assign_mono_caches(&mut analyzed, cp, ops, &mut next_cache);
            return AnalyzeOutcome::Ready(analyzed);
        }
        SinglePassOutcome::DeferForWarmIC if cp.call_count.get() < 2 => {
            return AnalyzeOutcome::DeferForWarmIC;
        }
        SinglePassOutcome::DeferForWarmIC
        | SinglePassOutcome::PruneAt(_)
        | SinglePassOutcome::Reject => {}
    }

    // Read-only WholeProc cold-branch bailout pruning: prune unsupported cold branches
    // (e.g. rare visual-box fallback or lazy cache init) straight to `bailout_blk` while
    // guaranteeing zero VM mutations before any bailout.
    let n = ops.len();
    if n == 0 || n > MAX_JIT_OPS {
        return AnalyzeOutcome::Reject;
    }
    let mut cold_exits = vec![false; n];
    for _round in 0..16 {
        match analyze_body_single_pass(
            vm,
            cp,
            ops,
            BodyMode::WholeProc,
            &inline_stack,
            Some(&cold_exits),
            None,
        ) {
            SinglePassOutcome::Ready(mut analyzed) => {
                if analyzed.has_writes {
                    return AnalyzeOutcome::Reject;
                }
                let mut next_cache = 0u32;
                assign_mono_caches(&mut analyzed, cp, ops, &mut next_cache);
                return AnalyzeOutcome::Ready(analyzed);
            }
            SinglePassOutcome::PruneAt(boundary) => {
                if boundary == 0 || boundary >= n || cold_exits[boundary] {
                    return AnalyzeOutcome::Reject;
                }
                cold_exits[boundary] = true;
                if boundary >= 2 && matches!(canonical_op(ops[boundary - 1]), Op::Stmt(_)) {
                    cold_exits[boundary - 1] = true;
                }
            }
            SinglePassOutcome::DeferForWarmIC => return AnalyzeOutcome::DeferForWarmIC,
            SinglePassOutcome::Reject => return AnalyzeOutcome::Reject,
        }
    }
    AnalyzeOutcome::Reject
}

fn analyze_osr_loop(
    vm: &Vm,
    cp: &CProc,
    ops: &[Op],
    runtime_slots: &[Value],
    header_pc: usize,
    latch_pc: usize,
    has_outer_range: bool,
) -> Option<AnalyzedBody> {
    let n = ops.len();
    if header_pc > latch_pc
        || latch_pc >= n
        || (latch_pc - header_pc + 1) > MAX_JIT_OPS
        || cp.num_slots as usize > MAX_JIT_SLOTS
        || runtime_slots.len() < cp.num_slots as usize
        || is_operator_dot_src(cp.pname)
    {
        return None;
    }
    let header_op = canonical_op(ops[header_pc]);
    let entry_rdepth = match header_op {
        Op::RangeNextSlot(_, _) | Op::RangeNext(_) => {
            if !has_outer_range {
                return None;
            }
            1
        }
        _ => 0,
    };

    let inline_stack = [cp as *const CProc as usize];
    let mut cold_exits = vec![false; n];
    for _round in 0..16 {
        match analyze_body_single_pass(
            vm,
            cp,
            ops,
            BodyMode::Osr {
                header_pc,
                latch_pc,
                entry_rdepth,
            },
            &inline_stack,
            Some(&cold_exits),
            Some(runtime_slots),
        ) {
            SinglePassOutcome::Ready(mut analyzed) => {
                let mut next_cache = 0u32;
                assign_mono_caches(&mut analyzed, cp, ops, &mut next_cache);
                return Some(analyzed);
            }
            SinglePassOutcome::PruneAt(boundary) => {
                if boundary <= header_pc || boundary > latch_pc || cold_exits[boundary] {
                    return None;
                }
                cold_exits[boundary] = true;
                // Hoist cold exit across a single immediately preceding `Op::Stmt(_)` so
                // cold branches exit directly to the branch's first `Stmt` (never double-charging budget).
                if boundary >= header_pc + 2
                    && matches!(canonical_op(ops[boundary - 1]), Op::Stmt(_))
                {
                    cold_exits[boundary - 1] = true;
                }
            }
            SinglePassOutcome::DeferForWarmIC | SinglePassOutcome::Reject => return None,
        }
    }
    None
}

fn is_operator_dot_src(name: &str) -> bool {
    matches!(
        name,
        "operator+="
            | "operator-="
            | "operator*="
            | "operator/="
            | "operator%="
            | "operator%%="
            | "operator|="
            | "operator&="
            | "operator^="
            | "operator<<="
            | "operator>>="
            | "operator:="
            | "operator++"
            | "operator--"
    )
}

/// Normalize quickened / root-keeping opcodes back to their canonical semantic form for analysis.
#[inline]
fn canonical_op(op: Op) -> Op {
    match op {
        Op::AddNum => Op::Add,
        Op::SubNum => Op::Sub,
        Op::MulNum => Op::Mul,
        Op::DivNum => Op::Div,
        Op::ModNum => Op::Mod,
        Op::BitAndNum => Op::BitAnd,
        Op::BitOrNum => Op::BitOr,
        Op::BitXorNum => Op::BitXor,
        Op::SlotAddNumFast(s) | Op::SlotListPush(s) => Op::SlotAddNum(s),
        Op::SlotSubNumFast(s) => Op::SlotSubNum(s),
        Op::SlotAddConstNum(s, k) => Op::SlotAddConst(s, k),
        Op::SlotAddSlotNum(dst, src) | Op::SlotListPushSlot(dst, src) => Op::SlotAddSlot(dst, src),
        Op::IncrSlotPopNum(s, d) => Op::IncrSlotPop(s, d),
        Op::LtNumJump(t) => Op::JumpIfNotLess(t),
        Op::LeNumJump(t) => Op::JumpIfNotLessEq(t),
        Op::GtNumJump(t) => Op::JumpIfNotGreater(t),
        Op::GeNumJump(t) => Op::JumpIfNotGreaterEq(t),
        Op::EqNumJump(t) => Op::JumpIfEq(t),
        Op::NeNumJump(t) => Op::JumpIfNotEq(t),
        Op::GetFieldNumIC(ic) | Op::GetFieldRoot(ic) => Op::GetField(ic),
        Op::LoadSlotFieldNumIC(s, ic) => Op::LoadSlotField(s, ic),
        Op::AddSlotFieldNumIC(s, ic) => Op::AddSlotField(s, ic),
        Op::LoadSelfFieldNumIC(ic) => Op::LoadSelfField(ic),
        Op::StoreSelfFieldNumIC(ic) => Op::StoreSelfField(ic),
        Op::SetFieldPopNumIC(ic) => Op::SetFieldPop(ic),
        Op::SelfFieldCompoundPopNumIC(ic, aop) => Op::SelfFieldCompoundPop(ic, aop),
        Op::FieldCompoundNumIC(packed) => Op::FieldCompound(packed),
        other => other,
    }
}

#[inline]
fn coord_index_for_sym(s: crate::sym::Sym) -> Option<u32> {
    match s {
        sym::X => Some(0),
        sym::Y => Some(1),
        sym::Z => Some(2),
        _ => None,
    }
}

#[inline]
fn is_list_type_path(vm: &Vm, ty: NodeIndex) -> bool {
    matches!(vm.type_path(ty), "/list" | "/alist")
}

/// Resolve `Vm::expr_decl_type(f, expr)` purely statically at JIT compile time.
/// Returns `None` if the result depends on runtime `src` or an unsupported expression.
fn resolve_static_decl_type(
    vm: &Vm,
    cp: &CProc,
    expr: &Expression,
    prev_load_slot: Option<usize>,
) -> Option<Option<NodeIndex>> {
    let Expression::Base { term, follow } = expr else {
        return Some(None);
    };
    let mut ty: NodeIndex = match &term.elem {
        Term::Expr(inner) if follow.is_empty() => {
            return resolve_static_decl_type(vm, cp, inner, prev_load_slot);
        }
        Term::Expr(inner) => match resolve_static_decl_type(vm, cp, inner, None)? {
            Some(t) => t,
            None => return Some(None),
        },
        Term::Ident(name) if name == "src" => return None,
        Term::Ident(name) if name == "global" => vm.tree.root().index(),
        Term::Ident(name) => {
            let sym = vm.sym_opt(name.as_str())?;
            let mut found_slot: Option<usize> = None;
            for (i, &s) in cp.slot_syms.iter().enumerate() {
                if s == sym {
                    if found_slot.is_some() {
                        return None;
                    }
                    found_slot = Some(i);
                }
            }
            if let Some(slot) = found_slot {
                // Only trust a non-parameter local slot if it was definitely loaded directly
                // by this expression (proving it is already in scope & declared).
                if slot >= cp.fixed_params && !(follow.is_empty() && prev_load_slot == Some(slot)) {
                    return None;
                }
                match cp.slot_types.get(slot).copied().flatten() {
                    Some(t) => t,
                    None => return Some(None),
                }
            } else if cp.ty == vm.tree.root().index() {
                match vm.declared_type(vm.tree.root().index(), name.as_str()) {
                    Some(t) => t,
                    None => return Some(None),
                }
            } else {
                return None;
            }
        }
        Term::GlobalIdent(name) => match vm.declared_type(vm.tree.root().index(), name.as_str()) {
            Some(t) => t,
            None => return Some(None),
        },
        _ => return Some(None),
    };
    for part in follow {
        match &part.elem {
            Follow::Field(_, name) | Follow::StaticField(name) => {
                match vm.declared_type(ty, name.as_str()) {
                    Some(next) => ty = next,
                    None => return Some(None),
                }
            }
            _ => return Some(None),
        }
    }
    Some(Some(ty))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InferSrc {
    Unknown,
    Null,
    Num,
    Obj,
    LocalList,
    Path(u32),
    Slot(u16),
    Field(u16),
}

fn analyze_body_single_pass(
    vm: &Vm,
    cp: &CProc,
    ops: &[Op],
    mode: BodyMode,
    inline_stack: &[usize],
    cold_exits: Option<&[bool]>,
    runtime_slots: Option<&[Value]>,
) -> SinglePassOutcome {
    let n = ops.len();
    let (entry_pc, region_start, region_end, entry_rdepth, is_osr, cur_inline_depth) = match mode {
        BodyMode::WholeProc => (0usize, 0usize, n.saturating_sub(1), 0usize, false, 0usize),
        BodyMode::Inlined { depth } => (0usize, 0usize, n.saturating_sub(1), 0usize, false, depth),
        BodyMode::Osr {
            header_pc,
            latch_pc,
            entry_rdepth,
        } => (header_pc, header_pc, latch_pc, entry_rdepth, true, 0usize),
    };
    if n == 0
        || (!is_osr && n > MAX_JIT_OPS)
        || (is_osr && (region_end < region_start || region_end >= n || region_end - region_start + 1 > MAX_JIT_OPS))
        || cp.num_slots as usize > MAX_JIT_SLOTS
        || (!is_osr && cp.fixed_params > MAX_JIT_PARAMS)
        || (!is_osr && (!cp.spawns.is_empty() || !cp.try_handlers.is_empty() || !cp.static_vars.is_empty()))
        || is_operator_dot_src(cp.pname)
    {
        return SinglePassOutcome::Reject;
    }

    let num_slots = cp.num_slots as usize;
    let mut slot_kinds = vec![SLOT_KIND_UNUSED; num_slots];
    let mut field_kinds = vec![FIELD_KIND_NONE; n];
    let mut declared_types: Vec<Option<Option<NodeIndex>>> = vec![None; n];
    let mut inlined_calls: Vec<Option<InlinedCallPlan>> = (0..n).map(|_| None).collect();
    let mut needs_src_obj = false;
    let mut has_interesting_work = false;
    let mut has_writes = false;
    let mut dead_mask = vec![false; n];
    let mut reachable_hot = vec![false; n];
    let mut touched_slots = vec![false; num_slots];
    let mut saw_unwarmed_ic = false;
    let has_val_layout = value_num_null_jit_layout().is_some();
    let has_val_write_layout = value_num_write_jit_layout().is_some();

    let is_cold = |pc: usize| cold_exits.is_some_and(|c| c[pc]);
    let in_region = |pc: usize| pc >= region_start && pc <= region_end;
    let is_ext_exit = |pc: usize| is_osr && !in_region(pc) && pc < n;

    let set_slot_kind = |kinds: &mut [u8], slot: usize, want: u8| -> Option<()> {
        if slot >= kinds.len() {
            return None;
        }
        if kinds[slot] == SLOT_KIND_UNUSED {
            kinds[slot] = want;
            Some(())
        } else if kinds[slot] == want {
            Some(())
        } else {
            None
        }
    };

    let set_field_kind = |kinds: &mut [u8], pc: usize, want: u8| -> Option<()> {
        if kinds[pc] == FIELD_KIND_NONE {
            kinds[pc] = want;
            Some(())
        } else if kinds[pc] == want {
            Some(())
        } else {
            None
        }
    };

    let allowed_field_ic = |ic: u32| -> Option<(Sym, u8)> {
        let (s, flags) = cp.field_ics.read(ic as usize, |x| (x.sym, x.flags));
        if (flags & FIELD_IC_PLAIN_READ) != 0 {
            return Some((s, flags));
        }
        if s == sym::LEN {
            return Some((s, flags));
        }
        if !vm.static_member_names.contains(&s)
            && (s == sym::LOC
                || coord_index_for_sym(s).is_some()
                || (!is_osr && s == sym::TRANSFORM))
        {
            return Some((s, flags));
        }
        None
    };

    let allowed_write_ic = |ic: usize| -> bool {
        if !has_val_layout || ic >= cp.field_ics.len() {
            return false;
        }
        let flags = cp.field_ics.read(ic, |x| x.flags);
        (flags & FIELD_IC_PURE_DATA) != 0
    };

    let native_op_ok = |nop: NativeOp, argc: u8| -> bool {
        match (nop, argc) {
            (
                NativeOp::Abs
                | NativeOp::Floor
                | NativeOp::Ceil
                | NativeOp::Round
                | NativeOp::Sqrt
                | NativeOp::Sin
                | NativeOp::Cos
                | NativeOp::Tan
                | NativeOp::ArcTan
                | NativeOp::Log
                | NativeOp::Sign
                | NativeOp::Trunc
                | NativeOp::Fract
                | NativeOp::IsInf
                | NativeOp::IsNan
                | NativeOp::IsNull
                | NativeOp::IsNum
                | NativeOp::IsList
                | NativeOp::IsText
                | NativeOp::IsPath
                | NativeOp::IsTurf
                | NativeOp::IsMob
                | NativeOp::IsObj
                | NativeOp::IsArea
                | NativeOp::IsLoc
                | NativeOp::IsMovable
                | NativeOp::Length
                | NativeOp::ValuesSum,
                1,
            ) => true,
            (
                NativeOp::Round
                | NativeOp::ArcTan
                | NativeOp::Log
                | NativeOp::IsType
                | NativeOp::IsPath
                | NativeOp::GetStep
                | NativeOp::GetDist
                | NativeOp::GetDir,
                2,
            ) => true,
            (NativeOp::Min | NativeOp::Max, a) if (2..=MAX_JIT_STACK as u8).contains(&a) => true,
            (NativeOp::Clamp | NativeOp::Lerp, 3) => true,
            _ => false,
        }
    };

    // Pass 1: opcode eligibility + direct constraints + B1 callee resolution.
    // For OSR, walk CFG from `entry_pc` tracking `(sp, rdepth, swdepth, clean_pc)` so
    // unsupported cold branches cleanly prune back to their enclosing `clean_pc`.
    if is_osr {
        let rt = runtime_slots.unwrap();
        let prune_or_reject = |boundary: usize| -> SinglePassOutcome {
            if boundary <= entry_pc {
                SinglePassOutcome::Reject
            } else {
                SinglePassOutcome::PruneAt(boundary)
            }
        };
        let rt_slot_read_ok = |s: usize| -> bool {
            s < num_slots && s < MAX_JIT_SLOTS && runtime_slot_kind(&rt[s]) != RT_SLOT_UNSUPPORTED
        };
        let rt_slot_write_num_ok = |s: usize| -> bool {
            s < num_slots
                && s < MAX_JIT_SLOTS
                && matches!(
                    runtime_slot_kind(&rt[s]),
                    SLOT_KIND_NUM | SLOT_KIND_UNUSED
                )
                && cp.slot_types.get(s).copied().flatten().is_none()
        };

        let mut cfg_states: Vec<Option<(usize, usize, usize, usize)>> = vec![None; n];
        cfg_states[entry_pc] = Some((0, entry_rdepth, 0, entry_pc));
        let mut cfg_wl = VecDeque::new();
        cfg_wl.push_back(entry_pc);
        let mut saw_backedge = false;

        let push_cfg = |target: usize,
                        sp: usize,
                        rd: usize,
                        swd: usize,
                        clean_pc: usize,
                        cfg_states: &mut [Option<(usize, usize, usize, usize)>],
                        cfg_wl: &mut VecDeque<usize>,
                        saw_backedge: &mut bool|
         -> Result<(), usize> {
            if sp > MAX_JIT_STACK || rd > MAX_JIT_RANGES || swd > MAX_JIT_SWITCHES || target >= n {
                return Err(clean_pc);
            }
            if is_ext_exit(target) || is_cold(target) {
                if sp == 0 && rd == entry_rdepth && swd == 0 {
                    return Ok(());
                }
                return Err(clean_pc);
            }
            if !in_region(target) {
                return Err(clean_pc);
            }
            if target == entry_pc {
                *saw_backedge = true;
            }
            let next_clean = if sp == 0 && rd == entry_rdepth && swd == 0 {
                target
            } else {
                clean_pc
            };
            match cfg_states[target] {
                None => {
                    cfg_states[target] = Some((sp, rd, swd, next_clean));
                    cfg_wl.push_back(target);
                    Ok(())
                }
                Some((esp, erd, eswd, eclean)) => {
                    if esp != sp || erd != rd || eswd != swd || ((sp > 0 || swd > 0) && eclean != next_clean) {
                        Err(clean_pc)
                    } else {
                        Ok(())
                    }
                }
            }
        };

        while let Some(pc) = cfg_wl.pop_front() {
            if is_cold(pc) || !in_region(pc) {
                continue;
            }
            let (mut sp, rdepth, mut swdepth, mut clean_pc) = cfg_states[pc].unwrap();
            if sp == 0 && rdepth == entry_rdepth && swdepth == 0 {
                clean_pc = pc;
            }
            reachable_hot[pc] = true;
            let op = canonical_op(ops[pc]);
            let next_pc = pc + 1;

            macro_rules! osr_try {
                ($cond:expr) => {
                    if !($cond) {
                        return prune_or_reject(clean_pc);
                    }
                };
            }
            macro_rules! osr_edge {
                ($t:expr, $sp:expr, $rd:expr, $swd:expr) => {
                    if let Err(b) = push_cfg(
                        $t,
                        $sp,
                        $rd,
                        $swd,
                        clean_pc,
                        &mut cfg_states,
                        &mut cfg_wl,
                        &mut saw_backedge,
                    ) {
                        return prune_or_reject(b);
                    }
                };
            }

            match op {
                Op::SavefileCheck(not_sf_pc) => {
                    let target = not_sf_pc as usize;
                    osr_try!(sp >= 1 && target > pc && target <= region_end);
                    osr_edge!(target, sp, rdepth, swdepth);
                    continue;
                }
                Op::LoadNull | Op::LoadNum(_) | Op::LoadGlobal(_) => {
                    sp += 1;
                }
                Op::LoadConst(ci) => {
                    osr_try!(matches!(
                        cp.consts.get(ci as usize),
                        Some(ConstVal::Path(_) | ConstVal::As(_))
                    ));
                    sp += 1;
                }
                Op::LoadSrc => {
                    needs_src_obj = true;
                    sp += 1;
                }
                Op::LoadSlot(s) | Op::LoadSlotRoot(s) => {
                    osr_try!(rt_slot_read_ok(s as usize));
                    touched_slots[s as usize] = true;
                    sp += 1;
                }
                Op::StoreSlot(s) | Op::InitSlot(s) => {
                    osr_try!(
                        sp >= 1
                            && rt_slot_write_num_ok(s as usize)
                            && set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_NUM).is_some()
                    );
                    touched_slots[s as usize] = true;
                    sp -= 1;
                }
                Op::StoreSlotKeep(s) => {
                    osr_try!(
                        sp >= 1
                            && rt_slot_write_num_ok(s as usize)
                            && set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_NUM).is_some()
                    );
                    touched_slots[s as usize] = true;
                }
                Op::IncrSlot(s, _) => {
                    osr_try!(rt_slot_write_num_ok(s as usize));
                    osr_try!(set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_NUM).is_some());
                    touched_slots[s as usize] = true;
                    sp += 1;
                }
                Op::IncrSlotPop(s, _) => {
                    osr_try!(rt_slot_write_num_ok(s as usize));
                    osr_try!(set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_NUM).is_some());
                    touched_slots[s as usize] = true;
                }
                Op::SlotAddConst(s, _) => {
                    let si = s as usize;
                    if si < num_slots && runtime_slot_kind(&rt[si]) == SLOT_KIND_LIST {
                        osr_try!(has_val_write_layout && set_slot_kind(&mut slot_kinds, si, SLOT_KIND_LIST).is_some());
                        touched_slots[si] = true;
                        has_writes = true;
                    } else {
                        osr_try!(rt_slot_write_num_ok(si));
                        osr_try!(set_slot_kind(&mut slot_kinds, si, SLOT_KIND_NUM).is_some());
                        touched_slots[si] = true;
                    }
                }
                Op::SlotAddNum(s) => {
                    let si = s as usize;
                    osr_try!(sp >= 1);
                    if si < num_slots && runtime_slot_kind(&rt[si]) == SLOT_KIND_LIST {
                        osr_try!(has_val_write_layout && set_slot_kind(&mut slot_kinds, si, SLOT_KIND_LIST).is_some());
                        touched_slots[si] = true;
                        has_writes = true;
                    } else {
                        osr_try!(rt_slot_write_num_ok(si));
                        osr_try!(set_slot_kind(&mut slot_kinds, si, SLOT_KIND_NUM).is_some());
                        touched_slots[si] = true;
                    }
                    sp -= 1;
                }
                Op::SlotSubNum(s) => {
                    osr_try!(sp >= 1 && rt_slot_write_num_ok(s as usize));
                    osr_try!(set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_NUM).is_some());
                    touched_slots[s as usize] = true;
                    sp -= 1;
                }
                Op::SlotAddSlot(dst, src) => {
                    let d = dst as usize;
                    let s = src as usize;
                    osr_try!(rt_slot_read_ok(s));
                    if d < num_slots && runtime_slot_kind(&rt[d]) == SLOT_KIND_LIST {
                        osr_try!(
                            has_val_write_layout
                                && matches!(
                                    runtime_slot_kind(&rt[s]),
                                    SLOT_KIND_NUM | SLOT_KIND_OBJ | SLOT_KIND_UNUSED
                                )
                                && set_slot_kind(&mut slot_kinds, d, SLOT_KIND_LIST).is_some()
                        );
                        touched_slots[d] = true;
                        touched_slots[s] = true;
                        has_writes = true;
                    } else {
                        osr_try!(
                            rt_slot_write_num_ok(d)
                                && matches!(
                                    runtime_slot_kind(&rt[s]),
                                    SLOT_KIND_NUM | SLOT_KIND_UNUSED
                                )
                                && set_slot_kind(&mut slot_kinds, d, SLOT_KIND_NUM).is_some()
                                && set_slot_kind(&mut slot_kinds, s, SLOT_KIND_NUM).is_some()
                        );
                        touched_slots[d] = true;
                        touched_slots[s] = true;
                    }
                }
                Op::SlotCompound(packed) => {
                    let (slot, aop) = unpack_slot_op(packed);
                    osr_try!(
                        sp >= 1
                            && !matches!(aop, AssignOp::AndAssign | AssignOp::OrAssign)
                            && rt_slot_write_num_ok(slot)
                    );
                    osr_try!(set_slot_kind(&mut slot_kinds, slot, SLOT_KIND_NUM).is_some());
                    touched_slots[slot] = true;
                }
                Op::Pop | Op::PopStmtEnd | Op::PopNextStmt(_) => {
                    osr_try!(sp >= 1);
                    sp -= 1;
                }
                Op::KeepExprRoot | Op::Stmt(_) | Op::StmtEnd | Op::NextStmt(_) => {}
                Op::LoadSlotField(s, ic) => {
                    osr_try!(rt_slot_read_ok(s as usize));
                    let Some((sym, flags)) = allowed_field_ic(ic) else {
                        return prune_or_reject(clean_pc);
                    };
                    touched_slots[s as usize] = true;
                    if sym == sym::LEN {
                        osr_try!(matches!(
                            runtime_slot_kind(&rt[s as usize]),
                            SLOT_KIND_LIST | SLOT_KIND_UNUSED
                        ));
                        osr_try!(set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_LIST).is_some());
                        osr_try!(set_field_kind(&mut field_kinds, pc, FIELD_KIND_NUM).is_some());
                    } else {
                        osr_try!(matches!(
                            runtime_slot_kind(&rt[s as usize]),
                            SLOT_KIND_OBJ | SLOT_KIND_UNUSED
                        ));
                        osr_try!(set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_OBJ).is_some());
                        if sym == sym::LOC {
                            osr_try!(set_field_kind(&mut field_kinds, pc, FIELD_KIND_OBJ).is_some());
                        } else if coord_index_for_sym(sym).is_some()
                            && (flags & FIELD_IC_PLAIN_READ) == 0
                        {
                            osr_try!(set_field_kind(&mut field_kinds, pc, FIELD_KIND_NUM).is_some());
                        }
                    }
                    sp += 1;
                }
                Op::AddSlotField(s, ic) => {
                    osr_try!(sp >= 1 && rt_slot_read_ok(s as usize));
                    let Some((sym, flags)) = allowed_field_ic(ic) else {
                        return prune_or_reject(clean_pc);
                    };
                    if sym == sym::LEN {
                        osr_try!(matches!(
                            runtime_slot_kind(&rt[s as usize]),
                            SLOT_KIND_LIST | SLOT_KIND_UNUSED
                        ));
                        touched_slots[s as usize] = true;
                        osr_try!(set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_LIST).is_some());
                        osr_try!(set_field_kind(&mut field_kinds, pc, FIELD_KIND_NUM).is_some());
                    } else {
                        osr_try!(
                            sym != sym::LOC
                                && ((flags & FIELD_IC_PLAIN_READ) != 0
                                    || coord_index_for_sym(sym).is_some())
                                && matches!(
                                    runtime_slot_kind(&rt[s as usize]),
                                    SLOT_KIND_OBJ | SLOT_KIND_UNUSED
                                )
                        );
                        touched_slots[s as usize] = true;
                        osr_try!(set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_OBJ).is_some());
                        osr_try!(set_field_kind(&mut field_kinds, pc, FIELD_KIND_NUM).is_some());
                    }
                }
                Op::LoadSelfField(ic) => {
                    let Some((sym, flags)) = allowed_field_ic(ic) else {
                        return prune_or_reject(clean_pc);
                    };
                    osr_try!(sym != sym::LEN);
                    if sym == sym::LOC {
                        osr_try!(set_field_kind(&mut field_kinds, pc, FIELD_KIND_OBJ).is_some());
                    } else if coord_index_for_sym(sym).is_some()
                        && (flags & FIELD_IC_PLAIN_READ) == 0
                    {
                        osr_try!(set_field_kind(&mut field_kinds, pc, FIELD_KIND_NUM).is_some());
                    }
                    needs_src_obj = true;
                    sp += 1;
                }
                Op::LoadInstanceVar(si) => {
                    let Some(sym) = cp.syms.get(si as usize).map(|x| x.0) else {
                        return prune_or_reject(clean_pc);
                    };
                    osr_try!(
                        !crate::vm_exec::is_special_read_field_sym(sym)
                            && !vm.static_member_names.contains(&sym)
                    );
                    needs_src_obj = true;
                    sp += 1;
                }
                Op::GetField(ic) => {
                    osr_try!(sp >= 1);
                    let Some((sym, flags)) = allowed_field_ic(ic) else {
                        return prune_or_reject(clean_pc);
                    };
                    if sym == sym::LOC {
                        osr_try!(set_field_kind(&mut field_kinds, pc, FIELD_KIND_OBJ).is_some());
                    } else if sym == sym::LEN
                        || (coord_index_for_sym(sym).is_some()
                            && (flags & FIELD_IC_PLAIN_READ) == 0)
                    {
                        osr_try!(set_field_kind(&mut field_kinds, pc, FIELD_KIND_NUM).is_some());
                    }
                }
                Op::GetIndex => {
                    osr_try!(sp >= 2);
                    sp -= 1;
                }
                Op::LoadSlotIndex(l, i) => {
                    osr_try!(
                        rt_slot_read_ok(l as usize)
                            && rt_slot_read_ok(i as usize)
                            && matches!(
                                runtime_slot_kind(&rt[l as usize]),
                                SLOT_KIND_LIST | SLOT_KIND_UNUSED
                            )
                            && matches!(
                                runtime_slot_kind(&rt[i as usize]),
                                SLOT_KIND_NUM | SLOT_KIND_UNUSED
                            )
                            && set_slot_kind(&mut slot_kinds, l as usize, SLOT_KIND_LIST).is_some()
                            && set_slot_kind(&mut slot_kinds, i as usize, SLOT_KIND_NUM).is_some()
                    );
                    touched_slots[l as usize] = true;
                    touched_slots[i as usize] = true;
                    sp += 1;
                }
                Op::SetIndex => {
                    osr_try!(has_val_write_layout && sp >= 3);
                    has_writes = true;
                    sp -= 2;
                }
                Op::SetIndexPop => {
                    osr_try!(has_val_write_layout && sp >= 3);
                    has_writes = true;
                    sp -= 3;
                }
                Op::SetSlotIndexPop(l, i) => {
                    osr_try!(
                        has_val_write_layout
                            && sp >= 1
                            && rt_slot_read_ok(l as usize)
                            && rt_slot_read_ok(i as usize)
                            && matches!(
                                runtime_slot_kind(&rt[l as usize]),
                                SLOT_KIND_LIST | SLOT_KIND_UNUSED
                            )
                            && matches!(
                                runtime_slot_kind(&rt[i as usize]),
                                SLOT_KIND_NUM | SLOT_KIND_UNUSED
                            )
                            && set_slot_kind(&mut slot_kinds, l as usize, SLOT_KIND_LIST).is_some()
                            && set_slot_kind(&mut slot_kinds, i as usize, SLOT_KIND_NUM).is_some()
                    );
                    touched_slots[l as usize] = true;
                    touched_slots[i as usize] = true;
                    has_writes = true;
                    sp -= 1;
                }
                Op::StoreSelfField(ic) => {
                    osr_try!(sp >= 1 && allowed_write_ic(ic as usize));
                    needs_src_obj = true;
                    has_writes = true;
                    sp -= 1;
                }
                Op::SelfFieldCompound(ic16, aop) => {
                    osr_try!(sp >= 1 && is_supported_write_aop(aop) && allowed_write_ic(ic16 as usize));
                    needs_src_obj = true;
                    has_writes = true;
                }
                Op::SelfFieldCompoundPop(ic16, aop) => {
                    osr_try!(sp >= 1 && is_supported_write_aop(aop) && allowed_write_ic(ic16 as usize));
                    needs_src_obj = true;
                    has_writes = true;
                    sp -= 1;
                }
                Op::SetField(ic) => {
                    osr_try!(sp >= 2 && allowed_write_ic(ic as usize));
                    has_writes = true;
                    sp -= 1;
                }
                Op::SetFieldPop(ic) => {
                    osr_try!(sp >= 2 && allowed_write_ic(ic as usize));
                    has_writes = true;
                    sp -= 2;
                }
                Op::FieldCompound(packed) => {
                    let (ic_idx, aop) = unpack_slot_op(packed);
                    osr_try!(sp >= 2 && is_supported_write_aop(aop) && allowed_write_ic(ic_idx));
                    has_writes = true;
                    sp -= 1;
                }
                Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Pow | Op::Mod | Op::FloatMod
                | Op::BitAnd | Op::BitOr | Op::BitXor | Op::LShift | Op::RShift
                | Op::Eq | Op::NotEq | Op::Equiv | Op::NotEquiv | Op::Less | Op::Greater
                | Op::LessEq | Op::GreaterEq | Op::LessOrGreater => {
                    osr_try!(sp >= 2);
                    sp -= 1;
                }
                Op::InRange => {
                    osr_try!(sp >= 3);
                    sp -= 2;
                }
                Op::Neg | Op::Not | Op::BitNot => {
                    osr_try!(sp >= 1);
                }
                Op::IsTypeDeclared(idx) => {
                    osr_try!(sp >= 1);
                    let Some(expr) = cp.exprs.get(idx as usize) else {
                        return prune_or_reject(clean_pc);
                    };
                    let prev_slot = if pc > region_start && reachable_hot[pc - 1] {
                        match canonical_op(ops[pc - 1]) {
                            Op::LoadSlot(s) | Op::LoadSlotRoot(s) => Some(s as usize),
                            _ => None,
                        }
                    } else {
                        None
                    };
                    let Some(resolved) = resolve_static_decl_type(vm, cp, expr, prev_slot) else {
                        return prune_or_reject(clean_pc);
                    };
                    declared_types[pc] = Some(resolved);
                }
                Op::CallNative(nop, argc) => {
                    osr_try!(sp >= argc as usize && native_op_ok(nop, argc));
                    sp = sp - argc as usize + 1;
                }
                Op::CallGlobalPos(packed) | Op::CallUnscopedPos(packed) => {
                    let (_, argc) = unpack_u24_u8(packed);
                    osr_try!(sp >= argc);
                    let InlineLookup::Ready(plan) =
                        resolve_inline_candidate(vm, cp, op, cur_inline_depth, inline_stack)
                    else {
                        return prune_or_reject(clean_pc);
                    };
                    if matches!(
                        plan.guard,
                        ReceiverGuard::CallerSrcNull
                            | ReceiverGuard::CallerSrcTypeGlobal(_)
                            | ReceiverGuard::RecvObjType(_)
                    ) {
                        needs_src_obj = true;
                    }
                    if plan.analyzed.has_writes {
                        has_writes = true;
                    }
                    inlined_calls[pc] = Some(plan);
                    sp = sp - argc + 1;
                }
                Op::CallProcPos(packed) => {
                    let (_, argc) = unpack_u24_u8(packed);
                    osr_try!(sp >= argc + 1);
                    let InlineLookup::Ready(plan) =
                        resolve_inline_candidate(vm, cp, op, cur_inline_depth, inline_stack)
                    else {
                        return prune_or_reject(clean_pc);
                    };
                    if plan.analyzed.has_writes {
                        has_writes = true;
                    }
                    inlined_calls[pc] = Some(plan);
                    sp -= argc;
                }
                Op::SelfMethod0(_) => {
                    let InlineLookup::Ready(plan) =
                        resolve_inline_candidate(vm, cp, op, cur_inline_depth, inline_stack)
                    else {
                        return prune_or_reject(clean_pc);
                    };
                    needs_src_obj = true;
                    if plan.analyzed.has_writes {
                        has_writes = true;
                    }
                    inlined_calls[pc] = Some(plan);
                    sp += 1;
                }
                Op::SlotMethod0(s, _) => {
                    osr_try!(
                        rt_slot_read_ok(s as usize)
                            && matches!(
                                runtime_slot_kind(&rt[s as usize]),
                                SLOT_KIND_OBJ | SLOT_KIND_UNUSED
                            )
                    );
                    let InlineLookup::Ready(plan) =
                        resolve_inline_candidate(vm, cp, op, cur_inline_depth, inline_stack)
                    else {
                        return prune_or_reject(clean_pc);
                    };
                    touched_slots[s as usize] = true;
                    osr_try!(set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_OBJ).is_some());
                    if plan.analyzed.has_writes {
                        has_writes = true;
                    }
                    inlined_calls[pc] = Some(plan);
                    sp += 1;
                }
                Op::RangeNext(exit_pc) => {
                    osr_try!(rdepth >= 1);
                    osr_edge!(exit_pc as usize, sp, rdepth, swdepth);
                    osr_edge!(next_pc, sp + 1, rdepth, swdepth);
                    continue;
                }
                Op::RangeNextSlot(s, exit_pc) => {
                    osr_try!(rdepth >= 1 && rt_slot_write_num_ok(s as usize));
                    touched_slots[s as usize] = true;
                    osr_try!(set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_NUM).is_some());
                    osr_edge!(exit_pc as usize, sp, rdepth, swdepth);
                    osr_edge!(next_pc, sp, rdepth, swdepth);
                    continue;
                }
                Op::SwitchPush => {
                    osr_try!(sp >= 1);
                    sp -= 1;
                    swdepth += 1;
                }
                Op::SwitchPop => {
                    osr_try!(swdepth >= 1);
                    swdepth -= 1;
                }
                Op::SwitchMatchExact(t) => {
                    osr_try!(sp >= 1 && swdepth >= 1);
                    sp -= 1;
                    osr_edge!(next_pc, sp, rdepth, swdepth);
                    osr_edge!(t as usize, sp, rdepth, swdepth - 1);
                    continue;
                }
                Op::SwitchMatchRange(t) => {
                    osr_try!(sp >= 2 && swdepth >= 1);
                    sp -= 2;
                    osr_edge!(next_pc, sp, rdepth, swdepth);
                    osr_edge!(t as usize, sp, rdepth, swdepth - 1);
                    continue;
                }
                Op::SwitchTable(idx) => {
                    let Some(tab) = cp.switch_tables.get(idx as usize) else {
                        return prune_or_reject(clean_pc);
                    };
                    osr_try!(swdepth >= 1 && tab.nums.len() <= MAX_JIT_SWITCH_TABLE_ARMS);
                    let next_sw = swdepth - 1;
                    for &t in tab.nums.values() {
                        osr_edge!(t as usize, sp, rdepth, next_sw);
                    }
                    if let Some(t) = tab.null_target {
                        osr_edge!(t as usize, sp, rdepth, next_sw);
                    }
                    osr_edge!(tab.default_target as usize, sp, rdepth, next_sw);
                    continue;
                }
                Op::Jump(t) => {
                    osr_edge!(t as usize, sp, rdepth, swdepth);
                    continue;
                }
                Op::JumpIfFalse(t) | Op::NotJumpIfFalse(t) => {
                    osr_try!(sp >= 1);
                    sp -= 1;
                    osr_edge!(t as usize, sp, rdepth, swdepth);
                    osr_edge!(next_pc, sp, rdepth, swdepth);
                    continue;
                }
                Op::SlotJumpIfFalse(s, t) => {
                    osr_try!(rt_slot_read_ok(s as usize));
                    touched_slots[s as usize] = true;
                    osr_edge!(t as usize, sp, rdepth, swdepth);
                    osr_edge!(next_pc, sp, rdepth, swdepth);
                    continue;
                }
                Op::JumpIfFalseKeep(t) | Op::JumpIfTrueKeep(t) => {
                    osr_try!(sp >= 1);
                    osr_edge!(t as usize, sp, rdepth, swdepth);
                    osr_edge!(next_pc, sp - 1, rdepth, swdepth);
                    continue;
                }
                Op::JumpIfNullKeep(t) => {
                    osr_try!(sp >= 1);
                    osr_edge!(t as usize, sp, rdepth, swdepth);
                    osr_edge!(next_pc, sp, rdepth, swdepth);
                    continue;
                }
                Op::JumpIfEq(t)
                | Op::JumpIfNotEq(t)
                | Op::JumpIfNotLess(t)
                | Op::JumpIfNotLessEq(t)
                | Op::JumpIfNotGreater(t)
                | Op::JumpIfNotGreaterEq(t) => {
                    osr_try!(sp >= 2);
                    sp -= 2;
                    osr_edge!(t as usize, sp, rdepth, swdepth);
                    osr_edge!(next_pc, sp, rdepth, swdepth);
                    continue;
                }
                _ => return prune_or_reject(clean_pc),
            }

            osr_edge!(next_pc, sp, rdepth, swdepth);
        }

        if !saw_backedge {
            return SinglePassOutcome::Reject;
        }
        // Seed `slot_kinds` from live runtime values for touched hot slots.
        for s in 0..num_slots {
            if touched_slots[s] && slot_kinds[s] == SLOT_KIND_UNUSED {
                let rk = runtime_slot_kind(&rt[s]);
                if rk != SLOT_KIND_UNUSED && rk != RT_SLOT_UNSUPPORTED {
                    slot_kinds[s] = rk;
                }
            }
        }
    } else if cold_exits.is_some() {
        // Read-only WholeProc / Inlined CFG Pass 1 with cold-branch pruning.
        let prune_or_reject = |boundary: usize| -> SinglePassOutcome {
            if boundary <= entry_pc {
                SinglePassOutcome::Reject
            } else {
                SinglePassOutcome::PruneAt(boundary)
            }
        };

        let mut cfg_states: Vec<Option<(usize, usize, usize, usize, usize)>> = vec![None; n];
        cfg_states[entry_pc] = Some((0, 0, 0, 0, entry_pc));
        let mut cfg_wl = VecDeque::new();
        cfg_wl.push_back(entry_pc);

        let push_cfg = |target: usize,
                        sp: usize,
                        rd: usize,
                        id: usize,
                        swd: usize,
                        clean_pc: usize,
                        cfg_states: &mut [Option<(usize, usize, usize, usize, usize)>],
                        cfg_wl: &mut VecDeque<usize>|
         -> Result<(), usize> {
            if sp > MAX_JIT_STACK
                || rd > MAX_JIT_RANGES
                || id > MAX_JIT_ITERS
                || swd > MAX_JIT_SWITCHES
                || target >= n
            {
                return Err(clean_pc);
            }
            if is_cold(target) {
                return Ok(());
            }
            let next_clean = if sp == 0 && swd == 0 {
                target
            } else {
                clean_pc
            };
            match &mut cfg_states[target] {
                None => {
                    cfg_states[target] = Some((sp, rd, id, swd, next_clean));
                    cfg_wl.push_back(target);
                    Ok(())
                }
                Some((esp, erd, eid, eswd, eclean)) => {
                    if *esp != sp || *erd != rd || *eid != id || *eswd != swd {
                        Err(clean_pc)
                    } else {
                        if next_clean < *eclean {
                            *eclean = next_clean;
                            cfg_wl.push_back(target);
                        }
                        Ok(())
                    }
                }
            }
        };

        while let Some(pc) = cfg_wl.pop_front() {
            if is_cold(pc) {
                continue;
            }
            let (mut sp, mut rdepth, mut idepth, mut swdepth, mut clean_pc) =
                cfg_states[pc].unwrap();
            if sp == 0 && swdepth == 0 {
                clean_pc = pc;
            }
            reachable_hot[pc] = true;
            let op = canonical_op(ops[pc]);
            let next_pc = pc + 1;

            macro_rules! wp_try {
                ($cond:expr) => {
                    if !($cond) {
                        return prune_or_reject(clean_pc);
                    }
                };
            }
            macro_rules! wp_edge {
                ($t:expr, $sp:expr, $rd:expr, $id:expr, $swd:expr) => {
                    if let Err(b) = push_cfg(
                        $t,
                        $sp,
                        $rd,
                        $id,
                        $swd,
                        clean_pc,
                        &mut cfg_states,
                        &mut cfg_wl,
                    ) {
                        return prune_or_reject(b);
                    }
                };
            }

            match op {
                Op::SavefileCheck(not_sf_pc) => {
                    let target = not_sf_pc as usize;
                    wp_try!(sp >= 1 && target > pc && target < n);
                    has_interesting_work = true;
                    wp_edge!(target, sp, rdepth, idepth, swdepth);
                    continue;
                }
                Op::LoadNull | Op::LoadNum(_) | Op::LoadDot => {
                    sp += 1;
                }
                Op::LoadGlobal(_) => {
                    has_interesting_work = true;
                    sp += 1;
                }
                Op::LoadConst(ci) => {
                    wp_try!(matches!(
                        cp.consts.get(ci as usize),
                        Some(ConstVal::Path(_) | ConstVal::As(_))
                    ));
                    sp += 1;
                }
                Op::LoadSrc => {
                    needs_src_obj = true;
                    has_interesting_work = true;
                    sp += 1;
                }
                Op::LoadSlot(s) | Op::LoadSlotRoot(s) => {
                    wp_try!((s as usize) < num_slots);
                    touched_slots[s as usize] = true;
                    sp += 1;
                }
                Op::StoreSlot(s) | Op::InitSlot(s) => {
                    wp_try!(sp >= 1 && (s as usize) < num_slots);
                    touched_slots[s as usize] = true;
                    sp -= 1;
                }
                Op::StoreSlotKeep(s) => {
                    wp_try!(sp >= 1 && (s as usize) < num_slots);
                    touched_slots[s as usize] = true;
                }
                Op::StoreDot => {
                    wp_try!(sp >= 1);
                }
                Op::StoreDotPop => {
                    wp_try!(sp >= 1);
                    sp -= 1;
                }
                Op::IncrSlot(s, _) => {
                    wp_try!(set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_NUM).is_some());
                    touched_slots[s as usize] = true;
                    has_interesting_work = true;
                    sp += 1;
                }
                Op::IncrSlotPop(s, _) => {
                    wp_try!(set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_NUM).is_some());
                    touched_slots[s as usize] = true;
                    has_interesting_work = true;
                }
                Op::SlotAddConst(s, _) => {
                    wp_try!(set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_NUM).is_some());
                    touched_slots[s as usize] = true;
                    has_interesting_work = true;
                }
                Op::SlotAddNum(s) | Op::SlotSubNum(s) => {
                    wp_try!(
                        sp >= 1
                            && set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_NUM).is_some()
                    );
                    touched_slots[s as usize] = true;
                    has_interesting_work = true;
                    sp -= 1;
                }
                Op::SlotAddSlot(dst, src) => {
                    wp_try!(
                        set_slot_kind(&mut slot_kinds, dst as usize, SLOT_KIND_NUM).is_some()
                            && set_slot_kind(&mut slot_kinds, src as usize, SLOT_KIND_NUM).is_some()
                    );
                    touched_slots[dst as usize] = true;
                    touched_slots[src as usize] = true;
                    has_interesting_work = true;
                }
                Op::SlotCompound(packed) => {
                    let (slot, aop) = unpack_slot_op(packed);
                    wp_try!(
                        sp >= 1
                            && !matches!(aop, AssignOp::AndAssign | AssignOp::OrAssign)
                            && set_slot_kind(&mut slot_kinds, slot, SLOT_KIND_NUM).is_some()
                    );
                    touched_slots[slot] = true;
                    has_interesting_work = true;
                }
                Op::Pop | Op::PopStmtEnd | Op::PopNextStmt(_) => {
                    wp_try!(sp >= 1);
                    sp -= 1;
                }
                Op::KeepExprRoot | Op::Stmt(_) | Op::StmtEnd | Op::NextStmt(_) => {}
                Op::LoadSlotField(s, ic) => {
                    wp_try!((s as usize) < num_slots);
                    let Some((sym, flags)) = allowed_field_ic(ic) else {
                        return prune_or_reject(clean_pc);
                    };
                    touched_slots[s as usize] = true;
                    if sym == sym::LEN {
                        wp_try!(
                            set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_LIST).is_some()
                                && set_field_kind(&mut field_kinds, pc, FIELD_KIND_NUM).is_some()
                        );
                    } else if sym == sym::TRANSFORM {
                        wp_try!(
                            set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_OBJ).is_some()
                                && set_field_kind(&mut field_kinds, pc, FIELD_KIND_TRANSFORM)
                                    .is_some()
                        );
                    } else {
                        if matrix_component_default(sym).is_none() {
                            wp_try!(
                                set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_OBJ).is_some()
                            );
                        }
                        if sym == sym::LOC {
                            wp_try!(set_field_kind(&mut field_kinds, pc, FIELD_KIND_OBJ).is_some());
                        } else if coord_index_for_sym(sym).is_some()
                            && (flags & FIELD_IC_PLAIN_READ) == 0
                        {
                            wp_try!(set_field_kind(&mut field_kinds, pc, FIELD_KIND_NUM).is_some());
                        }
                    }
                    has_interesting_work = true;
                    sp += 1;
                }
                Op::AddSlotField(s, ic) => {
                    wp_try!(sp >= 1 && (s as usize) < num_slots);
                    let Some((sym, flags)) = allowed_field_ic(ic) else {
                        return prune_or_reject(clean_pc);
                    };
                    if sym == sym::LEN {
                        wp_try!(
                            set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_LIST).is_some()
                                && set_field_kind(&mut field_kinds, pc, FIELD_KIND_NUM).is_some()
                        );
                    } else {
                        wp_try!(
                            sym != sym::LOC
                                && sym != sym::TRANSFORM
                                && ((flags & FIELD_IC_PLAIN_READ) != 0
                                    || coord_index_for_sym(sym).is_some())
                                && set_field_kind(&mut field_kinds, pc, FIELD_KIND_NUM).is_some()
                        );
                        if matrix_component_default(sym).is_none() {
                            wp_try!(
                                set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_OBJ).is_some()
                            );
                        }
                    }
                    touched_slots[s as usize] = true;
                    has_interesting_work = true;
                }
                Op::LoadSelfField(ic) => {
                    let Some((sym, flags)) = allowed_field_ic(ic) else {
                        return prune_or_reject(clean_pc);
                    };
                    wp_try!(sym != sym::LEN);
                    if sym == sym::TRANSFORM {
                        wp_try!(
                            set_field_kind(&mut field_kinds, pc, FIELD_KIND_TRANSFORM).is_some()
                        );
                    } else if sym == sym::LOC {
                        wp_try!(set_field_kind(&mut field_kinds, pc, FIELD_KIND_OBJ).is_some());
                    } else if coord_index_for_sym(sym).is_some()
                        && (flags & FIELD_IC_PLAIN_READ) == 0
                    {
                        wp_try!(set_field_kind(&mut field_kinds, pc, FIELD_KIND_NUM).is_some());
                    }
                    needs_src_obj = true;
                    has_interesting_work = true;
                    sp += 1;
                }
                Op::LoadInstanceVar(si) => {
                    let Some(sym) = cp.syms.get(si as usize).map(|x| x.0) else {
                        return prune_or_reject(clean_pc);
                    };
                    wp_try!(
                        !crate::vm_exec::is_special_read_field_sym(sym)
                            && !vm.static_member_names.contains(&sym)
                    );
                    needs_src_obj = true;
                    has_interesting_work = true;
                    sp += 1;
                }
                Op::GetField(ic) => {
                    wp_try!(sp >= 1);
                    let Some((sym, flags)) = allowed_field_ic(ic) else {
                        return prune_or_reject(clean_pc);
                    };
                    if sym == sym::TRANSFORM {
                        wp_try!(
                            set_field_kind(&mut field_kinds, pc, FIELD_KIND_TRANSFORM).is_some()
                        );
                    } else if sym == sym::LOC {
                        wp_try!(set_field_kind(&mut field_kinds, pc, FIELD_KIND_OBJ).is_some());
                    } else if sym == sym::LEN
                        || (coord_index_for_sym(sym).is_some()
                            && (flags & FIELD_IC_PLAIN_READ) == 0)
                    {
                        wp_try!(set_field_kind(&mut field_kinds, pc, FIELD_KIND_NUM).is_some());
                    }
                    has_interesting_work = true;
                }
                Op::GetIndex => {
                    wp_try!(sp >= 2);
                    has_interesting_work = true;
                    sp -= 1;
                }
                Op::LoadSlotIndex(l, i) => {
                    wp_try!(
                        set_slot_kind(&mut slot_kinds, l as usize, SLOT_KIND_LIST).is_some()
                            && set_slot_kind(&mut slot_kinds, i as usize, SLOT_KIND_NUM).is_some()
                    );
                    touched_slots[l as usize] = true;
                    touched_slots[i as usize] = true;
                    has_interesting_work = true;
                    sp += 1;
                }
                Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Pow | Op::Mod | Op::FloatMod
                | Op::BitAnd | Op::BitOr | Op::BitXor | Op::LShift | Op::RShift | Op::Eq
                | Op::NotEq | Op::Equiv | Op::NotEquiv | Op::Less | Op::Greater | Op::LessEq
                | Op::GreaterEq | Op::LessOrGreater => {
                    wp_try!(sp >= 2);
                    has_interesting_work = true;
                    sp -= 1;
                }
                Op::InRange => {
                    wp_try!(sp >= 3);
                    has_interesting_work = true;
                    sp -= 2;
                }
                Op::Neg | Op::Not | Op::BitNot => {
                    wp_try!(sp >= 1);
                    has_interesting_work = true;
                }
                Op::IsTypeDeclared(idx) => {
                    wp_try!(sp >= 1);
                    let Some(expr) = cp.exprs.get(idx as usize) else {
                        return prune_or_reject(clean_pc);
                    };
                    let prev_slot = if pc > 0 && reachable_hot[pc - 1] {
                        match canonical_op(ops[pc - 1]) {
                            Op::LoadSlot(s) | Op::LoadSlotRoot(s) => Some(s as usize),
                            _ => None,
                        }
                    } else {
                        None
                    };
                    let Some(resolved) = resolve_static_decl_type(vm, cp, expr, prev_slot) else {
                        return prune_or_reject(clean_pc);
                    };
                    declared_types[pc] = Some(resolved);
                    has_interesting_work = true;
                }
                Op::CallNative(nop, argc) => {
                    wp_try!(sp >= argc as usize && native_op_ok(nop, argc));
                    has_interesting_work = true;
                    sp = sp - argc as usize + 1;
                }
                Op::CallGlobalPos(packed) | Op::CallUnscopedPos(packed) => {
                    let (_, argc) = unpack_u24_u8(packed);
                    wp_try!(sp >= argc);
                    let plan = match resolve_inline_candidate(
                        vm,
                        cp,
                        op,
                        cur_inline_depth,
                        inline_stack,
                    ) {
                        InlineLookup::Ready(p) => p,
                        InlineLookup::Unwarmed if cp.call_count.get() < 2 => {
                            return SinglePassOutcome::DeferForWarmIC;
                        }
                        InlineLookup::Unwarmed | InlineLookup::NotInlinable => {
                            return prune_or_reject(clean_pc);
                        }
                    };
                    wp_try!(!plan.analyzed.has_writes);
                    if matches!(
                        plan.guard,
                        ReceiverGuard::CallerSrcNull | ReceiverGuard::CallerSrcTypeGlobal(_)
                    ) || (matches!(op, Op::CallUnscopedPos(_))
                        && matches!(plan.guard, ReceiverGuard::RecvObjType(_)))
                    {
                        needs_src_obj = true;
                    }
                    inlined_calls[pc] = Some(plan);
                    has_interesting_work = true;
                    sp = sp - argc + 1;
                }
                Op::CallProcPos(packed) => {
                    let (_, argc) = unpack_u24_u8(packed);
                    wp_try!(sp >= argc + 1);
                    let plan = match resolve_inline_candidate(
                        vm,
                        cp,
                        op,
                        cur_inline_depth,
                        inline_stack,
                    ) {
                        InlineLookup::Ready(p) => p,
                        InlineLookup::Unwarmed if cp.call_count.get() < 2 => {
                            return SinglePassOutcome::DeferForWarmIC;
                        }
                        InlineLookup::Unwarmed | InlineLookup::NotInlinable => {
                            return prune_or_reject(clean_pc);
                        }
                    };
                    wp_try!(!plan.analyzed.has_writes);
                    inlined_calls[pc] = Some(plan);
                    has_interesting_work = true;
                    sp -= argc;
                }
                Op::SelfMethod0(_) => {
                    let plan = match resolve_inline_candidate(
                        vm,
                        cp,
                        op,
                        cur_inline_depth,
                        inline_stack,
                    ) {
                        InlineLookup::Ready(p) => p,
                        InlineLookup::Unwarmed if cp.call_count.get() < 2 => {
                            return SinglePassOutcome::DeferForWarmIC;
                        }
                        InlineLookup::Unwarmed | InlineLookup::NotInlinable => {
                            return prune_or_reject(clean_pc);
                        }
                    };
                    wp_try!(!plan.analyzed.has_writes);
                    needs_src_obj = true;
                    inlined_calls[pc] = Some(plan);
                    has_interesting_work = true;
                    sp += 1;
                }
                Op::SlotMethod0(s, _) => {
                    wp_try!((s as usize) < num_slots);
                    let plan = match resolve_inline_candidate(
                        vm,
                        cp,
                        op,
                        cur_inline_depth,
                        inline_stack,
                    ) {
                        InlineLookup::Ready(p) => p,
                        InlineLookup::Unwarmed if cp.call_count.get() < 2 => {
                            return SinglePassOutcome::DeferForWarmIC;
                        }
                        InlineLookup::Unwarmed | InlineLookup::NotInlinable => {
                            return prune_or_reject(clean_pc);
                        }
                    };
                    wp_try!(
                        !plan.analyzed.has_writes
                            && set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_OBJ).is_some()
                    );
                    touched_slots[s as usize] = true;
                    inlined_calls[pc] = Some(plan);
                    has_interesting_work = true;
                    sp += 1;
                }
                Op::RangeInit => {
                    wp_try!(sp >= 3);
                    sp -= 3;
                    rdepth += 1;
                }
                Op::RangePop(cnt) => {
                    wp_try!(rdepth >= cnt as usize);
                    rdepth -= cnt as usize;
                }
                Op::RangeNext(exit_pc) => {
                    wp_try!(rdepth >= 1);
                    has_interesting_work = true;
                    wp_edge!(exit_pc as usize, sp, rdepth, idepth, swdepth);
                    wp_edge!(next_pc, sp + 1, rdepth, idepth, swdepth);
                    continue;
                }
                Op::RangeNextSlot(s, exit_pc) => {
                    wp_try!(
                        rdepth >= 1
                            && set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_NUM).is_some()
                    );
                    touched_slots[s as usize] = true;
                    has_interesting_work = true;
                    wp_edge!(exit_pc as usize, sp, rdepth, idepth, swdepth);
                    wp_edge!(next_pc, sp, rdepth, idepth, swdepth);
                    continue;
                }
                Op::IterStart(spec_idx) => {
                    wp_try!(cur_inline_depth == 0 && sp >= 1);
                    let Some(spec) = cp.iter_lists.get(spec_idx as usize) else {
                        return prune_or_reject(clean_pc);
                    };
                    wp_try!(spec.has_in_list);
                    let Some(Op::IterNextSlot(next_s, _)) =
                        ops.get(pc + 1).map(|&raw| canonical_op(raw))
                    else {
                        return prune_or_reject(clean_pc);
                    };
                    if spec.filter_ty.is_some() || spec.input_type.is_some() {
                        wp_try!(
                            set_slot_kind(&mut slot_kinds, next_s as usize, SLOT_KIND_OBJ).is_some()
                        );
                    }
                    has_interesting_work = true;
                    sp -= 1;
                    idepth += 1;
                }
                Op::IterPop(cnt) => {
                    wp_try!(cur_inline_depth == 0 && idepth >= cnt as usize);
                    idepth -= cnt as usize;
                }
                Op::IterNextSlot(s, exit_pc) => {
                    wp_try!(cur_inline_depth == 0 && idepth >= 1 && (s as usize) < num_slots);
                    touched_slots[s as usize] = true;
                    has_interesting_work = true;
                    wp_edge!(exit_pc as usize, sp, rdepth, idepth, swdepth);
                    wp_edge!(next_pc, sp, rdepth, idepth, swdepth);
                    continue;
                }
                Op::SwitchPush => {
                    wp_try!(sp >= 1);
                    sp -= 1;
                    swdepth += 1;
                }
                Op::SwitchPop => {
                    wp_try!(swdepth >= 1);
                    swdepth -= 1;
                }
                Op::SwitchMatchExact(t) => {
                    wp_try!(sp >= 1 && swdepth >= 1);
                    sp -= 1;
                    has_interesting_work = true;
                    wp_edge!(next_pc, sp, rdepth, idepth, swdepth);
                    wp_edge!(t as usize, sp, rdepth, idepth, swdepth - 1);
                    continue;
                }
                Op::SwitchMatchRange(t) => {
                    wp_try!(sp >= 2 && swdepth >= 1);
                    sp -= 2;
                    has_interesting_work = true;
                    wp_edge!(next_pc, sp, rdepth, idepth, swdepth);
                    wp_edge!(t as usize, sp, rdepth, idepth, swdepth - 1);
                    continue;
                }
                Op::SwitchTable(idx) => {
                    let Some(tab) = cp.switch_tables.get(idx as usize) else {
                        return prune_or_reject(clean_pc);
                    };
                    wp_try!(swdepth >= 1 && tab.nums.len() <= MAX_JIT_SWITCH_TABLE_ARMS);
                    let next_sw = swdepth - 1;
                    has_interesting_work = true;
                    for &t in tab.nums.values() {
                        wp_edge!(t as usize, sp, rdepth, idepth, next_sw);
                    }
                    if let Some(t) = tab.null_target {
                        wp_edge!(t as usize, sp, rdepth, idepth, next_sw);
                    }
                    wp_edge!(tab.default_target as usize, sp, rdepth, idepth, next_sw);
                    continue;
                }
                Op::Jump(t) => {
                    if (t as usize) <= pc {
                        has_interesting_work = true;
                    }
                    wp_edge!(t as usize, sp, rdepth, idepth, swdepth);
                    continue;
                }
                Op::JumpIfFalse(t) | Op::NotJumpIfFalse(t) => {
                    wp_try!(sp >= 1);
                    sp -= 1;
                    has_interesting_work = true;
                    wp_edge!(t as usize, sp, rdepth, idepth, swdepth);
                    wp_edge!(next_pc, sp, rdepth, idepth, swdepth);
                    continue;
                }
                Op::SlotJumpIfFalse(s, t) => {
                    wp_try!((s as usize) < num_slots);
                    touched_slots[s as usize] = true;
                    has_interesting_work = true;
                    wp_edge!(t as usize, sp, rdepth, idepth, swdepth);
                    wp_edge!(next_pc, sp, rdepth, idepth, swdepth);
                    continue;
                }
                Op::JumpIfFalseKeep(t) | Op::JumpIfTrueKeep(t) => {
                    wp_try!(sp >= 1);
                    has_interesting_work = true;
                    wp_edge!(t as usize, sp, rdepth, idepth, swdepth);
                    wp_edge!(next_pc, sp - 1, rdepth, idepth, swdepth);
                    continue;
                }
                Op::JumpIfNullKeep(t) => {
                    wp_try!(sp >= 1);
                    has_interesting_work = true;
                    wp_edge!(t as usize, sp, rdepth, idepth, swdepth);
                    wp_edge!(next_pc, sp, rdepth, idepth, swdepth);
                    continue;
                }
                Op::JumpIfEq(t)
                | Op::JumpIfNotEq(t)
                | Op::JumpIfNotLess(t)
                | Op::JumpIfNotLessEq(t)
                | Op::JumpIfNotGreater(t)
                | Op::JumpIfNotGreaterEq(t) => {
                    wp_try!(sp >= 2);
                    sp -= 2;
                    has_interesting_work = true;
                    wp_edge!(t as usize, sp, rdepth, idepth, swdepth);
                    wp_edge!(next_pc, sp, rdepth, idepth, swdepth);
                    continue;
                }
                Op::Ret => {
                    wp_try!(sp >= 1);
                    continue;
                }
                Op::RetVoid => {
                    continue;
                }
                _ => return prune_or_reject(clean_pc),
            }

            if next_pc < n {
                wp_edge!(next_pc, sp, rdepth, idepth, swdepth);
            }
        }

        if matches!(mode, BodyMode::WholeProc) && !has_interesting_work {
            return SinglePassOutcome::Reject;
        }
    } else {
        // Non-OSR (WholeProc / Inlined): linear Pass 1 over `0..n`.
        let mut pc = 0usize;
        while pc < n {
            reachable_hot[pc] = true;
            let op = canonical_op(ops[pc]);
            match op {
                Op::SavefileCheck(not_sf_pc) => {
                    let target = not_sf_pc as usize;
                    if target <= pc || target >= n {
                        return SinglePassOutcome::Reject;
                    }
                    for dead_pc in (pc + 1)..target {
                        dead_mask[dead_pc] = true;
                    }
                    has_interesting_work = true;
                    pc = target;
                    continue;
                }
                Op::LoadNull | Op::LoadNum(_) | Op::Pop | Op::KeepExprRoot | Op::Stmt(_)
                | Op::StmtEnd | Op::NextStmt(_) | Op::PopStmtEnd | Op::PopNextStmt(_)
                | Op::LoadDot | Op::StoreDot | Op::StoreDotPop | Op::Ret | Op::RetVoid
                | Op::RangeInit | Op::RangePop(_) | Op::SwitchPush | Op::SwitchPop => {}

                Op::IterPop(_) => {
                    if cur_inline_depth > 0 {
                        return SinglePassOutcome::Reject;
                    }
                }

                Op::LoadConst(ci) => match cp.consts.get(ci as usize) {
                    Some(ConstVal::Path(_) | ConstVal::As(_)) => {}
                    _ => return SinglePassOutcome::Reject,
                },

                Op::LoadSrc => {
                    needs_src_obj = true;
                    has_interesting_work = true;
                }

                Op::LoadGlobal(_) => {
                    has_interesting_work = true;
                }

                Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Pow | Op::Mod | Op::FloatMod
                | Op::BitAnd | Op::BitOr | Op::BitXor | Op::LShift | Op::RShift | Op::BitNot
                | Op::Eq | Op::NotEq | Op::Equiv | Op::NotEquiv | Op::Less | Op::Greater
                | Op::LessEq | Op::GreaterEq | Op::LessOrGreater | Op::InRange | Op::Neg
                | Op::Not => {
                    has_interesting_work = true;
                }

                Op::Jump(t) => {
                    if (t as usize) >= n {
                        return SinglePassOutcome::Reject;
                    }
                    if (t as usize) <= pc {
                        has_interesting_work = true;
                    }
                }
                Op::JumpIfFalse(t)
                | Op::JumpIfFalseKeep(t)
                | Op::JumpIfTrueKeep(t)
                | Op::JumpIfNullKeep(t)
                | Op::NotJumpIfFalse(t)
                | Op::JumpIfEq(t)
                | Op::JumpIfNotEq(t)
                | Op::JumpIfNotLess(t)
                | Op::JumpIfNotLessEq(t)
                | Op::JumpIfNotGreater(t)
                | Op::JumpIfNotGreaterEq(t)
                | Op::RangeNext(t)
                | Op::SwitchMatchExact(t)
                | Op::SwitchMatchRange(t) => {
                    if (t as usize) >= n {
                        return SinglePassOutcome::Reject;
                    }
                    has_interesting_work = true;
                }

                Op::SwitchTable(idx) => {
                    let Some(tab) = cp.switch_tables.get(idx as usize) else {
                        return SinglePassOutcome::Reject;
                    };
                    if tab.nums.len() > MAX_JIT_SWITCH_TABLE_ARMS
                        || (tab.default_target as usize) >= n
                        || tab.null_target.is_some_and(|t| (t as usize) >= n)
                        || tab.nums.values().any(|&t| (t as usize) >= n)
                    {
                        return SinglePassOutcome::Reject;
                    }
                    has_interesting_work = true;
                }

                Op::SlotJumpIfFalse(s, t) => {
                    if (t as usize) >= n || (s as usize) >= num_slots {
                        return SinglePassOutcome::Reject;
                    }
                    touched_slots[s as usize] = true;
                    has_interesting_work = true;
                }
                Op::RangeNextSlot(s, t) => {
                    if (t as usize) >= n
                        || set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_NUM).is_none()
                    {
                        return SinglePassOutcome::Reject;
                    }
                    touched_slots[s as usize] = true;
                    has_interesting_work = true;
                }
                Op::IncrSlot(s, _)
                | Op::IncrSlotPop(s, _)
                | Op::SlotSubNum(s) => {
                    if set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_NUM).is_none() {
                        return SinglePassOutcome::Reject;
                    }
                    touched_slots[s as usize] = true;
                    has_interesting_work = true;
                }
                Op::SlotAddConst(s, _) | Op::SlotAddNum(s) => {
                    if (s as usize) >= num_slots {
                        return SinglePassOutcome::Reject;
                    }
                    touched_slots[s as usize] = true;
                    has_interesting_work = true;
                }
                Op::SlotAddSlot(dst, src) => {
                    if (dst as usize) >= num_slots || (src as usize) >= num_slots {
                        return SinglePassOutcome::Reject;
                    }
                    touched_slots[dst as usize] = true;
                    touched_slots[src as usize] = true;
                    has_interesting_work = true;
                }
                Op::MakeListPos(0) => {
                    if cur_inline_depth > 0 || !has_val_write_layout {
                        return SinglePassOutcome::Reject;
                    }
                    has_interesting_work = true;
                }
                Op::SlotCompound(packed) => {
                    let (slot, aop) = unpack_slot_op(packed);
                    if matches!(aop, AssignOp::AndAssign | AssignOp::OrAssign)
                        || set_slot_kind(&mut slot_kinds, slot, SLOT_KIND_NUM).is_none()
                    {
                        return SinglePassOutcome::Reject;
                    }
                    touched_slots[slot] = true;
                    has_interesting_work = true;
                }

                Op::LoadSlot(s)
                | Op::LoadSlotRoot(s)
                | Op::StoreSlot(s)
                | Op::InitSlot(s)
                | Op::StoreSlotKeep(s) => {
                    if (s as usize) >= num_slots {
                        return SinglePassOutcome::Reject;
                    }
                    touched_slots[s as usize] = true;
                }

                Op::IterStart(spec_idx) => {
                    if cur_inline_depth > 0 {
                        return SinglePassOutcome::Reject;
                    }
                    let Some(spec) = cp.iter_lists.get(spec_idx as usize) else {
                        return SinglePassOutcome::Reject;
                    };
                    if !spec.has_in_list {
                        return SinglePassOutcome::Reject;
                    }
                    let Some(Op::IterNextSlot(next_s, _)) =
                        ops.get(pc + 1).map(|&raw| canonical_op(raw))
                    else {
                        return SinglePassOutcome::Reject;
                    };
                    if (spec.filter_ty.is_some() || spec.input_type.is_some())
                        && set_slot_kind(&mut slot_kinds, next_s as usize, SLOT_KIND_OBJ).is_none()
                    {
                        return SinglePassOutcome::Reject;
                    }
                    has_interesting_work = true;
                }
                Op::IterNextSlot(s, t) => {
                    if cur_inline_depth > 0 || (t as usize) >= n || (s as usize) >= num_slots {
                        return SinglePassOutcome::Reject;
                    }
                    touched_slots[s as usize] = true;
                    has_interesting_work = true;
                }

                Op::LoadSlotField(s, ic) => {
                    if (s as usize) >= num_slots {
                        return SinglePassOutcome::Reject;
                    }
                    let Some((sym, flags)) = allowed_field_ic(ic) else {
                        return SinglePassOutcome::Reject;
                    };
                    touched_slots[s as usize] = true;
                    if sym == sym::LEN {
                        if set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_LIST).is_none()
                            || set_field_kind(&mut field_kinds, pc, FIELD_KIND_NUM).is_none()
                        {
                            return SinglePassOutcome::Reject;
                        }
                    } else if sym == sym::TRANSFORM {
                        if set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_OBJ).is_none()
                            || set_field_kind(&mut field_kinds, pc, FIELD_KIND_TRANSFORM).is_none()
                        {
                            return SinglePassOutcome::Reject;
                        }
                    } else {
                        if matrix_component_default(sym).is_none()
                            && set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_OBJ).is_none()
                        {
                            return SinglePassOutcome::Reject;
                        }
                        if sym == sym::LOC {
                            if set_field_kind(&mut field_kinds, pc, FIELD_KIND_OBJ).is_none() {
                                return SinglePassOutcome::Reject;
                            }
                        } else if coord_index_for_sym(sym).is_some()
                            && (flags & FIELD_IC_PLAIN_READ) == 0
                            && set_field_kind(&mut field_kinds, pc, FIELD_KIND_NUM).is_none()
                        {
                            return SinglePassOutcome::Reject;
                        }
                    }
                    has_interesting_work = true;
                }
                Op::AddSlotField(s, ic) => {
                    if (s as usize) >= num_slots {
                        return SinglePassOutcome::Reject;
                    }
                    let Some((sym, flags)) = allowed_field_ic(ic) else {
                        return SinglePassOutcome::Reject;
                    };
                    if sym == sym::LEN {
                        if set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_LIST).is_none()
                            || set_field_kind(&mut field_kinds, pc, FIELD_KIND_NUM).is_none()
                        {
                            return SinglePassOutcome::Reject;
                        }
                    } else if sym == sym::LOC
                        || sym == sym::TRANSFORM
                        || ((flags & FIELD_IC_PLAIN_READ) == 0
                            && coord_index_for_sym(sym).is_none())
                        || (matrix_component_default(sym).is_none()
                            && set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_OBJ).is_none())
                        || set_field_kind(&mut field_kinds, pc, FIELD_KIND_NUM).is_none()
                    {
                        return SinglePassOutcome::Reject;
                    }
                    touched_slots[s as usize] = true;
                    has_interesting_work = true;
                }
                Op::LoadSelfField(ic) => {
                    let Some((sym, flags)) = allowed_field_ic(ic) else {
                        return SinglePassOutcome::Reject;
                    };
                    if sym == sym::LEN {
                        return SinglePassOutcome::Reject;
                    }
                    if sym == sym::TRANSFORM {
                        if set_field_kind(&mut field_kinds, pc, FIELD_KIND_TRANSFORM).is_none() {
                            return SinglePassOutcome::Reject;
                        }
                    } else if sym == sym::LOC {
                        if set_field_kind(&mut field_kinds, pc, FIELD_KIND_OBJ).is_none() {
                            return SinglePassOutcome::Reject;
                        }
                    } else if coord_index_for_sym(sym).is_some()
                        && (flags & FIELD_IC_PLAIN_READ) == 0
                        && set_field_kind(&mut field_kinds, pc, FIELD_KIND_NUM).is_none()
                    {
                        return SinglePassOutcome::Reject;
                    }
                    needs_src_obj = true;
                    has_interesting_work = true;
                }
                Op::LoadInstanceVar(si) => {
                    let Some(sym) = cp.syms.get(si as usize).map(|x| x.0) else {
                        return SinglePassOutcome::Reject;
                    };
                    if crate::vm_exec::is_special_read_field_sym(sym)
                        || vm.static_member_names.contains(&sym)
                    {
                        return SinglePassOutcome::Reject;
                    }
                    needs_src_obj = true;
                    has_interesting_work = true;
                }
                Op::GetField(ic) => {
                    let Some((sym, flags)) = allowed_field_ic(ic) else {
                        return SinglePassOutcome::Reject;
                    };
                    if sym == sym::TRANSFORM {
                        if set_field_kind(&mut field_kinds, pc, FIELD_KIND_TRANSFORM).is_none() {
                            return SinglePassOutcome::Reject;
                        }
                    } else if sym == sym::LOC {
                        if set_field_kind(&mut field_kinds, pc, FIELD_KIND_OBJ).is_none() {
                            return SinglePassOutcome::Reject;
                        }
                    } else if (sym == sym::LEN
                        || (coord_index_for_sym(sym).is_some()
                            && (flags & FIELD_IC_PLAIN_READ) == 0))
                        && set_field_kind(&mut field_kinds, pc, FIELD_KIND_NUM).is_none()
                    {
                        return SinglePassOutcome::Reject;
                    }
                    has_interesting_work = true;
                }
                Op::GetIndex => {
                    has_interesting_work = true;
                }
                Op::LoadSlotIndex(l, i) => {
                    if set_slot_kind(&mut slot_kinds, l as usize, SLOT_KIND_LIST).is_none()
                        || set_slot_kind(&mut slot_kinds, i as usize, SLOT_KIND_NUM).is_none()
                    {
                        return SinglePassOutcome::Reject;
                    }
                    touched_slots[l as usize] = true;
                    touched_slots[i as usize] = true;
                    has_interesting_work = true;
                }
                Op::SetIndex | Op::SetIndexPop => {
                    if cur_inline_depth > 0 || !has_val_write_layout {
                        return SinglePassOutcome::Reject;
                    }
                    has_interesting_work = true;
                }
                Op::SetSlotIndexPop(l, i) => {
                    if cur_inline_depth > 0
                        || !has_val_write_layout
                        || set_slot_kind(&mut slot_kinds, l as usize, SLOT_KIND_LIST).is_none()
                        || set_slot_kind(&mut slot_kinds, i as usize, SLOT_KIND_NUM).is_none()
                    {
                        return SinglePassOutcome::Reject;
                    }
                    touched_slots[l as usize] = true;
                    touched_slots[i as usize] = true;
                    has_interesting_work = true;
                }

                // Expansion A1: Side-effect-safe pure-data numeric field writes.
                Op::StoreSelfField(ic) => {
                    if !allowed_write_ic(ic as usize) {
                        return SinglePassOutcome::Reject;
                    }
                    needs_src_obj = true;
                    has_writes = true;
                    has_interesting_work = true;
                }
                Op::SelfFieldCompound(ic16, aop) | Op::SelfFieldCompoundPop(ic16, aop) => {
                    if !is_supported_write_aop(aop) || !allowed_write_ic(ic16 as usize) {
                        return SinglePassOutcome::Reject;
                    }
                    needs_src_obj = true;
                    has_writes = true;
                    has_interesting_work = true;
                }
                Op::SetField(ic) | Op::SetFieldPop(ic) => {
                    if !allowed_write_ic(ic as usize) {
                        return SinglePassOutcome::Reject;
                    }
                    has_writes = true;
                    has_interesting_work = true;
                }
                Op::FieldCompound(packed) => {
                    let (ic_idx, aop) = unpack_slot_op(packed);
                    if !is_supported_write_aop(aop) || !allowed_write_ic(ic_idx) {
                        return SinglePassOutcome::Reject;
                    }
                    has_writes = true;
                    has_interesting_work = true;
                }

                // Expansion B1: Speculative compile-time JIT inlining of small callees.
                Op::CallGlobalPos(_)
                | Op::CallUnscopedPos(_)
                | Op::CallProcPos(_)
                | Op::SelfMethod0(_)
                | Op::SlotMethod0(_, _) => {
                    if let Op::SlotMethod0(s, _) = op {
                        if set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_OBJ).is_none() {
                            return SinglePassOutcome::Reject;
                        }
                        touched_slots[s as usize] = true;
                    }
                    match resolve_inline_candidate(vm, cp, op, cur_inline_depth, inline_stack) {
                        InlineLookup::Ready(plan) => {
                            if matches!(op, Op::SelfMethod0(_))
                                || matches!(
                                    plan.guard,
                                    ReceiverGuard::CallerSrcNull
                                        | ReceiverGuard::CallerSrcTypeGlobal(_)
                                )
                                || (matches!(op, Op::CallUnscopedPos(_))
                                    && matches!(plan.guard, ReceiverGuard::RecvObjType(_)))
                            {
                                needs_src_obj = true;
                            }
                            if plan.analyzed.has_writes {
                                has_writes = true;
                            }
                            inlined_calls[pc] = Some(plan);
                            has_interesting_work = true;
                        }
                        InlineLookup::Unwarmed => {
                            saw_unwarmed_ic = true;
                        }
                        InlineLookup::NotInlinable => return SinglePassOutcome::Reject,
                    }
                }

                Op::IsTypeDeclared(idx) => {
                    let Some(expr) = cp.exprs.get(idx as usize) else {
                        return SinglePassOutcome::Reject;
                    };
                    let prev_slot = if pc > 0 && !dead_mask[pc - 1] {
                        match canonical_op(ops[pc - 1]) {
                            Op::LoadSlot(s) | Op::LoadSlotRoot(s) => Some(s as usize),
                            _ => None,
                        }
                    } else {
                        None
                    };
                    let Some(resolved) = resolve_static_decl_type(vm, cp, expr, prev_slot) else {
                        return SinglePassOutcome::Reject;
                    };
                    declared_types[pc] = Some(resolved);
                    has_interesting_work = true;
                }

                Op::CallNative(nop, argc) => {
                    if !native_op_ok(nop, argc) {
                        return SinglePassOutcome::Reject;
                    }
                    has_interesting_work = true;
                }

                _ => return SinglePassOutcome::Reject,
            }
            pc += 1;
        }

        if saw_unwarmed_ic {
            return SinglePassOutcome::DeferForWarmIC;
        }
        if matches!(mode, BodyMode::WholeProc) && !has_interesting_work {
            return SinglePassOutcome::Reject;
        }
    }

    // Pass 1b: lightweight producer-consumer constraint inference for `slot_kinds` and `field_kinds`.
    // Seed with explicit DM slot type declarations for unused touched slots where unambiguous,
    // after collecting usage constraints first so actual usage wins over untyped/mismatched vars.
    let mut infer_stacks: Vec<Option<Vec<InferSrc>>> = vec![None; n];
    infer_stacks[entry_pc] = Some(Vec::new());
    let mut infer_wl = VecDeque::new();
    infer_wl.push_back(entry_pc);

    let merge_infer = |target: usize,
                       st: &[InferSrc],
                       stacks: &mut [Option<Vec<InferSrc>>],
                       wl: &mut VecDeque<usize>| {
        if target >= n || st.len() > MAX_JIT_STACK || is_ext_exit(target) || is_cold(target) || !in_region(target) {
            return;
        }
        match &mut stacks[target] {
            None => {
                stacks[target] = Some(st.to_vec());
                wl.push_back(target);
            }
            Some(ex) if ex.len() == st.len() => {
                let mut changed = false;
                for (e, &s) in ex.iter_mut().zip(st.iter()) {
                    if *e != s {
                        let next = match (*e, s) {
                            (InferSrc::Null, other) | (other, InferSrc::Null) => other,
                            _ => InferSrc::Unknown,
                        };
                        if *e != next {
                            *e = next;
                            changed = true;
                        }
                    }
                }
                if changed {
                    wl.push_back(target);
                }
            }
            _ => {}
        }
    };

    // Track pairwise equality/copy edges between slots and field-reading PCs.
    let mut eq_pairs: Vec<(InferSrc, InferSrc)> = Vec::new();
    let mut slot_store_edges: Vec<(usize, InferSrc)> = Vec::new();
    let mut direct_constraints: Vec<(InferSrc, u8)> = Vec::new();
    let mut soft_constraints: Vec<(InferSrc, u8)> = Vec::new();

    let infer_ok: Option<()> = (|| {
        while let Some(pc) = infer_wl.pop_front() {
            if dead_mask[pc] || !reachable_hot[pc] || is_cold(pc) {
                continue;
            }
            let Some(mut st) = infer_stacks[pc].clone() else {
                continue;
            };
            let op = canonical_op(ops[pc]);
            let next_pc = pc + 1;

            match op {
                Op::SavefileCheck(t) => {
                    merge_infer(t as usize, &st, &mut infer_stacks, &mut infer_wl);
                    continue;
                }
                Op::LoadNull => st.push(InferSrc::Null),
                Op::LoadNum(_) | Op::LoadDot | Op::LoadGlobal(_) => st.push(InferSrc::Num),
                Op::LoadConst(ci) => match cp.consts[ci as usize] {
                    ConstVal::Path(ty) => st.push(InferSrc::Path(ty.index() as u32)),
                    ConstVal::As(_) => st.push(InferSrc::Num),
                    _ => return None,
                },
                Op::LoadSrc => st.push(InferSrc::Obj),
                Op::LoadSlot(s) | Op::LoadSlotRoot(s) => st.push(InferSrc::Slot(s)),
                Op::StoreSlot(s) | Op::InitSlot(s) => {
                    let v = st.pop()?;
                    eq_pairs.push((InferSrc::Slot(s), v));
                    slot_store_edges.push((s as usize, v));
                }
                Op::StoreSlotKeep(s) => {
                    let v = *st.last()?;
                    eq_pairs.push((InferSrc::Slot(s), v));
                    slot_store_edges.push((s as usize, v));
                }
                Op::MakeListPos(0) => {
                    st.push(InferSrc::LocalList);
                }
                Op::StoreDot => {
                    let v = *st.last()?;
                    direct_constraints.push((v, SLOT_KIND_NUM));
                }
                Op::StoreDotPop => {
                    let v = st.pop()?;
                    direct_constraints.push((v, SLOT_KIND_NUM));
                }
                Op::IncrSlot(_, _) => st.push(InferSrc::Num),
                Op::IncrSlotPop(_, _) | Op::SlotAddConst(_, _) => {}
                Op::SlotSubNum(_) => {
                    let v = st.pop()?;
                    direct_constraints.push((v, SLOT_KIND_NUM));
                }
                Op::SlotAddNum(_) => {
                    let v = st.pop()?;
                    soft_constraints.push((v, SLOT_KIND_NUM));
                }
                Op::SlotAddSlot(_, src) => {
                    soft_constraints.push((InferSrc::Slot(src), SLOT_KIND_NUM));
                }
                Op::SlotCompound(_) => {
                    let v = st.pop()?;
                    direct_constraints.push((v, SLOT_KIND_NUM));
                    st.push(InferSrc::Num);
                }
                Op::Pop | Op::PopStmtEnd | Op::PopNextStmt(_) => {
                    st.pop()?;
                }
                Op::KeepExprRoot | Op::Stmt(_) | Op::StmtEnd | Op::NextStmt(_) => {}
                Op::LoadSlotField(s, ic) => {
                    let sym = cp.field_ics.read(ic as usize, |x| x.sym);
                    if !is_osr && matrix_component_default(sym).is_some() {
                        soft_constraints.push((InferSrc::Slot(s), SLOT_KIND_OBJ));
                    }
                    st.push(InferSrc::Field(pc as u16));
                }
                Op::LoadSelfField(_) | Op::LoadInstanceVar(_) => {
                    st.push(InferSrc::Field(pc as u16));
                }
                Op::AddSlotField(s, ic) => {
                    let sym = cp.field_ics.read(ic as usize, |x| x.sym);
                    if !is_osr && matrix_component_default(sym).is_some() {
                        soft_constraints.push((InferSrc::Slot(s), SLOT_KIND_OBJ));
                    }
                    let v = *st.last()?;
                    direct_constraints.push((v, SLOT_KIND_NUM));
                    *st.last_mut()? = InferSrc::Num;
                }
                Op::GetField(ic) => {
                    let base = st.pop()?;
                    let sym = cp.field_ics.read(ic as usize, |x| x.sym);
                    if sym == sym::LEN {
                        direct_constraints.push((base, SLOT_KIND_LIST));
                    } else if !is_osr && matrix_component_default(sym).is_some() {
                        soft_constraints.push((base, SLOT_KIND_OBJ));
                    } else {
                        direct_constraints.push((base, SLOT_KIND_OBJ));
                    }
                    st.push(InferSrc::Field(pc as u16));
                }
                Op::GetIndex => {
                    let idx = st.pop()?;
                    let base = st.pop()?;
                    direct_constraints.push((idx, SLOT_KIND_NUM));
                    direct_constraints.push((base, SLOT_KIND_LIST));
                    st.push(InferSrc::Field(pc as u16));
                }
                Op::LoadSlotIndex(l, i) => {
                    direct_constraints.push((InferSrc::Slot(l), SLOT_KIND_LIST));
                    direct_constraints.push((InferSrc::Slot(i), SLOT_KIND_NUM));
                    st.push(InferSrc::Field(pc as u16));
                }
                Op::SetIndex => {
                    let idx = st.pop()?;
                    let base = st.pop()?;
                    let val = *st.last()?;
                    direct_constraints.push((idx, SLOT_KIND_NUM));
                    direct_constraints.push((base, SLOT_KIND_LIST));
                    direct_constraints.push((val, SLOT_KIND_NUM));
                }
                Op::SetIndexPop => {
                    let idx = st.pop()?;
                    let base = st.pop()?;
                    let val = st.pop()?;
                    direct_constraints.push((idx, SLOT_KIND_NUM));
                    direct_constraints.push((base, SLOT_KIND_LIST));
                    direct_constraints.push((val, SLOT_KIND_NUM));
                }
                Op::SetSlotIndexPop(l, i) => {
                    let val = st.pop()?;
                    direct_constraints.push((InferSrc::Slot(l), SLOT_KIND_LIST));
                    direct_constraints.push((InferSrc::Slot(i), SLOT_KIND_NUM));
                    direct_constraints.push((val, SLOT_KIND_NUM));
                }
                Op::StoreSelfField(_) | Op::SelfFieldCompoundPop(_, _) => {
                    let v = st.pop()?;
                    direct_constraints.push((v, SLOT_KIND_NUM));
                }
                Op::SelfFieldCompound(_, _) => {
                    let v = st.pop()?;
                    direct_constraints.push((v, SLOT_KIND_NUM));
                    st.push(InferSrc::Num);
                }
                Op::SetField(_) => {
                    let base = st.pop()?;
                    let val = *st.last()?;
                    direct_constraints.push((base, SLOT_KIND_OBJ));
                    direct_constraints.push((val, SLOT_KIND_NUM));
                }
                Op::SetFieldPop(_) => {
                    let base = st.pop()?;
                    let val = st.pop()?;
                    direct_constraints.push((base, SLOT_KIND_OBJ));
                    direct_constraints.push((val, SLOT_KIND_NUM));
                }
                Op::FieldCompound(_) => {
                    let base = st.pop()?;
                    let rhs = st.pop()?;
                    direct_constraints.push((base, SLOT_KIND_OBJ));
                    direct_constraints.push((rhs, SLOT_KIND_NUM));
                    st.push(InferSrc::Num);
                }
                Op::CallGlobalPos(_)
                | Op::CallUnscopedPos(_)
                | Op::CallProcPos(_)
                | Op::SelfMethod0(_)
                | Op::SlotMethod0(_, _) => {
                    let plan = inlined_calls[pc].as_ref()?;
                    let mut args = [InferSrc::Unknown; MAX_JIT_PARAMS];
                    for k in (0..plan.argc).rev() {
                        args[k] = st.pop()?;
                    }
                    if matches!(op, Op::CallProcPos(_)) {
                        let recv = st.pop()?;
                        direct_constraints.push((recv, SLOT_KIND_OBJ));
                    }
                    for k in 0..plan.argc {
                        let pk = plan.analyzed.param_kinds[k];
                        if pk != SLOT_KIND_UNUSED {
                            direct_constraints.push((args[k], pk));
                        }
                    }
                    st.push(val_kind_to_infer(plan.ret_kind));
                }
            Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Pow | Op::Mod | Op::FloatMod
            | Op::BitAnd | Op::BitOr | Op::BitXor | Op::LShift | Op::RShift | Op::Less
            | Op::Greater | Op::LessEq | Op::GreaterEq | Op::LessOrGreater => {
                let r = st.pop()?;
                let l = st.pop()?;
                direct_constraints.push((l, SLOT_KIND_NUM));
                direct_constraints.push((r, SLOT_KIND_NUM));
                st.push(InferSrc::Num);
            }
            Op::Eq | Op::NotEq | Op::Equiv | Op::NotEquiv => {
                let r = st.pop()?;
                let l = st.pop()?;
                eq_pairs.push((l, r));
                st.push(InferSrc::Num);
            }
            Op::InRange => {
                let c = st.pop()?;
                let b = st.pop()?;
                let a = st.pop()?;
                direct_constraints.push((a, SLOT_KIND_NUM));
                direct_constraints.push((b, SLOT_KIND_NUM));
                direct_constraints.push((c, SLOT_KIND_NUM));
                st.push(InferSrc::Num);
            }
            Op::Neg | Op::BitNot => {
                let v = st.pop()?;
                direct_constraints.push((v, SLOT_KIND_NUM));
                st.push(InferSrc::Num);
            }
            Op::Not => {
                st.pop()?;
                st.push(InferSrc::Num);
            }
            Op::IsTypeDeclared(_) => {
                let v = st.pop()?;
                if let Some(Some(ty)) = declared_types[pc] {
                    direct_constraints.push((
                        v,
                        if is_list_type_path(vm, ty) {
                            SLOT_KIND_LIST
                        } else {
                            SLOT_KIND_OBJ
                        },
                    ));
                }
                st.push(InferSrc::Num);
            }
            Op::CallNative(nop, argc) => {
                let mut args = [InferSrc::Unknown; MAX_JIT_STACK];
                for k in (0..argc as usize).rev() {
                    args[k] = st.pop()?;
                }
                match nop {
                    NativeOp::IsMob
                    | NativeOp::IsObj
                    | NativeOp::IsTurf
                    | NativeOp::IsArea
                    | NativeOp::IsLoc
                    | NativeOp::IsMovable => {
                        direct_constraints.push((args[0], SLOT_KIND_OBJ));
                    }
                    NativeOp::IsType => match args[1] {
                        InferSrc::Path(ty_idx) => {
                            let ty = NodeIndex::new(ty_idx as usize);
                            direct_constraints.push((
                                args[0],
                                if is_list_type_path(vm, ty) {
                                    SLOT_KIND_LIST
                                } else {
                                    SLOT_KIND_OBJ
                                },
                            ));
                        }
                        _ => {
                            direct_constraints.push((args[0], SLOT_KIND_OBJ));
                            direct_constraints.push((args[1], SLOT_KIND_OBJ));
                        }
                    },
                    NativeOp::ValuesSum | NativeOp::Length | NativeOp::IsList => {
                        soft_constraints.push((args[0], SLOT_KIND_LIST));
                    }
                    NativeOp::GetStep => {
                        direct_constraints.push((args[0], SLOT_KIND_OBJ));
                        direct_constraints.push((args[1], SLOT_KIND_NUM));
                    }
                    NativeOp::GetDist | NativeOp::GetDir => {
                        direct_constraints.push((args[0], SLOT_KIND_OBJ));
                        direct_constraints.push((args[1], SLOT_KIND_OBJ));
                    }
                    NativeOp::IsNull | NativeOp::IsNum | NativeOp::IsText | NativeOp::IsPath => {}
                    _ => {
                        for &a in &args[..argc as usize] {
                            direct_constraints.push((a, SLOT_KIND_NUM));
                        }
                    }
                }
                st.push(if matches!(nop, NativeOp::GetStep) {
                    InferSrc::Obj
                } else {
                    InferSrc::Num
                });
            }
            Op::RangeInit => {
                let c = st.pop()?;
                let b = st.pop()?;
                let a = st.pop()?;
                direct_constraints.push((a, SLOT_KIND_NUM));
                direct_constraints.push((b, SLOT_KIND_NUM));
                direct_constraints.push((c, SLOT_KIND_NUM));
            }
            Op::RangePop(_) | Op::IterPop(_) | Op::SwitchPop => {}
            Op::RangeNext(exit_pc) => {
                merge_infer(exit_pc as usize, &st, &mut infer_stacks, &mut infer_wl);
                st.push(InferSrc::Num);
                merge_infer(next_pc, &st, &mut infer_stacks, &mut infer_wl);
                continue;
            }
            Op::RangeNextSlot(_, exit_pc) | Op::IterNextSlot(_, exit_pc) => {
                merge_infer(exit_pc as usize, &st, &mut infer_stacks, &mut infer_wl);
                merge_infer(next_pc, &st, &mut infer_stacks, &mut infer_wl);
                continue;
            }
            Op::IterStart(_) => {
                let base = st.pop()?;
                direct_constraints.push((base, SLOT_KIND_LIST));
            }
            Op::SwitchPush => {
                st.pop()?;
            }
            Op::SwitchMatchExact(t) => {
                st.pop()?;
                merge_infer(t as usize, &st, &mut infer_stacks, &mut infer_wl);
                merge_infer(next_pc, &st, &mut infer_stacks, &mut infer_wl);
                continue;
            }
            Op::SwitchMatchRange(t) => {
                let hi = st.pop()?;
                let lo = st.pop()?;
                direct_constraints.push((lo, SLOT_KIND_NUM));
                direct_constraints.push((hi, SLOT_KIND_NUM));
                merge_infer(t as usize, &st, &mut infer_stacks, &mut infer_wl);
                merge_infer(next_pc, &st, &mut infer_stacks, &mut infer_wl);
                continue;
            }
            Op::SwitchTable(idx) => {
                let tab = &cp.switch_tables[idx as usize];
                for &t in tab.nums.values() {
                    merge_infer(t as usize, &st, &mut infer_stacks, &mut infer_wl);
                }
                if let Some(t) = tab.null_target {
                    merge_infer(t as usize, &st, &mut infer_stacks, &mut infer_wl);
                }
                merge_infer(
                    tab.default_target as usize,
                    &st,
                    &mut infer_stacks,
                    &mut infer_wl,
                );
                continue;
            }
            Op::Jump(t) => {
                merge_infer(t as usize, &st, &mut infer_stacks, &mut infer_wl);
                continue;
            }
            Op::JumpIfFalse(t) | Op::NotJumpIfFalse(t) => {
                st.pop()?;
                merge_infer(t as usize, &st, &mut infer_stacks, &mut infer_wl);
                merge_infer(next_pc, &st, &mut infer_stacks, &mut infer_wl);
                continue;
            }
            Op::SlotJumpIfFalse(_, t) => {
                merge_infer(t as usize, &st, &mut infer_stacks, &mut infer_wl);
                merge_infer(next_pc, &st, &mut infer_stacks, &mut infer_wl);
                continue;
            }
            Op::JumpIfFalseKeep(t) => {
                let mut taken = st.clone();
                // On Obj falsy branch, value becomes Null; keep generic src for Num.
                if let Some(top) = taken.last_mut() {
                    if matches!(*top, InferSrc::Obj) {
                        *top = InferSrc::Null;
                    }
                }
                merge_infer(t as usize, &taken, &mut infer_stacks, &mut infer_wl);
                st.pop()?;
                merge_infer(next_pc, &st, &mut infer_stacks, &mut infer_wl);
                continue;
            }
            Op::JumpIfTrueKeep(t) => {
                merge_infer(t as usize, &st, &mut infer_stacks, &mut infer_wl);
                st.pop()?;
                merge_infer(next_pc, &st, &mut infer_stacks, &mut infer_wl);
                continue;
            }
            Op::JumpIfNullKeep(t) => {
                let mut taken = st.clone();
                if let Some(top) = taken.last_mut() {
                    *top = InferSrc::Null;
                }
                merge_infer(t as usize, &taken, &mut infer_stacks, &mut infer_wl);
                merge_infer(next_pc, &st, &mut infer_stacks, &mut infer_wl);
                continue;
            }
            Op::JumpIfEq(t) | Op::JumpIfNotEq(t) => {
                let r = st.pop()?;
                let l = st.pop()?;
                eq_pairs.push((l, r));
                merge_infer(t as usize, &st, &mut infer_stacks, &mut infer_wl);
                merge_infer(next_pc, &st, &mut infer_stacks, &mut infer_wl);
                continue;
            }
            Op::JumpIfNotLess(t)
            | Op::JumpIfNotLessEq(t)
            | Op::JumpIfNotGreater(t)
            | Op::JumpIfNotGreaterEq(t) => {
                let r = st.pop()?;
                let l = st.pop()?;
                direct_constraints.push((l, SLOT_KIND_NUM));
                direct_constraints.push((r, SLOT_KIND_NUM));
                merge_infer(t as usize, &st, &mut infer_stacks, &mut infer_wl);
                merge_infer(next_pc, &st, &mut infer_stacks, &mut infer_wl);
                continue;
            }
            Op::Ret => {
                st.pop()?;
                continue;
            }
            Op::RetVoid => continue,
            _ => return None,
        }

            if next_pc < n {
                merge_infer(next_pc, &st, &mut infer_stacks, &mut infer_wl);
            }
        }
        Some(())
    })();
    if infer_ok.is_none() {
        return SinglePassOutcome::Reject;
    }

    // Propagate `FIELD_KIND_TRANSFORM` / `SLOT_KIND_TRANSFORM` forward along slot assignments
    // BEFORE `direct_constraints` and `cp.slot_types`, so `var/matrix/M = A.transform` keeps
    // `SLOT_KIND_TRANSFORM` even when followed by `istype(M)` or `M.a..f` reads.
    if !is_osr {
        for _ in 0..8 {
            let mut changed = false;
            for &(dst_s, src) in &slot_store_edges {
                if !touched_slots[dst_s] || slot_kinds[dst_s] != SLOT_KIND_UNUSED {
                    continue;
                }
                let src_is_tf = match src {
                    InferSrc::Field(fpc) => field_kinds[fpc as usize] == FIELD_KIND_TRANSFORM,
                    InferSrc::Slot(s2) => slot_kinds[s2 as usize] == SLOT_KIND_TRANSFORM,
                    _ => false,
                };
                if src_is_tf {
                    slot_kinds[dst_s] = SLOT_KIND_TRANSFORM;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    // Apply hard direct constraints first, then soft hints (e.g., `length`/`values_sum`/`islist`),
    // then declared DM slot types (`cp.slot_types`). Any actual conflicts are rejected in Pass 2.
    for (src, kind) in direct_constraints
        .into_iter()
        .chain(soft_constraints.into_iter())
    {
        match src {
            InferSrc::Slot(s) => {
                if touched_slots[s as usize] && slot_kinds[s as usize] == SLOT_KIND_UNUSED {
                    slot_kinds[s as usize] = kind;
                }
            }
            InferSrc::Field(fpc) => {
                if field_kinds[fpc as usize] == FIELD_KIND_NONE {
                    field_kinds[fpc as usize] = kind;
                }
            }
            _ => {}
        }
    }

    // Seed remaining unclassified touched slots using declared DM slot types (`cp.slot_types`).
    for (s, &decl_ty) in cp.slot_types.iter().enumerate().take(num_slots) {
        if touched_slots[s] && slot_kinds[s] == SLOT_KIND_UNUSED {
            if let Some(ty) = decl_ty {
                slot_kinds[s] = if is_list_type_path(vm, ty) {
                    SLOT_KIND_LIST
                } else {
                    SLOT_KIND_OBJ
                };
            }
        }
    }

    // Propagate equality/assignment constraints to fixpoint (bounded by 8 iterations).
    let src_kind = |src: InferSrc, sk: &[u8], fk: &[u8]| -> u8 {
        match src {
            InferSrc::Num => SLOT_KIND_NUM,
            InferSrc::Obj => SLOT_KIND_OBJ,
            InferSrc::LocalList => SLOT_KIND_LIST,
            InferSrc::Slot(s) => sk[s as usize],
            InferSrc::Field(fpc) => fk[fpc as usize],
            InferSrc::Unknown | InferSrc::Null | InferSrc::Path(_) => SLOT_KIND_UNUSED,
        }
    };
    for _ in 0..8 {
        let mut changed = false;
        for &(a, b) in &eq_pairs {
            let ka = src_kind(a, &slot_kinds, &field_kinds);
            let kb = src_kind(b, &slot_kinds, &field_kinds);
            if ka != SLOT_KIND_UNUSED && kb == SLOT_KIND_UNUSED {
                match b {
                    InferSrc::Slot(s) => {
                        if touched_slots[s as usize] {
                            slot_kinds[s as usize] = ka;
                            changed = true;
                        }
                    }
                    InferSrc::Field(fpc) => {
                        field_kinds[fpc as usize] = ka;
                        changed = true;
                    }
                    _ => {}
                }
            } else if kb != SLOT_KIND_UNUSED && ka == SLOT_KIND_UNUSED {
                match a {
                    InferSrc::Slot(s) => {
                        if touched_slots[s as usize] {
                            slot_kinds[s as usize] = kb;
                            changed = true;
                        }
                    }
                    InferSrc::Field(fpc) => {
                        field_kinds[fpc as usize] = kb;
                        changed = true;
                    }
                    _ => {}
                }
            }
        }
        if !changed {
            break;
        }
    }

    // Default any remaining touched unclassified slots/fields.
    for (pc, &raw_op) in ops.iter().enumerate() {
        if dead_mask[pc] || !reachable_hot[pc] || is_cold(pc) {
            continue;
        }
        match canonical_op(raw_op) {
            Op::IterNextSlot(s, _) => {
                if slot_kinds[s as usize] == SLOT_KIND_UNUSED {
                    slot_kinds[s as usize] = SLOT_KIND_OBJ;
                }
            }
            Op::LoadSlot(s)
            | Op::LoadSlotRoot(s)
            | Op::StoreSlot(s)
            | Op::InitSlot(s)
            | Op::StoreSlotKeep(s)
            | Op::SlotJumpIfFalse(s, _)
            | Op::SlotAddConst(s, _)
            | Op::SlotAddNum(s) => {
                if slot_kinds[s as usize] == SLOT_KIND_UNUSED {
                    slot_kinds[s as usize] = SLOT_KIND_NUM;
                }
            }
            Op::SlotAddSlot(dst, src) => {
                if slot_kinds[dst as usize] == SLOT_KIND_UNUSED {
                    slot_kinds[dst as usize] = SLOT_KIND_NUM;
                }
                if slot_kinds[src as usize] == SLOT_KIND_UNUSED {
                    slot_kinds[src as usize] = SLOT_KIND_NUM;
                }
            }
            Op::LoadSlotField(_, _)
            | Op::LoadSelfField(_)
            | Op::LoadInstanceVar(_)
            | Op::GetField(_)
            | Op::GetIndex
            | Op::LoadSlotIndex(_, _) => {
                if field_kinds[pc] == FIELD_KIND_NONE {
                    field_kinds[pc] = FIELD_KIND_NUM;
                }
            }
            _ => {}
        }
    }

    // Determine provably local-only list slots (allocated solely via `MakeListPos` inside
    // this WholeProc body, never aliasing parameters or fields). Mutations on local-only lists
    // cannot escape on `JIT_BAILOUT` (dropped via `jit_ctx.local_lists`), preserving zero-double-write safety.
    let mut local_only_lists = vec![false; num_slots];
    if matches!(mode, BodyMode::WholeProc) {
        let mut non_local = vec![false; num_slots];
        for s in 0..cp.fixed_params.min(num_slots) {
            non_local[s] = true;
        }
        for _ in 0..8 {
            let mut changed = false;
            for &(dst_s, src) in &slot_store_edges {
                if non_local[dst_s] {
                    continue;
                }
                let src_is_non_local = match src {
                    InferSrc::LocalList | InferSrc::Null => false,
                    InferSrc::Slot(s2) => non_local[s2 as usize],
                    _ => true,
                };
                if src_is_non_local {
                    non_local[dst_s] = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for s in 0..num_slots {
            if slot_kinds[s] == SLOT_KIND_LIST && !non_local[s] {
                local_only_lists[s] = true;
            }
        }
    }

    // Validate `GetIndex` / `LoadSlotIndex` output kind (only Num or Obj supported; List-in-List bails cleanly).
    for (pc, &raw_op) in ops.iter().enumerate() {
        if dead_mask[pc] || !reachable_hot[pc] || is_cold(pc) {
            continue;
        }
        if matches!(canonical_op(raw_op), Op::GetIndex | Op::LoadSlotIndex(_, _))
            && !matches!(field_kinds[pc], FIELD_KIND_NUM | FIELD_KIND_OBJ)
        {
            if is_osr {
                // Force Pass 2 to prune the enclosing statement cleanly.
                field_kinds[pc] = FIELD_KIND_NONE;
            } else {
                return SinglePassOutcome::Reject;
            }
        }
    }

    // Pass 2: strict worklist abstract interpretation to verify exact stack depths,
    // value kinds (with `Null` widening lattice), range/iter/switch depths, zero-double-write
    // ordering, and block leaders.
    let mut leaders = vec![false; n];
    leaders[entry_pc] = true;
    let mut entry_states: Vec<Option<PcState>> = vec![None; n];
    let init_state = PcState {
        stack: Vec::new(),
        switch_stack: Vec::new(),
        range_depth: entry_rdepth,
        iter_depth: 0,
        written: false,
        clean_pc: entry_pc,
    };
    entry_states[entry_pc] = Some(init_state);
    let mut worklist = VecDeque::new();
    worklist.push_back(entry_pc);

    let mut max_stack = 0usize;
    let mut max_ranges = entry_rdepth;
    let mut max_iters = 0usize;
    let mut max_switches = 0usize;
    let mut writes_dot = false;
    let mut joined_ret: Option<ValKind> = None;
    let mut saw_ret_void = false;
    let mut saw_fallthrough_end = false;
    let mut saw_backedge_p2 = false;
    let mut max_inline_depth = 0usize;
    let mut list_mutated_during_iter = false;
    let mut has_val_iters = false;

    let fail_p2 = |clean_pc: usize| -> SinglePassOutcome {
        if (is_osr || cold_exits.is_some()) && clean_pc > entry_pc {
            SinglePassOutcome::PruneAt(clean_pc)
        } else {
            SinglePassOutcome::Reject
        }
    };

    let merge_edge = |target: usize,
                      st: &PcState,
                      entry_states: &mut [Option<PcState>],
                      worklist: &mut VecDeque<usize>,
                      saw_backedge_p2: &mut bool|
     -> Option<()> {
        if target >= n
            || st.stack.len() > MAX_JIT_STACK
            || st.range_depth > MAX_JIT_RANGES
            || st.iter_depth > MAX_JIT_ITERS
            || st.switch_stack.len() > MAX_JIT_SWITCHES
        {
            return None;
        }
        if is_ext_exit(target) || is_cold(target) {
            if !is_osr && is_cold(target) {
                return Some(());
            }
            if st.stack.is_empty()
                && st.switch_stack.is_empty()
                && st.range_depth == entry_rdepth
                && st.iter_depth == 0
            {
                return Some(());
            }
            return None;
        }
        if !in_region(target) {
            return None;
        }
        if is_osr && target == entry_pc {
            *saw_backedge_p2 = true;
        }
        let mut next_st = st.clone();
        if is_osr
            && next_st.stack.is_empty()
            && next_st.switch_stack.is_empty()
            && next_st.range_depth == entry_rdepth
            && next_st.iter_depth == 0
        {
            next_st.clean_pc = target;
            next_st.written = false;
        } else if !is_osr
            && cold_exits.is_some()
            && next_st.stack.is_empty()
            && next_st.switch_stack.is_empty()
        {
            next_st.clean_pc = target;
        }
        match &mut entry_states[target] {
            None => {
                entry_states[target] = Some(next_st);
                worklist.push_back(target);
                Some(())
            }
            Some(existing) => {
                if existing.stack.len() != next_st.stack.len()
                    || existing.switch_stack.len() != next_st.switch_stack.len()
                    || existing.range_depth != next_st.range_depth
                    || existing.iter_depth != next_st.iter_depth
                {
                    return None;
                }
                if is_osr
                    && (!next_st.stack.is_empty() || !next_st.switch_stack.is_empty())
                    && existing.clean_pc != next_st.clean_pc
                {
                    return None;
                }
                let mut changed = false;
                if !is_osr && cold_exits.is_some() && next_st.clean_pc < existing.clean_pc {
                    existing.clean_pc = next_st.clean_pc;
                    changed = true;
                }
                for (ex, &inc) in existing.stack.iter_mut().zip(next_st.stack.iter()) {
                    let joined = join_val_kind(*ex, inc)?;
                    if *ex != joined {
                        *ex = joined;
                        changed = true;
                    }
                }
                for (ex, &inc) in existing
                    .switch_stack
                    .iter_mut()
                    .zip(next_st.switch_stack.iter())
                {
                    let joined = join_val_kind(*ex, inc)?;
                    if *ex != joined {
                        *ex = joined;
                        changed = true;
                    }
                }
                if next_st.written && !existing.written {
                    existing.written = true;
                    changed = true;
                }
                if changed {
                    worklist.push_back(target);
                }
                Some(())
            }
        }
    };

    let field_val_kind = |fk: u8| -> Option<ValKind> {
        match fk {
            FIELD_KIND_NUM => Some(ValKind::NumOrNull),
            FIELD_KIND_OBJ => Some(ValKind::Obj),
            FIELD_KIND_LIST => Some(ValKind::List),
            FIELD_KIND_TRANSFORM => Some(ValKind::Transform),
            _ => None,
        }
    };

    while let Some(pc) = worklist.pop_front() {
        if dead_mask[pc] || is_cold(pc) || !in_region(pc) {
            return SinglePassOutcome::Reject;
        }
        let mut st = entry_states[pc].clone().unwrap();
        if is_osr
            && st.stack.is_empty()
            && st.switch_stack.is_empty()
            && st.range_depth == entry_rdepth
            && st.iter_depth == 0
        {
            st.clean_pc = pc;
            st.written = false;
        } else if !is_osr
            && cold_exits.is_some()
            && st.stack.is_empty()
            && st.switch_stack.is_empty()
        {
            st.clean_pc = pc;
        }
        let cur_clean = st.clean_pc;
        let op = canonical_op(ops[pc]);
        let next_pc = pc + 1;

        if st.written && op_can_bail(op, pc, &st, &slot_kinds, declared_types[pc], mode) {
            return fail_p2(cur_clean);
        }

        let pop_num = |st: &mut PcState| -> Option<()> {
            match st.stack.pop()? {
                ValKind::NumOrNull | ValKind::Null => Some(()),
                _ => None,
            }
        };

        let step_ok: Option<()> = (|| {
            match op {
                Op::SavefileCheck(not_sf_pc) => match *st.stack.last()? {
                    ValKind::Null | ValKind::NumOrNull | ValKind::List => {
                        let t = not_sf_pc as usize;
                        if in_region(t) {
                            leaders[t] = true;
                        }
                        if next_pc < n && in_region(next_pc) {
                            leaders[next_pc] = true;
                        }
                        merge_edge(t, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                        return Some(());
                    }
                    ValKind::Obj | ValKind::Path(_) | ValKind::Transform => return None,
                },
                Op::LoadNull => st.stack.push(ValKind::Null),
                Op::LoadNum(_) | Op::LoadDot | Op::LoadGlobal(_) => {
                    st.stack.push(ValKind::NumOrNull);
                }
                Op::LoadConst(ci) => match cp.consts[ci as usize] {
                    ConstVal::Path(ty) => st.stack.push(ValKind::Path(ty.index() as u32)),
                    ConstVal::As(_) => st.stack.push(ValKind::NumOrNull),
                    _ => return None,
                },
                Op::LoadSrc => st.stack.push(ValKind::Obj),
                Op::LoadSlot(s) | Op::LoadSlotRoot(s) => match slot_kinds[s as usize] {
                    SLOT_KIND_NUM => st.stack.push(ValKind::NumOrNull),
                    SLOT_KIND_OBJ => st.stack.push(ValKind::Obj),
                    SLOT_KIND_LIST => st.stack.push(ValKind::List),
                    SLOT_KIND_TRANSFORM => st.stack.push(ValKind::Transform),
                    _ => return None,
                },
                Op::StoreSlot(s) | Op::InitSlot(s) => {
                    let v = st.stack.pop()?;
                    let sk = slot_kinds[s as usize];
                    if is_osr && sk != SLOT_KIND_NUM {
                        return None;
                    }
                    match (sk, v) {
                        (SLOT_KIND_NUM, ValKind::NumOrNull | ValKind::Null)
                        | (SLOT_KIND_OBJ, ValKind::Obj | ValKind::Null)
                        | (SLOT_KIND_LIST, ValKind::List | ValKind::Null)
                        | (SLOT_KIND_TRANSFORM, ValKind::Transform | ValKind::Null) => {}
                        _ => return None,
                    }
                    if is_osr {
                        st.written = true;
                    }
                }
                Op::StoreSlotKeep(s) => {
                    let v = *st.stack.last()?;
                    let sk = slot_kinds[s as usize];
                    if is_osr && sk != SLOT_KIND_NUM {
                        return None;
                    }
                    match (sk, v) {
                        (SLOT_KIND_NUM, ValKind::NumOrNull | ValKind::Null)
                        | (SLOT_KIND_OBJ, ValKind::Obj | ValKind::Null)
                        | (SLOT_KIND_LIST, ValKind::List | ValKind::Null)
                        | (SLOT_KIND_TRANSFORM, ValKind::Transform | ValKind::Null) => {}
                        _ => return None,
                    }
                    if is_osr {
                        st.written = true;
                    }
                }
                Op::StoreDot => {
                    if !matches!(st.stack.last()?, ValKind::NumOrNull | ValKind::Null) {
                        return None;
                    }
                    writes_dot = true;
                }
                Op::StoreDotPop => {
                    pop_num(&mut st)?;
                    writes_dot = true;
                }
                Op::IncrSlot(_, _) => {
                    st.stack.push(ValKind::NumOrNull);
                    if is_osr {
                        st.written = true;
                    }
                }
                Op::IncrSlotPop(_, _) => {
                    if is_osr {
                        st.written = true;
                    }
                }
                Op::MakeListPos(0) => {
                    if !has_val_write_layout || is_osr || cur_inline_depth > 0 {
                        return None;
                    }
                    st.stack.push(ValKind::List);
                }
                Op::SlotAddConst(s, _) => {
                    let si = s as usize;
                    if slot_kinds[si] == SLOT_KIND_LIST {
                        if !has_val_write_layout || cur_inline_depth > 0 {
                            return None;
                        }
                        if st.iter_depth > 0 {
                            list_mutated_during_iter = true;
                        }
                        if !local_only_lists[si] {
                            st.written = true;
                            has_writes = true;
                        }
                    } else if slot_kinds[si] == SLOT_KIND_NUM {
                        if is_osr {
                            st.written = true;
                        }
                    } else {
                        return None;
                    }
                }
                Op::SlotAddNum(s) => {
                    let si = s as usize;
                    if slot_kinds[si] == SLOT_KIND_LIST {
                        if !has_val_write_layout || cur_inline_depth > 0 {
                            return None;
                        }
                        match st.stack.pop()? {
                            ValKind::NumOrNull | ValKind::Null | ValKind::Obj => {}
                            _ => return None,
                        }
                        if st.iter_depth > 0 {
                            list_mutated_during_iter = true;
                        }
                        if !local_only_lists[si] {
                            st.written = true;
                            has_writes = true;
                        }
                    } else if slot_kinds[si] == SLOT_KIND_NUM {
                        pop_num(&mut st)?;
                        if is_osr {
                            st.written = true;
                        }
                    } else {
                        return None;
                    }
                }
                Op::SlotSubNum(_) => {
                    pop_num(&mut st)?;
                    if is_osr {
                        st.written = true;
                    }
                }
                Op::SlotAddSlot(dst, src) => {
                    let d = dst as usize;
                    let s = src as usize;
                    if slot_kinds[d] == SLOT_KIND_LIST {
                        if !has_val_write_layout || cur_inline_depth > 0 {
                            return None;
                        }
                        if !matches!(slot_kinds[s], SLOT_KIND_NUM | SLOT_KIND_OBJ) {
                            return None;
                        }
                        if st.iter_depth > 0 {
                            list_mutated_during_iter = true;
                        }
                        if !local_only_lists[d] {
                            st.written = true;
                            has_writes = true;
                        }
                    } else if slot_kinds[d] == SLOT_KIND_NUM {
                        if slot_kinds[s] != SLOT_KIND_NUM {
                            return None;
                        }
                        if is_osr {
                            st.written = true;
                        }
                    } else {
                        return None;
                    }
                }
                Op::SlotCompound(_) => {
                    pop_num(&mut st)?;
                    st.stack.push(ValKind::NumOrNull);
                    if is_osr {
                        st.written = true;
                    }
                }
                Op::Pop | Op::PopStmtEnd | Op::PopNextStmt(_) => {
                    st.stack.pop()?;
                }
                Op::KeepExprRoot | Op::Stmt(_) | Op::StmtEnd | Op::NextStmt(_) => {}

                Op::LoadSlotField(s, ic) => {
                    let sym = cp.field_ics.read(ic as usize, |x| x.sym);
                    match slot_kinds[s as usize] {
                        SLOT_KIND_LIST if sym == sym::LEN => st.stack.push(ValKind::NumOrNull),
                        SLOT_KIND_OBJ if sym != sym::LEN => {
                            st.stack.push(field_val_kind(field_kinds[pc])?);
                        }
                        SLOT_KIND_TRANSFORM
                            if matrix_component_default(sym).is_some()
                                && field_kinds[pc] == FIELD_KIND_NUM =>
                        {
                            st.stack.push(ValKind::NumOrNull);
                        }
                        _ => return None,
                    }
                }
                Op::AddSlotField(s, ic) => {
                    let sym = cp.field_ics.read(ic as usize, |x| x.sym);
                    let ok = if sym == sym::LEN {
                        slot_kinds[s as usize] == SLOT_KIND_LIST
                    } else if matrix_component_default(sym).is_some() {
                        matches!(slot_kinds[s as usize], SLOT_KIND_OBJ | SLOT_KIND_TRANSFORM)
                    } else {
                        slot_kinds[s as usize] == SLOT_KIND_OBJ
                    };
                    if !ok {
                        return None;
                    }
                    if !matches!(st.stack.last()?, ValKind::NumOrNull | ValKind::Null) {
                        return None;
                    }
                    *st.stack.last_mut()? = ValKind::NumOrNull;
                }
                Op::LoadSelfField(_) | Op::LoadInstanceVar(_) => {
                    st.stack.push(field_val_kind(field_kinds[pc])?);
                }
                Op::GetField(ic) => {
                    let sym = cp.field_ics.read(ic as usize, |x| x.sym);
                    match st.stack.pop()? {
                        ValKind::List if sym == sym::LEN => st.stack.push(ValKind::NumOrNull),
                        ValKind::Obj if sym != sym::LEN => {
                            st.stack.push(field_val_kind(field_kinds[pc])?);
                        }
                        ValKind::Transform
                            if matrix_component_default(sym).is_some()
                                && field_kinds[pc] == FIELD_KIND_NUM =>
                        {
                            st.stack.push(ValKind::NumOrNull);
                        }
                        ValKind::Null => {
                            st.stack.push(field_val_kind(field_kinds[pc])?);
                        }
                        _ => return None,
                    }
                }
                Op::GetIndex => {
                    pop_num(&mut st)?;
                    match st.stack.pop()? {
                        ValKind::List | ValKind::Null => {
                            st.stack.push(field_val_kind(field_kinds[pc])?);
                        }
                        _ => return None,
                    }
                }
                Op::LoadSlotIndex(l, i) => {
                    if slot_kinds[l as usize] != SLOT_KIND_LIST
                        || slot_kinds[i as usize] != SLOT_KIND_NUM
                    {
                        return None;
                    }
                    st.stack.push(field_val_kind(field_kinds[pc])?);
                }
                Op::SetIndex => {
                    if !has_val_write_layout || cur_inline_depth > 0 {
                        return None;
                    }
                    pop_num(&mut st)?;
                    match st.stack.pop()? {
                        ValKind::List | ValKind::Null => {}
                        _ => return None,
                    }
                    if !matches!(st.stack.last()?, ValKind::NumOrNull | ValKind::Null) {
                        return None;
                    }
                    if st.iter_depth > 0 {
                        list_mutated_during_iter = true;
                    }
                    st.written = true;
                    has_writes = true;
                }
                Op::SetIndexPop => {
                    if !has_val_write_layout || cur_inline_depth > 0 {
                        return None;
                    }
                    pop_num(&mut st)?;
                    match st.stack.pop()? {
                        ValKind::List | ValKind::Null => {}
                        _ => return None,
                    }
                    pop_num(&mut st)?;
                    if st.iter_depth > 0 {
                        list_mutated_during_iter = true;
                    }
                    st.written = true;
                    has_writes = true;
                }
                Op::SetSlotIndexPop(l, i) => {
                    if !has_val_write_layout
                        || cur_inline_depth > 0
                        || slot_kinds[l as usize] != SLOT_KIND_LIST
                        || slot_kinds[i as usize] != SLOT_KIND_NUM
                    {
                        return None;
                    }
                    pop_num(&mut st)?;
                    if st.iter_depth > 0 {
                        list_mutated_during_iter = true;
                    }
                    if !local_only_lists[l as usize] {
                        st.written = true;
                        has_writes = true;
                    }
                }

                // Expansion A1: field writes
                Op::StoreSelfField(_) | Op::SelfFieldCompoundPop(_, _) => {
                    pop_num(&mut st)?;
                    st.written = true;
                    has_writes = true;
                }
                Op::SelfFieldCompound(_, _) => {
                    pop_num(&mut st)?;
                    st.stack.push(ValKind::NumOrNull);
                    st.written = true;
                    has_writes = true;
                }
                Op::SetField(_) => {
                    match st.stack.pop()? {
                        ValKind::Obj | ValKind::Null => {}
                        _ => return None,
                    }
                    if !matches!(st.stack.last()?, ValKind::NumOrNull | ValKind::Null) {
                        return None;
                    }
                    st.written = true;
                    has_writes = true;
                }
                Op::SetFieldPop(_) => {
                    match st.stack.pop()? {
                        ValKind::Obj | ValKind::Null => {}
                        _ => return None,
                    }
                    pop_num(&mut st)?;
                    st.written = true;
                    has_writes = true;
                }
                Op::FieldCompound(_) => {
                    match st.stack.pop()? {
                        ValKind::Obj | ValKind::Null => {}
                        _ => return None,
                    }
                    pop_num(&mut st)?;
                    st.stack.push(ValKind::NumOrNull);
                    st.written = true;
                    has_writes = true;
                }

                // Expansion B1: speculatively inlined calls
                Op::CallGlobalPos(_)
                | Op::CallUnscopedPos(_)
                | Op::CallProcPos(_)
                | Op::SelfMethod0(_)
                | Op::SlotMethod0(_, _) => {
                    let plan = inlined_calls[pc].as_ref()?;
                    let mut arg_kinds = [ValKind::Null; MAX_JIT_PARAMS];
                    for k in (0..plan.argc).rev() {
                        arg_kinds[k] = st.stack.pop()?;
                    }
                    if matches!(op, Op::CallProcPos(_)) {
                        match st.stack.pop()? {
                            ValKind::Obj | ValKind::Null => {}
                            _ => return None,
                        }
                    }
                    for k in 0..plan.argc {
                        if !val_kind_matches_slot_kind(arg_kinds[k], plan.analyzed.param_kinds[k]) {
                            return None;
                        }
                    }
                    st.stack.push(plan.ret_kind);
                    if plan.analyzed.has_writes {
                        st.written = true;
                        has_writes = true;
                    }
                    max_inline_depth = max_inline_depth.max(1 + plan.analyzed.max_inline_depth);
                }

                Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Pow | Op::Mod | Op::FloatMod
                | Op::BitAnd | Op::BitOr | Op::BitXor | Op::LShift | Op::RShift | Op::Less
                | Op::Greater | Op::LessEq | Op::GreaterEq | Op::LessOrGreater => {
                    pop_num(&mut st)?;
                    pop_num(&mut st)?;
                    st.stack.push(ValKind::NumOrNull);
                }
                Op::Eq | Op::NotEq => {
                    let r = st.stack.pop()?;
                    let l = st.stack.pop()?;
                    let ok = !matches!(l, ValKind::Transform)
                        && !matches!(r, ValKind::Transform)
                        && (!matches!(l, ValKind::Path(_)) && !matches!(r, ValKind::Path(_))
                            || matches!((l, r), (ValKind::Path(_), ValKind::Path(_))));
                    if !ok {
                        return None;
                    }
                    st.stack.push(ValKind::NumOrNull);
                }
                Op::Equiv | Op::NotEquiv => {
                    let r = st.stack.pop()?;
                    let l = st.stack.pop()?;
                    match (l, r) {
                        (ValKind::NumOrNull | ValKind::Null, ValKind::NumOrNull | ValKind::Null)
                        | (ValKind::Obj | ValKind::Null, ValKind::Obj | ValKind::Null) => {}
                        _ => return None,
                    }
                    st.stack.push(ValKind::NumOrNull);
                }
                Op::InRange => {
                    pop_num(&mut st)?;
                    pop_num(&mut st)?;
                    pop_num(&mut st)?;
                    st.stack.push(ValKind::NumOrNull);
                }
                Op::Neg | Op::BitNot => {
                    pop_num(&mut st)?;
                    st.stack.push(ValKind::NumOrNull);
                }
                Op::Not => {
                    st.stack.pop()?;
                    st.stack.push(ValKind::NumOrNull);
                }
                Op::IsTypeDeclared(_) => {
                    let v = st.stack.pop()?;
                    if matches!(v, ValKind::Path(_)) {
                        return None;
                    }
                    st.stack.push(ValKind::NumOrNull);
                }

                Op::CallNative(nop, argc) => {
                    let mut args = [ValKind::Null; MAX_JIT_STACK];
                    for k in (0..argc as usize).rev() {
                        args[k] = st.stack.pop()?;
                    }
                    match nop {
                        NativeOp::IsNull
                        | NativeOp::IsNum
                        | NativeOp::IsList
                        | NativeOp::IsText
                        | NativeOp::IsTurf
                        | NativeOp::IsMob
                        | NativeOp::IsObj
                        | NativeOp::IsArea
                        | NativeOp::IsLoc
                        | NativeOp::IsMovable => {}
                        NativeOp::ValuesSum | NativeOp::Length => {
                            if matches!(args[0], ValKind::Transform) {
                                return None;
                            }
                        }
                        NativeOp::IsPath => {
                            if argc == 2
                                && !matches!(
                                    (args[0], args[1]),
                                    (ValKind::Path(_), ValKind::Path(_))
                                        | (
                                            ValKind::Null
                                                | ValKind::NumOrNull
                                                | ValKind::Obj
                                                | ValKind::List
                                                | ValKind::Transform,
                                            _
                                        )
                                )
                            {
                                return None;
                            }
                        }
                        NativeOp::IsType => match (args[0], args[1]) {
                            (
                                ValKind::Obj | ValKind::List | ValKind::NumOrNull | ValKind::Null,
                                ValKind::Path(_) | ValKind::Obj | ValKind::Null,
                            )
                            | (ValKind::Transform, ValKind::Path(_) | ValKind::Null) => {}
                            _ => return None,
                        },
                        NativeOp::GetStep => {
                            if !matches!(args[0], ValKind::Obj | ValKind::Null)
                                || !matches!(args[1], ValKind::NumOrNull | ValKind::Null)
                            {
                                return None;
                            }
                        }
                        NativeOp::GetDist | NativeOp::GetDir => {
                            if !matches!(args[0], ValKind::Obj | ValKind::Null)
                                || !matches!(args[1], ValKind::Obj | ValKind::Null)
                            {
                                return None;
                            }
                        }
                        _ => {
                            for &a in &args[..argc as usize] {
                                if !matches!(a, ValKind::NumOrNull | ValKind::Null) {
                                    return None;
                                }
                            }
                        }
                    }
                    st.stack.push(if matches!(nop, NativeOp::GetStep) {
                        ValKind::Obj
                    } else {
                        ValKind::NumOrNull
                    });
                }

                Op::RangeInit => {
                    pop_num(&mut st)?;
                    pop_num(&mut st)?;
                    pop_num(&mut st)?;
                    st.range_depth += 1;
                    max_ranges = max_ranges.max(st.range_depth);
                }
                Op::RangePop(cnt) => {
                    st.range_depth = st.range_depth.checked_sub(cnt as usize)?;
                }
                Op::RangeNext(exit_pc) => {
                    if st.range_depth == 0 {
                        return None;
                    }
                    let exit = exit_pc as usize;
                    if in_region(exit) {
                        leaders[exit] = true;
                    }
                    if next_pc < n && in_region(next_pc) {
                        leaders[next_pc] = true;
                    }
                    merge_edge(exit, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    st.stack.push(ValKind::NumOrNull);
                    if is_osr {
                        st.written = true;
                    }
                    max_stack = max_stack.max(st.stack.len());
                    merge_edge(next_pc, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    return Some(());
                }
                Op::RangeNextSlot(_, exit_pc) => {
                    if st.range_depth == 0 {
                        return None;
                    }
                    let exit = exit_pc as usize;
                    if in_region(exit) {
                        leaders[exit] = true;
                    }
                    if next_pc < n && in_region(next_pc) {
                        leaders[next_pc] = true;
                    }
                    merge_edge(exit, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    if is_osr {
                        st.written = true;
                    }
                    merge_edge(next_pc, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    return Some(());
                }

                Op::IterStart(spec_idx) => {
                    match st.stack.pop()? {
                        ValKind::List | ValKind::Null => {}
                        _ => return None,
                    }
                    let Some(Op::IterNextSlot(next_s, _)) =
                        ops.get(pc + 1).map(|&raw| canonical_op(raw))
                    else {
                        return None;
                    };
                    let spec = &cp.iter_lists[spec_idx as usize];
                    match slot_kinds[next_s as usize] {
                        SLOT_KIND_OBJ => {}
                        SLOT_KIND_NUM => {
                            if !has_val_write_layout
                                || spec.filter_ty.is_some()
                                || spec.input_type.is_some()
                            {
                                return None;
                            }
                            has_val_iters = true;
                        }
                        _ => return None,
                    }
                    st.iter_depth += 1;
                    max_iters = max_iters.max(st.iter_depth);
                }
                Op::IterPop(cnt) => {
                    st.iter_depth = st.iter_depth.checked_sub(cnt as usize)?;
                }
                Op::IterNextSlot(s, exit_pc) => {
                    if st.iter_depth == 0
                        || !matches!(slot_kinds[s as usize], SLOT_KIND_OBJ | SLOT_KIND_NUM)
                    {
                        return None;
                    }
                    let exit = exit_pc as usize;
                    leaders[exit] = true;
                    if next_pc < n {
                        leaders[next_pc] = true;
                    }
                    merge_edge(exit, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    merge_edge(next_pc, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    return Some(());
                }

                Op::SwitchPush => {
                    let v = st.stack.pop()?;
                    let sk = match v {
                        ValKind::NumOrNull | ValKind::Null => ValKind::NumOrNull,
                        ValKind::Obj => ValKind::Obj,
                        _ => return None,
                    };
                    st.switch_stack.push(sk);
                    max_switches = max_switches.max(st.switch_stack.len());
                }
                Op::SwitchPop => {
                    st.switch_stack.pop()?;
                }
                Op::SwitchMatchExact(target) => {
                    let sw_kind = *st.switch_stack.last()?;
                    let case_kind = st.stack.pop()?;
                    match (sw_kind, case_kind) {
                        (ValKind::NumOrNull, ValKind::NumOrNull | ValKind::Null)
                        | (ValKind::Obj, ValKind::Obj | ValKind::Null) => {}
                        _ => return None,
                    }
                    let t = target as usize;
                    if in_region(t) {
                        leaders[t] = true;
                    }
                    if next_pc < n && in_region(next_pc) {
                        leaders[next_pc] = true;
                    }
                    merge_edge(next_pc, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    st.switch_stack.pop()?;
                    merge_edge(t, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    return Some(());
                }
                Op::SwitchMatchRange(target) => {
                    let sw_kind = *st.switch_stack.last()?;
                    if sw_kind != ValKind::NumOrNull {
                        return None;
                    }
                    pop_num(&mut st)?;
                    pop_num(&mut st)?;
                    let t = target as usize;
                    if in_region(t) {
                        leaders[t] = true;
                    }
                    if next_pc < n && in_region(next_pc) {
                        leaders[next_pc] = true;
                    }
                    merge_edge(next_pc, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    st.switch_stack.pop()?;
                    merge_edge(t, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    return Some(());
                }
                Op::SwitchTable(idx) => {
                    let sw_kind = st.switch_stack.pop()?;
                    if sw_kind != ValKind::NumOrNull {
                        return None;
                    }
                    let tab = &cp.switch_tables[idx as usize];
                    for &t in tab.nums.values() {
                        if in_region(t as usize) {
                            leaders[t as usize] = true;
                        }
                        merge_edge(t as usize, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    }
                    if let Some(t) = tab.null_target {
                        if in_region(t as usize) {
                            leaders[t as usize] = true;
                        }
                        merge_edge(t as usize, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    }
                    let def = tab.default_target as usize;
                    if in_region(def) {
                        leaders[def] = true;
                    }
                    merge_edge(def, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    if next_pc < n && in_region(next_pc) {
                        leaders[next_pc] = true;
                    }
                    return Some(());
                }

                Op::Jump(target) => {
                    let t = target as usize;
                    if in_region(t) {
                        leaders[t] = true;
                    }
                    if next_pc < n && in_region(next_pc) {
                        leaders[next_pc] = true;
                    }
                    merge_edge(t, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    return Some(());
                }
                Op::JumpIfFalse(target) | Op::NotJumpIfFalse(target) => {
                    st.stack.pop()?;
                    let t = target as usize;
                    if in_region(t) {
                        leaders[t] = true;
                    }
                    if next_pc < n && in_region(next_pc) {
                        leaders[next_pc] = true;
                    }
                    merge_edge(t, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    merge_edge(next_pc, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    return Some(());
                }
                Op::SlotJumpIfFalse(_, target) => {
                    let t = target as usize;
                    if in_region(t) {
                        leaders[t] = true;
                    }
                    if next_pc < n && in_region(next_pc) {
                        leaders[next_pc] = true;
                    }
                    merge_edge(t, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    merge_edge(next_pc, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    return Some(());
                }
                Op::JumpIfFalseKeep(target) => {
                    let top = *st.stack.last()?;
                    let t = target as usize;
                    if in_region(t) {
                        leaders[t] = true;
                    }
                    if next_pc < n && in_region(next_pc) {
                        leaders[next_pc] = true;
                    }
                    match top {
                        ValKind::NumOrNull => {
                            merge_edge(t, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                            st.stack.pop()?;
                            merge_edge(next_pc, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                        }
                        ValKind::Null => {
                            merge_edge(t, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                        }
                        ValKind::Obj | ValKind::List | ValKind::Transform => {
                            let mut taken = st.clone();
                            *taken.stack.last_mut().unwrap() = ValKind::Null;
                            merge_edge(t, &taken, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                            st.stack.pop()?;
                            merge_edge(next_pc, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                        }
                        ValKind::Path(_) => {
                            st.stack.pop()?;
                            merge_edge(next_pc, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                        }
                    }
                    return Some(());
                }
                Op::JumpIfTrueKeep(target) => {
                    let top = *st.stack.last()?;
                    let t = target as usize;
                    if in_region(t) {
                        leaders[t] = true;
                    }
                    if next_pc < n && in_region(next_pc) {
                        leaders[next_pc] = true;
                    }
                    match top {
                        ValKind::Null => {
                            st.stack.pop()?;
                            merge_edge(next_pc, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                        }
                        ValKind::Path(_) => {
                            merge_edge(t, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                        }
                        ValKind::NumOrNull | ValKind::Obj | ValKind::List | ValKind::Transform => {
                            merge_edge(t, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                            st.stack.pop()?;
                            merge_edge(next_pc, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                        }
                    }
                    return Some(());
                }
                Op::JumpIfNullKeep(target) => {
                    let top = *st.stack.last()?;
                    let t = target as usize;
                    if in_region(t) {
                        leaders[t] = true;
                    }
                    if next_pc < n && in_region(next_pc) {
                        leaders[next_pc] = true;
                    }
                    match top {
                        ValKind::Null => {
                            merge_edge(t, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                        }
                        ValKind::Path(_) => {
                            merge_edge(next_pc, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                        }
                        ValKind::NumOrNull | ValKind::Obj | ValKind::List | ValKind::Transform => {
                            let mut taken = st.clone();
                            *taken.stack.last_mut().unwrap() = ValKind::Null;
                            merge_edge(t, &taken, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                            merge_edge(next_pc, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                        }
                    }
                    return Some(());
                }
                Op::JumpIfEq(target) | Op::JumpIfNotEq(target) => {
                    let r = st.stack.pop()?;
                    let l = st.stack.pop()?;
                    let ok = !matches!(l, ValKind::Transform)
                        && !matches!(r, ValKind::Transform)
                        && (!matches!(l, ValKind::Path(_)) && !matches!(r, ValKind::Path(_))
                            || matches!((l, r), (ValKind::Path(_), ValKind::Path(_))));
                    if !ok {
                        return None;
                    }
                    let t = target as usize;
                    if in_region(t) {
                        leaders[t] = true;
                    }
                    if next_pc < n && in_region(next_pc) {
                        leaders[next_pc] = true;
                    }
                    merge_edge(t, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    merge_edge(next_pc, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    return Some(());
                }
                Op::JumpIfNotLess(target)
                | Op::JumpIfNotLessEq(target)
                | Op::JumpIfNotGreater(target)
                | Op::JumpIfNotGreaterEq(target) => {
                    pop_num(&mut st)?;
                    pop_num(&mut st)?;
                    let t = target as usize;
                    if in_region(t) {
                        leaders[t] = true;
                    }
                    if next_pc < n && in_region(next_pc) {
                        leaders[next_pc] = true;
                    }
                    merge_edge(t, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    merge_edge(next_pc, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
                    return Some(());
                }

                Op::Ret => {
                    if is_osr {
                        return None;
                    }
                    let rk = st.stack.pop()?;
                    match rk {
                        ValKind::NumOrNull | ValKind::Null | ValKind::Obj => {}
                        _ => return None,
                    }
                    joined_ret = Some(match joined_ret {
                        None => rk,
                        Some(prev) => join_val_kind(prev, rk)?,
                    });
                    if next_pc < n {
                        leaders[next_pc] = true;
                    }
                    return Some(());
                }
                Op::RetVoid => {
                    if is_osr {
                        return None;
                    }
                    saw_ret_void = true;
                    if next_pc < n {
                        leaders[next_pc] = true;
                    }
                    return Some(());
                }

                _ => return None,
            }

            max_stack = max_stack.max(st.stack.len());
            if next_pc < n {
                merge_edge(next_pc, &st, &mut entry_states, &mut worklist, &mut saw_backedge_p2)?;
            } else if !is_osr {
                saw_fallthrough_end = true;
            } else {
                return None;
            }
            Some(())
        })();

        if step_ok.is_none() {
            return fail_p2(cur_clean);
        }
    }

    if is_osr && !saw_backedge_p2 {
        return SinglePassOutcome::Reject;
    }
    if !is_osr && cold_exits.is_some() && (has_writes || (!saw_ret_void && !saw_fallthrough_end && joined_ret.is_none())) {
        return SinglePassOutcome::Reject;
    }

    let ret_kind = if is_osr {
        ValKind::Null
    } else {
        let mut rk = joined_ret;
        if saw_ret_void || saw_fallthrough_end {
            let dot_k = if writes_dot {
                ValKind::NumOrNull
            } else {
                ValKind::Null
            };
            rk = Some(match rk {
                None => dot_k,
                Some(prev) => match join_val_kind(prev, dot_k) {
                    Some(j) => j,
                    None => return SinglePassOutcome::Reject,
                },
            });
        }
        match rk {
            Some(k) => k,
            None => {
                if matches!(mode, BodyMode::Inlined { .. }) {
                    return SinglePassOutcome::Reject;
                }
                ValKind::Null
            }
        }
    };

    // Compute straight-line statement budget bound (for tail-write budget entry guard).
    let mut straight_line_budget: u64 = 1;
    for (pc, &raw_op) in ops.iter().enumerate() {
        if entry_states[pc].is_none() {
            continue;
        }
        match canonical_op(raw_op) {
            Op::Stmt(_) | Op::NextStmt(_) | Op::PopNextStmt(_) => {
                straight_line_budget = straight_line_budget.saturating_add(1);
            }
            Op::CallGlobalPos(_)
            | Op::CallUnscopedPos(_)
            | Op::CallProcPos(_)
            | Op::SelfMethod0(_)
            | Op::SlotMethod0(_, _) => {
                if let Some(plan) = &inlined_calls[pc] {
                    straight_line_budget =
                        straight_line_budget.saturating_add(plan.analyzed.straight_line_budget);
                }
            }
            _ => {}
        }
    }

    let mut param_kinds = [SLOT_KIND_UNUSED; MAX_JIT_PARAMS];
    for (i, slot_kind) in slot_kinds
        .iter()
        .take(cp.fixed_params.min(MAX_JIT_PARAMS))
        .enumerate()
    {
        if *slot_kind == SLOT_KIND_TRANSFORM {
            return SinglePassOutcome::Reject;
        }
        param_kinds[i] = *slot_kind;
    }

    let mut num_import_slots = Vec::new();
    let mut obj_import_slots = Vec::new();
    let mut list_import_slots = Vec::new();
    if is_osr {
        for (s, &k) in slot_kinds.iter().enumerate() {
            match k {
                SLOT_KIND_NUM => num_import_slots.push(s as u16),
                SLOT_KIND_OBJ => obj_import_slots.push(s as u16),
                SLOT_KIND_LIST => list_import_slots.push(s as u16),
                _ => {}
            }
        }
    }

    SinglePassOutcome::Ready(AnalyzedBody {
        slot_kinds,
        param_kinds,
        field_kinds,
        mono_cache_slots: vec![u32::MAX; n],
        total_mono_caches: 0,
        declared_types,
        inlined_calls,
        cold_exits: cold_exits.map_or_else(|| vec![false; n], |c| c.to_vec()),
        ret_kind,
        needs_src_obj,
        needs_outer_range: entry_rdepth > 0,
        has_writes,
        list_mutated_during_iter,
        has_val_iters,
        straight_line_budget,
        max_inline_depth,
        max_stack,
        max_ranges,
        max_iters,
        max_switches,
        leaders,
        entry_states,
        num_import_slots,
        obj_import_slots,
        list_import_slots,
    })
}

// ---------------------------------------------------------------------------
// Cranelift IR Emitter
// ---------------------------------------------------------------------------

fn emit_switch_bsearch(
    b: &mut FunctionBuilder<'_>,
    bits_val: ClifVal,
    entries: &[(u32, Block)],
    default_blk: Block,
) {
    if entries.is_empty() {
        b.ins().jump(default_blk, &[]);
        return;
    }
    if entries.len() == 1 {
        let (key, target_blk) = entries[0];
        let k = b.ins().iconst(types::I32, key as i64);
        let eq = b.ins().icmp(IntCC::Equal, bits_val, k);
        b.ins().brif(eq, target_blk, &[], default_blk, &[]);
        return;
    }
    let mid = entries.len() / 2;
    let (key, target_blk) = entries[mid];
    let k = b.ins().iconst(types::I32, key as i64);
    let eq = b.ins().icmp(IntCC::Equal, bits_val, k);
    let ne_blk = b.create_block();
    b.ins().brif(eq, target_blk, &[], ne_blk, &[]);
    b.switch_to_block(ne_blk);
    let lt = b.ins().icmp(IntCC::UnsignedLessThan, bits_val, k);
    let lo_blk = if mid > 0 {
        b.create_block()
    } else {
        default_blk
    };
    let hi_blk = if mid + 1 < entries.len() {
        b.create_block()
    } else {
        default_blk
    };
    b.ins().brif(lt, lo_blk, &[], hi_blk, &[]);
    if mid > 0 {
        b.switch_to_block(lo_blk);
        emit_switch_bsearch(b, bits_val, &entries[..mid], default_blk);
    }
    if mid + 1 < entries.len() {
        b.switch_to_block(hi_blk);
        emit_switch_bsearch(b, bits_val, &entries[mid + 1..], default_blk);
    }
}

struct OsrExitState {
    header_pc: usize,
    latch_pc: usize,
    common_exit_blk: Block,
    exit_pc_var: Variable,
    exit_status_var: Variable,
    cur_loc_var: Variable,
    dirty_slots_var: Variable,
    normal_exits: Vec<(usize, Block)>,
    cold_exits: Vec<(usize, Block)>,
    guard_exits: Vec<(usize, Block)>,
}

impl OsrExitState {
    fn get_or_make_trampoline(
        list: &mut Vec<(usize, Block)>,
        b: &mut FunctionBuilder<'_>,
        target_pc: usize,
    ) -> Block {
        if let Some(&(_, blk)) = list.iter().find(|&&(pc, _)| pc == target_pc) {
            return blk;
        }
        let blk = b.create_block();
        list.push((target_pc, blk));
        blk
    }

    fn normal_exit(&mut self, b: &mut FunctionBuilder<'_>, target_pc: usize) -> Block {
        Self::get_or_make_trampoline(&mut self.normal_exits, b, target_pc)
    }

    fn cold_exit(&mut self, b: &mut FunctionBuilder<'_>, target_pc: usize) -> Block {
        Self::get_or_make_trampoline(&mut self.cold_exits, b, target_pc)
    }

    fn guard_exit(&mut self, b: &mut FunctionBuilder<'_>, clean_pc: usize) -> Block {
        Self::get_or_make_trampoline(&mut self.guard_exits, b, clean_pc)
    }

    /// Emit all deferred OSR exit trampolines after the current block is terminated.
    fn emit_trampolines(&self, b: &mut FunctionBuilder<'_>) {
        for &(target_pc, blk) in &self.normal_exits {
            b.switch_to_block(blk);
            let pc_val = b.ins().iconst(types::I32, target_pc as i64);
            let st_val = b.ins().iconst(types::I32, JIT_OSR_EXIT as i64);
            b.def_var(self.exit_pc_var, pc_val);
            b.def_var(self.exit_status_var, st_val);
            b.ins().jump(self.common_exit_blk, &[]);
        }
        for &(target_pc, blk) in &self.cold_exits {
            b.switch_to_block(blk);
            let pc_val = b.ins().iconst(types::I32, target_pc as i64);
            let st_val = b.ins().iconst(types::I32, JIT_OSR_COLD_EXIT as i64);
            b.def_var(self.exit_pc_var, pc_val);
            b.def_var(self.exit_status_var, st_val);
            b.ins().jump(self.common_exit_blk, &[]);
        }
        for &(clean_pc, blk) in &self.guard_exits {
            b.switch_to_block(blk);
            let pc_val = b.ins().iconst(types::I32, clean_pc as i64);
            let st_val = b.ins().iconst(types::I32, JIT_OSR_GUARD_EXIT as i64);
            b.def_var(self.exit_pc_var, pc_val);
            b.def_var(self.exit_status_var, st_val);
            b.ins().jump(self.common_exit_blk, &[]);
        }
    }
}

enum ExitMode<'a> {
    WholeProc {
        bailout_blk: Block,
    },
    Inlined {
        ret_blk: Block,
        ret_kind: ValKind,
        ret_val: Variable,
        ret_tag: Variable,
        ret_obj: Variable,
        fail_blk: Block,
    },
    Osr(&'a mut OsrExitState),
}

struct BodySlotVars {
    slot_val: Vec<Variable>,
    slot_tag: Vec<Variable>,
    slot_obj: Vec<Variable>,
    slot_list: Vec<Variable>,
    r_cur: Vec<Variable>,
    r_end: Vec<Variable>,
    r_step: Vec<Variable>,
}

struct EmitShared {
    ptr_ty: types::Type,
    ptr_bytes: i32,
    helpers: LocalHelpers,
    ctx_ptr: ClifVal,
    budget_var: Variable,
    backedge_var: Variable,
    inlined_calls_var: Variable,
    max_budget_var: Variable,
    obj_pages_ptr_var: Variable,
    obj_pages_len_var: Variable,
    mono_caches_ptr_var: Variable,
    hud_empty_var: Variable,
    field_tmp_val: Variable,
    field_tmp_tag: Variable,
    tmp_i32_var: Variable,
    out_slot: StackSlot,
    ty_dm_filter_idx: Option<u32>,
    val_layout: Option<(usize, u8, usize, Option<u8>)>,
    val_write_layout: Option<ValueNumJitLayout>,
    off_iter_ptrs: i32,
    off_iter_lens: i32,
    off_al_list_ptr: i32,
    off_al_data_ptr: i32,
    off_al_len: i32,
    off_al_cap: i32,
    off_al_writable: i32,
    off_al_assoc_empty: i32,
    off_budget_used: i32,
    off_inlined_calls: i32,
    off_out_num: i32,
    off_out_obj: i32,
    off_obj_ty: i32,
    off_obj_kind: i32,
    off_obj_xyz: i32,
    off_obj_own_layout: i32,
    off_obj_own_vals: i32,
    off_obj_defaults: i32,
    off_obj_rev: i32,
    site_stride: i64,
    entry_stride: i64,
    off_mc_layout: i32,
    off_mc_defaults: i32,
    off_mc_val_off: i32,
    off_mc_ty: i32,
    off_mc_kind: i32,
    off_mc_mode: i32,
}

impl EmitShared {
    fn new(
        b: &mut FunctionBuilder<'_>,
        ptr_ty: types::Type,
        helpers: LocalHelpers,
        ctx_ptr: ClifVal,
        ty_dm_filter_idx: Option<u32>,
        val_layout: Option<(usize, u8, usize, Option<u8>)>,
        val_write_layout: Option<ValueNumJitLayout>,
    ) -> Self {
        let budget_var = b.declare_var(types::I64);
        let backedge_var = b.declare_var(types::I64);
        let inlined_calls_var = b.declare_var(types::I64);
        let max_budget_var = b.declare_var(types::I64);
        let obj_pages_ptr_var = b.declare_var(ptr_ty);
        let obj_pages_len_var = b.declare_var(types::I64);
        let mono_caches_ptr_var = b.declare_var(ptr_ty);
        let hud_empty_var = b.declare_var(types::I8);
        let field_tmp_val = b.declare_var(types::F32);
        let field_tmp_tag = b.declare_var(types::I8);
        let tmp_i32_var = b.declare_var(types::I32);
        let out_slot =
            b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 8, 3));

        let fzero = b.ins().f32const(0.0);
        let zero8 = b.ins().iconst(types::I8, 0);
        let null_obj32 = b.ins().iconst(types::I32, NULL_OBJ_ID as i64);
        let zero64 = b.ins().iconst(types::I64, 0);

        let off_obj_pages_ptr = std::mem::offset_of!(JitCtx, obj_pages_ptr) as i32;
        let off_obj_pages_len = std::mem::offset_of!(JitCtx, obj_pages_len) as i32;
        let off_mono_caches_ptr = std::mem::offset_of!(JitCtx, mono_caches_ptr) as i32;
        let off_max_budget = std::mem::offset_of!(JitCtx, max_budget) as i32;
        let off_hud_empty = std::mem::offset_of!(JitCtx, hud_watchers_empty) as i32;

        let max_b = b
            .ins()
            .load(types::I64, MemFlagsData::trusted(), ctx_ptr, off_max_budget);
        let pages_ptr_init =
            b.ins()
                .load(ptr_ty, MemFlagsData::trusted(), ctx_ptr, off_obj_pages_ptr);
        let pages_len_init =
            b.ins()
                .load(types::I64, MemFlagsData::trusted(), ctx_ptr, off_obj_pages_len);
        let mono_ptr_init =
            b.ins()
                .load(ptr_ty, MemFlagsData::trusted(), ctx_ptr, off_mono_caches_ptr);
        let hud_empty_init =
            b.ins()
                .load(types::I8, MemFlagsData::trusted(), ctx_ptr, off_hud_empty);

        b.def_var(max_budget_var, max_b);
        b.def_var(budget_var, zero64);
        b.def_var(backedge_var, zero64);
        b.def_var(inlined_calls_var, zero64);
        b.def_var(obj_pages_ptr_var, pages_ptr_init);
        b.def_var(obj_pages_len_var, pages_len_init);
        b.def_var(mono_caches_ptr_var, mono_ptr_init);
        b.def_var(hud_empty_var, hud_empty_init);
        b.def_var(field_tmp_val, fzero);
        b.def_var(field_tmp_tag, zero8);
        b.def_var(tmp_i32_var, null_obj32);

        Self {
            ptr_ty,
            ptr_bytes: ptr_ty.bytes() as i32,
            helpers,
            ctx_ptr,
            budget_var,
            backedge_var,
            inlined_calls_var,
            max_budget_var,
            obj_pages_ptr_var,
            obj_pages_len_var,
            mono_caches_ptr_var,
            hud_empty_var,
            field_tmp_val,
            field_tmp_tag,
            tmp_i32_var,
            out_slot,
            ty_dm_filter_idx,
            val_layout,
            val_write_layout,
            off_iter_ptrs: std::mem::offset_of!(JitCtx, iter_ptrs) as i32,
            off_iter_lens: std::mem::offset_of!(JitCtx, iter_lens) as i32,
            off_al_list_ptr: (std::mem::offset_of!(JitCtx, active_list)
                + std::mem::offset_of!(JitActiveList, list_ptr)) as i32,
            off_al_data_ptr: (std::mem::offset_of!(JitCtx, active_list)
                + std::mem::offset_of!(JitActiveList, data_ptr)) as i32,
            off_al_len: (std::mem::offset_of!(JitCtx, active_list)
                + std::mem::offset_of!(JitActiveList, len)) as i32,
            off_al_cap: (std::mem::offset_of!(JitCtx, active_list)
                + std::mem::offset_of!(JitActiveList, cap)) as i32,
            off_al_writable: (std::mem::offset_of!(JitCtx, active_list)
                + std::mem::offset_of!(JitActiveList, writable)) as i32,
            off_al_assoc_empty: (std::mem::offset_of!(JitCtx, active_list)
                + std::mem::offset_of!(JitActiveList, assoc_empty)) as i32,
            off_budget_used: std::mem::offset_of!(JitCtx, budget_used) as i32,
            off_inlined_calls: std::mem::offset_of!(JitCtx, inlined_calls) as i32,
            off_out_num: std::mem::offset_of!(JitCtx, out_num) as i32,
            off_out_obj: std::mem::offset_of!(JitCtx, out_obj) as i32,
            off_obj_ty: std::mem::offset_of!(Obj, ty) as i32,
            off_obj_kind: std::mem::offset_of!(Obj, kind) as i32,
            off_obj_xyz: std::mem::offset_of!(Obj, xyz) as i32,
            off_obj_own_layout: (std::mem::offset_of!(Obj, vars)
                + std::mem::offset_of!(VarStore, own)
                + std::mem::offset_of!(OwnVars, layout)) as i32,
            off_obj_own_vals: (std::mem::offset_of!(Obj, vars)
                + std::mem::offset_of!(VarStore, own)
                + std::mem::offset_of!(OwnVars, vals)) as i32,
            off_obj_defaults: (std::mem::offset_of!(Obj, vars)
                + std::mem::offset_of!(VarStore, defaults)) as i32,
            off_obj_rev: (std::mem::offset_of!(Obj, vars)
                + std::mem::offset_of!(VarStore, rev)) as i32,
            site_stride: std::mem::size_of::<JitFieldICCache>() as i64,
            entry_stride: std::mem::size_of::<JitMonoFieldCache>() as i64,
            off_mc_layout: std::mem::offset_of!(JitMonoFieldCache, layout_word) as i32,
            off_mc_defaults: std::mem::offset_of!(JitMonoFieldCache, defaults_word) as i32,
            off_mc_val_off: std::mem::offset_of!(JitMonoFieldCache, val_offset_or_bits) as i32,
            off_mc_ty: std::mem::offset_of!(JitMonoFieldCache, ty_idx) as i32,
            off_mc_kind: std::mem::offset_of!(JitMonoFieldCache, kind) as i32,
            off_mc_mode: std::mem::offset_of!(JitMonoFieldCache, mode) as i32,
        }
    }

    fn emit_store_num_or_null(
        &self,
        b: &mut FunctionBuilder<'_>,
        elem_ptr: ClifVal,
        val: ClifVal,
        tag: ClifVal,
        slow_blk: Block,
    ) {
        let layout = self.val_write_layout.unwrap();
        let is_num = b.ins().icmp_imm_s(IntCC::NotEqual, tag, 0);
        if cfg!(target_endian = "little") {
            let bits32 = b.ins().bitcast(types::I32, MemFlagsData::new(), val);
            let bits64 = b.ins().uextend(types::I64, bits32);
            let word_idx = layout.f32_off / 8;
            let shift = ((layout.f32_off % 8) * 8) as i64;
            let shifted = if shift != 0 {
                b.ins().ishl_imm_u(bits64, shift)
            } else {
                bits64
            };
            let base_w0 = b.ins().iconst(types::I64, layout.num_zero_words[0] as i64);
            let base_w1 = b.ins().iconst(types::I64, layout.num_zero_words[1] as i64);
            let (num_w0, num_w1) = if word_idx == 0 {
                (b.ins().bor(base_w0, shifted), base_w1)
            } else {
                (base_w0, b.ins().bor(base_w1, shifted))
            };
            if let Some(null_words) = layout.null_words {
                let nw0 = b.ins().iconst(types::I64, null_words[0] as i64);
                let nw1 = b.ins().iconst(types::I64, null_words[1] as i64);
                let w0 = b.ins().select(is_num, num_w0, nw0);
                let w1 = b.ins().select(is_num, num_w1, nw1);
                b.ins().store(MemFlagsData::trusted(), w0, elem_ptr, 0);
                b.ins().store(MemFlagsData::trusted(), w1, elem_ptr, 8);
            } else {
                let num_blk = b.create_block();
                b.ins().brif(is_num, num_blk, &[], slow_blk, &[]);
                b.switch_to_block(num_blk);
                b.ins().store(MemFlagsData::trusted(), num_w0, elem_ptr, 0);
                b.ins().store(MemFlagsData::trusted(), num_w1, elem_ptr, 8);
            }
        } else {
            let num_blk = b.create_block();
            b.ins().brif(is_num, num_blk, &[], slow_blk, &[]);
            b.switch_to_block(num_blk);
            let w0 = b.ins().iconst(types::I64, layout.num_zero_words[0] as i64);
            let w1 = b.ins().iconst(types::I64, layout.num_zero_words[1] as i64);
            b.ins().store(MemFlagsData::trusted(), w0, elem_ptr, 0);
            b.ins().store(MemFlagsData::trusted(), w1, elem_ptr, 8);
            b.ins()
                .store(MemFlagsData::trusted(), val, elem_ptr, layout.f32_off as i32);
        }
    }

    fn emit_list_push_num_inline(
        &self,
        b: &mut FunctionBuilder<'_>,
        lp: ClifVal,
        val: ClifVal,
        tag: ClifVal,
        fail_blk: Block,
    ) {
        let slow_blk = b.create_block();
        let done_blk = b.create_block();
        let check_cap_blk = b.create_block();
        let write_blk = b.create_block();

        let cur_lp =
            b.ins()
                .load(self.ptr_ty, MemFlagsData::trusted(), self.ctx_ptr, self.off_al_list_ptr);
        let lp_nz = b.ins().icmp_imm_s(IntCC::NotEqual, lp, 0);
        let lp_eq = b.ins().icmp(IntCC::Equal, lp, cur_lp);
        let writable =
            b.ins()
                .load(types::I8, MemFlagsData::trusted(), self.ctx_ptr, self.off_al_writable);
        let is_wr = b.ins().icmp_imm_s(IntCC::NotEqual, writable, 0);
        let m0 = b.ins().band(lp_nz, lp_eq);
        let fast_hit = b.ins().band(m0, is_wr);
        b.ins().brif(fast_hit, check_cap_blk, &[], slow_blk, &[]);

        b.switch_to_block(check_cap_blk);
        let len = b
            .ins()
            .load(types::I64, MemFlagsData::trusted(), self.ctx_ptr, self.off_al_len);
        let cap = b
            .ins()
            .load(types::I64, MemFlagsData::trusted(), self.ctx_ptr, self.off_al_cap);
        let has_room = b.ins().icmp(IntCC::UnsignedLessThan, len, cap);
        b.ins().brif(has_room, write_blk, &[], slow_blk, &[]);

        b.switch_to_block(write_blk);
        let data_ptr =
            b.ins()
                .load(self.ptr_ty, MemFlagsData::trusted(), self.ctx_ptr, self.off_al_data_ptr);
        let byte_off = b.ins().ishl_imm_u(len, 4);
        let elem_ptr = b.ins().iadd(data_ptr, byte_off);
        self.emit_store_num_or_null(b, elem_ptr, val, tag, slow_blk);
        let next_len = b.ins().iadd_imm_s(len, 1);
        b.ins()
            .store(MemFlagsData::trusted(), next_len, self.ctx_ptr, self.off_al_len);
        b.ins().jump(done_blk, &[]);

        b.switch_to_block(slow_blk);
        let call = b.ins().call(
            self.helpers.list_push_num_slow,
            &[self.ctx_ptr, lp, val, tag],
        );
        let ok = b.inst_results(call)[0];
        let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
        b.ins().brif(ok_flag, done_blk, &[], fail_blk, &[]);

        b.switch_to_block(done_blk);
    }

    fn emit_list_push_obj_inline(
        &self,
        b: &mut FunctionBuilder<'_>,
        lp: ClifVal,
        obj_id: ClifVal,
        fail_blk: Block,
    ) {
        let call = b
            .ins()
            .call(self.helpers.list_push_obj_slow, &[self.ctx_ptr, lp, obj_id]);
        let ok = b.inst_results(call)[0];
        let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
        let done_blk = b.create_block();
        b.ins().brif(ok_flag, done_blk, &[], fail_blk, &[]);
        b.switch_to_block(done_blk);
    }

    fn emit_list_get_num_inline(
        &self,
        b: &mut FunctionBuilder<'_>,
        lp: ClifVal,
        idx_v: ClifVal,
        fail_blk: Block,
    ) -> (ClifVal, ClifVal) {
        let slow_blk = b.create_block();
        let done_blk = b.create_block();
        if let Some(layout) = self.val_write_layout {
            let bounds_blk = b.create_block();
            let idx_blk = b.create_block();
            let load_blk = b.create_block();
            let num_blk = b.create_block();
            let cur_lp = b.ins().load(
                self.ptr_ty,
                MemFlagsData::trusted(),
                self.ctx_ptr,
                self.off_al_list_ptr,
            );
            let lp_nz = b.ins().icmp_imm_s(IntCC::NotEqual, lp, 0);
            let lp_eq = b.ins().icmp(IntCC::Equal, lp, cur_lp);
            let hit = b.ins().band(lp_nz, lp_eq);
            b.ins().brif(hit, bounds_blk, &[], slow_blk, &[]);

            b.switch_to_block(bounds_blk);
            let f1 = b.ins().f32const(1.0);
            let fmax = b.ins().f32const(2147483648.0);
            let ge1 = b.ins().fcmp(FloatCC::GreaterThanOrEqual, idx_v, f1);
            let ltmax = b.ins().fcmp(FloatCC::LessThan, idx_v, fmax);
            let in_range = b.ins().band(ge1, ltmax);
            b.ins().brif(in_range, idx_blk, &[], fail_blk, &[]);

            b.switch_to_block(idx_blk);
            // SAFETY: `1.0 <= idx_v < 2^31` was just verified, so `fcvt_to_sint` cannot trap.
            let i64_idx = b.ins().fcvt_to_sint(types::I64, idx_v);
            let len = b
                .ins()
                .load(types::I64, MemFlagsData::trusted(), self.ctx_ptr, self.off_al_len);
            let in_bounds = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, i64_idx, len);
            b.ins().brif(in_bounds, load_blk, &[], fail_blk, &[]);

            b.switch_to_block(load_blk);
            let data_ptr = b.ins().load(
                self.ptr_ty,
                MemFlagsData::trusted(),
                self.ctx_ptr,
                self.off_al_data_ptr,
            );
            let zero_idx = b.ins().iadd_imm_s(i64_idx, -1);
            let byte_off = b.ins().ishl_imm_u(zero_idx, 4);
            let elem_ptr = b.ins().iadd(data_ptr, byte_off);
            let vtag = b.ins().load(
                types::I8,
                MemFlagsData::trusted(),
                elem_ptr,
                layout.tag_off as i32,
            );
            let is_num = b
                .ins()
                .icmp_imm_s(IntCC::Equal, vtag, layout.num_tag as i64);
            let non_num_blk = if layout.null_tag.is_some() {
                b.create_block()
            } else {
                fail_blk
            };
            b.ins().brif(is_num, num_blk, &[], non_num_blk, &[]);

            b.switch_to_block(num_blk);
            let loaded = b.ins().load(
                types::F32,
                MemFlagsData::trusted(),
                elem_ptr,
                layout.f32_off as i32,
            );
            let o8 = b.ins().iconst(types::I8, 1);
            b.def_var(self.field_tmp_val, loaded);
            b.def_var(self.field_tmp_tag, o8);
            b.ins().jump(done_blk, &[]);

            if let Some(null_tag) = layout.null_tag {
                b.switch_to_block(non_num_blk);
                let is_null = b.ins().icmp_imm_s(IntCC::Equal, vtag, null_tag as i64);
                let null_ok_blk = b.create_block();
                b.ins().brif(is_null, null_ok_blk, &[], fail_blk, &[]);
                b.switch_to_block(null_ok_blk);
                let fz = b.ins().f32const(0.0);
                let z8 = b.ins().iconst(types::I8, 0);
                b.def_var(self.field_tmp_val, fz);
                b.def_var(self.field_tmp_tag, z8);
                b.ins().jump(done_blk, &[]);
            }
        } else {
            b.ins().jump(slow_blk, &[]);
        }

        b.switch_to_block(slow_blk);
        let out_addr = b.ins().stack_addr(self.ptr_ty, self.out_slot, 0);
        let call = b
            .ins()
            .call(self.helpers.list_get_num, &[self.ctx_ptr, lp, idx_v, out_addr]);
        let kind_code = b.inst_results(call)[0];
        let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, kind_code, 0);
        let slow_ok = b.create_block();
        b.ins().brif(ok_flag, slow_ok, &[], fail_blk, &[]);

        b.switch_to_block(slow_ok);
        let is_num = b.ins().icmp_imm_s(IntCC::Equal, kind_code, 1);
        let loaded = b
            .ins()
            .load(types::F32, MemFlagsData::trusted(), out_addr, 0);
        let fz = b.ins().f32const(0.0);
        let o8 = b.ins().iconst(types::I8, 1);
        let z8 = b.ins().iconst(types::I8, 0);
        let sval = b.ins().select(is_num, loaded, fz);
        let stag = b.ins().select(is_num, o8, z8);
        b.def_var(self.field_tmp_val, sval);
        b.def_var(self.field_tmp_tag, stag);
        b.ins().jump(done_blk, &[]);

        b.switch_to_block(done_blk);
        (b.use_var(self.field_tmp_val), b.use_var(self.field_tmp_tag))
    }

    fn emit_list_set_num_inline(
        &self,
        b: &mut FunctionBuilder<'_>,
        lp: ClifVal,
        idx_v: ClifVal,
        val_v: ClifVal,
        val_t: ClifVal,
        fail_blk: Block,
    ) {
        let layout = self.val_write_layout.unwrap();
        let slow_blk = b.create_block();
        let bounds_blk = b.create_block();
        let idx_blk = b.create_block();
        let check_old_blk = b.create_block();
        let write_blk = b.create_block();
        let done_blk = b.create_block();

        let cur_lp =
            b.ins()
                .load(self.ptr_ty, MemFlagsData::trusted(), self.ctx_ptr, self.off_al_list_ptr);
        let lp_nz = b.ins().icmp_imm_s(IntCC::NotEqual, lp, 0);
        let lp_eq = b.ins().icmp(IntCC::Equal, lp, cur_lp);
        let writable =
            b.ins()
                .load(types::I8, MemFlagsData::trusted(), self.ctx_ptr, self.off_al_writable);
        let is_wr = b.ins().icmp_imm_s(IntCC::NotEqual, writable, 0);
        let assoc_empty = b.ins().load(
            types::I8,
            MemFlagsData::trusted(),
            self.ctx_ptr,
            self.off_al_assoc_empty,
        );
        let is_ae = b.ins().icmp_imm_s(IntCC::NotEqual, assoc_empty, 0);
        let m0 = b.ins().band(lp_nz, lp_eq);
        let m1 = b.ins().band(is_wr, is_ae);
        let hit = b.ins().band(m0, m1);
        b.ins().brif(hit, bounds_blk, &[], slow_blk, &[]);

        b.switch_to_block(bounds_blk);
        let f1 = b.ins().f32const(1.0);
        let fmax = b.ins().f32const(2147483648.0);
        let ge1 = b.ins().fcmp(FloatCC::GreaterThanOrEqual, idx_v, f1);
        let ltmax = b.ins().fcmp(FloatCC::LessThan, idx_v, fmax);
        let in_range = b.ins().band(ge1, ltmax);
        b.ins().brif(in_range, idx_blk, &[], fail_blk, &[]);

        b.switch_to_block(idx_blk);
        // SAFETY: `1.0 <= idx_v < 2^31` was just verified, so `fcvt_to_sint` cannot trap.
        let i64_idx = b.ins().fcvt_to_sint(types::I64, idx_v);
        let len = b
            .ins()
            .load(types::I64, MemFlagsData::trusted(), self.ctx_ptr, self.off_al_len);
        let in_bounds = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, i64_idx, len);
        b.ins().brif(in_bounds, check_old_blk, &[], fail_blk, &[]);

        b.switch_to_block(check_old_blk);
        let data_ptr =
            b.ins()
                .load(self.ptr_ty, MemFlagsData::trusted(), self.ctx_ptr, self.off_al_data_ptr);
        let zero_idx = b.ins().iadd_imm_s(i64_idx, -1);
        let byte_off = b.ins().ishl_imm_u(zero_idx, 4);
        let elem_ptr = b.ins().iadd(data_ptr, byte_off);
        let old_tag = b.ins().load(
            types::I8,
            MemFlagsData::trusted(),
            elem_ptr,
            layout.tag_off as i32,
        );
        let old_is_num = b
            .ins()
            .icmp_imm_s(IntCC::Equal, old_tag, layout.num_tag as i64);
        let old_pod = if let Some(null_tag) = layout.null_tag {
            let old_is_null = b.ins().icmp_imm_s(IntCC::Equal, old_tag, null_tag as i64);
            b.ins().bor(old_is_num, old_is_null)
        } else {
            old_is_num
        };
        b.ins().brif(old_pod, write_blk, &[], slow_blk, &[]);

        b.switch_to_block(write_blk);
        self.emit_store_num_or_null(b, elem_ptr, val_v, val_t, slow_blk);
        b.ins().jump(done_blk, &[]);

        b.switch_to_block(slow_blk);
        let call = b.ins().call(
            self.helpers.list_set_num_slow,
            &[self.ctx_ptr, lp, idx_v, val_v, val_t],
        );
        let ok = b.inst_results(call)[0];
        let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
        b.ins().brif(ok_flag, done_blk, &[], fail_blk, &[]);

        b.switch_to_block(done_blk);
    }

    fn emit_list_len_inline(
        &self,
        b: &mut FunctionBuilder<'_>,
        lp: ClifVal,
        fail_blk: Block,
    ) -> ClifVal {
        let fast_blk = b.create_block();
        let slow_blk = b.create_block();
        let done_blk = b.create_block();

        let cur_lp =
            b.ins()
                .load(self.ptr_ty, MemFlagsData::trusted(), self.ctx_ptr, self.off_al_list_ptr);
        let lp_nz = b.ins().icmp_imm_s(IntCC::NotEqual, lp, 0);
        let lp_eq = b.ins().icmp(IntCC::Equal, lp, cur_lp);
        let hit = b.ins().band(lp_nz, lp_eq);
        b.ins().brif(hit, fast_blk, &[], slow_blk, &[]);

        b.switch_to_block(fast_blk);
        let len64 = b
            .ins()
            .load(types::I64, MemFlagsData::trusted(), self.ctx_ptr, self.off_al_len);
        let len_f = b.ins().fcvt_from_sint(types::F32, len64);
        b.def_var(self.field_tmp_val, len_f);
        b.ins().jump(done_blk, &[]);

        b.switch_to_block(slow_blk);
        let out_addr = b.ins().stack_addr(self.ptr_ty, self.out_slot, 0);
        let call = b
            .ins()
            .call(self.helpers.list_len, &[self.ctx_ptr, lp, out_addr]);
        let ok = b.inst_results(call)[0];
        let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
        let slow_ok = b.create_block();
        b.ins().brif(ok_flag, slow_ok, &[], fail_blk, &[]);

        b.switch_to_block(slow_ok);
        let loaded = b
            .ins()
            .load(types::F32, MemFlagsData::trusted(), out_addr, 0);
        b.def_var(self.field_tmp_val, loaded);
        b.ins().jump(done_blk, &[]);

        b.switch_to_block(done_blk);
        b.use_var(self.field_tmp_val)
    }

    fn emit_lookup_obj_ptr(
        &self,
        b: &mut FunctionBuilder<'_>,
        obj_id: ClifVal,
        miss_blk: Block,
    ) -> ClifVal {
        let check_page_blk = b.create_block();
        let load_obj_blk = b.create_block();
        let found_blk = b.create_block();

        let id64 = b.ins().uextend(types::I64, obj_id);
        let page_idx = b.ins().ushr_imm_u(id64, OBJ_PAGE_SHIFT);
        let pages_len = b.use_var(self.obj_pages_len_var);
        let in_pages = b.ins().icmp(IntCC::UnsignedLessThan, page_idx, pages_len);
        b.ins().brif(in_pages, check_page_blk, &[], miss_blk, &[]);

        b.switch_to_block(check_page_blk);
        let pages_ptr = b.use_var(self.obj_pages_ptr_var);
        let page_byte_off = b.ins().ishl_imm_u(page_idx, 3);
        let page_slot_ptr = b.ins().iadd(pages_ptr, page_byte_off);
        let page_ptr = b
            .ins()
            .load(self.ptr_ty, MemFlagsData::trusted(), page_slot_ptr, 0);
        let page_ok = b.ins().icmp_imm_s(IntCC::NotEqual, page_ptr, 0);
        b.ins().brif(page_ok, load_obj_blk, &[], miss_blk, &[]);

        b.switch_to_block(load_obj_blk);
        let slot_idx = b.ins().band_imm_s(id64, OBJ_PAGE_MASK);
        let obj_byte_off = b.ins().ishl_imm_u(slot_idx, 3);
        let obj_slot_ptr = b.ins().iadd(page_ptr, obj_byte_off);
        let obj_ptr = b
            .ins()
            .load(self.ptr_ty, MemFlagsData::trusted(), obj_slot_ptr, 0);
        let obj_ok = b.ins().icmp_imm_s(IntCC::NotEqual, obj_ptr, 0);
        b.ins().brif(obj_ok, found_blk, &[], miss_blk, &[]);

        b.switch_to_block(found_blk);
        obj_ptr
    }

    fn emit_read_field_inline(
        &self,
        b: &mut FunctionBuilder<'_>,
        obj_id: ClifVal,
        sym: Sym,
        cache_idx: u32,
        fail_blk: Block,
    ) -> (ClifVal, ClifVal) {
        let slow_blk = b.create_block();
        let check_e1_blk = b.create_block();
        let done_blk = b.create_block();

        let obj_ptr = self.emit_lookup_obj_ptr(b, obj_id, slow_blk);

        let mono_base = b.use_var(self.mono_caches_ptr_var);
        let site_ptr = b
            .ins()
            .iadd_imm_s(mono_base, (cache_idx as i64) * self.site_stride);
        let obj_layout = b.ins().load(
            self.ptr_ty,
            MemFlagsData::trusted(),
            obj_ptr,
            self.off_obj_own_layout,
        );
        let obj_ty = b
            .ins()
            .load(types::I32, MemFlagsData::trusted(), obj_ptr, self.off_obj_ty);
        let obj_kind = b
            .ins()
            .load(types::I8, MemFlagsData::trusted(), obj_ptr, self.off_obj_kind);

        let emit_probe_entry = |b: &mut FunctionBuilder<'_>, cache_ptr: ClifVal, miss_blk: Block| {
            let cached_layout = b.ins().load(
                self.ptr_ty,
                MemFlagsData::trusted(),
                cache_ptr,
                self.off_mc_layout,
            );
            let layout_eq = b.ins().icmp(IntCC::Equal, obj_layout, cached_layout);
            let meta_blk = b.create_block();
            b.ins().brif(layout_eq, meta_blk, &[], miss_blk, &[]);

            b.switch_to_block(meta_blk);
            let cached_ty =
                b.ins()
                    .load(types::I32, MemFlagsData::trusted(), cache_ptr, self.off_mc_ty);
            let ty_eq = b.ins().icmp(IntCC::Equal, obj_ty, cached_ty);
            let cached_kind = b.ins().load(
                types::I8,
                MemFlagsData::trusted(),
                cache_ptr,
                self.off_mc_kind,
            );
            let kind_eq = b.ins().icmp(IntCC::Equal, obj_kind, cached_kind);
            let meta_ok = b.ins().band(ty_eq, kind_eq);
            let mode_blk = b.create_block();
            b.ins().brif(meta_ok, mode_blk, &[], miss_blk, &[]);

            b.switch_to_block(mode_blk);
            let mode = b.ins().load(
                types::I8,
                MemFlagsData::trusted(),
                cache_ptr,
                self.off_mc_mode,
            );
            let is_own = b
                .ins()
                .icmp_imm_s(IntCC::Equal, mode, MONO_MODE_OWN as i64);
            let own_blk = b.create_block();
            let def_blk = b.create_block();
            b.ins().brif(is_own, own_blk, &[], def_blk, &[]);

            b.switch_to_block(own_blk);
            if let Some((tag_off, num_tag, f32_off, null_tag_opt)) = self.val_layout {
                let vals_ptr = b.ins().load(
                    self.ptr_ty,
                    MemFlagsData::trusted(),
                    obj_ptr,
                    self.off_obj_own_vals,
                );
                let val_off32 = b.ins().load(
                    types::I32,
                    MemFlagsData::trusted(),
                    cache_ptr,
                    self.off_mc_val_off,
                );
                let val_off = b.ins().uextend(self.ptr_ty, val_off32);
                let val_ptr = b.ins().iadd(vals_ptr, val_off);
                let vtag = b.ins().load(
                    types::I8,
                    MemFlagsData::trusted(),
                    val_ptr,
                    tag_off as i32,
                );
                let is_num_tag = b.ins().icmp_imm_s(IntCC::Equal, vtag, num_tag as i64);
                let load_num_blk = b.create_block();
                let non_num_blk = if null_tag_opt.is_some() {
                    b.create_block()
                } else {
                    slow_blk
                };
                b.ins()
                    .brif(is_num_tag, load_num_blk, &[], non_num_blk, &[]);

                b.switch_to_block(load_num_blk);
                let own_num = b.ins().load(
                    types::F32,
                    MemFlagsData::trusted(),
                    val_ptr,
                    f32_off as i32,
                );
                let o8 = b.ins().iconst(types::I8, 1);
                b.def_var(self.field_tmp_val, own_num);
                b.def_var(self.field_tmp_tag, o8);
                b.ins().jump(done_blk, &[]);

                if let Some(null_tag) = null_tag_opt {
                    b.switch_to_block(non_num_blk);
                    let is_null_tag = b.ins().icmp_imm_s(IntCC::Equal, vtag, null_tag as i64);
                    let null_ok_blk = b.create_block();
                    b.ins().brif(is_null_tag, null_ok_blk, &[], slow_blk, &[]);
                    b.switch_to_block(null_ok_blk);
                    let fz = b.ins().f32const(0.0);
                    let z8 = b.ins().iconst(types::I8, 0);
                    b.def_var(self.field_tmp_val, fz);
                    b.def_var(self.field_tmp_tag, z8);
                    b.ins().jump(done_blk, &[]);
                }
            } else {
                b.ins().jump(slow_blk, &[]);
            }

            b.switch_to_block(def_blk);
            let obj_defs = b.ins().load(
                self.ptr_ty,
                MemFlagsData::trusted(),
                obj_ptr,
                self.off_obj_defaults,
            );
            let cached_defs = b.ins().load(
                self.ptr_ty,
                MemFlagsData::trusted(),
                cache_ptr,
                self.off_mc_defaults,
            );
            let defs_eq = b.ins().icmp(IntCC::Equal, obj_defs, cached_defs);
            let load_def_blk = b.create_block();
            b.ins().brif(defs_eq, load_def_blk, &[], miss_blk, &[]);

            b.switch_to_block(load_def_blk);
            let is_def_num = b
                .ins()
                .icmp_imm_s(IntCC::Equal, mode, MONO_MODE_DEFAULT_NUM as i64);
            let raw_def_num = b.ins().load(
                types::F32,
                MemFlagsData::trusted(),
                cache_ptr,
                self.off_mc_val_off,
            );
            let fz = b.ins().f32const(0.0);
            let o8 = b.ins().iconst(types::I8, 1);
            let z8 = b.ins().iconst(types::I8, 0);
            let def_val = b.ins().select(is_def_num, raw_def_num, fz);
            let def_tag = b.ins().select(is_def_num, o8, z8);
            b.def_var(self.field_tmp_val, def_val);
            b.def_var(self.field_tmp_tag, def_tag);
            b.ins().jump(done_blk, &[]);
        };

        emit_probe_entry(b, site_ptr, check_e1_blk);

        b.switch_to_block(check_e1_blk);
        let e1_ptr = b.ins().iadd_imm_s(site_ptr, self.entry_stride);
        emit_probe_entry(b, e1_ptr, slow_blk);

        b.switch_to_block(slow_blk);
        let out_addr = b.ins().stack_addr(self.ptr_ty, self.out_slot, 0);
        let sym_val = b.ins().iconst(types::I32, sym.0 as i64);
        let ci_val = b.ins().iconst(types::I32, cache_idx as i64);
        let call = b.ins().call(
            self.helpers.read_num_field,
            &[self.ctx_ptr, obj_id, sym_val, ci_val, out_addr],
        );
        let kind_code = b.inst_results(call)[0];
        let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, kind_code, 0);
        let slow_ok_blk = b.create_block();
        b.ins().brif(ok_flag, slow_ok_blk, &[], fail_blk, &[]);

        b.switch_to_block(slow_ok_blk);
        let is_num = b.ins().icmp_imm_s(IntCC::Equal, kind_code, 1);
        let slow_num = b
            .ins()
            .load(types::F32, MemFlagsData::trusted(), out_addr, 0);
        let fz = b.ins().f32const(0.0);
        let o8 = b.ins().iconst(types::I8, 1);
        let z8 = b.ins().iconst(types::I8, 0);
        let sval = b.ins().select(is_num, slow_num, fz);
        let stag = b.ins().select(is_num, o8, z8);
        b.def_var(self.field_tmp_val, sval);
        b.def_var(self.field_tmp_tag, stag);
        b.ins().jump(done_blk, &[]);

        b.switch_to_block(done_blk);
        (b.use_var(self.field_tmp_val), b.use_var(self.field_tmp_tag))
    }

    /// Expansion A1: Inline 2-way `MONO_MODE_OWN` pure-data numeric field write / compound write.
    /// Guards RHS `Num` tag, div/mod-by-zero, live `Obj`, cached `(layout, ty, kind, MONO_MODE_OWN)`,
    /// existing `own.vals[slot]` tag == `num_tag`, and `hud_watchers_empty` (for datums `rev & 1 == 0`)
    /// BEFORE any store. Falls back to `jit_write_num_field` on miss / first default->own promotion.
    fn emit_write_field_inline(
        &self,
        b: &mut FunctionBuilder<'_>,
        obj_id: ClifVal,
        sym: Sym,
        cache_idx: u32,
        aop: AssignOp,
        rhs_val: ClifVal,
        rhs_tag: ClifVal,
        fail_blk: Block,
    ) -> ClifVal {
        // 1. Validate RHS is `Value::Num` and non-zero for Div/Mod BEFORE touching memory.
        let rhs_ok_blk = b.create_block();
        let rhs_is_num = b.ins().icmp_imm_s(IntCC::NotEqual, rhs_tag, 0);
        b.ins().brif(rhs_is_num, rhs_ok_blk, &[], fail_blk, &[]);
        b.switch_to_block(rhs_ok_blk);

        match aop {
            AssignOp::DivAssign => {
                let fz = b.ins().f32const(0.0);
                let is_zero = b.ins().fcmp(FloatCC::Equal, rhs_val, fz);
                let cont = b.create_block();
                b.ins().brif(is_zero, fail_blk, &[], cont, &[]);
                b.switch_to_block(cont);
            }
            AssignOp::ModAssign => {
                let lim = b.ins().f32const(2147483648.0);
                let abs_r = b.ins().fabs(rhs_val);
                let in_range = b.ins().fcmp(FloatCC::LessThan, abs_r, lim);
                let ib = b.ins().fcvt_to_sint_sat(types::I64, rhs_val);
                let nz = b.ins().icmp_imm_s(IntCC::NotEqual, ib, 0);
                let ok = b.ins().band(in_range, nz);
                let cont = b.create_block();
                b.ins().brif(ok, cont, &[], fail_blk, &[]);
                b.switch_to_block(cont);
            }
            _ => {}
        }

        let slow_blk = b.create_block();
        let check_e1_blk = b.create_block();
        let done_blk = b.create_block();

        let obj_ptr = self.emit_lookup_obj_ptr(b, obj_id, slow_blk);

        let mono_base = b.use_var(self.mono_caches_ptr_var);
        let site_ptr = b
            .ins()
            .iadd_imm_s(mono_base, (cache_idx as i64) * self.site_stride);
        let obj_layout = b.ins().load(
            self.ptr_ty,
            MemFlagsData::trusted(),
            obj_ptr,
            self.off_obj_own_layout,
        );
        let obj_ty = b
            .ins()
            .load(types::I32, MemFlagsData::trusted(), obj_ptr, self.off_obj_ty);
        let obj_kind = b
            .ins()
            .load(types::I8, MemFlagsData::trusted(), obj_ptr, self.off_obj_kind);

        let (tag_off, num_tag, f32_off, _) = self.val_layout.unwrap();

        let emit_write_probe = |b: &mut FunctionBuilder<'_>, cache_ptr: ClifVal, miss_blk: Block| {
            let cached_layout = b.ins().load(
                self.ptr_ty,
                MemFlagsData::trusted(),
                cache_ptr,
                self.off_mc_layout,
            );
            let layout_eq = b.ins().icmp(IntCC::Equal, obj_layout, cached_layout);
            let meta_blk = b.create_block();
            b.ins().brif(layout_eq, meta_blk, &[], miss_blk, &[]);

            b.switch_to_block(meta_blk);
            let cached_ty =
                b.ins()
                    .load(types::I32, MemFlagsData::trusted(), cache_ptr, self.off_mc_ty);
            let ty_eq = b.ins().icmp(IntCC::Equal, obj_ty, cached_ty);
            let cached_kind = b.ins().load(
                types::I8,
                MemFlagsData::trusted(),
                cache_ptr,
                self.off_mc_kind,
            );
            let kind_eq = b.ins().icmp(IntCC::Equal, obj_kind, cached_kind);
            let mode = b.ins().load(
                types::I8,
                MemFlagsData::trusted(),
                cache_ptr,
                self.off_mc_mode,
            );
            let is_own = b
                .ins()
                .icmp_imm_s(IntCC::Equal, mode, MONO_MODE_OWN as i64);
            let m0 = b.ins().band(ty_eq, kind_eq);
            let meta_ok = b.ins().band(m0, is_own);
            let slot_blk = b.create_block();
            b.ins().brif(meta_ok, slot_blk, &[], miss_blk, &[]);

            b.switch_to_block(slot_blk);
            let vals_ptr = b.ins().load(
                self.ptr_ty,
                MemFlagsData::trusted(),
                obj_ptr,
                self.off_obj_own_vals,
            );
            let val_off32 = b.ins().load(
                types::I32,
                MemFlagsData::trusted(),
                cache_ptr,
                self.off_mc_val_off,
            );
            let val_off = b.ins().uextend(self.ptr_ty, val_off32);
            let val_ptr = b.ins().iadd(vals_ptr, val_off);
            let vtag = b.ins().load(
                types::I8,
                MemFlagsData::trusted(),
                val_ptr,
                tag_off as i32,
            );
            let is_num_tag = b.ins().icmp_imm_s(IntCC::Equal, vtag, num_tag as i64);
            let rev_guard_blk = b.create_block();
            b.ins()
                .brif(is_num_tag, rev_guard_blk, &[], slow_blk, &[]);

            // Guard HUD watchers for plain datums (`rev & 1 == 0`) BEFORE writing.
            b.switch_to_block(rev_guard_blk);
            let cur_rev = b
                .ins()
                .load(types::I32, MemFlagsData::trusted(), obj_ptr, self.off_obj_rev);
            let rev_low = b.ins().band_imm_s(cur_rev, 1);
            let is_datum_rev = b.ins().icmp_imm_s(IntCC::Equal, rev_low, 0);
            let hud_empty = b.use_var(self.hud_empty_var);
            let hud_nonempty = b.ins().icmp_imm_s(IntCC::Equal, hud_empty, 0);
            let need_hud_bail = b.ins().band(is_datum_rev, hud_nonempty);
            let compute_blk = b.create_block();
            b.ins()
                .brif(need_hud_bail, fail_blk, &[], compute_blk, &[]);

            b.switch_to_block(compute_blk);
            let new_val = match aop {
                AssignOp::Assign => rhs_val,
                AssignOp::AddAssign => {
                    let cur = b.ins().load(
                        types::F32,
                        MemFlagsData::trusted(),
                        val_ptr,
                        f32_off as i32,
                    );
                    b.ins().fadd(cur, rhs_val)
                }
                AssignOp::SubAssign => {
                    let cur = b.ins().load(
                        types::F32,
                        MemFlagsData::trusted(),
                        val_ptr,
                        f32_off as i32,
                    );
                    b.ins().fsub(cur, rhs_val)
                }
                AssignOp::MulAssign => {
                    let cur = b.ins().load(
                        types::F32,
                        MemFlagsData::trusted(),
                        val_ptr,
                        f32_off as i32,
                    );
                    b.ins().fmul(cur, rhs_val)
                }
                AssignOp::DivAssign => {
                    let cur = b.ins().load(
                        types::F32,
                        MemFlagsData::trusted(),
                        val_ptr,
                        f32_off as i32,
                    );
                    b.ins().fdiv(cur, rhs_val)
                }
                AssignOp::ModAssign => {
                    let cur = b.ins().load(
                        types::F32,
                        MemFlagsData::trusted(),
                        val_ptr,
                        f32_off as i32,
                    );
                    let lim = b.ins().f32const(2147483648.0);
                    let abs_a = b.ins().fabs(cur);
                    let ok_a = b.ins().fcmp(FloatCC::LessThan, abs_a, lim);
                    let mod_ok_blk = b.create_block();
                    b.ins().brif(ok_a, mod_ok_blk, &[], fail_blk, &[]);
                    b.switch_to_block(mod_ok_blk);
                    let ia = b.ins().fcvt_to_sint_sat(types::I64, cur);
                    let ib = b.ins().fcvt_to_sint_sat(types::I64, rhs_val);
                    let rem = b.ins().srem(ia, ib);
                    b.ins().fcvt_from_sint(types::F32, rem)
                }
                _ => unreachable!(),
            };
            // Commit in-place `f32` store (tag is already `num_tag`, zero GC work!).
            b.ins()
                .store(MemFlagsData::trusted(), new_val, val_ptr, f32_off as i32);
            b.def_var(self.field_tmp_val, new_val);
            let bump_rev_blk = b.create_block();
            b.ins()
                .brif(is_datum_rev, bump_rev_blk, &[], done_blk, &[]);

            b.switch_to_block(bump_rev_blk);
            let max_m2 = b.ins().iconst(types::I32, (u32::MAX - 2) as i64);
            let can_add = b
                .ins()
                .icmp(IntCC::UnsignedLessThanOrEqual, cur_rev, max_m2);
            let added = b.ins().iadd_imm_s(cur_rev, 2);
            let sat = b.ins().iconst(types::I32, u32::MAX as i64);
            let next_rev = b.ins().select(can_add, added, sat);
            b.ins()
                .store(MemFlagsData::trusted(), next_rev, obj_ptr, self.off_obj_rev);
            b.ins().jump(done_blk, &[]);
        };

        emit_write_probe(b, site_ptr, check_e1_blk);

        b.switch_to_block(check_e1_blk);
        let e1_ptr = b.ins().iadd_imm_s(site_ptr, self.entry_stride);
        emit_write_probe(b, e1_ptr, slow_blk);

        b.switch_to_block(slow_blk);
        let out_addr = b.ins().stack_addr(self.ptr_ty, self.out_slot, 0);
        let sym_val = b.ins().iconst(types::I32, sym.0 as i64);
        let ci_val = b.ins().iconst(types::I32, cache_idx as i64);
        let aop_val = b.ins().iconst(types::I32, assign_op_byte(aop) as i64);
        let call = b.ins().call(
            self.helpers.write_num_field,
            &[
                self.ctx_ptr,
                obj_id,
                sym_val,
                ci_val,
                aop_val,
                rhs_val,
                out_addr,
            ],
        );
        let ok = b.inst_results(call)[0];
        let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
        let slow_ok_blk = b.create_block();
        b.ins().brif(ok_flag, slow_ok_blk, &[], fail_blk, &[]);

        b.switch_to_block(slow_ok_blk);
        let written_num = b
            .ins()
            .load(types::F32, MemFlagsData::trusted(), out_addr, 0);
        b.def_var(self.field_tmp_val, written_num);
        b.ins().jump(done_blk, &[]);

        b.switch_to_block(done_blk);
        b.use_var(self.field_tmp_val)
    }

    /// Expansion B1: Inline receiver concrete-type guard for speculatively inlined calls.
    fn emit_receiver_guard(
        &self,
        b: &mut FunctionBuilder<'_>,
        guard: ReceiverGuard,
        recv_or_caller_src: ClifVal,
        fail_blk: Block,
    ) -> ClifVal {
        let null_obj32 = b.ins().iconst(types::I32, NULL_OBJ_ID as i64);
        match guard {
            ReceiverGuard::NoneGlobal => null_obj32,
            ReceiverGuard::CallerSrcNull => {
                let is_null = b
                    .ins()
                    .icmp_imm_s(IntCC::Equal, recv_or_caller_src, NULL_OBJ_ID as i64);
                let ok_blk = b.create_block();
                b.ins().brif(is_null, ok_blk, &[], fail_blk, &[]);
                b.switch_to_block(ok_blk);
                null_obj32
            }
            ReceiverGuard::CallerSrcTypeGlobal(expected_ty)
            | ReceiverGuard::RecvObjType(expected_ty) => {
                let not_null =
                    b.ins()
                        .icmp_imm_s(IntCC::NotEqual, recv_or_caller_src, NULL_OBJ_ID as i64);
                let lookup_blk = b.create_block();
                b.ins().brif(not_null, lookup_blk, &[], fail_blk, &[]);
                b.switch_to_block(lookup_blk);
                let obj_ptr = self.emit_lookup_obj_ptr(b, recv_or_caller_src, fail_blk);
                let obj_ty = b.ins().load(
                    types::I32,
                    MemFlagsData::trusted(),
                    obj_ptr,
                    self.off_obj_ty,
                );
                let ty_ok = b.ins().icmp_imm_s(IntCC::Equal, obj_ty, expected_ty as i64);
                let obj_kind = b.ins().load(
                    types::I8,
                    MemFlagsData::trusted(),
                    obj_ptr,
                    self.off_obj_kind,
                );
                let not_app =
                    b.ins()
                        .icmp_imm_s(IntCC::NotEqual, obj_kind, Kind::Appearance as i64);
                let ok = b.ins().band(ty_ok, not_app);
                let ok_blk = b.create_block();
                b.ins().brif(ok, ok_blk, &[], fail_blk, &[]);
                b.switch_to_block(ok_blk);
                if matches!(guard, ReceiverGuard::RecvObjType(_)) {
                    recv_or_caller_src
                } else {
                    null_obj32
                }
            }
        }
    }

    fn emit_read_coord_inline(
        &self,
        b: &mut FunctionBuilder<'_>,
        obj_id: ClifVal,
        coord_idx: u32,
        fail_blk: Block,
    ) -> (ClifVal, ClifVal) {
        let slow_blk = b.create_block();
        let turf_blk = b.create_block();
        let done_blk = b.create_block();

        let obj_ptr = self.emit_lookup_obj_ptr(b, obj_id, slow_blk);
        let obj_kind = b
            .ins()
            .load(types::I8, MemFlagsData::trusted(), obj_ptr, self.off_obj_kind);
        let is_turf = b
            .ins()
            .icmp_imm_s(IntCC::Equal, obj_kind, Kind::Turf as i64);
        b.ins().brif(is_turf, turf_blk, &[], slow_blk, &[]);

        b.switch_to_block(turf_blk);
        let coord_i32 = b.ins().load(
            types::I32,
            MemFlagsData::trusted(),
            obj_ptr,
            self.off_obj_xyz + (coord_idx as i32) * 4,
        );
        let coord_f32 = b.ins().fcvt_from_sint(types::F32, coord_i32);
        let o8 = b.ins().iconst(types::I8, 1);
        b.def_var(self.field_tmp_val, coord_f32);
        b.def_var(self.field_tmp_tag, o8);
        b.ins().jump(done_blk, &[]);

        b.switch_to_block(slow_blk);
        let c_val = b.ins().iconst(types::I32, coord_idx as i64);
        let out_addr = b.ins().stack_addr(self.ptr_ty, self.out_slot, 0);
        let call = b.ins().call(
            self.helpers.read_coord_field,
            &[self.ctx_ptr, obj_id, c_val, out_addr],
        );
        let kind_code = b.inst_results(call)[0];
        let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, kind_code, 0);
        let slow_ok_blk = b.create_block();
        b.ins().brif(ok_flag, slow_ok_blk, &[], fail_blk, &[]);

        b.switch_to_block(slow_ok_blk);
        let is_num = b.ins().icmp_imm_s(IntCC::Equal, kind_code, 1);
        let slow_num = b
            .ins()
            .load(types::F32, MemFlagsData::trusted(), out_addr, 0);
        let fz = b.ins().f32const(0.0);
        let o8 = b.ins().iconst(types::I8, 1);
        let z8 = b.ins().iconst(types::I8, 0);
        let sval = b.ins().select(is_num, slow_num, fz);
        let stag = b.ins().select(is_num, o8, z8);
        b.def_var(self.field_tmp_val, sval);
        b.def_var(self.field_tmp_tag, stag);
        b.ins().jump(done_blk, &[]);

        b.switch_to_block(done_blk);
        (b.use_var(self.field_tmp_val), b.use_var(self.field_tmp_tag))
    }

    fn emit_istype_obj_path(
        &self,
        b: &mut FunctionBuilder<'_>,
        obj_id: ClifVal,
        expected_ty: u32,
    ) -> ClifVal {
        let done_blk = b.create_block();
        let check_blk = b.create_block();
        let slow_blk = b.create_block();
        let fz = b.ins().f32const(0.0);
        let f1 = b.ins().f32const(1.0);
        b.def_var(self.field_tmp_val, fz);

        let is_null = b
            .ins()
            .icmp_imm_s(IntCC::Equal, obj_id, NULL_OBJ_ID as i64);
        b.ins().brif(is_null, done_blk, &[], check_blk, &[]);

        b.switch_to_block(check_blk);
        let obj_ptr = self.emit_lookup_obj_ptr(b, obj_id, slow_blk);
        let obj_kind = b
            .ins()
            .load(types::I8, MemFlagsData::trusted(), obj_ptr, self.off_obj_kind);
        let is_app = b
            .ins()
            .icmp_imm_s(IntCC::Equal, obj_kind, Kind::Appearance as i64);
        let not_app_blk = b.create_block();
        b.ins().brif(is_app, done_blk, &[], not_app_blk, &[]);

        b.switch_to_block(not_app_blk);
        if self.ty_dm_filter_idx != Some(expected_ty) {
            let obj_ty = b
                .ins()
                .load(types::I32, MemFlagsData::trusted(), obj_ptr, self.off_obj_ty);
            let exact = b.ins().icmp_imm_s(IntCC::Equal, obj_ty, expected_ty as i64);
            let hit_blk = b.create_block();
            b.ins().brif(exact, hit_blk, &[], slow_blk, &[]);

            b.switch_to_block(hit_blk);
            b.def_var(self.field_tmp_val, f1);
            b.ins().jump(done_blk, &[]);
        } else {
            b.ins().jump(slow_blk, &[]);
        }

        b.switch_to_block(slow_blk);
        let ty_val = b.ins().iconst(types::I32, expected_ty as i64);
        let call = b
            .ins()
            .call(self.helpers.istype_obj, &[self.ctx_ptr, obj_id, ty_val]);
        let res = b.inst_results(call)[0];
        let hit = b.ins().icmp_imm_s(IntCC::NotEqual, res, 0);
        let out = b.ins().select(hit, f1, fz);
        b.def_var(self.field_tmp_val, out);
        b.ins().jump(done_blk, &[]);

        b.switch_to_block(done_blk);
        b.use_var(self.field_tmp_val)
    }

    fn emit_istype_list_path(
        &self,
        b: &mut FunctionBuilder<'_>,
        list_ptr: ClifVal,
        expected_ty: u32,
        fail_blk: Block,
    ) -> ClifVal {
        let ty_val = b.ins().iconst(types::I32, expected_ty as i64);
        let call = b
            .ins()
            .call(self.helpers.istype_list, &[self.ctx_ptr, list_ptr, ty_val]);
        let res = b.inst_results(call)[0];
        let bad = b.ins().icmp_imm_s(IntCC::SignedLessThan, res, 0);
        let ok_blk = b.create_block();
        b.ins().brif(bad, fail_blk, &[], ok_blk, &[]);
        b.switch_to_block(ok_blk);
        let hit = b.ins().icmp_imm_s(IntCC::NotEqual, res, 0);
        let f1 = b.ins().f32const(1.0);
        let f0 = b.ins().f32const(0.0);
        b.ins().select(hit, f1, f0)
    }

    fn emit_load_obj_kind(&self, b: &mut FunctionBuilder<'_>, obj_id: ClifVal) -> ClifVal {
        let done_blk = b.create_block();
        let check_blk = b.create_block();
        let slow_blk = b.create_block();
        let neg1 = b.ins().iconst(types::I32, -1);
        b.def_var(self.tmp_i32_var, neg1);

        let is_null = b
            .ins()
            .icmp_imm_s(IntCC::Equal, obj_id, NULL_OBJ_ID as i64);
        b.ins().brif(is_null, done_blk, &[], check_blk, &[]);

        b.switch_to_block(check_blk);
        let obj_ptr = self.emit_lookup_obj_ptr(b, obj_id, slow_blk);
        let k8 = b
            .ins()
            .load(types::I8, MemFlagsData::trusted(), obj_ptr, self.off_obj_kind);
        let k32 = b.ins().uextend(types::I32, k8);
        b.def_var(self.tmp_i32_var, k32);
        b.ins().jump(done_blk, &[]);

        b.switch_to_block(slow_blk);
        let call = b
            .ins()
            .call(self.helpers.obj_kind, &[self.ctx_ptr, obj_id]);
        let sk = b.inst_results(call)[0];
        b.def_var(self.tmp_i32_var, sk);
        b.ins().jump(done_blk, &[]);

        b.switch_to_block(done_blk);
        b.use_var(self.tmp_i32_var)
    }

    fn emit_bit_binop(
        &self,
        b: &mut FunctionBuilder<'_>,
        op_kind: Op,
        a: ClifVal,
        r: ClifVal,
        fail_blk: Block,
    ) -> ClifVal {
        let shift = matches!(op_kind, Op::LShift | Op::RShift);
        let ia64 = b.ins().fcvt_to_sint_sat(types::I64, a);
        let ib64 = b.ins().fcvt_to_sint_sat(types::I64, r);
        let mut biased = b.ins().iadd_imm_s(ia64, 1 << 31);
        if !shift {
            let biased_r = b.ins().iadd_imm_s(ib64, 1 << 31);
            biased = b.ins().bor(biased, biased_r);
        }
        let out_of_range = b.ins().ushr_imm_u(biased, 32);
        let cont = b.create_block();
        b.ins().brif(out_of_range, fail_blk, &[], cont, &[]);
        b.switch_to_block(cont);
        let ia = b.ins().ireduce(types::I32, ia64);
        let ia = b.ins().band_imm_s(ia, 0xFF_FFFF);
        let res = if shift {
            let fz = b.ins().f32const(0.0);
            let f_u32_max = b.ins().f32const(u32::MAX as f32);
            let gt_zero = b.ins().fcmp(FloatCC::GreaterThan, r, fz);
            let le_max = b.ins().fcmp(FloatCC::LessThanOrEqual, r, f_u32_max);
            let ib32 = b.ins().ireduce(types::I32, ib64);
            let mod32 = b.ins().band_imm_s(ib32, 31);
            let c31 = b.ins().iconst(types::I32, 31);
            let c0 = b.ins().iconst(types::I32, 0);
            let pos_count = b.ins().select(le_max, mod32, c31);
            let count = b.ins().select(gt_zero, pos_count, c0);
            if matches!(op_kind, Op::LShift) {
                let sh = b.ins().ishl(ia, count);
                b.ins().band_imm_s(sh, 0xFF_FFFF)
            } else {
                b.ins().sshr(ia, count)
            }
        } else {
            let ib = b.ins().ireduce(types::I32, ib64);
            let ib = b.ins().band_imm_s(ib, 0xFF_FFFF);
            match op_kind {
                Op::BitAnd => b.ins().band(ia, ib),
                Op::BitOr => b.ins().bor(ia, ib),
                _ => b.ins().bxor(ia, ib),
            }
        };
        b.ins().fcvt_from_sint(types::F32, res)
    }

    fn emit_int24(&self, b: &mut FunctionBuilder<'_>, v: ClifVal, fail_blk: Block) -> ClifVal {
        let i64v = b.ins().fcvt_to_sint_sat(types::I64, v);
        let biased = b.ins().iadd_imm_s(i64v, 1 << 31);
        let out_of_range = b.ins().ushr_imm_u(biased, 32);
        let cont = b.create_block();
        b.ins().brif(out_of_range, fail_blk, &[], cont, &[]);
        b.switch_to_block(cont);
        let i32v = b.ins().ireduce(types::I32, i64v);
        let masked = b.ins().band_imm_s(i32v, 0xFF_FFFF);
        b.ins().fcvt_from_sint(types::F32, masked)
    }

    /// Read a `/matrix` component (`a`..`f`) from a non-escaping `ValKind::Transform` handle.
    /// Fast path: `mat_id == IDENTITY_TRANSFORM_ID` returns the compile-time identity constant
    /// with zero FFI and zero memory reads; otherwise delegates to `emit_read_field_inline`
    /// and forces `tag = 1` (matching `mat_of`: stored `Null` coerces to `0.0`).
    fn emit_read_transform_component(
        &self,
        b: &mut FunctionBuilder<'_>,
        mat_id: ClifVal,
        sym: Sym,
        cache_idx: u32,
        fail_blk: Block,
    ) -> (ClifVal, ClifVal) {
        let def = matrix_component_default(sym).unwrap();
        let is_ident = b
            .ins()
            .icmp_imm_s(IntCC::Equal, mat_id, IDENTITY_TRANSFORM_ID as i64);
        let ident_blk = b.create_block();
        let mat_blk = b.create_block();
        let done_blk = b.create_block();
        b.ins().brif(is_ident, ident_blk, &[], mat_blk, &[]);

        b.switch_to_block(ident_blk);
        let fv = b.ins().f32const(def);
        b.def_var(self.field_tmp_val, fv);
        b.ins().jump(done_blk, &[]);

        b.switch_to_block(mat_blk);
        let (lv, _lt) = self.emit_read_field_inline(b, mat_id, sym, cache_idx, fail_blk);
        b.def_var(self.field_tmp_val, lv);
        b.ins().jump(done_blk, &[]);

        b.switch_to_block(done_blk);
        let o8 = b.ins().iconst(types::I8, 1);
        (b.use_var(self.field_tmp_val), o8)
    }

    /// Recursively emit Cranelift IR for a whole-proc JIT, an inlined callee (depth 1..2),
    /// or a Loop OSR body. Caller initializes `vars` (`slot_*`, `r_*`) and jumps into
    /// the entry block returned by `pc_blocks[entry_pc]` (or switches into `entry_blk`).
    fn emit_body(
        &self,
        mut b: &mut FunctionBuilder<'_>,
        vm: &Vm,
        cp: &CProc,
        ops: &[Op],
        analyzed: &AnalyzedBody,
        vars: &BodySlotVars,
        src_obj_val: ClifVal,
        entry_pc: usize,
        mut exit_mode: ExitMode<'_>,
    ) {
        let n = ops.len();
        let ptr_ty = self.ptr_ty;
        let ptr_bytes = self.ptr_bytes;
        let ctx_ptr = self.ctx_ptr;
        let out_slot = self.out_slot;
        let budget_var = self.budget_var;
        let backedge_var = self.backedge_var;
        let max_budget_var = self.max_budget_var;
        let field_tmp_val = self.field_tmp_val;
        let off_iter_ptrs = self.off_iter_ptrs;
        let off_iter_lens = self.off_iter_lens;
        let off_budget_used = self.off_budget_used;
        let off_inlined_calls = self.off_inlined_calls;
        let off_out_num = self.off_out_num;
        let off_out_obj = self.off_out_obj;

        let fn_read_obj_field = self.helpers.read_obj_field;
        let fn_read_list_field = self.helpers.read_list_field;
        let fn_read_transform_ro = self.helpers.read_transform_ro;
        let fn_get_step = self.helpers.get_step;
        let fn_get_dist = self.helpers.get_dist;
        let fn_get_dir = self.helpers.get_dir;
        let fn_read_global = self.helpers.read_global_num;
        let fn_make_list_empty = self.helpers.make_list_empty;
        let fn_iter_start = self.helpers.iter_start;
        let fn_iter_start_val = self.helpers.iter_start_val;
        let fn_list_get_obj = self.helpers.list_get_obj;
        let fn_length_list = self.helpers.length_list;
        let fn_length_obj_ok = self.helpers.length_obj_ok;
        let fn_values_sum = self.helpers.values_sum;
        let fn_istype_obj_obj = self.helpers.istype_obj_obj;
        let fn_equiv_obj = self.helpers.equiv_obj;
        let fn_fmodf = self.helpers.fmodf;
        let fn_powf = self.helpers.powf;
        let fn_clamp = self.helpers.clamp;
        let fn_sin = self.helpers.sin;
        let fn_cos = self.helpers.cos;
        let fn_tan = self.helpers.tan;
        let fn_arctan1 = self.helpers.arctan1;
        let fn_arctan2 = self.helpers.arctan2;
        let fn_log1 = self.helpers.log1;
        let fn_log2 = self.helpers.log2;
        let fn_assign_shl = self.helpers.assign_shl;
        let fn_assign_shr = self.helpers.assign_shr;

        let slot_val = &vars.slot_val;
        let slot_tag = &vars.slot_tag;
        let slot_obj = &vars.slot_obj;
        let slot_list = &vars.slot_list;
        let r_cur = &vars.r_cur;
        let r_end = &vars.r_end;
        let r_step = &vars.r_step;

        let mut pc_blocks: Vec<Option<Block>> = vec![None; n];
        for pc in 0..n {
            if analyzed.leaders[pc] && analyzed.entry_states[pc].is_some() {
                pc_blocks[pc] = Some(b.create_block());
            }
        }

        let mut stack_val: Vec<Variable> = Vec::with_capacity(analyzed.max_stack);
        let mut stack_tag: Vec<Variable> = Vec::with_capacity(analyzed.max_stack);
        let mut stack_obj: Vec<Variable> = Vec::with_capacity(analyzed.max_stack);
        let mut stack_list: Vec<Variable> = Vec::with_capacity(analyzed.max_stack);
        for _ in 0..analyzed.max_stack {
            stack_val.push(b.declare_var(types::F32));
            stack_tag.push(b.declare_var(types::I8));
            stack_obj.push(b.declare_var(types::I32));
            stack_list.push(b.declare_var(ptr_ty));
        }

        let mut it_ptr: Vec<Variable> = Vec::with_capacity(analyzed.max_iters);
        let mut it_len: Vec<Variable> = Vec::with_capacity(analyzed.max_iters);
        let mut it_idx: Vec<Variable> = Vec::with_capacity(analyzed.max_iters);
        for _ in 0..analyzed.max_iters {
            it_ptr.push(b.declare_var(ptr_ty));
            it_len.push(b.declare_var(types::I64));
            it_idx.push(b.declare_var(types::I64));
        }

        let mut sw_val: Vec<Variable> = Vec::with_capacity(analyzed.max_switches);
        let mut sw_tag: Vec<Variable> = Vec::with_capacity(analyzed.max_switches);
        let mut sw_obj: Vec<Variable> = Vec::with_capacity(analyzed.max_switches);
        for _ in 0..analyzed.max_switches {
            sw_val.push(b.declare_var(types::F32));
            sw_tag.push(b.declare_var(types::I8));
            sw_obj.push(b.declare_var(types::I32));
        }

        let dot_val = b.declare_var(types::F32);
        let dot_tag = b.declare_var(types::I8);
        let fzero = b.ins().f32const(0.0);
        let zero8 = b.ins().iconst(types::I8, 0);
        let null_obj32 = b.ins().iconst(types::I32, NULL_OBJ_ID as i64);
        let zero64 = b.ins().iconst(types::I64, 0);
        let zero_ptr = b.ins().iconst(ptr_ty, 0);
        b.def_var(dot_val, fzero);
        b.def_var(dot_tag, zero8);
        for d in 0..analyzed.max_stack {
            b.def_var(stack_val[d], fzero);
            b.def_var(stack_tag[d], zero8);
            b.def_var(stack_obj[d], null_obj32);
            b.def_var(stack_list[d], zero_ptr);
        }
        for d in 0..analyzed.max_iters {
            b.def_var(it_ptr[d], zero_ptr);
            b.def_var(it_len[d], zero64);
            b.def_var(it_idx[d], zero64);
        }
        for d in 0..analyzed.max_switches {
            b.def_var(sw_val[d], fzero);
            b.def_var(sw_tag[d], zero8);
            b.def_var(sw_obj[d], null_obj32);
        }
        b.ins().jump(pc_blocks[entry_pc].unwrap(), &[]);

        let require_num = |b: &mut &mut FunctionBuilder<'_>, tag: ClifVal, bail: Block| {
            let cont = b.create_block();
            let is_num = b.ins().icmp_imm_s(IntCC::NotEqual, tag, 0);
            b.ins().brif(is_num, cont, &[], bail, &[]);
            b.switch_to_block(cont);
        };

        let require_both_num =
            |b: &mut &mut FunctionBuilder<'_>, t1: ClifVal, t2: ClifVal, bail: Block| {
                let cont = b.create_block();
                let both = b.ins().band(t1, t2);
                let is_num = b.ins().icmp_imm_s(IntCC::NotEqual, both, 0);
                b.ins().brif(is_num, cont, &[], bail, &[]);
                b.switch_to_block(cont);
            };

        let emit_truthy_num =
            |b: &mut &mut FunctionBuilder<'_>, val: ClifVal, tag: ClifVal| -> ClifVal {
                let fz = b.ins().f32const(0.0);
                let nonzero = b.ins().fcmp(FloatCC::NotEqual, val, fz);
                let is_num = b.ins().icmp_imm_s(IntCC::NotEqual, tag, 0);
                b.ins().band(is_num, nonzero)
            };

        let emit_dm_eq_num = |b: &mut &mut FunctionBuilder<'_>,
                              lv: ClifVal,
                              lt: ClifVal,
                              rv: ClifVal,
                              rt: ClifVal|
         -> ClifVal {
            let any_t = b.ins().bor(lt, rt);
            let both_null = b.ins().icmp_imm_s(IntCC::Equal, any_t, 0);
            let both_t = b.ins().band(lt, rt);
            let both_num = b.ins().icmp_imm_s(IntCC::NotEqual, both_t, 0);
            let f_eq = b.ins().fcmp(FloatCC::Equal, lv, rv);
            let num_eq = b.ins().band(both_num, f_eq);
            b.ins().bor(both_null, num_eq)
        };

        let emit_write_null_all = |b: &mut &mut FunctionBuilder<'_>, d: usize| {
            let fz = b.ins().f32const(0.0);
            let z8 = b.ins().iconst(types::I8, 0);
            let no32 = b.ins().iconst(types::I32, NULL_OBJ_ID as i64);
            let zp = b.ins().iconst(ptr_ty, 0);
            b.def_var(stack_val[d], fz);
            b.def_var(stack_tag[d], z8);
            b.def_var(stack_obj[d], no32);
            b.def_var(stack_list[d], zp);
        };

        let emit_stack_truthy =
            |b: &mut &mut FunctionBuilder<'_>, d: usize, kind: ValKind| -> ClifVal {
                match kind {
                    ValKind::Null => b.ins().iconst(types::I8, 0),
                    ValKind::Path(_) => b.ins().iconst(types::I8, 1),
                    ValKind::NumOrNull => {
                        let v = b.use_var(stack_val[d]);
                        let t = b.use_var(stack_tag[d]);
                        emit_truthy_num(b, v, t)
                    }
                    ValKind::Obj | ValKind::Transform => {
                        let id = b.use_var(stack_obj[d]);
                        b.ins()
                            .icmp_imm_s(IntCC::NotEqual, id, NULL_OBJ_ID as i64)
                    }
                    ValKind::List => {
                        let lp = b.use_var(stack_list[d]);
                        b.ins().icmp_imm_s(IntCC::NotEqual, lp, 0)
                    }
                }
            };

        let emit_dm_eq_values = |b: &mut &mut FunctionBuilder<'_>,
                                 ld: usize,
                                 lk: ValKind,
                                 rd: usize,
                                 rk: ValKind|
         -> ClifVal {
            match (lk, rk) {
                (ValKind::Null, ValKind::Null) => b.ins().iconst(types::I8, 1),
                (ValKind::Path(a), ValKind::Path(r)) => {
                    b.ins().iconst(types::I8, i64::from(a == r))
                }
                (ValKind::NumOrNull, ValKind::NumOrNull) => {
                    let lv = b.use_var(stack_val[ld]);
                    let lt = b.use_var(stack_tag[ld]);
                    let rv = b.use_var(stack_val[rd]);
                    let rt = b.use_var(stack_tag[rd]);
                    emit_dm_eq_num(b, lv, lt, rv, rt)
                }
                (ValKind::NumOrNull, ValKind::Null) => {
                    let lt = b.use_var(stack_tag[ld]);
                    b.ins().icmp_imm_s(IntCC::Equal, lt, 0)
                }
                (ValKind::Null, ValKind::NumOrNull) => {
                    let rt = b.use_var(stack_tag[rd]);
                    b.ins().icmp_imm_s(IntCC::Equal, rt, 0)
                }
                (ValKind::Obj, ValKind::Obj) => {
                    let a = b.use_var(stack_obj[ld]);
                    let r = b.use_var(stack_obj[rd]);
                    b.ins().icmp(IntCC::Equal, a, r)
                }
                (ValKind::Obj, ValKind::Null) => {
                    let a = b.use_var(stack_obj[ld]);
                    b.ins().icmp_imm_s(IntCC::Equal, a, NULL_OBJ_ID as i64)
                }
                (ValKind::Null, ValKind::Obj) => {
                    let r = b.use_var(stack_obj[rd]);
                    b.ins().icmp_imm_s(IntCC::Equal, r, NULL_OBJ_ID as i64)
                }
                (ValKind::List, ValKind::List) => {
                    let a = b.use_var(stack_list[ld]);
                    let r = b.use_var(stack_list[rd]);
                    b.ins().icmp(IntCC::Equal, a, r)
                }
                (ValKind::List, ValKind::Null) => {
                    let a = b.use_var(stack_list[ld]);
                    b.ins().icmp_imm_s(IntCC::Equal, a, 0)
                }
                (ValKind::Null, ValKind::List) => {
                    let r = b.use_var(stack_list[rd]);
                    b.ins().icmp_imm_s(IntCC::Equal, r, 0)
                }
                (ValKind::NumOrNull, ValKind::Obj) => {
                    let lt = b.use_var(stack_tag[ld]);
                    let r = b.use_var(stack_obj[rd]);
                    let ln = b.ins().icmp_imm_s(IntCC::Equal, lt, 0);
                    let rn = b.ins().icmp_imm_s(IntCC::Equal, r, NULL_OBJ_ID as i64);
                    b.ins().band(ln, rn)
                }
                (ValKind::Obj, ValKind::NumOrNull) => {
                    let l = b.use_var(stack_obj[ld]);
                    let rt = b.use_var(stack_tag[rd]);
                    let ln = b.ins().icmp_imm_s(IntCC::Equal, l, NULL_OBJ_ID as i64);
                    let rn = b.ins().icmp_imm_s(IntCC::Equal, rt, 0);
                    b.ins().band(ln, rn)
                }
                (ValKind::NumOrNull, ValKind::List) => {
                    let lt = b.use_var(stack_tag[ld]);
                    let r = b.use_var(stack_list[rd]);
                    let ln = b.ins().icmp_imm_s(IntCC::Equal, lt, 0);
                    let rn = b.ins().icmp_imm_s(IntCC::Equal, r, 0);
                    b.ins().band(ln, rn)
                }
                (ValKind::List, ValKind::NumOrNull) => {
                    let l = b.use_var(stack_list[ld]);
                    let rt = b.use_var(stack_tag[rd]);
                    let ln = b.ins().icmp_imm_s(IntCC::Equal, l, 0);
                    let rn = b.ins().icmp_imm_s(IntCC::Equal, rt, 0);
                    b.ins().band(ln, rn)
                }
                (ValKind::Obj, ValKind::List) => {
                    let l = b.use_var(stack_obj[ld]);
                    let r = b.use_var(stack_list[rd]);
                    let ln = b.ins().icmp_imm_s(IntCC::Equal, l, NULL_OBJ_ID as i64);
                    let rn = b.ins().icmp_imm_s(IntCC::Equal, r, 0);
                    b.ins().band(ln, rn)
                }
                (ValKind::List, ValKind::Obj) => {
                    let l = b.use_var(stack_list[ld]);
                    let r = b.use_var(stack_obj[rd]);
                    let ln = b.ins().icmp_imm_s(IntCC::Equal, l, 0);
                    let rn = b.ins().icmp_imm_s(IntCC::Equal, r, NULL_OBJ_ID as i64);
                    b.ins().band(ln, rn)
                }
                _ => b.ins().iconst(types::I8, 0),
            }
        };

        let resolve_target = |b: &mut &mut FunctionBuilder<'_>,
                              exit_mode: &mut ExitMode<'_>,
                              target: usize|
         -> Block {
            match exit_mode {
                ExitMode::Osr(osr) => {
                    if target < osr.header_pc || target > osr.latch_pc {
                        osr.normal_exit(b, target)
                    } else if analyzed.cold_exits[target] {
                        osr.cold_exit(b, target)
                    } else {
                        pc_blocks[target].unwrap()
                    }
                }
                ExitMode::WholeProc { bailout_blk } => {
                    if analyzed.cold_exits[target] {
                        *bailout_blk
                    } else {
                        pc_blocks[target].unwrap()
                    }
                }
                ExitMode::Inlined { fail_blk, .. } => {
                    if analyzed.cold_exits[target] {
                        *fail_blk
                    } else {
                        pc_blocks[target].unwrap()
                    }
                }
            }
        };

        let mark_slot_dirty =
            |b: &mut &mut FunctionBuilder<'_>, exit_mode: &ExitMode<'_>, idx: usize| {
                if let ExitMode::Osr(osr) = exit_mode {
                    let cur = b.use_var(osr.dirty_slots_var);
                    let bit = b.ins().iconst(types::I64, (1u64 << idx) as i64);
                    let next = b.ins().bor(cur, bit);
                    b.def_var(osr.dirty_slots_var, next);
                }
            };

        let body_mode_for_bail = match &exit_mode {
            ExitMode::WholeProc { .. } => BodyMode::WholeProc,
            ExitMode::Inlined { .. } => BodyMode::Inlined { depth: 1 },
            ExitMode::Osr(osr) => BodyMode::Osr {
                header_pc: osr.header_pc,
                latch_pc: osr.latch_pc,
                entry_rdepth: usize::from(analyzed.needs_outer_range),
            },
        };

        // --- Translate reachable bytecode blocks ---
        let mut terminated = true;
        for pc in 0..n {
            let Some(ref entry_st) = analyzed.entry_states[pc] else {
                continue;
            };
            if let Some(blk) = pc_blocks[pc] {
                if !terminated {
                    b.ins().jump(blk, &[]);
                }
                b.switch_to_block(blk);
                terminated = false;
            } else if terminated {
                continue;
            }

            let op = canonical_op(ops[pc]);
            let sp = entry_st.stack.len();
            let rdepth = entry_st.range_depth;
            let idepth = entry_st.iter_depth;
            let swdepth = entry_st.switch_stack.len();
            let next_pc = pc + 1;

            let bailout_block = match &mut exit_mode {
                ExitMode::WholeProc { bailout_blk } => *bailout_blk,
                ExitMode::Inlined { fail_blk, .. } => *fail_blk,
                ExitMode::Osr(osr) => {
                    if op_can_bail(
                        op,
                        pc,
                        entry_st,
                        &analyzed.slot_kinds,
                        analyzed.declared_types[pc],
                        body_mode_for_bail,
                    ) {
                        osr.guard_exit(b, entry_st.clean_pc)
                    } else {
                        osr.common_exit_blk
                    }
                }
            };

            let push_num = |b: &mut &mut FunctionBuilder<'_>, d: usize, v: ClifVal| {
                let o8 = b.ins().iconst(types::I8, 1);
                b.def_var(stack_val[d], v);
                b.def_var(stack_tag[d], o8);
            };
            let push_val_tag =
                |b: &mut &mut FunctionBuilder<'_>, d: usize, v: ClifVal, t: ClifVal| {
                    b.def_var(stack_val[d], v);
                    b.def_var(stack_tag[d], t);
                };
            let read_num_or_null = |b: &mut &mut FunctionBuilder<'_>,
                                    d: usize,
                                    k: ValKind|
             -> (ClifVal, ClifVal) {
                match k {
                    ValKind::Null => (b.ins().f32const(0.0), b.ins().iconst(types::I8, 0)),
                    _ => (b.use_var(stack_val[d]), b.use_var(stack_tag[d])),
                }
            };
            let read_obj_or_null =
                |b: &mut &mut FunctionBuilder<'_>, d: usize, k: ValKind| -> ClifVal {
                    match k {
                        ValKind::Null => b.ins().iconst(types::I32, NULL_OBJ_ID as i64),
                        _ => b.use_var(stack_obj[d]),
                    }
                };
            let read_list_or_null =
                |b: &mut &mut FunctionBuilder<'_>, d: usize, k: ValKind| -> ClifVal {
                    match k {
                        ValKind::Null => b.ins().iconst(ptr_ty, 0),
                        _ => b.use_var(stack_list[d]),
                    }
                };

            match op {
                Op::SavefileCheck(not_sf_pc) => {
                    let target_blk = resolve_target(&mut b, &mut exit_mode, not_sf_pc as usize);
                    b.ins().jump(target_blk, &[]);
                    terminated = true;
                }
                Op::LoadNull => {
                    emit_write_null_all(&mut b, sp);
                }
                Op::LoadNum(num) => {
                    let v = b.ins().f32const(num);
                    push_num(&mut b, sp, v);
                }
                Op::LoadConst(ci) => match cp.consts[ci as usize] {
                    ConstVal::Path(_) => {}
                    ConstVal::As(bits) => {
                        let v = b.ins().f32const(bits);
                        push_num(&mut b, sp, v);
                    }
                    _ => unreachable!(),
                },
                Op::LoadSrc => {
                    b.def_var(stack_obj[sp], src_obj_val);
                }
                Op::LoadGlobal(si) => {
                    let sym_raw = cp.syms[si as usize].0 .0;
                    let sym_val = b.ins().iconst(types::I32, sym_raw as i64);
                    let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                    let call = b.ins().call(fn_read_global, &[ctx_ptr, sym_val, out_addr]);
                    let kind_code = b.inst_results(call)[0];
                    let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, kind_code, 0);
                    let cont = b.create_block();
                    b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                    b.switch_to_block(cont);
                    let is_num = b.ins().icmp_imm_s(IntCC::Equal, kind_code, 1);
                    let loaded = b
                        .ins()
                        .load(types::F32, MemFlagsData::trusted(), out_addr, 0);
                    let fz = b.ins().f32const(0.0);
                    let v = b.ins().select(is_num, loaded, fz);
                    let o8 = b.ins().iconst(types::I8, 1);
                    let z8 = b.ins().iconst(types::I8, 0);
                    let tag = b.ins().select(is_num, o8, z8);
                    push_val_tag(&mut b, sp, v, tag);
                }
                Op::LoadDot => {
                    let v = b.use_var(dot_val);
                    let t = b.use_var(dot_tag);
                    push_val_tag(&mut b, sp, v, t);
                }
                Op::StoreDot | Op::StoreDotPop => {
                    let (v, t) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    b.def_var(dot_val, v);
                    b.def_var(dot_tag, t);
                }
                Op::LoadSlot(s) | Op::LoadSlotRoot(s) => {
                    let idx = s as usize;
                    match analyzed.slot_kinds[idx] {
                        SLOT_KIND_NUM => {
                            let v = b.use_var(slot_val[idx]);
                            let t = b.use_var(slot_tag[idx]);
                            push_val_tag(&mut b, sp, v, t);
                        }
                        SLOT_KIND_OBJ | SLOT_KIND_TRANSFORM => {
                            let id = b.use_var(slot_obj[idx]);
                            b.def_var(stack_obj[sp], id);
                        }
                        SLOT_KIND_LIST => {
                            let lp = b.use_var(slot_list[idx]);
                            b.def_var(stack_list[sp], lp);
                        }
                        _ => unreachable!(),
                    }
                }
                Op::StoreSlot(s) | Op::InitSlot(s) | Op::StoreSlotKeep(s) => {
                    let idx = s as usize;
                    let src_k = entry_st.stack[sp - 1];
                    match analyzed.slot_kinds[idx] {
                        SLOT_KIND_NUM => {
                            let (v, t) = read_num_or_null(&mut b, sp - 1, src_k);
                            b.def_var(slot_val[idx], v);
                            b.def_var(slot_tag[idx], t);
                            mark_slot_dirty(&mut b, &exit_mode, idx);
                        }
                        SLOT_KIND_OBJ | SLOT_KIND_TRANSFORM => {
                            let id = read_obj_or_null(&mut b, sp - 1, src_k);
                            b.def_var(slot_obj[idx], id);
                        }
                        SLOT_KIND_LIST => {
                            let lp = read_list_or_null(&mut b, sp - 1, src_k);
                            b.def_var(slot_list[idx], lp);
                        }
                        _ => unreachable!(),
                    }
                }
                Op::IncrSlot(s, delta) | Op::IncrSlotPop(s, delta) => {
                    let idx = s as usize;
                    let t = b.use_var(slot_tag[idx]);
                    require_num(&mut b, t, bailout_block);
                    let old = b.use_var(slot_val[idx]);
                    let step = b.ins().f32const(if delta > 0 { 1.0 } else { -1.0 });
                    let new_v = b.ins().fadd(old, step);
                    b.def_var(slot_val[idx], new_v);
                    mark_slot_dirty(&mut b, &exit_mode, idx);
                    if matches!(op, Op::IncrSlot(..)) {
                        push_num(&mut b, sp, if delta.abs() == 1 { new_v } else { old });
                    }
                }
                Op::MakeListPos(0) => {
                    let call = b.ins().call(fn_make_list_empty, &[ctx_ptr]);
                    let lp = b.inst_results(call)[0];
                    let ok = b.ins().icmp_imm_s(IntCC::NotEqual, lp, 0);
                    let cont = b.create_block();
                    b.ins().brif(ok, cont, &[], bailout_block, &[]);
                    b.switch_to_block(cont);
                    b.def_var(stack_list[sp], lp);
                }
                Op::SlotAddConst(s, k) => {
                    let idx = s as usize;
                    if analyzed.slot_kinds[idx] == SLOT_KIND_LIST {
                        let lp = b.use_var(slot_list[idx]);
                        let rhs = b.ins().f32const(k as f32);
                        let o8 = b.ins().iconst(types::I8, 1);
                        self.emit_list_push_num_inline(b, lp, rhs, o8, bailout_block);
                    } else {
                        let old = b.use_var(slot_val[idx]);
                        let t = b.use_var(slot_tag[idx]);
                        let rhs = b.ins().f32const(k as f32);
                        let added = b.ins().fadd(old, rhs);
                        let is_num = b.ins().icmp_imm_s(IntCC::NotEqual, t, 0);
                        let res = b.ins().select(is_num, added, rhs);
                        let o8 = b.ins().iconst(types::I8, 1);
                        b.def_var(slot_val[idx], res);
                        b.def_var(slot_tag[idx], o8);
                        mark_slot_dirty(&mut b, &exit_mode, idx);
                    }
                }
                Op::SlotAddNum(s) | Op::SlotSubNum(s) => {
                    let idx = s as usize;
                    let add = matches!(op, Op::SlotAddNum(_));
                    if add && analyzed.slot_kinds[idx] == SLOT_KIND_LIST {
                        let lp = b.use_var(slot_list[idx]);
                        let rhs_k = entry_st.stack[sp - 1];
                        if rhs_k == ValKind::Obj {
                            let obj_id = b.use_var(stack_obj[sp - 1]);
                            self.emit_list_push_obj_inline(b, lp, obj_id, bailout_block);
                        } else {
                            let (rv, rt) = read_num_or_null(&mut b, sp - 1, rhs_k);
                            self.emit_list_push_num_inline(b, lp, rv, rt, bailout_block);
                        }
                    } else {
                        let (rv, rt) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                        require_num(&mut b, rt, bailout_block);
                        let old = b.use_var(slot_val[idx]);
                        let lt = b.use_var(slot_tag[idx]);
                        let is_num = b.ins().icmp_imm_s(IntCC::NotEqual, lt, 0);
                        let res = if add {
                            let sum = b.ins().fadd(old, rv);
                            b.ins().select(is_num, sum, rv)
                        } else {
                            let diff = b.ins().fsub(old, rv);
                            let neg = b.ins().fneg(rv);
                            b.ins().select(is_num, diff, neg)
                        };
                        let o8 = b.ins().iconst(types::I8, 1);
                        b.def_var(slot_val[idx], res);
                        b.def_var(slot_tag[idx], o8);
                        mark_slot_dirty(&mut b, &exit_mode, idx);
                    }
                }
                Op::SlotAddSlot(dst, src) => {
                    let d = dst as usize;
                    let s = src as usize;
                    if analyzed.slot_kinds[d] == SLOT_KIND_LIST {
                        let lp = b.use_var(slot_list[d]);
                        if analyzed.slot_kinds[s] == SLOT_KIND_OBJ {
                            let obj_id = b.use_var(slot_obj[s]);
                            self.emit_list_push_obj_inline(b, lp, obj_id, bailout_block);
                        } else {
                            let rv = b.use_var(slot_val[s]);
                            let rt = b.use_var(slot_tag[s]);
                            self.emit_list_push_num_inline(b, lp, rv, rt, bailout_block);
                        }
                    } else {
                        let rv = b.use_var(slot_val[s]);
                        let rt = b.use_var(slot_tag[s]);
                        require_num(&mut b, rt, bailout_block);
                        let old = b.use_var(slot_val[d]);
                        let lt = b.use_var(slot_tag[d]);
                        let is_num = b.ins().icmp_imm_s(IntCC::NotEqual, lt, 0);
                        let sum = b.ins().fadd(old, rv);
                        let res = b.ins().select(is_num, sum, rv);
                        let o8 = b.ins().iconst(types::I8, 1);
                        b.def_var(slot_val[d], res);
                        b.def_var(slot_tag[d], o8);
                        mark_slot_dirty(&mut b, &exit_mode, d);
                    }
                }
                Op::SlotCompound(packed) => {
                    let (idx, aop) = unpack_slot_op(packed);
                    let (rv, rt) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    let old = b.use_var(slot_val[idx]);
                    let lt = b.use_var(slot_tag[idx]);
                    let fz = b.ins().f32const(0.0);
                    let o8 = b.ins().iconst(types::I8, 1);
                    let (res_v, res_t) = match aop {
                        AssignOp::Assign | AssignOp::AssignInto => (rv, rt),
                        AssignOp::AddAssign => {
                            // `null += rhs` returns `rhs` verbatim (null if rhs is null);
                            // `Num(a) += Num(b)` is `a + b`; `Num(a) += null` is `a + 0.0`.
                            let l_is_num = b.ins().icmp_imm_s(IntCC::NotEqual, lt, 0);
                            let sum = b.ins().fadd(old, rv);
                            let out_v = b.ins().select(l_is_num, sum, rv);
                            let out_t = b.ins().select(l_is_num, o8, rt);
                            (out_v, out_t)
                        }
                        AssignOp::SubAssign => (b.ins().fsub(old, rv), o8),
                        AssignOp::MulAssign => {
                            let both_t = b.ins().band(lt, rt);
                            let both_num = b.ins().icmp_imm_s(IntCC::NotEqual, both_t, 0);
                            let prod = b.ins().fmul(old, rv);
                            (b.ins().select(both_num, prod, fz), o8)
                        }
                        AssignOp::DivAssign => {
                            require_both_num(&mut b, lt, rt, bailout_block);
                            let is_zero = b.ins().fcmp(FloatCC::Equal, rv, fz);
                            let cont = b.create_block();
                            b.ins().brif(is_zero, bailout_block, &[], cont, &[]);
                            b.switch_to_block(cont);
                            (b.ins().fdiv(old, rv), o8)
                        }
                        AssignOp::ModAssign => {
                            require_both_num(&mut b, lt, rt, bailout_block);
                            let lim = b.ins().f32const(2147483648.0);
                            let abs_a = b.ins().fabs(old);
                            let abs_r = b.ins().fabs(rv);
                            let ok_a = b.ins().fcmp(FloatCC::LessThan, abs_a, lim);
                            let ok_r = b.ins().fcmp(FloatCC::LessThan, abs_r, lim);
                            let in_range = b.ins().band(ok_a, ok_r);
                            let ia = b.ins().fcvt_to_sint_sat(types::I64, old);
                            let ib = b.ins().fcvt_to_sint_sat(types::I64, rv);
                            let nz_b = b.ins().icmp_imm_s(IntCC::NotEqual, ib, 0);
                            let ok = b.ins().band(in_range, nz_b);
                            let cont = b.create_block();
                            b.ins().brif(ok, cont, &[], bailout_block, &[]);
                            b.switch_to_block(cont);
                            let rem = b.ins().srem(ia, ib);
                            (b.ins().fcvt_from_sint(types::F32, rem), o8)
                        }
                        AssignOp::FloatModAssign => {
                            require_both_num(&mut b, lt, rt, bailout_block);
                            let is_zero = b.ins().fcmp(FloatCC::Equal, rv, fz);
                            let cont = b.create_block();
                            b.ins().brif(is_zero, bailout_block, &[], cont, &[]);
                            b.switch_to_block(cont);
                            let call = b.ins().call(fn_fmodf, &[old, rv]);
                            (b.inst_results(call)[0], o8)
                        }
                        AssignOp::BitAndAssign => {
                            let both_t = b.ins().band(lt, rt);
                            let both_num = b.ins().icmp_imm_s(IntCC::NotEqual, both_t, 0);
                            let num_blk = b.create_block();
                            let null_blk = b.create_block();
                            let done_blk = b.create_block();
                            b.ins().brif(both_num, num_blk, &[], null_blk, &[]);
                            b.switch_to_block(num_blk);
                            let r = self.emit_bit_binop(b, Op::BitAnd, old, rv, bailout_block);
                            b.def_var(field_tmp_val, r);
                            b.ins().jump(done_blk, &[]);
                            b.switch_to_block(null_blk);
                            b.def_var(field_tmp_val, fz);
                            b.ins().jump(done_blk, &[]);
                            b.switch_to_block(done_blk);
                            (b.use_var(field_tmp_val), o8)
                        }
                        AssignOp::BitOrAssign | AssignOp::BitXorAssign => {
                            // BYOND 516:
                            // (Null, Num(b)) -> int24(b)
                            // (Null, Null)   -> 0.0
                            // (Num(a), Null) -> a verbatim (no int24!)
                            // (Num(a), Num(b)) -> bits::or/xor(a, b)
                            let l_is_num = b.ins().icmp_imm_s(IntCC::NotEqual, lt, 0);
                            let r_is_num = b.ins().icmp_imm_s(IntCC::NotEqual, rt, 0);
                            let l_num_blk = b.create_block();
                            let l_null_blk = b.create_block();
                            let both_blk = b.create_block();
                            let done_blk = b.create_block();
                            b.ins().brif(l_is_num, l_num_blk, &[], l_null_blk, &[]);

                            b.switch_to_block(l_num_blk);
                            b.def_var(field_tmp_val, old);
                            b.ins().brif(r_is_num, both_blk, &[], done_blk, &[]);

                            b.switch_to_block(both_blk);
                            let bop = if aop == AssignOp::BitOrAssign {
                                Op::BitOr
                            } else {
                                Op::BitXor
                            };
                            let r = self.emit_bit_binop(b, bop, old, rv, bailout_block);
                            b.def_var(field_tmp_val, r);
                            b.ins().jump(done_blk, &[]);

                            b.switch_to_block(l_null_blk);
                            let r_int = self.emit_int24(b, rv, bailout_block);
                            let nres = b.ins().select(r_is_num, r_int, fz);
                            b.def_var(field_tmp_val, nres);
                            b.ins().jump(done_blk, &[]);

                            b.switch_to_block(done_blk);
                            (b.use_var(field_tmp_val), o8)
                        }
                        AssignOp::LShiftAssign => {
                            let call = b.ins().call(fn_assign_shl, &[old, rv]);
                            (b.inst_results(call)[0], o8)
                        }
                        AssignOp::RShiftAssign => {
                            let call = b.ins().call(fn_assign_shr, &[old, rv]);
                            (b.inst_results(call)[0], o8)
                        }
                        _ => unreachable!(),
                    };
                    b.def_var(slot_val[idx], res_v);
                    b.def_var(slot_tag[idx], res_t);
                    mark_slot_dirty(&mut b, &exit_mode, idx);
                    push_val_tag(&mut b, sp - 1, res_v, res_t);
                }

                Op::Pop | Op::PopStmtEnd | Op::KeepExprRoot | Op::StmtEnd => {}
                Op::Stmt(loc) | Op::NextStmt(loc) | Op::PopNextStmt(loc) => {
                    if let ExitMode::Osr(osr) = &exit_mode {
                        let loc_v = b.ins().iconst(types::I32, loc as i64);
                        b.def_var(osr.cur_loc_var, loc_v);
                    }
                    let cur_b = b.use_var(budget_var);
                    let inc_b = b.ins().iadd_imm_s(cur_b, 1);
                    b.def_var(budget_var, inc_b);
                }

                Op::LoadSlotField(s, ic) => {
                    let idx = s as usize;
                    let sym = cp.field_ics.read(ic as usize, |x| x.sym);
                    if analyzed.slot_kinds[idx] == SLOT_KIND_LIST {
                        let lp = b.use_var(slot_list[idx]);
                        let loaded = self.emit_list_len_inline(b, lp, bailout_block);
                        push_num(&mut b, sp, loaded);
                    } else if analyzed.slot_kinds[idx] == SLOT_KIND_TRANSFORM {
                        let mat_id = b.use_var(slot_obj[idx]);
                        let (lv, lt) = self.emit_read_transform_component(
                            b,
                            mat_id,
                            sym,
                            analyzed.mono_cache_slots[pc],
                            bailout_block,
                        );
                        push_val_tag(&mut b, sp, lv, lt);
                    } else {
                        let obj_id = b.use_var(slot_obj[idx]);
                        match analyzed.field_kinds[pc] {
                            FIELD_KIND_NUM => {
                                let (lv, lt) = if let Some(ci) = coord_index_for_sym(sym) {
                                    self.emit_read_coord_inline(b, obj_id, ci, bailout_block)
                                } else {
                                    self.emit_read_field_inline(
                                        b,
                                        obj_id,
                                        sym,
                                        analyzed.mono_cache_slots[pc],
                                        bailout_block,
                                    )
                                };
                                push_val_tag(&mut b, sp, lv, lt);
                            }
                            FIELD_KIND_OBJ => {
                                let sym_val = b.ins().iconst(types::I32, sym.0 as i64);
                                let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                                let call = b.ins().call(
                                    fn_read_obj_field,
                                    &[ctx_ptr, obj_id, sym_val, out_addr],
                                );
                                let ok = b.inst_results(call)[0];
                                let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                                let cont = b.create_block();
                                b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                                b.switch_to_block(cont);
                                let loaded =
                                    b.ins().load(types::I32, MemFlagsData::trusted(), out_addr, 0);
                                b.def_var(stack_obj[sp], loaded);
                            }
                            FIELD_KIND_LIST => {
                                let sym_val = b.ins().iconst(types::I32, sym.0 as i64);
                                let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                                let call = b.ins().call(
                                    fn_read_list_field,
                                    &[ctx_ptr, obj_id, sym_val, out_addr],
                                );
                                let ok = b.inst_results(call)[0];
                                let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                                let cont = b.create_block();
                                b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                                b.switch_to_block(cont);
                                let loaded =
                                    b.ins().load(ptr_ty, MemFlagsData::trusted(), out_addr, 0);
                                b.def_var(stack_list[sp], loaded);
                            }
                            FIELD_KIND_TRANSFORM => {
                                let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                                let call = b
                                    .ins()
                                    .call(fn_read_transform_ro, &[ctx_ptr, obj_id, out_addr]);
                                let ok = b.inst_results(call)[0];
                                let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                                let cont = b.create_block();
                                b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                                b.switch_to_block(cont);
                                let loaded =
                                    b.ins().load(types::I32, MemFlagsData::trusted(), out_addr, 0);
                                b.def_var(stack_obj[sp], loaded);
                            }
                            _ => unreachable!(),
                        }
                    }
                }
                Op::AddSlotField(s, ic) => {
                    let idx = s as usize;
                    let (top_v, top_t) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    require_num(&mut b, top_t, bailout_block);
                    let sym = cp.field_ics.read(ic as usize, |x| x.sym);
                    let loaded_v = if sym == sym::LEN {
                        let lp = b.use_var(slot_list[idx]);
                        self.emit_list_len_inline(b, lp, bailout_block)
                    } else if analyzed.slot_kinds[idx] == SLOT_KIND_TRANSFORM {
                        let mat_id = b.use_var(slot_obj[idx]);
                        let (lv, _lt) = self.emit_read_transform_component(
                            b,
                            mat_id,
                            sym,
                            analyzed.mono_cache_slots[pc],
                            bailout_block,
                        );
                        lv
                    } else {
                        let obj_id = b.use_var(slot_obj[idx]);
                        let (lv, lt) = if let Some(ci) = coord_index_for_sym(sym) {
                            self.emit_read_coord_inline(b, obj_id, ci, bailout_block)
                        } else {
                            self.emit_read_field_inline(
                                b,
                                obj_id,
                                sym,
                                analyzed.mono_cache_slots[pc],
                                bailout_block,
                            )
                        };
                        require_num(&mut b, lt, bailout_block);
                        lv
                    };
                    let sum = b.ins().fadd(top_v, loaded_v);
                    push_num(&mut b, sp - 1, sum);
                }
                Op::LoadSelfField(ic) => {
                    let obj_id = src_obj_val;
                    let sym = cp.field_ics.read(ic as usize, |x| x.sym);
                    match analyzed.field_kinds[pc] {
                        FIELD_KIND_NUM => {
                            let (lv, lt) = if let Some(ci) = coord_index_for_sym(sym) {
                                self.emit_read_coord_inline(b, obj_id, ci, bailout_block)
                            } else {
                                self.emit_read_field_inline(
                                    b,
                                    obj_id,
                                    sym,
                                    analyzed.mono_cache_slots[pc],
                                    bailout_block,
                                )
                            };
                            push_val_tag(&mut b, sp, lv, lt);
                        }
                        FIELD_KIND_OBJ => {
                            let sym_val = b.ins().iconst(types::I32, sym.0 as i64);
                            let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                            let call = b.ins().call(
                                fn_read_obj_field,
                                &[ctx_ptr, obj_id, sym_val, out_addr],
                            );
                            let ok = b.inst_results(call)[0];
                            let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                            let cont = b.create_block();
                            b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                            b.switch_to_block(cont);
                            let loaded =
                                b.ins().load(types::I32, MemFlagsData::trusted(), out_addr, 0);
                            b.def_var(stack_obj[sp], loaded);
                        }
                        FIELD_KIND_LIST => {
                            let sym_val = b.ins().iconst(types::I32, sym.0 as i64);
                            let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                            let call = b.ins().call(
                                fn_read_list_field,
                                &[ctx_ptr, obj_id, sym_val, out_addr],
                            );
                            let ok = b.inst_results(call)[0];
                            let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                            let cont = b.create_block();
                            b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                            b.switch_to_block(cont);
                            let loaded =
                                b.ins().load(ptr_ty, MemFlagsData::trusted(), out_addr, 0);
                            b.def_var(stack_list[sp], loaded);
                        }
                        FIELD_KIND_TRANSFORM => {
                            let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                            let call = b
                                .ins()
                                .call(fn_read_transform_ro, &[ctx_ptr, obj_id, out_addr]);
                            let ok = b.inst_results(call)[0];
                            let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                            let cont = b.create_block();
                            b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                            b.switch_to_block(cont);
                            let loaded =
                                b.ins().load(types::I32, MemFlagsData::trusted(), out_addr, 0);
                            b.def_var(stack_obj[sp], loaded);
                        }
                        _ => unreachable!(),
                    }
                }
                Op::LoadInstanceVar(si) => {
                    let obj_id = src_obj_val;
                    let sym = cp.syms[si as usize].0;
                    match analyzed.field_kinds[pc] {
                        FIELD_KIND_NUM => {
                            let cache_idx = analyzed.mono_cache_slots[pc];
                            let (lv, lt) =
                                self.emit_read_field_inline(b, obj_id, sym, cache_idx, bailout_block);
                            push_val_tag(&mut b, sp, lv, lt);
                        }
                        FIELD_KIND_OBJ => {
                            let sym_val = b.ins().iconst(types::I32, sym.0 as i64);
                            let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                            let call = b.ins().call(
                                fn_read_obj_field,
                                &[ctx_ptr, obj_id, sym_val, out_addr],
                            );
                            let ok = b.inst_results(call)[0];
                            let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                            let cont = b.create_block();
                            b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                            b.switch_to_block(cont);
                            let loaded =
                                b.ins().load(types::I32, MemFlagsData::trusted(), out_addr, 0);
                            b.def_var(stack_obj[sp], loaded);
                        }
                        FIELD_KIND_LIST => {
                            let sym_val = b.ins().iconst(types::I32, sym.0 as i64);
                            let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                            let call = b.ins().call(
                                fn_read_list_field,
                                &[ctx_ptr, obj_id, sym_val, out_addr],
                            );
                            let ok = b.inst_results(call)[0];
                            let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                            let cont = b.create_block();
                            b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                            b.switch_to_block(cont);
                            let loaded =
                                b.ins().load(ptr_ty, MemFlagsData::trusted(), out_addr, 0);
                            b.def_var(stack_list[sp], loaded);
                        }
                        _ => unreachable!(),
                    }
                }
                Op::GetField(ic) => {
                    let base_k = entry_st.stack[sp - 1];
                    let sym = cp.field_ics.read(ic as usize, |x| x.sym);
                    if base_k == ValKind::Null {
                        b.ins().jump(bailout_block, &[]);
                        terminated = true;
                    } else if base_k == ValKind::List {
                        let lp = b.use_var(stack_list[sp - 1]);
                        let loaded = self.emit_list_len_inline(b, lp, bailout_block);
                        push_num(&mut b, sp - 1, loaded);
                    } else if base_k == ValKind::Transform {
                        let mat_id = b.use_var(stack_obj[sp - 1]);
                        let (lv, lt) = self.emit_read_transform_component(
                            b,
                            mat_id,
                            sym,
                            analyzed.mono_cache_slots[pc],
                            bailout_block,
                        );
                        push_val_tag(&mut b, sp - 1, lv, lt);
                    } else {
                        let obj_id = b.use_var(stack_obj[sp - 1]);
                        match analyzed.field_kinds[pc] {
                            FIELD_KIND_NUM => {
                                let (lv, lt) = if let Some(ci) = coord_index_for_sym(sym) {
                                    self.emit_read_coord_inline(b, obj_id, ci, bailout_block)
                                } else {
                                    self.emit_read_field_inline(
                                        b,
                                        obj_id,
                                        sym,
                                        analyzed.mono_cache_slots[pc],
                                        bailout_block,
                                    )
                                };
                                push_val_tag(&mut b, sp - 1, lv, lt);
                            }
                            FIELD_KIND_OBJ => {
                                let sym_val = b.ins().iconst(types::I32, sym.0 as i64);
                                let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                                let call = b.ins().call(
                                    fn_read_obj_field,
                                    &[ctx_ptr, obj_id, sym_val, out_addr],
                                );
                                let ok = b.inst_results(call)[0];
                                let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                                let cont = b.create_block();
                                b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                                b.switch_to_block(cont);
                                let loaded =
                                    b.ins().load(types::I32, MemFlagsData::trusted(), out_addr, 0);
                                b.def_var(stack_obj[sp - 1], loaded);
                            }
                            FIELD_KIND_LIST => {
                                let sym_val = b.ins().iconst(types::I32, sym.0 as i64);
                                let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                                let call = b.ins().call(
                                    fn_read_list_field,
                                    &[ctx_ptr, obj_id, sym_val, out_addr],
                                );
                                let ok = b.inst_results(call)[0];
                                let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                                let cont = b.create_block();
                                b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                                b.switch_to_block(cont);
                                let loaded =
                                    b.ins().load(ptr_ty, MemFlagsData::trusted(), out_addr, 0);
                                b.def_var(stack_list[sp - 1], loaded);
                            }
                            FIELD_KIND_TRANSFORM => {
                                let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                                let call = b
                                    .ins()
                                    .call(fn_read_transform_ro, &[ctx_ptr, obj_id, out_addr]);
                                let ok = b.inst_results(call)[0];
                                let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                                let cont = b.create_block();
                                b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                                b.switch_to_block(cont);
                                let loaded =
                                    b.ins().load(types::I32, MemFlagsData::trusted(), out_addr, 0);
                                b.def_var(stack_obj[sp - 1], loaded);
                            }
                            _ => unreachable!(),
                        }
                    }
                }
                // Expansion A1: Side-effect-safe pure-data numeric field writes
                Op::StoreSelfField(ic) => {
                    let sym = cp.field_ics.read(ic as usize, |x| x.sym);
                    let (rv, rt) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    let _ = self.emit_write_field_inline(
                        b,
                        src_obj_val,
                        sym,
                        analyzed.mono_cache_slots[pc],
                        AssignOp::Assign,
                        rv,
                        rt,
                        bailout_block,
                    );
                }
                Op::SelfFieldCompound(ic16, aop) | Op::SelfFieldCompoundPop(ic16, aop) => {
                    let sym = cp.field_ics.read(ic16 as usize, |x| x.sym);
                    let (rv, rt) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    let new_v = self.emit_write_field_inline(
                        b,
                        src_obj_val,
                        sym,
                        analyzed.mono_cache_slots[pc],
                        aop,
                        rv,
                        rt,
                        bailout_block,
                    );
                    if matches!(op, Op::SelfFieldCompound(_, _)) {
                        push_num(&mut b, sp - 1, new_v);
                    }
                }
                Op::SetField(ic) | Op::SetFieldPop(ic) => {
                    let sym = cp.field_ics.read(ic as usize, |x| x.sym);
                    let obj_id = read_obj_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    let (rv, rt) = read_num_or_null(&mut b, sp - 2, entry_st.stack[sp - 2]);
                    let new_v = self.emit_write_field_inline(
                        b,
                        obj_id,
                        sym,
                        analyzed.mono_cache_slots[pc],
                        AssignOp::Assign,
                        rv,
                        rt,
                        bailout_block,
                    );
                    if matches!(op, Op::SetField(_)) {
                        push_num(&mut b, sp - 2, new_v);
                    }
                }
                Op::FieldCompound(packed) => {
                    let (ic_idx, aop) = unpack_slot_op(packed);
                    let sym = cp.field_ics.read(ic_idx, |x| x.sym);
                    let obj_id = read_obj_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    let (rv, rt) = read_num_or_null(&mut b, sp - 2, entry_st.stack[sp - 2]);
                    let new_v = self.emit_write_field_inline(
                        b,
                        obj_id,
                        sym,
                        analyzed.mono_cache_slots[pc],
                        aop,
                        rv,
                        rt,
                        bailout_block,
                    );
                    push_num(&mut b, sp - 2, new_v);
                }

                // Expansion B1: Speculatively inlined small DM proc calls
                Op::CallGlobalPos(_)
                | Op::CallUnscopedPos(_)
                | Op::CallProcPos(_)
                | Op::SelfMethod0(_)
                | Op::SlotMethod0(_, _) => {
                    let plan = analyzed.inlined_calls[pc].as_ref().unwrap();
                    let arg_base = sp - plan.argc;
                    let result_slot = if matches!(op, Op::CallProcPos(_)) {
                        arg_base - 1
                    } else {
                        arg_base
                    };
                    let raw_recv = match op {
                        Op::CallProcPos(_) => {
                            read_obj_or_null(&mut b, arg_base - 1, entry_st.stack[arg_base - 1])
                        }
                        Op::SlotMethod0(s, _) => b.use_var(slot_obj[s as usize]),
                        _ => src_obj_val,
                    };
                    let callee_src =
                        self.emit_receiver_guard(b, plan.guard, raw_recv, bailout_block);

                    let callee = &plan.callee;
                    let c_an = &plan.analyzed;
                    let c_num_slots = c_an.slot_kinds.len();
                    let mut c_vars = BodySlotVars {
                        slot_val: Vec::with_capacity(c_num_slots),
                        slot_tag: Vec::with_capacity(c_num_slots),
                        slot_obj: Vec::with_capacity(c_num_slots),
                        slot_list: Vec::with_capacity(c_num_slots),
                        r_cur: Vec::with_capacity(c_an.max_ranges),
                        r_end: Vec::with_capacity(c_an.max_ranges),
                        r_step: Vec::with_capacity(c_an.max_ranges),
                    };
                    let fz = b.ins().f32const(0.0);
                    let f1 = b.ins().f32const(1.0);
                    let z8 = b.ins().iconst(types::I8, 0);
                    let o8 = b.ins().iconst(types::I8, 1);
                    let no32 = b.ins().iconst(types::I32, NULL_OBJ_ID as i64);
                    let zp = b.ins().iconst(ptr_ty, 0);
                    for s in 0..c_num_slots {
                        c_vars.slot_val.push(b.declare_var(types::F32));
                        c_vars.slot_tag.push(b.declare_var(types::I8));
                        c_vars.slot_obj.push(b.declare_var(types::I32));
                        c_vars.slot_list.push(b.declare_var(ptr_ty));
                        b.def_var(c_vars.slot_val[s], fz);
                        b.def_var(c_vars.slot_tag[s], z8);
                        b.def_var(c_vars.slot_obj[s], no32);
                        b.def_var(c_vars.slot_list[s], zp);
                        if s < callee.fixed_params {
                            let def_num = match callee.param_defaults.get(s).and_then(|d| d.as_ref()) {
                                Some(ParamDefault::Literal(Value::Num(dn))) => Some(*dn),
                                _ => None,
                            };
                            match c_an.slot_kinds[s] {
                                SLOT_KIND_NUM => {
                                    if s < plan.argc {
                                        let (av, at) = read_num_or_null(
                                            &mut b,
                                            arg_base + s,
                                            entry_st.stack[arg_base + s],
                                        );
                                        if let Some(dn) = def_num {
                                            let is_null = b.ins().icmp_imm_s(IntCC::Equal, at, 0);
                                            let dv = b.ins().f32const(dn);
                                            let iv = b.ins().select(is_null, dv, av);
                                            let it = b.ins().select(is_null, o8, at);
                                            b.def_var(c_vars.slot_val[s], iv);
                                            b.def_var(c_vars.slot_tag[s], it);
                                        } else {
                                            b.def_var(c_vars.slot_val[s], av);
                                            b.def_var(c_vars.slot_tag[s], at);
                                        }
                                    } else if let Some(dn) = def_num {
                                        let dv = b.ins().f32const(dn);
                                        b.def_var(c_vars.slot_val[s], dv);
                                        b.def_var(c_vars.slot_tag[s], o8);
                                    }
                                }
                                SLOT_KIND_OBJ => {
                                    if s < plan.argc {
                                        let id = read_obj_or_null(
                                            &mut b,
                                            arg_base + s,
                                            entry_st.stack[arg_base + s],
                                        );
                                        b.def_var(c_vars.slot_obj[s], id);
                                    }
                                }
                                SLOT_KIND_LIST => {
                                    if s < plan.argc {
                                        let lp = read_list_or_null(
                                            &mut b,
                                            arg_base + s,
                                            entry_st.stack[arg_base + s],
                                        );
                                        b.def_var(c_vars.slot_list[s], lp);
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    for d in 0..c_an.max_ranges {
                        c_vars.r_cur.push(b.declare_var(types::F32));
                        c_vars.r_end.push(b.declare_var(types::F32));
                        c_vars.r_step.push(b.declare_var(types::F32));
                        b.def_var(c_vars.r_cur[d], fz);
                        b.def_var(c_vars.r_end[d], fz);
                        b.def_var(c_vars.r_step[d], f1);
                    }

                    let ret_blk = b.create_block();
                    let ret_val = b.declare_var(types::F32);
                    let ret_tag = b.declare_var(types::I8);
                    let ret_obj = b.declare_var(types::I32);
                    b.def_var(ret_val, fz);
                    b.def_var(ret_tag, z8);
                    b.def_var(ret_obj, no32);

                    self.emit_body(
                        b,
                        vm,
                        callee,
                        &plan.callee_ops,
                        c_an,
                        &c_vars,
                        callee_src,
                        0,
                        ExitMode::Inlined {
                            ret_blk,
                            ret_kind: plan.ret_kind,
                            ret_val,
                            ret_tag,
                            ret_obj,
                            fail_blk: bailout_block,
                        },
                    );

                    b.switch_to_block(ret_blk);
                    let cur_ic = b.use_var(self.inlined_calls_var);
                    let next_ic = b.ins().iadd_imm_s(cur_ic, 1);
                    b.def_var(self.inlined_calls_var, next_ic);
                    match plan.ret_kind {
                        ValKind::Null => emit_write_null_all(&mut b, result_slot),
                        ValKind::NumOrNull => {
                            let rv = b.use_var(ret_val);
                            let rt = b.use_var(ret_tag);
                            push_val_tag(&mut b, result_slot, rv, rt);
                        }
                        ValKind::Obj => {
                            let rid = b.use_var(ret_obj);
                            b.def_var(stack_obj[result_slot], rid);
                        }
                        _ => unreachable!(),
                    }
                }
                Op::GetIndex => {
                    let (idx_v, idx_t) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    require_num(&mut b, idx_t, bailout_block);
                    let lp = read_list_or_null(&mut b, sp - 2, entry_st.stack[sp - 2]);
                    match analyzed.field_kinds[pc] {
                        FIELD_KIND_NUM => {
                            let (sval, stag) =
                                self.emit_list_get_num_inline(b, lp, idx_v, bailout_block);
                            push_val_tag(&mut b, sp - 2, sval, stag);
                        }
                        FIELD_KIND_OBJ => {
                            let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                            let call =
                                b.ins().call(fn_list_get_obj, &[ctx_ptr, lp, idx_v, out_addr]);
                            let ok = b.inst_results(call)[0];
                            let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                            let cont = b.create_block();
                            b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                            b.switch_to_block(cont);
                            let loaded =
                                b.ins().load(types::I32, MemFlagsData::trusted(), out_addr, 0);
                            b.def_var(stack_obj[sp - 2], loaded);
                        }
                        _ => unreachable!(),
                    }
                }
                Op::LoadSlotIndex(l, i) => {
                    let idx_v = b.use_var(slot_val[i as usize]);
                    let idx_t = b.use_var(slot_tag[i as usize]);
                    require_num(&mut b, idx_t, bailout_block);
                    let lp = b.use_var(slot_list[l as usize]);
                    match analyzed.field_kinds[pc] {
                        FIELD_KIND_NUM => {
                            let (sval, stag) =
                                self.emit_list_get_num_inline(b, lp, idx_v, bailout_block);
                            push_val_tag(&mut b, sp, sval, stag);
                        }
                        FIELD_KIND_OBJ => {
                            let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                            let call =
                                b.ins().call(fn_list_get_obj, &[ctx_ptr, lp, idx_v, out_addr]);
                            let ok = b.inst_results(call)[0];
                            let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                            let cont = b.create_block();
                            b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                            b.switch_to_block(cont);
                            let loaded =
                                b.ins().load(types::I32, MemFlagsData::trusted(), out_addr, 0);
                            b.def_var(stack_obj[sp], loaded);
                        }
                        _ => unreachable!(),
                    }
                }
                Op::SetIndex | Op::SetIndexPop => {
                    let (idx_v, idx_t) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    require_num(&mut b, idx_t, bailout_block);
                    let lp = read_list_or_null(&mut b, sp - 2, entry_st.stack[sp - 2]);
                    let (val_v, val_t) = read_num_or_null(&mut b, sp - 3, entry_st.stack[sp - 3]);
                    self.emit_list_set_num_inline(b, lp, idx_v, val_v, val_t, bailout_block);
                }
                Op::SetSlotIndexPop(l, i) => {
                    let idx_v = b.use_var(slot_val[i as usize]);
                    let idx_t = b.use_var(slot_tag[i as usize]);
                    require_num(&mut b, idx_t, bailout_block);
                    let lp = b.use_var(slot_list[l as usize]);
                    let (val_v, val_t) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    self.emit_list_set_num_inline(b, lp, idx_v, val_v, val_t, bailout_block);
                }

                Op::Add => {
                    let (a, lt) = read_num_or_null(&mut b, sp - 2, entry_st.stack[sp - 2]);
                    let (r, rt) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    require_both_num(&mut b, lt, rt, bailout_block);
                    let out = b.ins().fadd(a, r);
                    push_num(&mut b, sp - 2, out);
                }
                Op::Sub => {
                    let (a, _) = read_num_or_null(&mut b, sp - 2, entry_st.stack[sp - 2]);
                    let (r, _) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    let out = b.ins().fsub(a, r);
                    push_num(&mut b, sp - 2, out);
                }
                Op::Mul => {
                    let (a, lt) = read_num_or_null(&mut b, sp - 2, entry_st.stack[sp - 2]);
                    let (r, rt) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    let both_t = b.ins().band(lt, rt);
                    let both_num = b.ins().icmp_imm_s(IntCC::NotEqual, both_t, 0);
                    let prod = b.ins().fmul(a, r);
                    let fz = b.ins().f32const(0.0);
                    let out = b.ins().select(both_num, prod, fz);
                    push_num(&mut b, sp - 2, out);
                }
                Op::Div => {
                    let (a, lt) = read_num_or_null(&mut b, sp - 2, entry_st.stack[sp - 2]);
                    let (r, rt) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    require_both_num(&mut b, lt, rt, bailout_block);
                    let fz = b.ins().f32const(0.0);
                    let is_zero = b.ins().fcmp(FloatCC::Equal, r, fz);
                    let cont = b.create_block();
                    b.ins().brif(is_zero, bailout_block, &[], cont, &[]);
                    b.switch_to_block(cont);
                    let out = b.ins().fdiv(a, r);
                    push_num(&mut b, sp - 2, out);
                }
                Op::Mod => {
                    let (a, lt) = read_num_or_null(&mut b, sp - 2, entry_st.stack[sp - 2]);
                    let (r, rt) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    require_both_num(&mut b, lt, rt, bailout_block);
                    let lim = b.ins().f32const(2147483648.0);
                    let abs_a = b.ins().fabs(a);
                    let abs_r = b.ins().fabs(r);
                    let ok_a = b.ins().fcmp(FloatCC::LessThan, abs_a, lim);
                    let ok_r = b.ins().fcmp(FloatCC::LessThan, abs_r, lim);
                    let in_range = b.ins().band(ok_a, ok_r);
                    let ia = b.ins().fcvt_to_sint_sat(types::I64, a);
                    let ib = b.ins().fcvt_to_sint_sat(types::I64, r);
                    let nz_b = b.ins().icmp_imm_s(IntCC::NotEqual, ib, 0);
                    let ok = b.ins().band(in_range, nz_b);
                    let cont = b.create_block();
                    b.ins().brif(ok, cont, &[], bailout_block, &[]);
                    b.switch_to_block(cont);
                    let rem = b.ins().srem(ia, ib);
                    let out = b.ins().fcvt_from_sint(types::F32, rem);
                    push_num(&mut b, sp - 2, out);
                }
                Op::Pow => {
                    let (a, lt) = read_num_or_null(&mut b, sp - 2, entry_st.stack[sp - 2]);
                    let (r, rt) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    require_both_num(&mut b, lt, rt, bailout_block);
                    let fz = b.ins().f32const(0.0);
                    let inf = b.ins().f32const(f32::INFINITY);
                    let a_neg = b.ins().fcmp(FloatCC::LessThan, a, fz);
                    let abs_r = b.ins().fabs(r);
                    let r_finite = b.ins().fcmp(FloatCC::LessThan, abs_r, inf);
                    let tr = b.ins().trunc(r);
                    let r_int = b.ins().fcmp(FloatCC::Equal, r, tr);
                    let valid_exp = b.ins().band(r_finite, r_int);
                    let o8 = b.ins().iconst(types::I8, 1);
                    let bad_exp = b.ins().bxor(valid_exp, o8);
                    let bad = b.ins().band(a_neg, bad_exp);
                    let cont = b.create_block();
                    b.ins().brif(bad, bailout_block, &[], cont, &[]);
                    b.switch_to_block(cont);
                    let call = b.ins().call(fn_powf, &[a, r]);
                    let out = b.inst_results(call)[0];
                    push_num(&mut b, sp - 2, out);
                }
                Op::FloatMod => {
                    let (a, lt) = read_num_or_null(&mut b, sp - 2, entry_st.stack[sp - 2]);
                    let (r, rt) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    require_both_num(&mut b, lt, rt, bailout_block);
                    let fz = b.ins().f32const(0.0);
                    let is_zero = b.ins().fcmp(FloatCC::Equal, r, fz);
                    let cont = b.create_block();
                    b.ins().brif(is_zero, bailout_block, &[], cont, &[]);
                    b.switch_to_block(cont);
                    let call = b.ins().call(fn_fmodf, &[a, r]);
                    let out = b.inst_results(call)[0];
                    push_num(&mut b, sp - 2, out);
                }
                Op::BitAnd | Op::BitOr | Op::BitXor | Op::LShift | Op::RShift => {
                    let (a, lt) = read_num_or_null(&mut b, sp - 2, entry_st.stack[sp - 2]);
                    let (r, rt) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    require_both_num(&mut b, lt, rt, bailout_block);
                    let out = self.emit_bit_binop(b, op, a, r, bailout_block);
                    push_num(&mut b, sp - 2, out);
                }
                Op::BitNot => {
                    let (a, _) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    let ia64 = b.ins().fcvt_to_sint_sat(types::I64, a);
                    let biased = b.ins().iadd_imm_s(ia64, 1 << 31);
                    let out_of_range = b.ins().ushr_imm_u(biased, 32);
                    let cont = b.create_block();
                    b.ins().brif(out_of_range, bailout_block, &[], cont, &[]);
                    b.switch_to_block(cont);
                    let ia = b.ins().ireduce(types::I32, ia64);
                    let not_ia = b.ins().bnot(ia);
                    let masked = b.ins().band_imm_s(not_ia, 0xFF_FFFF);
                    let out = b.ins().fcvt_from_sint(types::F32, masked);
                    push_num(&mut b, sp - 1, out);
                }
                Op::Eq | Op::NotEq => {
                    let lk = entry_st.stack[sp - 2];
                    let rk = entry_st.stack[sp - 1];
                    let eq = emit_dm_eq_values(&mut b, sp - 2, lk, sp - 1, rk);
                    let f1 = b.ins().f32const(1.0);
                    let f0 = b.ins().f32const(0.0);
                    let out = if matches!(op, Op::Eq) {
                        b.ins().select(eq, f1, f0)
                    } else {
                        b.ins().select(eq, f0, f1)
                    };
                    push_num(&mut b, sp - 2, out);
                }
                Op::Equiv | Op::NotEquiv => {
                    let lk = entry_st.stack[sp - 2];
                    let rk = entry_st.stack[sp - 1];
                    let eq = if matches!(lk, ValKind::Obj) || matches!(rk, ValKind::Obj) {
                        let a = read_obj_or_null(&mut b, sp - 2, lk);
                        let r = read_obj_or_null(&mut b, sp - 1, rk);
                        let call = b.ins().call(fn_equiv_obj, &[ctx_ptr, a, r]);
                        let res = b.inst_results(call)[0];
                        let bad = b.ins().icmp_imm_s(IntCC::SignedLessThan, res, 0);
                        let cont = b.create_block();
                        b.ins().brif(bad, bailout_block, &[], cont, &[]);
                        b.switch_to_block(cont);
                        b.ins().icmp_imm_s(IntCC::NotEqual, res, 0)
                    } else {
                        emit_dm_eq_values(&mut b, sp - 2, lk, sp - 1, rk)
                    };
                    let f1 = b.ins().f32const(1.0);
                    let f0 = b.ins().f32const(0.0);
                    let out = if matches!(op, Op::Equiv) {
                        b.ins().select(eq, f1, f0)
                    } else {
                        b.ins().select(eq, f0, f1)
                    };
                    push_num(&mut b, sp - 2, out);
                }
                Op::Less | Op::Greater | Op::LessEq | Op::GreaterEq => {
                    // Null coerces to 0.0 in DM numeric relational comparisons.
                    let (a, _) = read_num_or_null(&mut b, sp - 2, entry_st.stack[sp - 2]);
                    let (r, _) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    let cc = match op {
                        Op::Less => FloatCC::LessThan,
                        Op::Greater => FloatCC::GreaterThan,
                        Op::LessEq => FloatCC::LessThanOrEqual,
                        _ => FloatCC::GreaterThanOrEqual,
                    };
                    let cmp = b.ins().fcmp(cc, a, r);
                    let f1 = b.ins().f32const(1.0);
                    let f0 = b.ins().f32const(0.0);
                    let out = b.ins().select(cmp, f1, f0);
                    push_num(&mut b, sp - 2, out);
                }
                Op::LessOrGreater => {
                    let (a, _) = read_num_or_null(&mut b, sp - 2, entry_st.stack[sp - 2]);
                    let (r, _) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    let is_lt = b.ins().fcmp(FloatCC::LessThan, a, r);
                    let is_gt = b.ins().fcmp(FloatCC::GreaterThan, a, r);
                    let fm1 = b.ins().f32const(-1.0);
                    let f0 = b.ins().f32const(0.0);
                    let f1 = b.ins().f32const(1.0);
                    let gt_or_eq = b.ins().select(is_gt, f1, f0);
                    let out = b.ins().select(is_lt, fm1, gt_or_eq);
                    push_num(&mut b, sp - 2, out);
                }
                Op::InRange => {
                    let (val, _) = read_num_or_null(&mut b, sp - 3, entry_st.stack[sp - 3]);
                    let (lo, _) = read_num_or_null(&mut b, sp - 2, entry_st.stack[sp - 2]);
                    let (hi, _) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    let ge = b.ins().fcmp(FloatCC::GreaterThanOrEqual, val, lo);
                    let le = b.ins().fcmp(FloatCC::LessThanOrEqual, val, hi);
                    let ok = b.ins().band(ge, le);
                    let f1 = b.ins().f32const(1.0);
                    let f0 = b.ins().f32const(0.0);
                    let out = b.ins().select(ok, f1, f0);
                    push_num(&mut b, sp - 3, out);
                }
                Op::Neg => {
                    // `-null` is `-0.0` in DM, matching `fneg(0.0)`.
                    let (v, _) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    let out = b.ins().fneg(v);
                    push_num(&mut b, sp - 1, out);
                }
                Op::Not => {
                    let truthy = emit_stack_truthy(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    let f0 = b.ins().f32const(0.0);
                    let f1 = b.ins().f32const(1.0);
                    let out = b.ins().select(truthy, f0, f1);
                    push_num(&mut b, sp - 1, out);
                }
                Op::IsTypeDeclared(_) => {
                    let vk = entry_st.stack[sp - 1];
                    let f0 = b.ins().f32const(0.0);
                    let f1 = b.ins().f32const(1.0);
                    let out = match analyzed.declared_types[pc].unwrap() {
                        Some(ty) => {
                            let ty_idx = ty.index() as u32;
                            match vk {
                                ValKind::Obj => {
                                    let id = b.use_var(stack_obj[sp - 1]);
                                    self.emit_istype_obj_path(b, id, ty_idx)
                                }
                                ValKind::List => {
                                    let lp = b.use_var(stack_list[sp - 1]);
                                    self.emit_istype_list_path(b, lp, ty_idx, bailout_block)
                                }
                                ValKind::Transform => {
                                    if vm.ty_matrix.is_some_and(|mt| vm.is_subtype(mt, ty)) {
                                        let id = b.use_var(stack_obj[sp - 1]);
                                        let nn = b
                                            .ins()
                                            .icmp_imm_s(IntCC::NotEqual, id, NULL_OBJ_ID as i64);
                                        b.ins().select(nn, f1, f0)
                                    } else {
                                        f0
                                    }
                                }
                                ValKind::Null | ValKind::NumOrNull => f0,
                                ValKind::Path(_) => unreachable!(),
                            }
                        }
                        None => match vk {
                            ValKind::Null => f0,
                            ValKind::NumOrNull => {
                                let t = b.use_var(stack_tag[sp - 1]);
                                let nn = b.ins().icmp_imm_s(IntCC::NotEqual, t, 0);
                                b.ins().select(nn, f1, f0)
                            }
                            ValKind::Obj | ValKind::Transform => {
                                let id = b.use_var(stack_obj[sp - 1]);
                                let nn = b
                                    .ins()
                                    .icmp_imm_s(IntCC::NotEqual, id, NULL_OBJ_ID as i64);
                                b.ins().select(nn, f1, f0)
                            }
                            ValKind::List => {
                                let lp = b.use_var(stack_list[sp - 1]);
                                let nn = b.ins().icmp_imm_s(IntCC::NotEqual, lp, 0);
                                b.ins().select(nn, f1, f0)
                            }
                            ValKind::Path(_) => unreachable!(),
                        },
                    };
                    push_num(&mut b, sp - 1, out);
                }

                Op::CallNative(nop, argc) => {
                    let base = sp - argc as usize;
                    let f0 = b.ins().f32const(0.0);
                    let f1 = b.ins().f32const(1.0);
                    match nop {
                        NativeOp::Min | NativeOp::Max => {
                            // Exact reverse-order `numeric_extremum`: preserves `Null` return
                            // and breaks `0.0` vs `Null` ties in favor of `Num(0.0)`.
                            let cc = if matches!(nop, NativeOp::Max) {
                                FloatCC::GreaterThan
                            } else {
                                FloatCC::LessThan
                            };
                            let last = base + argc as usize - 1;
                            let (mut best_v, mut best_t) =
                                read_num_or_null(&mut b, last, entry_st.stack[last]);
                            for k in (0..argc as usize - 1).rev() {
                                let (v, vt) =
                                    read_num_or_null(&mut b, base + k, entry_st.stack[base + k]);
                                let strict = b.ins().fcmp(cc, v, best_v);
                                let v_zero = b.ins().fcmp(FloatCC::Equal, v, f0);
                                let v_num = b.ins().icmp_imm_s(IntCC::NotEqual, vt, 0);
                                let best_null = b.ins().icmp_imm_s(IntCC::Equal, best_t, 0);
                                let tie_num = b.ins().band(v_zero, v_num);
                                let tie_beats = b.ins().band(tie_num, best_null);
                                let take = b.ins().bor(strict, tie_beats);
                                best_v = b.ins().select(take, v, best_v);
                                best_t = b.ins().select(take, vt, best_t);
                            }
                            push_val_tag(&mut b, base, best_v, best_t);
                        }
                        NativeOp::IsNull => {
                            let out = match entry_st.stack[base] {
                                ValKind::Null => f1,
                                ValKind::Path(_) => f0,
                                ValKind::NumOrNull => {
                                    let t = b.use_var(stack_tag[base]);
                                    let isn = b.ins().icmp_imm_s(IntCC::Equal, t, 0);
                                    b.ins().select(isn, f1, f0)
                                }
                                ValKind::Obj | ValKind::Transform => {
                                    let id = b.use_var(stack_obj[base]);
                                    let isn = b
                                        .ins()
                                        .icmp_imm_s(IntCC::Equal, id, NULL_OBJ_ID as i64);
                                    b.ins().select(isn, f1, f0)
                                }
                                ValKind::List => {
                                    let lp = b.use_var(stack_list[base]);
                                    let isn = b.ins().icmp_imm_s(IntCC::Equal, lp, 0);
                                    b.ins().select(isn, f1, f0)
                                }
                            };
                            push_num(&mut b, base, out);
                        }
                        NativeOp::IsNum => {
                            let out = match entry_st.stack[base] {
                                ValKind::NumOrNull => {
                                    let t = b.use_var(stack_tag[base]);
                                    let is_n = b.ins().icmp_imm_s(IntCC::NotEqual, t, 0);
                                    b.ins().select(is_n, f1, f0)
                                }
                                _ => f0,
                            };
                            push_num(&mut b, base, out);
                        }
                        NativeOp::IsList => {
                            let out = match entry_st.stack[base] {
                                ValKind::List => {
                                    let lp = b.use_var(stack_list[base]);
                                    let is_l = b.ins().icmp_imm_s(IntCC::NotEqual, lp, 0);
                                    b.ins().select(is_l, f1, f0)
                                }
                                _ => f0,
                            };
                            push_num(&mut b, base, out);
                        }
                        NativeOp::IsText => {
                            push_num(&mut b, base, f0);
                        }
                        NativeOp::IsPath => {
                            let out = if argc == 1 {
                                if matches!(entry_st.stack[base], ValKind::Path(_)) {
                                    f1
                                } else {
                                    f0
                                }
                            } else {
                                match (entry_st.stack[base], entry_st.stack[base + 1]) {
                                    (ValKind::Path(p), ValKind::Path(parent)) => {
                                        if vm.is_subtype(
                                            NodeIndex::new(p as usize),
                                            NodeIndex::new(parent as usize),
                                        ) {
                                            f1
                                        } else {
                                            f0
                                        }
                                    }
                                    _ => f0,
                                }
                            };
                            push_num(&mut b, base, out);
                        }
                        NativeOp::IsMob
                        | NativeOp::IsObj
                        | NativeOp::IsTurf
                        | NativeOp::IsArea
                        | NativeOp::IsLoc
                        | NativeOp::IsMovable => {
                            let out = if entry_st.stack[base] == ValKind::Obj {
                                let mask: u32 = match nop {
                                    NativeOp::IsMob => 1 << (Kind::Mob as u8),
                                    NativeOp::IsObj => {
                                        (1 << (Kind::Obj as u8)) | (1 << (Kind::Movable as u8))
                                    }
                                    NativeOp::IsTurf => 1 << (Kind::Turf as u8),
                                    NativeOp::IsArea => 1 << (Kind::Area as u8),
                                    NativeOp::IsLoc => {
                                        (1 << (Kind::Atom as u8))
                                            | (1 << (Kind::Movable as u8))
                                            | (1 << (Kind::Area as u8))
                                            | (1 << (Kind::Turf as u8))
                                            | (1 << (Kind::Obj as u8))
                                            | (1 << (Kind::Mob as u8))
                                    }
                                    NativeOp::IsMovable => {
                                        (1 << (Kind::Movable as u8))
                                            | (1 << (Kind::Obj as u8))
                                            | (1 << (Kind::Mob as u8))
                                    }
                                    _ => unreachable!(),
                                };
                                let id = b.use_var(stack_obj[base]);
                                let k32 = self.emit_load_obj_kind(b, id);
                                let valid = b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, k32, 0);
                                let bit_one = b.ins().iconst(types::I32, 1);
                                let shifted = b.ins().ishl(bit_one, k32);
                                let masked = b.ins().band_imm_s(shifted, mask as i64);
                                let hit = b.ins().icmp_imm_s(IntCC::NotEqual, masked, 0);
                                let ok = b.ins().band(valid, hit);
                                b.ins().select(ok, f1, f0)
                            } else {
                                f0
                            };
                            push_num(&mut b, base, out);
                        }
                        NativeOp::IsType => {
                            let vk = entry_st.stack[base];
                            let tk = entry_st.stack[base + 1];
                            let out = match (vk, tk) {
                                (ValKind::Obj, ValKind::Path(ty_idx)) => {
                                    let id = b.use_var(stack_obj[base]);
                                    self.emit_istype_obj_path(b, id, ty_idx)
                                }
                                (ValKind::Obj, ValKind::Obj) => {
                                    let id = b.use_var(stack_obj[base]);
                                    let tid = b.use_var(stack_obj[base + 1]);
                                    let call = b.ins().call(fn_istype_obj_obj, &[ctx_ptr, id, tid]);
                                    let res = b.inst_results(call)[0];
                                    let hit = b.ins().icmp_imm_s(IntCC::NotEqual, res, 0);
                                    b.ins().select(hit, f1, f0)
                                }
                                (ValKind::List, ValKind::Path(ty_idx)) => {
                                    let lp = b.use_var(stack_list[base]);
                                    self.emit_istype_list_path(b, lp, ty_idx, bailout_block)
                                }
                                (ValKind::Transform, ValKind::Path(ty_idx)) => {
                                    let ty = NodeIndex::new(ty_idx as usize);
                                    if vm.ty_matrix.is_some_and(|mt| vm.is_subtype(mt, ty)) {
                                        let id = b.use_var(stack_obj[base]);
                                        let nn = b
                                            .ins()
                                            .icmp_imm_s(IntCC::NotEqual, id, NULL_OBJ_ID as i64);
                                        b.ins().select(nn, f1, f0)
                                    } else {
                                        f0
                                    }
                                }
                                _ => f0,
                            };
                            push_num(&mut b, base, out);
                        }
                        NativeOp::GetStep => {
                            let obj_id = read_obj_or_null(&mut b, base, entry_st.stack[base]);
                            let (dir_v, _) =
                                read_num_or_null(&mut b, base + 1, entry_st.stack[base + 1]);
                            let call = b.ins().call(fn_get_step, &[ctx_ptr, obj_id, dir_v]);
                            let res_id = b.inst_results(call)[0];
                            b.def_var(stack_obj[base], res_id);
                        }
                        NativeOp::GetDist | NativeOp::GetDir => {
                            let id_a = read_obj_or_null(&mut b, base, entry_st.stack[base]);
                            let id_b =
                                read_obj_or_null(&mut b, base + 1, entry_st.stack[base + 1]);
                            let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                            let func = if matches!(nop, NativeOp::GetDist) {
                                fn_get_dist
                            } else {
                                fn_get_dir
                            };
                            let call = b.ins().call(func, &[ctx_ptr, id_a, id_b, out_addr]);
                            let ok = b.inst_results(call)[0];
                            let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                            let cont = b.create_block();
                            b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                            b.switch_to_block(cont);
                            let loaded = b
                                .ins()
                                .load(types::F32, MemFlagsData::trusted(), out_addr, 0);
                            push_num(&mut b, base, loaded);
                        }
                        NativeOp::Length => {
                            let out = match entry_st.stack[base] {
                                ValKind::List => {
                                    let lp = b.use_var(stack_list[base]);
                                    let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                                    let call = b.ins().call(fn_length_list, &[ctx_ptr, lp, out_addr]);
                                    let ok = b.inst_results(call)[0];
                                    let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                                    let cont = b.create_block();
                                    b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                                    b.switch_to_block(cont);
                                    b.ins()
                                        .load(types::F32, MemFlagsData::trusted(), out_addr, 0)
                                }
                                ValKind::Obj => {
                                    let id = b.use_var(stack_obj[base]);
                                    let call = b.ins().call(fn_length_obj_ok, &[ctx_ptr, id]);
                                    let ok = b.inst_results(call)[0];
                                    let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                                    let cont = b.create_block();
                                    b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                                    b.switch_to_block(cont);
                                    f0
                                }
                                _ => f0,
                            };
                            push_num(&mut b, base, out);
                        }
                        NativeOp::ValuesSum => {
                            let out = match entry_st.stack[base] {
                                ValKind::List => {
                                    let lp = b.use_var(stack_list[base]);
                                    let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                                    let call = b.ins().call(fn_values_sum, &[ctx_ptr, lp, out_addr]);
                                    let ok = b.inst_results(call)[0];
                                    let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                                    let cont = b.create_block();
                                    b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                                    b.switch_to_block(cont);
                                    b.ins()
                                        .load(types::F32, MemFlagsData::trusted(), out_addr, 0)
                                }
                                _ => f0,
                            };
                            push_num(&mut b, base, out);
                        }
                        NativeOp::Clamp => {
                            // `clamp` with any Null arg can return `Value::Null`; require all 3 Num.
                            let (a0, t0) = read_num_or_null(&mut b, base, entry_st.stack[base]);
                            let (a1, t1) =
                                read_num_or_null(&mut b, base + 1, entry_st.stack[base + 1]);
                            let (a2, t2) =
                                read_num_or_null(&mut b, base + 2, entry_st.stack[base + 2]);
                            let all_t = b.ins().band(t0, t1);
                            let all_t = b.ins().band(all_t, t2);
                            require_num(&mut b, all_t, bailout_block);
                            let call = b.ins().call(fn_clamp, &[a0, a1, a2]);
                            let out = b.inst_results(call)[0];
                            push_num(&mut b, base, out);
                        }
                        _ => {
                            // Scalar math builtins: Null coerces to 0.0 (`as_num().unwrap_or(0.0)`).
                            let (a0, _) = read_num_or_null(&mut b, base, entry_st.stack[base]);
                            let out = match nop {
                                NativeOp::Abs => b.ins().fabs(a0),
                                NativeOp::Floor => b.ins().floor(a0),
                                NativeOp::Ceil => b.ins().ceil(a0),
                                NativeOp::Round if argc == 1 => b.ins().floor(a0),
                                NativeOp::Round => {
                                    // Exact match to `natives::math::round_to(x, to)`:
                                    // `((f64::from(x) / to + 0.5).floor() * to) as f32`
                                    let (step, _) = read_num_or_null(
                                        &mut b,
                                        base + 1,
                                        entry_st.stack[base + 1],
                                    );
                                    let is_zero = b.ins().fcmp(FloatCC::Equal, step, f0);
                                    let cont = b.create_block();
                                    b.ins().brif(is_zero, bailout_block, &[], cont, &[]);
                                    b.switch_to_block(cont);
                                    let x64 = b.ins().fpromote(types::F64, a0);
                                    let to64 = b.ins().fpromote(types::F64, step);
                                    let half = b.ins().f64const(0.5);
                                    let q = b.ins().fdiv(x64, to64);
                                    let shifted = b.ins().fadd(q, half);
                                    let fl = b.ins().floor(shifted);
                                    let scaled = b.ins().fmul(fl, to64);
                                    b.ins().fdemote(types::F32, scaled)
                                }
                                NativeOp::Trunc => b.ins().trunc(a0),
                                NativeOp::Fract => {
                                    let abs_x = b.ins().fabs(a0);
                                    let inf = b.ins().f32const(f32::INFINITY);
                                    let is_inf = b.ins().fcmp(FloatCC::Equal, abs_x, inf);
                                    let tr = b.ins().trunc(a0);
                                    let frac = b.ins().fsub(a0, tr);
                                    b.ins().select(is_inf, f0, frac)
                                }
                                NativeOp::Sign => {
                                    let fm1 = b.ins().f32const(-1.0);
                                    let gt = b.ins().fcmp(FloatCC::GreaterThan, a0, f0);
                                    let lt = b.ins().fcmp(FloatCC::LessThan, a0, f0);
                                    let neg_or_zero = b.ins().select(lt, fm1, f0);
                                    b.ins().select(gt, f1, neg_or_zero)
                                }
                                NativeOp::IsInf => {
                                    let abs_x = b.ins().fabs(a0);
                                    let inf = b.ins().f32const(f32::INFINITY);
                                    let is_inf = b.ins().fcmp(FloatCC::Equal, abs_x, inf);
                                    b.ins().select(is_inf, f1, f0)
                                }
                                NativeOp::IsNan => {
                                    let is_nan = b.ins().fcmp(FloatCC::Unordered, a0, a0);
                                    b.ins().select(is_nan, f1, f0)
                                }
                                NativeOp::Sqrt => {
                                    let neg = b.ins().fcmp(FloatCC::LessThan, a0, f0);
                                    let cont = b.create_block();
                                    b.ins().brif(neg, bailout_block, &[], cont, &[]);
                                    b.switch_to_block(cont);
                                    b.ins().sqrt(a0)
                                }
                                NativeOp::Sin => {
                                    let call = b.ins().call(fn_sin, &[a0]);
                                    b.inst_results(call)[0]
                                }
                                NativeOp::Cos => {
                                    let call = b.ins().call(fn_cos, &[a0]);
                                    b.inst_results(call)[0]
                                }
                                NativeOp::Tan => {
                                    let call = b.ins().call(fn_tan, &[a0]);
                                    b.inst_results(call)[0]
                                }
                                NativeOp::ArcTan if argc == 1 => {
                                    let call = b.ins().call(fn_arctan1, &[a0]);
                                    b.inst_results(call)[0]
                                }
                                NativeOp::ArcTan => {
                                    let (a1, _) = read_num_or_null(
                                        &mut b,
                                        base + 1,
                                        entry_st.stack[base + 1],
                                    );
                                    let call = b.ins().call(fn_arctan2, &[a0, a1]);
                                    b.inst_results(call)[0]
                                }
                                NativeOp::Log if argc == 1 => {
                                    let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                                    let call = b.ins().call(fn_log1, &[a0, out_addr]);
                                    let ok = b.inst_results(call)[0];
                                    let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                                    let cont = b.create_block();
                                    b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                                    b.switch_to_block(cont);
                                    b.ins()
                                        .load(types::F32, MemFlagsData::trusted(), out_addr, 0)
                                }
                                NativeOp::Log => {
                                    let (a1, _) = read_num_or_null(
                                        &mut b,
                                        base + 1,
                                        entry_st.stack[base + 1],
                                    );
                                    let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                                    let call = b.ins().call(fn_log2, &[a0, a1, out_addr]);
                                    let ok = b.inst_results(call)[0];
                                    let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                                    let cont = b.create_block();
                                    b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                                    b.switch_to_block(cont);
                                    b.ins()
                                        .load(types::F32, MemFlagsData::trusted(), out_addr, 0)
                                }
                                NativeOp::Lerp => {
                                    let (a1, _) = read_num_or_null(
                                        &mut b,
                                        base + 1,
                                        entry_st.stack[base + 1],
                                    );
                                    let (t, _) = read_num_or_null(
                                        &mut b,
                                        base + 2,
                                        entry_st.stack[base + 2],
                                    );
                                    let diff = b.ins().fsub(a1, a0);
                                    let scaled = b.ins().fmul(diff, t);
                                    let mid = b.ins().fadd(a0, scaled);
                                    let is_one = b.ins().fcmp(FloatCC::Equal, t, f1);
                                    let r1 = b.ins().select(is_one, a1, mid);
                                    let is_zero = b.ins().fcmp(FloatCC::Equal, t, f0);
                                    b.ins().select(is_zero, a0, r1)
                                }
                                _ => unreachable!(),
                            };
                            push_num(&mut b, base, out);
                        }
                    }
                }

                Op::RangeInit => {
                    let (start, t0) = read_num_or_null(&mut b, sp - 3, entry_st.stack[sp - 3]);
                    let (end, t1) = read_num_or_null(&mut b, sp - 2, entry_st.stack[sp - 2]);
                    let (step, t2) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    let all_t = b.ins().band(t0, t1);
                    let all_t = b.ins().band(all_t, t2);
                    require_num(&mut b, all_t, bailout_block);
                    b.def_var(r_cur[rdepth], start);
                    b.def_var(r_end[rdepth], end);
                    b.def_var(r_step[rdepth], step);
                }
                Op::RangePop(_) => {}
                Op::RangeNext(exit_pc) | Op::RangeNextSlot(_, exit_pc) => {
                    let d = rdepth - 1;
                    let cur = b.use_var(r_cur[d]);
                    let end = b.use_var(r_end[d]);
                    let step = b.use_var(r_step[d]);
                    let fz = b.ins().f32const(0.0);
                    // NaN-safe positive/negative step check: matches `step > 0.0` / `step < 0.0`.
                    let pos_step = b.ins().fcmp(FloatCC::GreaterThan, step, fz);
                    let neg_step = b.ins().fcmp(FloatCC::LessThan, step, fz);
                    let le_end = b.ins().fcmp(FloatCC::LessThanOrEqual, cur, end);
                    let ge_end = b.ins().fcmp(FloatCC::GreaterThanOrEqual, cur, end);
                    let ok_pos = b.ins().band(pos_step, le_end);
                    let ok_neg = b.ins().band(neg_step, ge_end);
                    let active = b.ins().bor(ok_pos, ok_neg);
                    let exit_blk = resolve_target(&mut b, &mut exit_mode, exit_pc as usize);
                    let next_blk = resolve_target(&mut b, &mut exit_mode, next_pc);
                    let body_prep = b.create_block();
                    b.ins().brif(active, body_prep, &[], exit_blk, &[]);
                    b.switch_to_block(body_prep);
                    let next_cur = b.ins().fadd(cur, step);
                    b.def_var(r_cur[d], next_cur);
                    if let Op::RangeNextSlot(slot, _) = op {
                        let o8 = b.ins().iconst(types::I8, 1);
                        b.def_var(slot_val[slot as usize], cur);
                        b.def_var(slot_tag[slot as usize], o8);
                        mark_slot_dirty(&mut b, &exit_mode, slot as usize);
                    } else {
                        push_num(&mut b, sp, cur);
                    }
                    b.ins().jump(next_blk, &[]);
                    terminated = true;
                }

                Op::IterStart(spec_idx) => {
                    let lp = read_list_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    let d_val = b.ins().iconst(types::I32, idepth as i64);
                    let is_num_iter = match canonical_op(ops[pc + 1]) {
                        Op::IterNextSlot(next_s, _) => {
                            analyzed.slot_kinds[next_s as usize] == SLOT_KIND_NUM
                        }
                        _ => false,
                    };
                    let call = if is_num_iter {
                        let snap_v = b
                            .ins()
                            .iconst(types::I32, i64::from(analyzed.list_mutated_during_iter));
                        b.ins()
                            .call(fn_iter_start_val, &[ctx_ptr, lp, d_val, snap_v])
                    } else {
                        let sp_val = b.ins().iconst(types::I32, spec_idx as i64);
                        b.ins()
                            .call(fn_iter_start, &[ctx_ptr, lp, sp_val, d_val])
                    };
                    let ok = b.inst_results(call)[0];
                    let cont = b.create_block();
                    let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                    b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                    b.switch_to_block(cont);
                    let ptr_val = b.ins().load(
                        ptr_ty,
                        MemFlagsData::trusted(),
                        ctx_ptr,
                        off_iter_ptrs + (idepth as i32) * ptr_bytes,
                    );
                    let len_val = b.ins().load(
                        types::I64,
                        MemFlagsData::trusted(),
                        ctx_ptr,
                        off_iter_lens + (idepth as i32) * 8,
                    );
                    let z64 = b.ins().iconst(types::I64, 0);
                    b.def_var(it_ptr[idepth], ptr_val);
                    b.def_var(it_len[idepth], len_val);
                    b.def_var(it_idx[idepth], z64);
                }
                Op::IterPop(_) => {}
                Op::IterNextSlot(slot, exit_pc) => {
                    let d = idepth - 1;
                    let idx = b.use_var(it_idx[d]);
                    let len = b.use_var(it_len[d]);
                    let has_more = b.ins().icmp(IntCC::UnsignedLessThan, idx, len);
                    let exit_blk = resolve_target(&mut b, &mut exit_mode, exit_pc as usize);
                    let next_blk = resolve_target(&mut b, &mut exit_mode, next_pc);
                    let body_prep = b.create_block();
                    b.ins().brif(has_more, body_prep, &[], exit_blk, &[]);
                    b.switch_to_block(body_prep);
                    let base_ptr = b.use_var(it_ptr[d]);
                    if analyzed.slot_kinds[slot as usize] == SLOT_KIND_NUM {
                        let layout = self.val_write_layout.unwrap();
                        let byte_off = b.ins().ishl_imm_u(idx, 4);
                        let elem_ptr = b.ins().iadd(base_ptr, byte_off);
                        let vtag = b.ins().load(
                            types::I8,
                            MemFlagsData::trusted(),
                            elem_ptr,
                            layout.tag_off as i32,
                        );
                        let is_num = b
                            .ins()
                            .icmp_imm_s(IntCC::Equal, vtag, layout.num_tag as i64);
                        let num_blk = b.create_block();
                        let non_num_blk = if layout.null_tag.is_some() {
                            b.create_block()
                        } else {
                            bailout_block
                        };
                        b.ins().brif(is_num, num_blk, &[], non_num_blk, &[]);

                        b.switch_to_block(num_blk);
                        let loaded = b.ins().load(
                            types::F32,
                            MemFlagsData::trusted(),
                            elem_ptr,
                            layout.f32_off as i32,
                        );
                        let o8 = b.ins().iconst(types::I8, 1);
                        let next_idx = b.ins().iadd_imm_s(idx, 1);
                        b.def_var(it_idx[d], next_idx);
                        b.def_var(slot_val[slot as usize], loaded);
                        b.def_var(slot_tag[slot as usize], o8);
                        b.ins().jump(next_blk, &[]);

                        if let Some(null_tag) = layout.null_tag {
                            b.switch_to_block(non_num_blk);
                            let is_null =
                                b.ins().icmp_imm_s(IntCC::Equal, vtag, null_tag as i64);
                            let null_ok_blk = b.create_block();
                            b.ins().brif(is_null, null_ok_blk, &[], bailout_block, &[]);

                            b.switch_to_block(null_ok_blk);
                            let fz = b.ins().f32const(0.0);
                            let z8 = b.ins().iconst(types::I8, 0);
                            let next_idx = b.ins().iadd_imm_s(idx, 1);
                            b.def_var(it_idx[d], next_idx);
                            b.def_var(slot_val[slot as usize], fz);
                            b.def_var(slot_tag[slot as usize], z8);
                            b.ins().jump(next_blk, &[]);
                        }
                    } else {
                        let byte_off = b.ins().ishl_imm_u(idx, 2);
                        let elem_ptr = b.ins().iadd(base_ptr, byte_off);
                        let obj_id = b
                            .ins()
                            .load(types::I32, MemFlagsData::trusted(), elem_ptr, 0);
                        let next_idx = b.ins().iadd_imm_s(idx, 1);
                        b.def_var(it_idx[d], next_idx);
                        b.def_var(slot_obj[slot as usize], obj_id);
                        b.ins().jump(next_blk, &[]);
                    }
                    terminated = true;
                }

                Op::SwitchPush => {
                    let k = entry_st.stack[sp - 1];
                    match k {
                        ValKind::NumOrNull | ValKind::Null => {
                            let (v, t) = read_num_or_null(&mut b, sp - 1, k);
                            b.def_var(sw_val[swdepth], v);
                            b.def_var(sw_tag[swdepth], t);
                        }
                        ValKind::Obj => {
                            let id = b.use_var(stack_obj[sp - 1]);
                            b.def_var(sw_obj[swdepth], id);
                        }
                        _ => unreachable!(),
                    }
                }
                Op::SwitchPop => {}
                Op::SwitchMatchExact(target) => {
                    let d = swdepth - 1;
                    let sw_k = entry_st.switch_stack[d];
                    let case_k = entry_st.stack[sp - 1];
                    let eq = match sw_k {
                        ValKind::NumOrNull => {
                            let sv = b.use_var(sw_val[d]);
                            let st = b.use_var(sw_tag[d]);
                            let (cv, ct) = read_num_or_null(&mut b, sp - 1, case_k);
                            emit_dm_eq_num(&mut b, sv, st, cv, ct)
                        }
                        ValKind::Obj => {
                            let sid = b.use_var(sw_obj[d]);
                            let cid = read_obj_or_null(&mut b, sp - 1, case_k);
                            b.ins().icmp(IntCC::Equal, sid, cid)
                        }
                        _ => unreachable!(),
                    };
                    let target_blk = resolve_target(&mut b, &mut exit_mode, target as usize);
                    let next_blk = resolve_target(&mut b, &mut exit_mode, next_pc);
                    b.ins().brif(eq, target_blk, &[], next_blk, &[]);
                    terminated = true;
                }
                Op::SwitchMatchRange(target) => {
                    let d = swdepth - 1;
                    let sv = b.use_var(sw_val[d]);
                    let st = b.use_var(sw_tag[d]);
                    let (lo_v, _) = read_num_or_null(&mut b, sp - 2, entry_st.stack[sp - 2]);
                    let (hi_v, _) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    // Exact match to `vm_exec.rs`: input MUST be `Value::Num` (never Null),
                    // while `lo`/`hi` coerce Null to 0.0 via `.as_num()`.
                    let is_num = b.ins().icmp_imm_s(IntCC::NotEqual, st, 0);
                    let ge = b.ins().fcmp(FloatCC::GreaterThanOrEqual, sv, lo_v);
                    let le = b.ins().fcmp(FloatCC::LessThanOrEqual, sv, hi_v);
                    let in_bounds = b.ins().band(ge, le);
                    let ok = b.ins().band(is_num, in_bounds);
                    let target_blk = resolve_target(&mut b, &mut exit_mode, target as usize);
                    let next_blk = resolve_target(&mut b, &mut exit_mode, next_pc);
                    b.ins().brif(ok, target_blk, &[], next_blk, &[]);
                    terminated = true;
                }
                Op::SwitchTable(idx) => {
                    let d = swdepth - 1;
                    let sv = b.use_var(sw_val[d]);
                    let st = b.use_var(sw_tag[d]);
                    let tab = &cp.switch_tables[idx as usize];
                    let default_blk =
                        resolve_target(&mut b, &mut exit_mode, tab.default_target as usize);
                    let null_blk = tab.null_target.map_or(default_blk, |t| {
                        resolve_target(&mut b, &mut exit_mode, t as usize)
                    });
                    let is_null = b.ins().icmp_imm_s(IntCC::Equal, st, 0);
                    let num_blk = b.create_block();
                    b.ins().brif(is_null, null_blk, &[], num_blk, &[]);

                    b.switch_to_block(num_blk);
                    let fz = b.ins().f32const(0.0);
                    let is_zero = b.ins().fcmp(FloatCC::Equal, sv, fz);
                    let norm = b.ins().select(is_zero, fz, sv);
                    let bits_val = b.ins().bitcast(types::I32, MemFlagsData::new(), norm);
                    let mut raw_entries: Vec<(u32, u32)> =
                        tab.nums.iter().map(|(&k, &t)| (k, t)).collect();
                    raw_entries.sort_unstable_by_key(|&(k, _)| k);
                    let entries: Vec<(u32, Block)> = raw_entries
                        .into_iter()
                        .map(|(k, t)| (k, resolve_target(&mut b, &mut exit_mode, t as usize)))
                        .collect();
                    emit_switch_bsearch(b, bits_val, &entries, default_blk);
                    terminated = true;
                }

                Op::Jump(target) => {
                    let t = target as usize;
                    let target_blk = resolve_target(&mut b, &mut exit_mode, t);
                    if t <= pc {
                        let cur_b = b.use_var(budget_var);
                        let cur_be = b.use_var(backedge_var);
                        let next_be = b.ins().iadd_imm_s(cur_be, 1);
                        b.def_var(backedge_var, next_be);
                        let max_b = b.use_var(max_budget_var);
                        let ex_b = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, cur_b, max_b);
                        let ex_be =
                            b.ins()
                                .icmp(IntCC::UnsignedGreaterThanOrEqual, next_be, max_b);
                        let exceeded = b.ins().bor(ex_b, ex_be);
                        let limit_blk = match &mut exit_mode {
                            ExitMode::Osr(osr) if sp == 0 && swdepth == 0 && t == osr.header_pc => {
                                osr.guard_exit(b, osr.header_pc)
                            }
                            ExitMode::Osr(osr) => osr.guard_exit(b, entry_st.clean_pc),
                            _ => bailout_block,
                        };
                        b.ins().brif(exceeded, limit_blk, &[], target_blk, &[]);
                    } else {
                        b.ins().jump(target_blk, &[]);
                    }
                    terminated = true;
                }
                Op::JumpIfFalse(target) | Op::NotJumpIfFalse(target) => {
                    let truthy = emit_stack_truthy(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    let t = target as usize;
                    let real_target = resolve_target(&mut b, &mut exit_mode, t);
                    let next_blk = resolve_target(&mut b, &mut exit_mode, next_pc);
                    let backedge = (t <= pc).then(|| {
                        let check_blk = b.create_block();
                        let limit_blk = match &mut exit_mode {
                            ExitMode::Osr(osr) if sp == 1 && swdepth == 0 && t == osr.header_pc => {
                                osr.guard_exit(b, osr.header_pc)
                            }
                            ExitMode::Osr(osr) => osr.guard_exit(b, entry_st.clean_pc),
                            _ => bailout_block,
                        };
                        (check_blk, real_target, limit_blk)
                    });
                    let target_blk = backedge.map_or(real_target, |(cb, _, _)| cb);
                    if matches!(op, Op::JumpIfFalse(_)) {
                        b.ins().brif(truthy, next_blk, &[], target_blk, &[]);
                    } else {
                        b.ins().brif(truthy, target_blk, &[], next_blk, &[]);
                    }
                    if let Some((check_blk, dest_blk, limit_blk)) = backedge {
                        b.switch_to_block(check_blk);
                        let cur_b = b.use_var(budget_var);
                        let cur_be = b.use_var(backedge_var);
                        let next_be = b.ins().iadd_imm_s(cur_be, 1);
                        b.def_var(backedge_var, next_be);
                        let max_b = b.use_var(max_budget_var);
                        let ex_b = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, cur_b, max_b);
                        let ex_be =
                            b.ins()
                                .icmp(IntCC::UnsignedGreaterThanOrEqual, next_be, max_b);
                        let exceeded = b.ins().bor(ex_b, ex_be);
                        b.ins().brif(exceeded, limit_blk, &[], dest_blk, &[]);
                    }
                    terminated = true;
                }
                Op::SlotJumpIfFalse(slot, target) => {
                    let s = slot as usize;
                    let truthy = match analyzed.slot_kinds[s] {
                        SLOT_KIND_NUM => {
                            let v = b.use_var(slot_val[s]);
                            let t = b.use_var(slot_tag[s]);
                            emit_truthy_num(&mut b, v, t)
                        }
                        SLOT_KIND_OBJ | SLOT_KIND_TRANSFORM => {
                            let id = b.use_var(slot_obj[s]);
                            b.ins()
                                .icmp_imm_s(IntCC::NotEqual, id, NULL_OBJ_ID as i64)
                        }
                        SLOT_KIND_LIST => {
                            let lp = b.use_var(slot_list[s]);
                            b.ins().icmp_imm_s(IntCC::NotEqual, lp, 0)
                        }
                        _ => unreachable!(),
                    };
                    let t = target as usize;
                    let real_target = resolve_target(&mut b, &mut exit_mode, t);
                    let next_blk = resolve_target(&mut b, &mut exit_mode, next_pc);
                    let backedge = (t <= pc).then(|| {
                        let check_blk = b.create_block();
                        let limit_blk = match &mut exit_mode {
                            ExitMode::Osr(osr) if sp == 0 && swdepth == 0 && t == osr.header_pc => {
                                osr.guard_exit(b, osr.header_pc)
                            }
                            ExitMode::Osr(osr) => osr.guard_exit(b, entry_st.clean_pc),
                            _ => bailout_block,
                        };
                        (check_blk, real_target, limit_blk)
                    });
                    let target_blk = backedge.map_or(real_target, |(cb, _, _)| cb);
                    b.ins().brif(truthy, next_blk, &[], target_blk, &[]);
                    if let Some((check_blk, dest_blk, limit_blk)) = backedge {
                        b.switch_to_block(check_blk);
                        let cur_b = b.use_var(budget_var);
                        let cur_be = b.use_var(backedge_var);
                        let next_be = b.ins().iadd_imm_s(cur_be, 1);
                        b.def_var(backedge_var, next_be);
                        let max_b = b.use_var(max_budget_var);
                        let ex_b = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, cur_b, max_b);
                        let ex_be =
                            b.ins()
                                .icmp(IntCC::UnsignedGreaterThanOrEqual, next_be, max_b);
                        let exceeded = b.ins().bor(ex_b, ex_be);
                        b.ins().brif(exceeded, limit_blk, &[], dest_blk, &[]);
                    }
                    terminated = true;
                }
                Op::JumpIfFalseKeep(target) => {
                    let top = entry_st.stack[sp - 1];
                    let t = target as usize;
                    let real_target = resolve_target(&mut b, &mut exit_mode, t);
                    let backedge = (t <= pc).then(|| {
                        let check_blk = b.create_block();
                        let limit_blk = match &mut exit_mode {
                            ExitMode::Osr(osr) => osr.guard_exit(b, entry_st.clean_pc),
                            _ => bailout_block,
                        };
                        (check_blk, real_target, limit_blk)
                    });
                    let target_blk = backedge.map_or(real_target, |(cb, _, _)| cb);
                    match top {
                        ValKind::Null => {
                            emit_write_null_all(&mut b, sp - 1);
                            b.ins().jump(target_blk, &[]);
                        }
                        ValKind::Path(_) => {
                            let next_blk = resolve_target(&mut b, &mut exit_mode, next_pc);
                            b.ins().jump(next_blk, &[]);
                        }
                        ValKind::NumOrNull => {
                            let v = b.use_var(stack_val[sp - 1]);
                            let tag = b.use_var(stack_tag[sp - 1]);
                            let truthy = emit_truthy_num(&mut b, v, tag);
                            let next_blk = resolve_target(&mut b, &mut exit_mode, next_pc);
                            b.ins().brif(truthy, next_blk, &[], target_blk, &[]);
                        }
                        ValKind::Obj | ValKind::List | ValKind::Transform => {
                            let truthy = emit_stack_truthy(&mut b, sp - 1, top);
                            let next_blk = resolve_target(&mut b, &mut exit_mode, next_pc);
                            let falsy_blk = b.create_block();
                            b.ins().brif(truthy, next_blk, &[], falsy_blk, &[]);
                            b.switch_to_block(falsy_blk);
                            emit_write_null_all(&mut b, sp - 1);
                            b.ins().jump(target_blk, &[]);
                        }
                    }
                    if let Some((check_blk, dest_blk, limit_blk)) = backedge {
                        b.switch_to_block(check_blk);
                        let cur_b = b.use_var(budget_var);
                        let cur_be = b.use_var(backedge_var);
                        let next_be = b.ins().iadd_imm_s(cur_be, 1);
                        b.def_var(backedge_var, next_be);
                        let max_b = b.use_var(max_budget_var);
                        let ex_b = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, cur_b, max_b);
                        let ex_be =
                            b.ins()
                                .icmp(IntCC::UnsignedGreaterThanOrEqual, next_be, max_b);
                        let exceeded = b.ins().bor(ex_b, ex_be);
                        b.ins().brif(exceeded, limit_blk, &[], dest_blk, &[]);
                    }
                    terminated = true;
                }
                Op::JumpIfTrueKeep(target) => {
                    let top = entry_st.stack[sp - 1];
                    let t = target as usize;
                    let real_target = resolve_target(&mut b, &mut exit_mode, t);
                    let backedge = (t <= pc).then(|| {
                        let check_blk = b.create_block();
                        let limit_blk = match &mut exit_mode {
                            ExitMode::Osr(osr) => osr.guard_exit(b, entry_st.clean_pc),
                            _ => bailout_block,
                        };
                        (check_blk, real_target, limit_blk)
                    });
                    let target_blk = backedge.map_or(real_target, |(cb, _, _)| cb);
                    match top {
                        ValKind::Null => {
                            let next_blk = resolve_target(&mut b, &mut exit_mode, next_pc);
                            b.ins().jump(next_blk, &[]);
                        }
                        ValKind::Path(_) => {
                            b.ins().jump(target_blk, &[]);
                        }
                        ValKind::NumOrNull | ValKind::Obj | ValKind::List | ValKind::Transform => {
                            let truthy = emit_stack_truthy(&mut b, sp - 1, top);
                            let next_blk = resolve_target(&mut b, &mut exit_mode, next_pc);
                            b.ins().brif(truthy, target_blk, &[], next_blk, &[]);
                        }
                    }
                    if let Some((check_blk, dest_blk, limit_blk)) = backedge {
                        b.switch_to_block(check_blk);
                        let cur_b = b.use_var(budget_var);
                        let cur_be = b.use_var(backedge_var);
                        let next_be = b.ins().iadd_imm_s(cur_be, 1);
                        b.def_var(backedge_var, next_be);
                        let max_b = b.use_var(max_budget_var);
                        let ex_b = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, cur_b, max_b);
                        let ex_be =
                            b.ins()
                                .icmp(IntCC::UnsignedGreaterThanOrEqual, next_be, max_b);
                        let exceeded = b.ins().bor(ex_b, ex_be);
                        b.ins().brif(exceeded, limit_blk, &[], dest_blk, &[]);
                    }
                    terminated = true;
                }
                Op::JumpIfNullKeep(target) => {
                    let top = entry_st.stack[sp - 1];
                    let t = target as usize;
                    let real_target = resolve_target(&mut b, &mut exit_mode, t);
                    let backedge = (t <= pc).then(|| {
                        let check_blk = b.create_block();
                        let limit_blk = match &mut exit_mode {
                            ExitMode::Osr(osr) => osr.guard_exit(b, entry_st.clean_pc),
                            _ => bailout_block,
                        };
                        (check_blk, real_target, limit_blk)
                    });
                    let target_blk = backedge.map_or(real_target, |(cb, _, _)| cb);
                    match top {
                        ValKind::Null => {
                            emit_write_null_all(&mut b, sp - 1);
                            b.ins().jump(target_blk, &[]);
                        }
                        ValKind::Path(_) => {
                            let next_blk = resolve_target(&mut b, &mut exit_mode, next_pc);
                            b.ins().jump(next_blk, &[]);
                        }
                        ValKind::NumOrNull | ValKind::Obj | ValKind::List | ValKind::Transform => {
                            let is_null = match top {
                                ValKind::NumOrNull => {
                                    let tag = b.use_var(stack_tag[sp - 1]);
                                    b.ins().icmp_imm_s(IntCC::Equal, tag, 0)
                                }
                                ValKind::Obj | ValKind::Transform => {
                                    let id = b.use_var(stack_obj[sp - 1]);
                                    b.ins()
                                        .icmp_imm_s(IntCC::Equal, id, NULL_OBJ_ID as i64)
                                }
                                ValKind::List => {
                                    let lp = b.use_var(stack_list[sp - 1]);
                                    b.ins().icmp_imm_s(IntCC::Equal, lp, 0)
                                }
                                _ => unreachable!(),
                            };
                            let next_blk = resolve_target(&mut b, &mut exit_mode, next_pc);
                            let null_blk = b.create_block();
                            b.ins().brif(is_null, null_blk, &[], next_blk, &[]);
                            b.switch_to_block(null_blk);
                            emit_write_null_all(&mut b, sp - 1);
                            b.ins().jump(target_blk, &[]);
                        }
                    }
                    if let Some((check_blk, dest_blk, limit_blk)) = backedge {
                        b.switch_to_block(check_blk);
                        let cur_b = b.use_var(budget_var);
                        let cur_be = b.use_var(backedge_var);
                        let next_be = b.ins().iadd_imm_s(cur_be, 1);
                        b.def_var(backedge_var, next_be);
                        let max_b = b.use_var(max_budget_var);
                        let ex_b = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, cur_b, max_b);
                        let ex_be =
                            b.ins()
                                .icmp(IntCC::UnsignedGreaterThanOrEqual, next_be, max_b);
                        let exceeded = b.ins().bor(ex_b, ex_be);
                        b.ins().brif(exceeded, limit_blk, &[], dest_blk, &[]);
                    }
                    terminated = true;
                }
                Op::JumpIfEq(target) | Op::JumpIfNotEq(target) => {
                    let lk = entry_st.stack[sp - 2];
                    let rk = entry_st.stack[sp - 1];
                    let eq = emit_dm_eq_values(&mut b, sp - 2, lk, sp - 1, rk);
                    let t = target as usize;
                    let real_target = resolve_target(&mut b, &mut exit_mode, t);
                    let next_blk = resolve_target(&mut b, &mut exit_mode, next_pc);
                    let backedge = (t <= pc).then(|| {
                        let check_blk = b.create_block();
                        let limit_blk = match &mut exit_mode {
                            ExitMode::Osr(osr) if sp == 2 && swdepth == 0 && t == osr.header_pc => {
                                osr.guard_exit(b, osr.header_pc)
                            }
                            ExitMode::Osr(osr) => osr.guard_exit(b, entry_st.clean_pc),
                            _ => bailout_block,
                        };
                        (check_blk, real_target, limit_blk)
                    });
                    let target_blk = backedge.map_or(real_target, |(cb, _, _)| cb);
                    if matches!(op, Op::JumpIfEq(_)) {
                        b.ins().brif(eq, target_blk, &[], next_blk, &[]);
                    } else {
                        b.ins().brif(eq, next_blk, &[], target_blk, &[]);
                    }
                    if let Some((check_blk, dest_blk, limit_blk)) = backedge {
                        b.switch_to_block(check_blk);
                        let cur_b = b.use_var(budget_var);
                        let cur_be = b.use_var(backedge_var);
                        let next_be = b.ins().iadd_imm_s(cur_be, 1);
                        b.def_var(backedge_var, next_be);
                        let max_b = b.use_var(max_budget_var);
                        let ex_b = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, cur_b, max_b);
                        let ex_be =
                            b.ins()
                                .icmp(IntCC::UnsignedGreaterThanOrEqual, next_be, max_b);
                        let exceeded = b.ins().bor(ex_b, ex_be);
                        b.ins().brif(exceeded, limit_blk, &[], dest_blk, &[]);
                    }
                    terminated = true;
                }
                Op::JumpIfNotLess(target)
                | Op::JumpIfNotLessEq(target)
                | Op::JumpIfNotGreater(target)
                | Op::JumpIfNotGreaterEq(target) => {
                    let (a, _) = read_num_or_null(&mut b, sp - 2, entry_st.stack[sp - 2]);
                    let (r, _) = read_num_or_null(&mut b, sp - 1, entry_st.stack[sp - 1]);
                    let cc = match op {
                        Op::JumpIfNotLess(_) => FloatCC::LessThan,
                        Op::JumpIfNotLessEq(_) => FloatCC::LessThanOrEqual,
                        Op::JumpIfNotGreater(_) => FloatCC::GreaterThan,
                        _ => FloatCC::GreaterThanOrEqual,
                    };
                    let ok = b.ins().fcmp(cc, a, r);
                    let t = target as usize;
                    let real_target = resolve_target(&mut b, &mut exit_mode, t);
                    let next_blk = resolve_target(&mut b, &mut exit_mode, next_pc);
                    let backedge = (t <= pc).then(|| {
                        let check_blk = b.create_block();
                        let limit_blk = match &mut exit_mode {
                            ExitMode::Osr(osr) if sp == 2 && swdepth == 0 && t == osr.header_pc => {
                                osr.guard_exit(b, osr.header_pc)
                            }
                            ExitMode::Osr(osr) => osr.guard_exit(b, entry_st.clean_pc),
                            _ => bailout_block,
                        };
                        (check_blk, real_target, limit_blk)
                    });
                    let target_blk = backedge.map_or(real_target, |(cb, _, _)| cb);
                    b.ins().brif(ok, next_blk, &[], target_blk, &[]);
                    if let Some((check_blk, dest_blk, limit_blk)) = backedge {
                        b.switch_to_block(check_blk);
                        let cur_b = b.use_var(budget_var);
                        let cur_be = b.use_var(backedge_var);
                        let next_be = b.ins().iadd_imm_s(cur_be, 1);
                        b.def_var(backedge_var, next_be);
                        let max_b = b.use_var(max_budget_var);
                        let ex_b = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, cur_b, max_b);
                        let ex_be =
                            b.ins()
                                .icmp(IntCC::UnsignedGreaterThanOrEqual, next_be, max_b);
                        let exceeded = b.ins().bor(ex_b, ex_be);
                        b.ins().brif(exceeded, limit_blk, &[], dest_blk, &[]);
                    }
                    terminated = true;
                }

                Op::Ret => {
                    match &exit_mode {
                        ExitMode::WholeProc { .. } => {
                            let used = b.use_var(budget_var);
                            b.ins()
                                .store(MemFlagsData::trusted(), used, ctx_ptr, off_budget_used);
                            let ic = b.use_var(self.inlined_calls_var);
                            b.ins()
                                .store(MemFlagsData::trusted(), ic, ctx_ptr, off_inlined_calls);
                            match entry_st.stack[sp - 1] {
                                ValKind::Null => {
                                    let ok_null = b.ins().iconst(types::I32, JIT_OK_NULL as i64);
                                    b.ins().return_(&[ok_null]);
                                }
                                ValKind::NumOrNull => {
                                    let v = b.use_var(stack_val[sp - 1]);
                                    let t = b.use_var(stack_tag[sp - 1]);
                                    b.ins().store(
                                        MemFlagsData::trusted(),
                                        v,
                                        ctx_ptr,
                                        off_out_num,
                                    );
                                    let is_num = b.ins().icmp_imm_s(IntCC::NotEqual, t, 0);
                                    let ok_num = b.ins().iconst(types::I32, JIT_OK_NUM as i64);
                                    let ok_null = b.ins().iconst(types::I32, JIT_OK_NULL as i64);
                                    let code = b.ins().select(is_num, ok_num, ok_null);
                                    b.ins().return_(&[code]);
                                }
                                ValKind::Obj => {
                                    let id = b.use_var(stack_obj[sp - 1]);
                                    b.ins().store(
                                        MemFlagsData::trusted(),
                                        id,
                                        ctx_ptr,
                                        off_out_obj,
                                    );
                                    let is_null = b
                                        .ins()
                                        .icmp_imm_s(IntCC::Equal, id, NULL_OBJ_ID as i64);
                                    let ok_null = b.ins().iconst(types::I32, JIT_OK_NULL as i64);
                                    let ok_obj = b.ins().iconst(types::I32, JIT_OK_OBJ as i64);
                                    let code = b.ins().select(is_null, ok_null, ok_obj);
                                    b.ins().return_(&[code]);
                                }
                                _ => unreachable!(),
                            }
                        }
                        ExitMode::Inlined {
                            ret_blk,
                            ret_kind,
                            ret_val,
                            ret_tag,
                            ret_obj,
                            ..
                        } => {
                            let fz = b.ins().f32const(0.0);
                            let z8 = b.ins().iconst(types::I8, 0);
                            let no32 = b.ins().iconst(types::I32, NULL_OBJ_ID as i64);
                            match (entry_st.stack[sp - 1], *ret_kind) {
                                (ValKind::Null, _) => {
                                    b.def_var(*ret_val, fz);
                                    b.def_var(*ret_tag, z8);
                                    b.def_var(*ret_obj, no32);
                                }
                                (ValKind::NumOrNull, ValKind::NumOrNull) => {
                                    let v = b.use_var(stack_val[sp - 1]);
                                    let t = b.use_var(stack_tag[sp - 1]);
                                    b.def_var(*ret_val, v);
                                    b.def_var(*ret_tag, t);
                                }
                                (ValKind::Obj, ValKind::Obj) => {
                                    let id = b.use_var(stack_obj[sp - 1]);
                                    b.def_var(*ret_obj, id);
                                }
                                _ => unreachable!(),
                            }
                            b.ins().jump(*ret_blk, &[]);
                        }
                        ExitMode::Osr(_) => unreachable!("Ret inside OSR hot body"),
                    }
                    terminated = true;
                }
                Op::RetVoid => {
                    match &exit_mode {
                        ExitMode::WholeProc { .. } => {
                            let v = b.use_var(dot_val);
                            let t = b.use_var(dot_tag);
                            let used = b.use_var(budget_var);
                            b.ins()
                                .store(MemFlagsData::trusted(), used, ctx_ptr, off_budget_used);
                            let ic = b.use_var(self.inlined_calls_var);
                            b.ins()
                                .store(MemFlagsData::trusted(), ic, ctx_ptr, off_inlined_calls);
                            b.ins()
                                .store(MemFlagsData::trusted(), v, ctx_ptr, off_out_num);
                            let is_num = b.ins().icmp_imm_s(IntCC::NotEqual, t, 0);
                            let ok_num = b.ins().iconst(types::I32, JIT_OK_NUM as i64);
                            let ok_null = b.ins().iconst(types::I32, JIT_OK_NULL as i64);
                            let code = b.ins().select(is_num, ok_num, ok_null);
                            b.ins().return_(&[code]);
                        }
                        ExitMode::Inlined {
                            ret_blk,
                            ret_kind,
                            ret_val,
                            ret_tag,
                            ret_obj,
                            ..
                        } => {
                            let fz = b.ins().f32const(0.0);
                            let z8 = b.ins().iconst(types::I8, 0);
                            let no32 = b.ins().iconst(types::I32, NULL_OBJ_ID as i64);
                            match *ret_kind {
                                ValKind::NumOrNull => {
                                    let v = b.use_var(dot_val);
                                    let t = b.use_var(dot_tag);
                                    b.def_var(*ret_val, v);
                                    b.def_var(*ret_tag, t);
                                }
                                ValKind::Obj => {
                                    b.def_var(*ret_obj, no32);
                                }
                                ValKind::Null => {
                                    b.def_var(*ret_val, fz);
                                    b.def_var(*ret_tag, z8);
                                    b.def_var(*ret_obj, no32);
                                }
                                _ => unreachable!(),
                            }
                            b.ins().jump(*ret_blk, &[]);
                        }
                        ExitMode::Osr(_) => unreachable!("RetVoid inside OSR hot body"),
                    }
                    terminated = true;
                }

                _ => unreachable!("unexpected op in JIT emitter: {op:?}"),
            }

            if !terminated {
                match &mut exit_mode {
                    ExitMode::Osr(osr) => {
                        if next_pc > osr.latch_pc || analyzed.cold_exits[next_pc] {
                            let target_blk = resolve_target(&mut b, &mut exit_mode, next_pc);
                            b.ins().jump(target_blk, &[]);
                            terminated = true;
                        }
                    }
                    ExitMode::WholeProc { bailout_blk } => {
                        if next_pc < n && analyzed.cold_exits[next_pc] {
                            b.ins().jump(*bailout_blk, &[]);
                            terminated = true;
                        }
                    }
                    ExitMode::Inlined { fail_blk, .. } => {
                        if next_pc < n && analyzed.cold_exits[next_pc] {
                            b.ins().jump(*fail_blk, &[]);
                            terminated = true;
                        }
                    }
                }
            }
        }

        if !terminated {
            match &exit_mode {
                ExitMode::WholeProc { .. } => {
                    let v = b.use_var(dot_val);
                    let t = b.use_var(dot_tag);
                    let used = b.use_var(budget_var);
                    b.ins()
                        .store(MemFlagsData::trusted(), used, ctx_ptr, off_budget_used);
                    let ic = b.use_var(self.inlined_calls_var);
                    b.ins()
                        .store(MemFlagsData::trusted(), ic, ctx_ptr, off_inlined_calls);
                    b.ins()
                        .store(MemFlagsData::trusted(), v, ctx_ptr, off_out_num);
                    let is_num = b.ins().icmp_imm_s(IntCC::NotEqual, t, 0);
                    let ok_num = b.ins().iconst(types::I32, JIT_OK_NUM as i64);
                    let ok_null = b.ins().iconst(types::I32, JIT_OK_NULL as i64);
                    let code = b.ins().select(is_num, ok_num, ok_null);
                    b.ins().return_(&[code]);
                }
                ExitMode::Inlined {
                    ret_blk,
                    ret_kind,
                    ret_val,
                    ret_tag,
                    ret_obj,
                    ..
                } => {
                    let fz = b.ins().f32const(0.0);
                    let z8 = b.ins().iconst(types::I8, 0);
                    let no32 = b.ins().iconst(types::I32, NULL_OBJ_ID as i64);
                    match *ret_kind {
                        ValKind::NumOrNull => {
                            let v = b.use_var(dot_val);
                            let t = b.use_var(dot_tag);
                            b.def_var(*ret_val, v);
                            b.def_var(*ret_tag, t);
                        }
                        ValKind::Obj => {
                            b.def_var(*ret_obj, no32);
                        }
                        ValKind::Null => {
                            b.def_var(*ret_val, fz);
                            b.def_var(*ret_tag, z8);
                            b.def_var(*ret_obj, no32);
                        }
                        _ => unreachable!(),
                    }
                    b.ins().jump(*ret_blk, &[]);
                }
                ExitMode::Osr(_) => unreachable!("unterminated OSR hot block"),
            }
        }
    }
}

fn compile_to_native(
    engine: &mut JitEngine,
    vm: &Vm,
    cp: &CProc,
) -> AnalyzeOutcome<Box<JitCompiled>> {
    if engine.compiled.len() >= MAX_JIT_PROCS_PER_THREAD {
        return AnalyzeOutcome::Reject;
    }
    let ops: Vec<Op> = cp.main.code.read_slice(|s| s.to_vec());
    let analyzed = match analyze_proc(vm, cp, &ops) {
        AnalyzeOutcome::Ready(a) => a,
        AnalyzeOutcome::DeferForWarmIC => return AnalyzeOutcome::DeferForWarmIC,
        AnalyzeOutcome::Reject => return AnalyzeOutcome::Reject,
    };
    let ptr_ty = engine.module.target_config().pointer_type();
    let ptr_bytes = ptr_ty.bytes() as i32;

    let mut sig = engine.module.make_signature();
    sig.params.push(AbiParam::new(ptr_ty));
    sig.returns.push(AbiParam::new(types::I32));
    let id = engine.next_id;
    engine.next_id += 1;
    let Ok(func_id) = engine
        .module
        .declare_function(&format!("dmrun_jit_{id}"), Linkage::Local, &sig)
    else {
        return AnalyzeOutcome::Reject;
    };

    let mut ctx = engine.module.make_context();
    ctx.func.signature = sig;
    let helpers = LocalHelpers::declare(&mut engine.module, &engine.helpers, &mut ctx.func);
    let ty_dm_filter_idx = vm.ty_dm_filter.map(|ti| ti.index() as u32);
    let val_layout = value_num_null_jit_layout();
    let val_write_layout = value_num_write_jit_layout();

    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut engine.fbx);
        let entry_blk = b.create_block();
        b.append_block_params_for_function_params(entry_blk);
        b.switch_to_block(entry_blk);

        let ctx_ptr = b.block_params(entry_blk)[0];
        let shared = EmitShared::new(
            &mut b,
            ptr_ty,
            helpers,
            ctx_ptr,
            ty_dm_filter_idx,
            val_layout,
            val_write_layout,
        );
        let bailout_blk = b.create_block();

        let off_num_args = std::mem::offset_of!(JitCtx, num_args) as i32;
        let off_num_arg_tags = std::mem::offset_of!(JitCtx, num_arg_tags) as i32;
        let off_obj_args = std::mem::offset_of!(JitCtx, obj_args) as i32;
        let off_list_args = std::mem::offset_of!(JitCtx, list_args) as i32;
        let off_src_obj = std::mem::offset_of!(JitCtx, src_obj) as i32;

        let fzero = b.ins().f32const(0.0);
        let fone = b.ins().f32const(1.0);
        let zero8 = b.ins().iconst(types::I8, 0);
        let null_obj32 = b.ins().iconst(types::I32, NULL_OBJ_ID as i64);
        let zero_ptr = b.ins().iconst(ptr_ty, 0);

        let src_obj_val = if analyzed.needs_src_obj {
            b.ins()
                .load(types::I32, MemFlagsData::trusted(), ctx_ptr, off_src_obj)
        } else {
            null_obj32
        };

        let num_slots = cp.num_slots as usize;
        let mut vars = BodySlotVars {
            slot_val: Vec::with_capacity(num_slots),
            slot_tag: Vec::with_capacity(num_slots),
            slot_obj: Vec::with_capacity(num_slots),
            slot_list: Vec::with_capacity(num_slots),
            r_cur: Vec::with_capacity(analyzed.max_ranges),
            r_end: Vec::with_capacity(analyzed.max_ranges),
            r_step: Vec::with_capacity(analyzed.max_ranges),
        };
        for s in 0..num_slots {
            vars.slot_val.push(b.declare_var(types::F32));
            vars.slot_tag.push(b.declare_var(types::I8));
            vars.slot_obj.push(b.declare_var(types::I32));
            vars.slot_list.push(b.declare_var(ptr_ty));
            b.def_var(vars.slot_val[s], fzero);
            b.def_var(vars.slot_tag[s], zero8);
            b.def_var(vars.slot_obj[s], null_obj32);
            b.def_var(vars.slot_list[s], zero_ptr);
        }
        for d in 0..analyzed.max_ranges {
            vars.r_cur.push(b.declare_var(types::F32));
            vars.r_end.push(b.declare_var(types::F32));
            vars.r_step.push(b.declare_var(types::F32));
            b.def_var(vars.r_cur[d], fzero);
            b.def_var(vars.r_end[d], fzero);
            b.def_var(vars.r_step[d], fone);
        }

        let has_num_p = analyzed.param_kinds[..cp.fixed_params].contains(&SLOT_KIND_NUM);
        let has_obj_p = analyzed.param_kinds[..cp.fixed_params].contains(&SLOT_KIND_OBJ);
        let has_list_p = analyzed.param_kinds[..cp.fixed_params].contains(&SLOT_KIND_LIST);
        let num_args_ptr = has_num_p.then(|| {
            b.ins()
                .load(ptr_ty, MemFlagsData::trusted(), ctx_ptr, off_num_args)
        });
        let num_tags_ptr = has_num_p.then(|| {
            b.ins()
                .load(ptr_ty, MemFlagsData::trusted(), ctx_ptr, off_num_arg_tags)
        });
        let obj_args_ptr = has_obj_p.then(|| {
            b.ins()
                .load(ptr_ty, MemFlagsData::trusted(), ctx_ptr, off_obj_args)
        });
        let list_args_ptr = has_list_p.then(|| {
            b.ins()
                .load(ptr_ty, MemFlagsData::trusted(), ctx_ptr, off_list_args)
        });
        for s in 0..cp.fixed_params {
            match analyzed.param_kinds[s] {
                SLOT_KIND_NUM => {
                    let v = b.ins().load(
                        types::F32,
                        MemFlagsData::trusted(),
                        num_args_ptr.unwrap(),
                        (s as i32) * 4,
                    );
                    let t = b.ins().load(
                        types::I8,
                        MemFlagsData::trusted(),
                        num_tags_ptr.unwrap(),
                        s as i32,
                    );
                    b.def_var(vars.slot_val[s], v);
                    b.def_var(vars.slot_tag[s], t);
                }
                SLOT_KIND_OBJ => {
                    let id_v = b.ins().load(
                        types::I32,
                        MemFlagsData::trusted(),
                        obj_args_ptr.unwrap(),
                        (s as i32) * 4,
                    );
                    b.def_var(vars.slot_obj[s], id_v);
                }
                SLOT_KIND_LIST => {
                    let lp_v = b.ins().load(
                        ptr_ty,
                        MemFlagsData::trusted(),
                        list_args_ptr.unwrap(),
                        (s as i32) * ptr_bytes,
                    );
                    b.def_var(vars.slot_list[s], lp_v);
                }
                _ => {}
            }
        }

        shared.emit_body(
            &mut b,
            vm,
            cp,
            &ops,
            &analyzed,
            &vars,
            src_obj_val,
            0,
            ExitMode::WholeProc { bailout_blk },
        );

        b.switch_to_block(bailout_blk);
        let bail_code = b.ins().iconst(types::I32, JIT_BAILOUT as i64);
        b.ins().return_(&[bail_code]);

        b.seal_all_blocks();
        b.finalize(engine.module.target_config());
    }

    if engine.module.define_function(func_id, &mut ctx).is_err() {
        engine.module.clear_context(&mut ctx);
        return AnalyzeOutcome::Reject;
    }
    engine.module.clear_context(&mut ctx);
    if engine.module.finalize_definitions().is_err() {
        return AnalyzeOutcome::Reject;
    }
    let code_ptr = engine.module.get_finalized_function(func_id);
    // SAFETY: Signature matches `unsafe extern "C" fn(*mut JitCtx) -> i32`.
    let entry: JitEntryFn = unsafe { std::mem::transmute(code_ptr) };

    let mono_caches =
        vec![JitFieldICCache::empty(); analyzed.total_mono_caches].into_boxed_slice();
    let has_num_params = analyzed.param_kinds[..cp.fixed_params].contains(&SLOT_KIND_NUM);
    let has_obj_params = analyzed.param_kinds[..cp.fixed_params].contains(&SLOT_KIND_OBJ);
    let has_list_params = analyzed.param_kinds[..cp.fixed_params].contains(&SLOT_KIND_LIST);
    AnalyzeOutcome::Ready(Box::new(JitCompiled {
        entry,
        epoch: vm.jit_epoch.get(),
        param_kinds: analyzed.param_kinds,
        fixed_params: cp.fixed_params,
        needs_src_obj: analyzed.needs_src_obj,
        has_writes: analyzed.has_writes,
        straight_line_budget: analyzed.straight_line_budget,
        max_inline_depth: analyzed.max_inline_depth,
        has_num_params,
        has_obj_params,
        has_list_params,
        has_iters: analyzed.max_iters > 0,
        has_val_iters: analyzed.has_val_iters && analyzed.list_mutated_during_iter,
        mono_caches: UnsafeCell::new(mono_caches),
        pins: JitPins::new(),
    }))
}

fn compile_osr_loop(
    engine: &mut JitEngine,
    vm: &Vm,
    cp: &CProc,
    runtime_slots: &[Value],
    header_pc: usize,
    latch_pc: usize,
    has_outer_range: bool,
) -> Option<Box<OsrCompiled>> {
    if engine.osr_unit_count >= MAX_OSR_UNITS_PER_THREAD {
        return None;
    }
    let ops: Vec<Op> = cp.main.code.read_slice(|s| s.to_vec());
    let analyzed =
        analyze_osr_loop(vm, cp, &ops, runtime_slots, header_pc, latch_pc, has_outer_range)?;
    let ptr_ty = engine.module.target_config().pointer_type();
    let ptr_bytes = ptr_ty.bytes() as i32;

    let mut sig = engine.module.make_signature();
    sig.params.push(AbiParam::new(ptr_ty));
    sig.returns.push(AbiParam::new(types::I32));
    let id = engine.next_id;
    engine.next_id += 1;
    let func_id = engine
        .module
        .declare_function(&format!("dmrun_osr_{id}"), Linkage::Local, &sig)
        .ok()?;

    let mut ctx = engine.module.make_context();
    ctx.func.signature = sig;
    let helpers = LocalHelpers::declare(&mut engine.module, &engine.helpers, &mut ctx.func);
    let ty_dm_filter_idx = vm.ty_dm_filter.map(|ti| ti.index() as u32);
    let val_layout = value_num_null_jit_layout();
    let val_write_layout = value_num_write_jit_layout();

    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut engine.fbx);
        let entry_blk = b.create_block();
        b.append_block_params_for_function_params(entry_blk);
        b.switch_to_block(entry_blk);

        let ctx_ptr = b.block_params(entry_blk)[0];
        let shared = EmitShared::new(
            &mut b,
            ptr_ty,
            helpers,
            ctx_ptr,
            ty_dm_filter_idx,
            val_layout,
            val_write_layout,
        );
        let common_exit_blk = b.create_block();

        let exit_pc_var = b.declare_var(types::I32);
        let exit_status_var = b.declare_var(types::I32);
        let cur_loc_var = b.declare_var(types::I32);
        let dirty_slots_var = b.declare_var(types::I64);

        let off_num_args = std::mem::offset_of!(JitCtx, num_args) as i32;
        let off_num_arg_tags = std::mem::offset_of!(JitCtx, num_arg_tags) as i32;
        let off_obj_args = std::mem::offset_of!(JitCtx, obj_args) as i32;
        let off_list_args = std::mem::offset_of!(JitCtx, list_args) as i32;
        let off_src_obj = std::mem::offset_of!(JitCtx, src_obj) as i32;
        let off_dirty_slots = std::mem::offset_of!(JitCtx, dirty_slots) as i32;
        let off_range_cur = std::mem::offset_of!(JitCtx, range_cur) as i32;
        let off_range_end = std::mem::offset_of!(JitCtx, range_end) as i32;
        let off_range_step = std::mem::offset_of!(JitCtx, range_step) as i32;
        let off_osr_exit_pc = std::mem::offset_of!(JitCtx, osr_exit_pc) as i32;
        let off_osr_loc_idx = std::mem::offset_of!(JitCtx, osr_loc_idx) as i32;

        let init_loc = b
            .ins()
            .load(types::I32, MemFlagsData::trusted(), ctx_ptr, off_osr_loc_idx);
        let init_pc = b.ins().iconst(types::I32, header_pc as i64);
        let init_st = b.ins().iconst(types::I32, JIT_OSR_GUARD_EXIT as i64);
        let zero64 = b.ins().iconst(types::I64, 0);
        b.def_var(cur_loc_var, init_loc);
        b.def_var(exit_pc_var, init_pc);
        b.def_var(exit_status_var, init_st);
        b.def_var(dirty_slots_var, zero64);

        let fzero = b.ins().f32const(0.0);
        let fone = b.ins().f32const(1.0);
        let zero8 = b.ins().iconst(types::I8, 0);
        let null_obj32 = b.ins().iconst(types::I32, NULL_OBJ_ID as i64);
        let zero_ptr = b.ins().iconst(ptr_ty, 0);

        let src_obj_val = if analyzed.needs_src_obj {
            b.ins()
                .load(types::I32, MemFlagsData::trusted(), ctx_ptr, off_src_obj)
        } else {
            null_obj32
        };

        let num_slots = cp.num_slots as usize;
        let mut vars = BodySlotVars {
            slot_val: Vec::with_capacity(num_slots),
            slot_tag: Vec::with_capacity(num_slots),
            slot_obj: Vec::with_capacity(num_slots),
            slot_list: Vec::with_capacity(num_slots),
            r_cur: Vec::with_capacity(analyzed.max_ranges),
            r_end: Vec::with_capacity(analyzed.max_ranges),
            r_step: Vec::with_capacity(analyzed.max_ranges),
        };
        for s in 0..num_slots {
            vars.slot_val.push(b.declare_var(types::F32));
            vars.slot_tag.push(b.declare_var(types::I8));
            vars.slot_obj.push(b.declare_var(types::I32));
            vars.slot_list.push(b.declare_var(ptr_ty));
            b.def_var(vars.slot_val[s], fzero);
            b.def_var(vars.slot_tag[s], zero8);
            b.def_var(vars.slot_obj[s], null_obj32);
            b.def_var(vars.slot_list[s], zero_ptr);
        }
        for d in 0..analyzed.max_ranges {
            vars.r_cur.push(b.declare_var(types::F32));
            vars.r_end.push(b.declare_var(types::F32));
            vars.r_step.push(b.declare_var(types::F32));
            b.def_var(vars.r_cur[d], fzero);
            b.def_var(vars.r_end[d], fzero);
            b.def_var(vars.r_step[d], fone);
        }

        // Selectively import ONLY slots actually touched by the hot loop region.
        let num_args_ptr = (!analyzed.num_import_slots.is_empty()).then(|| {
            b.ins()
                .load(ptr_ty, MemFlagsData::trusted(), ctx_ptr, off_num_args)
        });
        let num_tags_ptr = (!analyzed.num_import_slots.is_empty()).then(|| {
            b.ins()
                .load(ptr_ty, MemFlagsData::trusted(), ctx_ptr, off_num_arg_tags)
        });
        let obj_args_ptr = (!analyzed.obj_import_slots.is_empty()).then(|| {
            b.ins()
                .load(ptr_ty, MemFlagsData::trusted(), ctx_ptr, off_obj_args)
        });
        let list_args_ptr = (!analyzed.list_import_slots.is_empty()).then(|| {
            b.ins()
                .load(ptr_ty, MemFlagsData::trusted(), ctx_ptr, off_list_args)
        });

        for &s16 in &analyzed.num_import_slots {
            let s = s16 as usize;
            let v = b.ins().load(
                types::F32,
                MemFlagsData::trusted(),
                num_args_ptr.unwrap(),
                (s as i32) * 4,
            );
            let t = b.ins().load(
                types::I8,
                MemFlagsData::trusted(),
                num_tags_ptr.unwrap(),
                s as i32,
            );
            b.def_var(vars.slot_val[s], v);
            b.def_var(vars.slot_tag[s], t);
        }
        for &s16 in &analyzed.obj_import_slots {
            let s = s16 as usize;
            let id_v = b.ins().load(
                types::I32,
                MemFlagsData::trusted(),
                obj_args_ptr.unwrap(),
                (s as i32) * 4,
            );
            b.def_var(vars.slot_obj[s], id_v);
        }
        for &s16 in &analyzed.list_import_slots {
            let s = s16 as usize;
            let lp_v = b.ins().load(
                ptr_ty,
                MemFlagsData::trusted(),
                list_args_ptr.unwrap(),
                (s as i32) * ptr_bytes,
            );
            b.def_var(vars.slot_list[s], lp_v);
        }

        if analyzed.needs_outer_range {
            let rc = b
                .ins()
                .load(types::F32, MemFlagsData::trusted(), ctx_ptr, off_range_cur);
            let re = b
                .ins()
                .load(types::F32, MemFlagsData::trusted(), ctx_ptr, off_range_end);
            let rs = b
                .ins()
                .load(types::F32, MemFlagsData::trusted(), ctx_ptr, off_range_step);
            b.def_var(vars.r_cur[0], rc);
            b.def_var(vars.r_end[0], re);
            b.def_var(vars.r_step[0], rs);
        }

        let mut osr_exit = OsrExitState {
            header_pc,
            latch_pc,
            common_exit_blk,
            exit_pc_var,
            exit_status_var,
            cur_loc_var,
            dirty_slots_var,
            normal_exits: Vec::new(),
            cold_exits: Vec::new(),
            guard_exits: Vec::new(),
        };

        shared.emit_body(
            &mut b,
            vm,
            cp,
            &ops,
            &analyzed,
            &vars,
            src_obj_val,
            header_pc,
            ExitMode::Osr(&mut osr_exit),
        );
        osr_exit.emit_trampolines(&mut b);

        b.switch_to_block(common_exit_blk);
        let used = b.use_var(shared.budget_var);
        b.ins()
            .store(MemFlagsData::trusted(), used, ctx_ptr, shared.off_budget_used);
        let ic = b.use_var(shared.inlined_calls_var);
        b.ins().store(
            MemFlagsData::trusted(),
            ic,
            ctx_ptr,
            shared.off_inlined_calls,
        );
        let dirty = b.use_var(dirty_slots_var);
        b.ins()
            .store(MemFlagsData::trusted(), dirty, ctx_ptr, off_dirty_slots);
        let epc = b.use_var(exit_pc_var);
        b.ins()
            .store(MemFlagsData::trusted(), epc, ctx_ptr, off_osr_exit_pc);
        let eloc = b.use_var(cur_loc_var);
        b.ins()
            .store(MemFlagsData::trusted(), eloc, ctx_ptr, off_osr_loc_idx);
        if analyzed.needs_outer_range {
            let rc = b.use_var(vars.r_cur[0]);
            let re = b.use_var(vars.r_end[0]);
            let rs = b.use_var(vars.r_step[0]);
            b.ins()
                .store(MemFlagsData::trusted(), rc, ctx_ptr, off_range_cur);
            b.ins()
                .store(MemFlagsData::trusted(), re, ctx_ptr, off_range_end);
            b.ins()
                .store(MemFlagsData::trusted(), rs, ctx_ptr, off_range_step);
        }
        if !analyzed.num_import_slots.is_empty() {
            let nptr = b
                .ins()
                .load(ptr_ty, MemFlagsData::trusted(), ctx_ptr, off_num_args);
            let tptr = b
                .ins()
                .load(ptr_ty, MemFlagsData::trusted(), ctx_ptr, off_num_arg_tags);
            for &s16 in &analyzed.num_import_slots {
                let s = s16 as usize;
                let v = b.use_var(vars.slot_val[s]);
                let t = b.use_var(vars.slot_tag[s]);
                b.ins()
                    .store(MemFlagsData::trusted(), v, nptr, (s as i32) * 4);
                b.ins().store(MemFlagsData::trusted(), t, tptr, s as i32);
            }
        }
        let st = b.use_var(exit_status_var);
        b.ins().return_(&[st]);

        b.seal_all_blocks();
        b.finalize(engine.module.target_config());
    }

    if engine.module.define_function(func_id, &mut ctx).is_err() {
        engine.module.clear_context(&mut ctx);
        return None;
    }
    engine.module.clear_context(&mut ctx);
    if engine.module.finalize_definitions().is_err() {
        return None;
    }
    let code_ptr = engine.module.get_finalized_function(func_id);
    // SAFETY: Signature matches `unsafe extern "C" fn(*mut JitCtx) -> i32`.
    let entry: JitEntryFn = unsafe { std::mem::transmute(code_ptr) };
    engine.osr_unit_count += 1;

    let mono_caches =
        vec![JitFieldICCache::empty(); analyzed.total_mono_caches].into_boxed_slice();
    Some(Box::new(OsrCompiled {
        entry,
        epoch: vm.jit_epoch.get(),
        num_import_slots: analyzed.num_import_slots.into_boxed_slice(),
        obj_import_slots: analyzed.obj_import_slots.into_boxed_slice(),
        list_import_slots: analyzed.list_import_slots.into_boxed_slice(),
        needs_src_obj: analyzed.needs_src_obj,
        needs_outer_range: analyzed.needs_outer_range,
        has_writes: analyzed.has_writes,
        max_inline_depth: analyzed.max_inline_depth,
        mono_caches: UnsafeCell::new(mono_caches),
        pins: JitPins::new(),
    }))
}

#[inline]
fn record_jit_bailout(vm: &mut Vm, cp: &CProc) {
    vm.vm_stats.jit_bailouts += 1;
    let next = cp.jit_bailouts.get().saturating_add(1);
    cp.jit_bailouts.set(next);
    if next >= MAX_CONSECUTIVE_JIT_BAILOUTS {
        cp.jit_state.set(JIT_STATE_REJECTED);
    }
}

#[inline]
fn resolve_or_compile_jit(
    vm: &mut Vm,
    cp: &CProc,
    next_call_delta: u32,
) -> Option<*const JitCompiled> {
    let cur_epoch = vm.jit_epoch.get();
    let state = cp.jit_state.get();
    if state == JIT_STATE_READY {
        let ptr = cp.jit_code_ptr.get() as *const JitCompiled;
        if !ptr.is_null() && unsafe { (*ptr).epoch == cur_epoch } {
            return Some(ptr);
        }
        // Stale epoch (hot-reload / proc override): recompile cleanly.
        cp.invalidate_jit();
    } else if state == JIT_STATE_REJECTED {
        return None;
    }
    let thresh = jit_threshold();
    let eff_calls = cp.call_count.get().saturating_add(next_call_delta);
    let eff_heat = cp.heat.get().saturating_add(next_call_delta);
    if eff_calls < thresh && eff_heat < thresh {
        return None;
    }
    let outcome = JIT_ENGINE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let engine_opt = guard.get_or_insert_with(JitEngine::new);
        let Some(engine) = engine_opt.as_mut() else {
            return AnalyzeOutcome::Reject;
        };
        match compile_to_native(engine, vm, cp) {
            AnalyzeOutcome::Ready(compiled) => {
                let raw = (&*compiled) as *const JitCompiled;
                engine.compiled.push(compiled);
                AnalyzeOutcome::Ready(raw)
            }
            AnalyzeOutcome::DeferForWarmIC => AnalyzeOutcome::DeferForWarmIC,
            AnalyzeOutcome::Reject => AnalyzeOutcome::Reject,
        }
    });
    match outcome {
        AnalyzeOutcome::Ready(raw) => {
            cp.jit_code_ptr.set(raw as usize);
            cp.jit_state.set(JIT_STATE_READY);
            vm.vm_stats.jit_compiled += 1;
            Some(raw)
        }
        AnalyzeOutcome::DeferForWarmIC => {
            // Allow interpreted warm-up runs so callee compilation & call ICs can populate.
            if eff_calls >= 8 && eff_heat >= 8 {
                cp.jit_state.set(JIT_STATE_REJECTED);
            }
            None
        }
        AnalyzeOutcome::Reject => {
            cp.jit_state.set(JIT_STATE_REJECTED);
            None
        }
    }
}

#[inline]
fn unbox_src_obj(vm: &Vm, src: &Value) -> Option<u32> {
    match src {
        Value::Ref(id) => {
            if id.0 == NULL_OBJ_ID {
                return None;
            }
            Some(if vm.obj(*id).is_some() {
                id.0
            } else {
                NULL_OBJ_ID
            })
        }
        Value::Null => Some(NULL_OBJ_ID),
        _ => None,
    }
}

/// Unbox one parameter into the `MaybeUninit` argument arrays.
/// SAFETY: `i < buf_len` and the caller passes the buffer matching `kind`.
#[inline]
unsafe fn unbox_param(
    vm: &Vm,
    kind: u8,
    i: usize,
    slot_val: &Value,
    num_args: *mut f32,
    num_arg_tags: *mut u8,
    obj_args: *mut u32,
    list_args: *mut *const ListCell,
) -> bool {
    match kind {
        SLOT_KIND_UNUSED => true,
        SLOT_KIND_NUM => match slot_val {
            Value::Num(n) => {
                num_args.add(i).write(*n);
                num_arg_tags.add(i).write(1);
                true
            }
            Value::Null => {
                num_args.add(i).write(0.0);
                num_arg_tags.add(i).write(0);
                true
            }
            _ => false,
        },
        SLOT_KIND_OBJ => match slot_val {
            Value::Ref(id) => {
                if id.0 == NULL_OBJ_ID {
                    return false;
                }
                let live_id = if vm.obj(*id).is_some() {
                    id.0
                } else {
                    NULL_OBJ_ID
                };
                obj_args.add(i).write(live_id);
                true
            }
            Value::Null => {
                obj_args.add(i).write(NULL_OBJ_ID);
                true
            }
            _ => false,
        },
        SLOT_KIND_LIST => match slot_val {
            Value::List(rc) => {
                let Some(ptr) = live_list_ptr(vm, rc) else {
                    return false;
                };
                list_args.add(i).write(ptr);
                true
            }
            Value::Null => {
                list_args.add(i).write(std::ptr::null());
                true
            }
            _ => false,
        },
        _ => false,
    }
}

/// Frameless Cranelift JIT entry called directly from `invoke_proc_entry_pos`
/// before allocating a `Frame`, `slot_locals`, `call_stack` entry, or `LiveFrameGuard`.
#[inline]
pub(super) fn try_exec_jit_frameless(
    vm: &mut Vm,
    cp: &CProc,
    src: &Value,
    usr: &Value,
    pos: &[Value],
) -> Option<Value> {
    if !jit_enabled() || cp.param_has_code {
        return None;
    }
    let compiled_ptr = resolve_or_compile_jit(vm, cp, 1)?;
    // SAFETY: `compiled_ptr` lives in this thread's `JIT_ENGINE` for the thread lifetime,
    // and `Rc<CProc>` is `!Send`.
    let compiled = unsafe { &*compiled_ptr };

    let max_budget = 2_000_000_000u64.saturating_sub(vm.budget);
    if max_budget == 0 {
        return None;
    }
    if compiled.has_writes
        && (crate::interp::trace_write_active() || max_budget < compiled.straight_line_budget)
    {
        return None;
    }
    if compiled.max_inline_depth > 0
        && (crate::interp::trace_active()
            || crate::interp::proc_stats_enabled()
            || vm.profile.enabled
            || vm.depth + compiled.max_inline_depth + 1 >= crate::interp::MAX_DEPTH
            || vm.stack_is_low())
    {
        return None;
    }

    // Use `MaybeUninit` so unused parameter slots are never zero-initialized on entry;
    // JIT IR only reads indices `i` with matching `compiled.param_kinds[i]`.
    let mut num_args = MaybeUninit::<[f32; MAX_JIT_PARAMS]>::uninit();
    let mut num_arg_tags = MaybeUninit::<[u8; MAX_JIT_PARAMS]>::uninit();
    let mut obj_args = MaybeUninit::<[u32; MAX_JIT_PARAMS]>::uninit();
    let mut list_args = MaybeUninit::<[*const ListCell; MAX_JIT_PARAMS]>::uninit();
    let num_ptr = num_args.as_mut_ptr().cast::<f32>();
    let tag_ptr = num_arg_tags.as_mut_ptr().cast::<u8>();
    let obj_ptr = obj_args.as_mut_ptr().cast::<u32>();
    let list_ptr = list_args.as_mut_ptr().cast::<*const ListCell>();

    for i in 0..compiled.fixed_params {
        let kind = compiled.param_kinds[i];
        if kind == SLOT_KIND_UNUSED {
            continue;
        }
        let raw = pos.get(i).unwrap_or(&Value::Null);
        let slot_val = match (raw, cp.param_defaults.get(i).and_then(|d| d.as_ref())) {
            (Value::Null, Some(ParamDefault::Literal(v))) => v,
            (Value::Null, Some(ParamDefault::Code(_))) => return None,
            (v, _) => v,
        };
        let ok = unsafe {
            unbox_param(
                vm, kind, i, slot_val, num_ptr, tag_ptr, obj_ptr, list_ptr,
            )
        };
        if !ok {
            record_jit_bailout(vm, cp);
            return None;
        }
    }

    let src_obj = if compiled.needs_src_obj {
        match unbox_src_obj(vm, src) {
            Some(id) => id,
            None => {
                record_jit_bailout(vm, cp);
                return None;
            }
        }
    } else {
        NULL_OBJ_ID
    };

    let mono_caches_ptr = unsafe {
        let slice = &mut *compiled.mono_caches.get();
        if slice.is_empty() {
            std::ptr::null_mut()
        } else {
            slice.as_mut_ptr()
        }
    };
    let mut jit_ctx = JitCtx {
        vm: vm as *mut Vm,
        cp: cp as *const CProc,
        obj_pages_ptr: vm.objs.pages_as_ptr(),
        obj_pages_len: vm.objs.pages_len(),
        mono_caches_ptr,
        compiled_pins: &compiled.pins as *const JitPins,
        num_args: if compiled.has_num_params {
            num_ptr
        } else {
            std::ptr::null_mut()
        },
        num_arg_tags: if compiled.has_num_params {
            tag_ptr
        } else {
            std::ptr::null_mut()
        },
        obj_args: if compiled.has_obj_params {
            obj_ptr
        } else {
            std::ptr::null()
        },
        list_args: if compiled.has_list_params {
            list_ptr
        } else {
            std::ptr::null()
        },
        iter_ptrs: MaybeUninit::uninit(),
        iter_lens: MaybeUninit::uninit(),
        active_list: JitActiveList::empty(),
        max_budget,
        budget_used: 0,
        inlined_calls: 0,
        dirty_slots: 0,
        src_obj,
        out_num: 0.0,
        out_obj: NULL_OBJ_ID,
        range_cur: 0.0,
        range_end: 0.0,
        range_step: 1.0,
        osr_exit_pc: 0,
        osr_loc_idx: u32::MAX,
        hud_watchers_empty: u8::from(crate::interp::hud_watchers_empty()),
        iter_storage: compiled.has_iters.then(|| JIT_ITERS.take()),
        iter_val_storage: compiled.has_val_iters.then(|| JIT_VAL_ITERS.take()),
        local_lists: Vec::new(),
    };

    // SAFETY: `jit_ctx` pointers remain valid for the duration of this non-reentrant call.
    let status = unsafe { (compiled.entry)(&mut jit_ctx) };
    unsafe {
        jit_ctx.flush_active_list();
    }
    if let Some(storage) = jit_ctx.iter_storage.take() {
        JIT_ITERS.set(storage);
    }
    if let Some(mut storage) = jit_ctx.iter_val_storage.take() {
        for v in &mut storage {
            v.clear();
        }
        JIT_VAL_ITERS.set(storage);
    }
    match status {
        JIT_OK_NUM | JIT_OK_NULL | JIT_OK_OBJ => {
            let _ = Frame::next_id();
            cp.call_count.set(cp.call_count.get().saturating_add(1));
            cp.jit_bailouts.set(0);
            vm.budget = vm.budget.saturating_add(jit_ctx.budget_used);
            vm.vm_stats.vm_calls += 1 + jit_ctx.inlined_calls;
            vm.vm_stats.jit_calls += 1;
            vm.vm_stats.jit_inlined_calls += jit_ctx.inlined_calls;
            if let Value::Ref(id) = src {
                if vm.gc_counts.as_ref().is_some_and(|c| c.count(*id) == 0) {
                    vm.gc_queue_candidate(*id);
                }
            }
            if let Value::Ref(id) = usr {
                if vm.gc_counts.as_ref().is_some_and(|c| c.count(*id) == 0) {
                    vm.gc_queue_candidate(*id);
                }
            }
            Some(match status {
                JIT_OK_NUM => Value::Num(jit_ctx.out_num),
                JIT_OK_OBJ => {
                    let id = ObjId(jit_ctx.out_obj);
                    if vm.gc_counts.as_ref().is_some_and(|c| c.count(id) == 0) {
                        vm.gc_queue_candidate(id);
                    }
                    Value::Ref(id)
                }
                _ => Value::Null,
            })
        }
        _ => {
            record_jit_bailout(vm, cp);
            None
        }
    }
}

/// Attempt to compile (once hot) and execute `cp` via Cranelift native code.
/// Returns `true` if JIT completed execution and wrote `f.dot`; returns `false`
/// if `cp` is cold, ineligible, or bailed out (zero VM state modified).
pub(super) fn try_exec_jit(vm: &mut Vm, f: &mut Frame, cp: &CProc) -> bool {
    if !jit_enabled()
        || vm.has_gc_pending()
        || f.dead_catch().is_some()
        || f.args_used.get()
        || f.has_locals()
        || f.has_statics()
    {
        return false;
    }

    let Some(compiled_ptr) = resolve_or_compile_jit(vm, cp, 0) else {
        return false;
    };

    // SAFETY: `compiled_ptr` lives in this thread's `JIT_ENGINE` for the thread lifetime,
    // and `Rc<CProc>` is `!Send`.
    let compiled = unsafe { &*compiled_ptr };

    let max_budget = 2_000_000_000u64.saturating_sub(vm.budget);
    if max_budget == 0 {
        return false;
    }
    if compiled.has_writes
        && (crate::interp::trace_write_active() || max_budget < compiled.straight_line_budget)
    {
        return false;
    }
    if compiled.max_inline_depth > 0
        && (crate::interp::trace_active()
            || crate::interp::proc_stats_enabled()
            || vm.profile.enabled
            || vm.depth + compiled.max_inline_depth >= crate::interp::MAX_DEPTH
            || vm.stack_is_low())
    {
        return false;
    }

    let mut num_args = MaybeUninit::<[f32; MAX_JIT_PARAMS]>::uninit();
    let mut num_arg_tags = MaybeUninit::<[u8; MAX_JIT_PARAMS]>::uninit();
    let mut obj_args = MaybeUninit::<[u32; MAX_JIT_PARAMS]>::uninit();
    let mut list_args = MaybeUninit::<[*const ListCell; MAX_JIT_PARAMS]>::uninit();
    let num_ptr = num_args.as_mut_ptr().cast::<f32>();
    let tag_ptr = num_arg_tags.as_mut_ptr().cast::<u8>();
    let obj_ptr = obj_args.as_mut_ptr().cast::<u32>();
    let list_ptr = list_args.as_mut_ptr().cast::<*const ListCell>();

    for i in 0..compiled.fixed_params {
        let kind = compiled.param_kinds[i];
        if kind == SLOT_KIND_UNUSED {
            continue;
        }
        let Some(slot_val) = f.slot_locals.get(i) else {
            return false;
        };
        let ok = unsafe {
            unbox_param(
                vm, kind, i, slot_val, num_ptr, tag_ptr, obj_ptr, list_ptr,
            )
        };
        if !ok {
            record_jit_bailout(vm, cp);
            return false;
        }
    }

    let src_obj = if compiled.needs_src_obj {
        match unbox_src_obj(vm, &f.src) {
            Some(id) => id,
            None => {
                record_jit_bailout(vm, cp);
                return false;
            }
        }
    } else {
        NULL_OBJ_ID
    };

    let mono_caches_ptr = unsafe {
        let slice = &mut *compiled.mono_caches.get();
        if slice.is_empty() {
            std::ptr::null_mut()
        } else {
            slice.as_mut_ptr()
        }
    };
    let mut jit_ctx = JitCtx {
        vm: vm as *mut Vm,
        cp: cp as *const CProc,
        obj_pages_ptr: vm.objs.pages_as_ptr(),
        obj_pages_len: vm.objs.pages_len(),
        mono_caches_ptr,
        compiled_pins: &compiled.pins as *const JitPins,
        num_args: if compiled.has_num_params {
            num_ptr
        } else {
            std::ptr::null_mut()
        },
        num_arg_tags: if compiled.has_num_params {
            tag_ptr
        } else {
            std::ptr::null_mut()
        },
        obj_args: if compiled.has_obj_params {
            obj_ptr
        } else {
            std::ptr::null()
        },
        list_args: if compiled.has_list_params {
            list_ptr
        } else {
            std::ptr::null()
        },
        iter_ptrs: MaybeUninit::uninit(),
        iter_lens: MaybeUninit::uninit(),
        active_list: JitActiveList::empty(),
        max_budget,
        budget_used: 0,
        inlined_calls: 0,
        dirty_slots: 0,
        src_obj,
        out_num: 0.0,
        out_obj: NULL_OBJ_ID,
        range_cur: 0.0,
        range_end: 0.0,
        range_step: 1.0,
        osr_exit_pc: 0,
        osr_loc_idx: u32::MAX,
        hud_watchers_empty: u8::from(crate::interp::hud_watchers_empty()),
        iter_storage: compiled.has_iters.then(|| JIT_ITERS.take()),
        iter_val_storage: compiled.has_val_iters.then(|| JIT_VAL_ITERS.take()),
        local_lists: Vec::new(),
    };

    // SAFETY: `jit_ctx` pointers remain valid for the duration of this non-reentrant call.
    let status = unsafe { (compiled.entry)(&mut jit_ctx) };
    unsafe {
        jit_ctx.flush_active_list();
    }
    if let Some(storage) = jit_ctx.iter_storage.take() {
        JIT_ITERS.set(storage);
    }
    if let Some(mut storage) = jit_ctx.iter_val_storage.take() {
        for v in &mut storage {
            v.clear();
        }
        JIT_VAL_ITERS.set(storage);
    }
    match status {
        JIT_OK_NUM => {
            cp.jit_bailouts.set(0);
            vm.budget = vm.budget.saturating_add(jit_ctx.budget_used);
            vm.vm_stats.vm_calls += 1 + jit_ctx.inlined_calls;
            vm.vm_stats.jit_calls += 1;
            vm.vm_stats.jit_inlined_calls += jit_ctx.inlined_calls;
            let old = std::mem::replace(&mut f.dot, Value::Num(jit_ctx.out_num));
            if old.is_gc() {
                vm.gc_release(&old);
            }
            true
        }
        JIT_OK_NULL => {
            cp.jit_bailouts.set(0);
            vm.budget = vm.budget.saturating_add(jit_ctx.budget_used);
            vm.vm_stats.vm_calls += 1 + jit_ctx.inlined_calls;
            vm.vm_stats.jit_calls += 1;
            vm.vm_stats.jit_inlined_calls += jit_ctx.inlined_calls;
            let old = std::mem::replace(&mut f.dot, Value::Null);
            if old.is_gc() {
                vm.gc_release(&old);
            }
            true
        }
        JIT_OK_OBJ => {
            cp.jit_bailouts.set(0);
            vm.budget = vm.budget.saturating_add(jit_ctx.budget_used);
            vm.vm_stats.vm_calls += 1 + jit_ctx.inlined_calls;
            vm.vm_stats.jit_calls += 1;
            vm.vm_stats.jit_inlined_calls += jit_ctx.inlined_calls;
            let new_val = Value::Ref(ObjId(jit_ctx.out_obj));
            vm.gc_retain(&new_val);
            let old = std::mem::replace(&mut f.dot, new_val);
            if old.is_gc() {
                vm.gc_release(&old);
            }
            true
        }
        _ => {
            record_jit_bailout(vm, cp);
            false
        }
    }
}

/// Expansion C: Natural-loop On-Stack Replacement (OSR) entry called from
/// `exec_cblock_inner` on a hot loop backedge (`header_pc <= latch_pc`).
/// Returns `Some((exit_pc, out_loc_idx))` if OSR executed and committed state;
/// returns `None` if OSR is unavailable/rejected/inapplicable (zero VM state modified).
pub(super) fn try_exec_osr(
    vm: &mut Vm,
    f: &mut Frame,
    cp: &CProc,
    header_pc: usize,
    latch_pc: usize,
    mut range_top: Option<&mut RangeState>,
    cur_loc_idx: Option<u32>,
) -> Option<(usize, Option<u32>)> {
    if !jit_enabled()
        || vm.has_gc_pending()
        || f.dead_catch().is_some()
        || f.args_used.get()
        || f.has_locals()
        || f.has_statics()
        || crate::interp::trace_active()
        || crate::interp::proc_stats_enabled()
        || vm.profile.enabled
        || vm.export_dot_next
        || f.slot_locals.len() < cp.num_slots as usize
        || (cp.num_slots as usize) > MAX_JIT_SLOTS
    {
        return None;
    }

    let max_budget = 2_000_000_000u64.saturating_sub(vm.budget);
    if max_budget == 0 {
        return None;
    }

    let cur_epoch = vm.jit_epoch.get();
    let mut table_ptr = cp.jit_osr_ptr.get() as *mut OsrProcTable;
    if table_ptr.is_null() {
        let new_ptr = JIT_ENGINE.with(|cell| {
            let mut guard = cell.borrow_mut();
            let engine_opt = guard.get_or_insert_with(JitEngine::new);
            let engine = engine_opt.as_mut()?;
            let mut tbl = Box::new(OsrProcTable {
                epoch: cur_epoch,
                entries: Vec::new(),
            });
            let raw = (&mut *tbl) as *mut OsrProcTable;
            engine.osr_tables.push(tbl);
            Some(raw)
        })?;
        cp.jit_osr_ptr.set(new_ptr as usize);
        table_ptr = new_ptr;
    }

    // SAFETY: `table_ptr` lives in this thread's `JIT_ENGINE` for the thread lifetime,
    // and OSR is strictly non-reentrant (no nested DM calls ever escape OSR).
    let table = unsafe { &mut *table_ptr };
    if table.epoch != cur_epoch {
        table.entries.clear();
        table.epoch = cur_epoch;
    }

    let header32 = u32::try_from(header_pc).ok()?;
    let entry_idx = match table.entries.iter().position(|e| e.header_pc == header32) {
        Some(idx) => {
            if table.entries[idx].state == OSR_STATE_REJECTED {
                return None;
            }
            idx
        }
        None => {
            if table.entries.len() >= MAX_OSR_LOOPS_PER_PROC {
                return None;
            }
            let compiled_opt = JIT_ENGINE.with(|cell| {
                let mut guard = cell.borrow_mut();
                let engine_opt = guard.get_or_insert_with(JitEngine::new);
                let engine = engine_opt.as_mut()?;
                compile_osr_loop(
                    engine,
                    vm,
                    cp,
                    &f.slot_locals,
                    header_pc,
                    latch_pc,
                    range_top.is_some(),
                )
            });
            let idx = table.entries.len();
            match compiled_opt {
                Some(compiled) => {
                    vm.vm_stats.osr_compiled += 1;
                    table.entries.push(OsrSlotEntry {
                        header_pc: header32,
                        state: OSR_STATE_READY,
                        guard_exits: 0,
                        compiled: Some(compiled),
                    });
                    idx
                }
                None => {
                    table.entries.push(OsrSlotEntry {
                        header_pc: header32,
                        state: OSR_STATE_REJECTED,
                        guard_exits: 0,
                        compiled: None,
                    });
                    if header_pc < 64 {
                        cp.osr_rejected_mask
                            .set(cp.osr_rejected_mask.get() | (1u64 << header_pc));
                    }
                    return None;
                }
            }
        }
    };

    let osr_ptr: *const OsrCompiled = match table.entries[entry_idx].compiled.as_deref() {
        Some(c) if c.epoch == cur_epoch => c as *const OsrCompiled,
        _ => return None,
    };
    let osr = unsafe { &*osr_ptr };

    if osr.has_writes && crate::interp::trace_write_active() {
        return None;
    }
    if osr.max_inline_depth > 0
        && (vm.depth + osr.max_inline_depth >= crate::interp::MAX_DEPTH || vm.stack_is_low())
    {
        return None;
    }
    if osr.needs_outer_range && range_top.is_none() {
        return None;
    }

    let mut num_args = MaybeUninit::<[f32; MAX_JIT_SLOTS]>::uninit();
    let mut num_arg_tags = MaybeUninit::<[u8; MAX_JIT_SLOTS]>::uninit();
    let mut obj_args = MaybeUninit::<[u32; MAX_JIT_SLOTS]>::uninit();
    let mut list_args = MaybeUninit::<[*const ListCell; MAX_JIT_SLOTS]>::uninit();
    let num_ptr = num_args.as_mut_ptr().cast::<f32>();
    let tag_ptr = num_arg_tags.as_mut_ptr().cast::<u8>();
    let obj_ptr = obj_args.as_mut_ptr().cast::<u32>();
    let list_ptr = list_args.as_mut_ptr().cast::<*const ListCell>();

    for &s16 in osr.num_import_slots.iter() {
        let s = s16 as usize;
        let ok = unsafe {
            unbox_param(
                vm,
                SLOT_KIND_NUM,
                s,
                &f.slot_locals[s],
                num_ptr,
                tag_ptr,
                obj_ptr,
                list_ptr,
            )
        };
        if !ok {
            return None;
        }
    }
    for &s16 in osr.obj_import_slots.iter() {
        let s = s16 as usize;
        let ok = unsafe {
            unbox_param(
                vm,
                SLOT_KIND_OBJ,
                s,
                &f.slot_locals[s],
                num_ptr,
                tag_ptr,
                obj_ptr,
                list_ptr,
            )
        };
        if !ok {
            return None;
        }
    }
    for &s16 in osr.list_import_slots.iter() {
        let s = s16 as usize;
        let ok = unsafe {
            unbox_param(
                vm,
                SLOT_KIND_LIST,
                s,
                &f.slot_locals[s],
                num_ptr,
                tag_ptr,
                obj_ptr,
                list_ptr,
            )
        };
        if !ok {
            return None;
        }
    }

    let src_obj = if osr.needs_src_obj {
        unbox_src_obj(vm, &f.src)?
    } else {
        NULL_OBJ_ID
    };

    let (range_cur, range_end, range_step) = if osr.needs_outer_range {
        let r = range_top.as_deref().unwrap();
        (r.cur, r.end, r.step)
    } else {
        (0.0, 0.0, 1.0)
    };

    let mono_caches_ptr = unsafe {
        let slice = &mut *osr.mono_caches.get();
        if slice.is_empty() {
            std::ptr::null_mut()
        } else {
            slice.as_mut_ptr()
        }
    };

    let mut jit_ctx = JitCtx {
        vm: vm as *mut Vm,
        cp: cp as *const CProc,
        obj_pages_ptr: vm.objs.pages_as_ptr(),
        obj_pages_len: vm.objs.pages_len(),
        mono_caches_ptr,
        compiled_pins: &osr.pins as *const JitPins,
        num_args: if osr.num_import_slots.is_empty() {
            std::ptr::null_mut()
        } else {
            num_ptr
        },
        num_arg_tags: if osr.num_import_slots.is_empty() {
            std::ptr::null_mut()
        } else {
            tag_ptr
        },
        obj_args: if osr.obj_import_slots.is_empty() {
            std::ptr::null()
        } else {
            obj_ptr
        },
        list_args: if osr.list_import_slots.is_empty() {
            std::ptr::null()
        } else {
            list_ptr
        },
        iter_ptrs: MaybeUninit::uninit(),
        iter_lens: MaybeUninit::uninit(),
        active_list: JitActiveList::empty(),
        max_budget,
        budget_used: 0,
        inlined_calls: 0,
        dirty_slots: 0,
        src_obj,
        out_num: 0.0,
        out_obj: NULL_OBJ_ID,
        range_cur,
        range_end,
        range_step,
        osr_exit_pc: header32,
        osr_loc_idx: cur_loc_idx.unwrap_or(u32::MAX),
        hud_watchers_empty: u8::from(crate::interp::hud_watchers_empty()),
        iter_storage: None,
        iter_val_storage: None,
        local_lists: Vec::new(),
    };

    // SAFETY: `jit_ctx` pointers remain valid for the duration of this non-reentrant OSR call.
    let status = unsafe { (osr.entry)(&mut jit_ctx) };
    unsafe {
        jit_ctx.flush_active_list();
    }
    if !matches!(
        status,
        JIT_OSR_EXIT | JIT_OSR_COLD_EXIT | JIT_OSR_GUARD_EXIT
    ) {
        return None;
    }

    vm.budget = vm.budget.saturating_add(jit_ctx.budget_used);
    vm.vm_stats.vm_calls += jit_ctx.inlined_calls;
    vm.vm_stats.jit_inlined_calls += jit_ctx.inlined_calls;
    vm.vm_stats.osr_entries += 1;

    // Commit ONLY modified `SLOT_KIND_NUM` slots back to `f.slot_locals`.
    // Entry unboxing verified every imported `SLOT_KIND_NUM` slot held `Num | Null` (non-GC).
    let mut dirty = jit_ctx.dirty_slots;
    while dirty != 0 {
        let s = dirty.trailing_zeros() as usize;
        dirty &= dirty - 1;
        debug_assert!(s < f.slot_locals.len());
        let tag = unsafe { *tag_ptr.add(s) };
        let val = if tag != 0 {
            Value::Num(unsafe { *num_ptr.add(s) })
        } else {
            Value::Null
        };
        debug_assert!(!f.slot_locals[s].is_gc());
        f.slot_locals[s] = val;
        f.set_slot_declared(s);
    }

    if osr.needs_outer_range {
        if let Some(r) = range_top.as_deref_mut() {
            r.cur = jit_ctx.range_cur;
            r.end = jit_ctx.range_end;
            r.step = jit_ctx.range_step;
        }
    }

    let entry = &mut table.entries[entry_idx];
    match status {
        JIT_OSR_EXIT => {
            entry.guard_exits = 0;
        }
        JIT_OSR_COLD_EXIT => {
            entry.guard_exits = 0;
            vm.vm_stats.osr_side_exits += 1;
        }
        JIT_OSR_GUARD_EXIT => {
            vm.vm_stats.osr_side_exits += 1;
            if jit_ctx.budget_used == 0 && vm.budget < 2_000_000_000 {
                entry.guard_exits = entry.guard_exits.saturating_add(1);
                if entry.guard_exits >= MAX_CONSECUTIVE_OSR_GUARD_EXITS {
                    entry.state = OSR_STATE_REJECTED;
                    if header_pc < 64 {
                        cp.osr_rejected_mask
                            .set(cp.osr_rejected_mask.get() | (1u64 << header_pc));
                    }
                }
            } else {
                entry.guard_exits = 0;
            }
        }
        _ => {}
    }

    let out_loc = (jit_ctx.osr_loc_idx != u32::MAX).then_some(jit_ctx.osr_loc_idx);
    Some((jit_ctx.osr_exit_pc as usize, out_loc))
}


#[cfg(test)]
mod tests {
    use super::*;

    fn run_mode(src: &str, use_vm: bool, jit: bool, threshold: u32, verify_gc: bool) -> (Vm, String) {
        let exec = || {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("jit_test.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = use_vm;
            if verify_gc {
                vm.gc_verify_override = Some((1, true));
            }
            vm.boot(&[]).unwrap();
            let sym = vm.intern("OUT");
            let val = vm.get_global_sym(sym).unwrap().unwrap_or(Value::Null);
            let out = vm.flat(&val).to_string();
            (vm, out)
        };
        with_jit_override(jit, threshold, exec)
    }

    fn assert_three_tier_parity(
        src: &str,
        global_procs: &[&'static str],
        type_procs: &[(&str, &'static str)],
        expect_max_bailouts: Option<u64>,
    ) -> (Vm, String) {
        let (_, ast_out) = run_mode(src, false, false, 64, false);
        let (_, bc_out) = run_mode(src, true, false, 64, true);
        assert_eq!(bc_out, ast_out, "Bytecode vs AST mismatch");

        let (mut jit_vm, jit_out) = run_mode(src, true, true, 1, true);
        assert_eq!(jit_out, bc_out, "JIT vs Bytecode mismatch");
        assert_eq!(jit_out, ast_out, "JIT vs AST mismatch");

        let root = jit_vm.tree.root().index();
        for &name in global_procs {
            let cp = jit_vm
                .get_or_compile_proc(root, 0, name)
                .unwrap_or_else(|| panic!("global proc /{name} must compile"));
            assert_eq!(
                cp.jit_state.get(),
                JIT_STATE_READY,
                "global proc /{name} must compile to JIT_STATE_READY (state={})",
                cp.jit_state.get()
            );
        }
        for &(ty_path, name) in type_procs {
            let ty = jit_vm
                .find_type(ty_path)
                .unwrap_or_else(|| panic!("type {ty_path} must exist"));
            let cp = jit_vm
                .get_or_compile_proc(ty, 0, name)
                .unwrap_or_else(|| panic!("type proc {ty_path}/proc/{name} must compile"));
            assert_eq!(
                cp.jit_state.get(),
                JIT_STATE_READY,
                "type proc {ty_path}/proc/{name} must compile to JIT_STATE_READY (state={})",
                cp.jit_state.get()
            );
        }
        assert!(
            jit_vm.vm_stats.jit_calls > 0,
            "expected jit_calls > 0, got {}",
            jit_vm.vm_stats.jit_calls
        );
        if let Some(max_b) = expect_max_bailouts {
            assert!(
                jit_vm.vm_stats.jit_bailouts <= max_b,
                "expected jit_bailouts <= {max_b}, got {}",
                jit_vm.vm_stats.jit_bailouts
            );
        }
        (jit_vm, jit_out)
    }

    #[test]
    fn d1_load_instance_var_ic_and_nullable_num_params() {
        assert!(
            value_num_null_jit_layout().is_some(),
            "value_num_null_jit_layout() must discover exact tag/payload offsets"
        );

        // Happy-path polymorphic LoadInstanceVar + nullable num params -> ZERO bailouts!
        let happy_src = r#"
var/global/OUT = ""

/datum/passer
    var/density = 0
    var/pass_flags_self = 2
    var/extra = null
    proc/can_pass(req_flags, bonus = 1)
        var/acc = 0
        for(var/i = 1 to 2)
            if(density)
                if(isnull(req_flags) || !(req_flags & pass_flags_self))
                    return 0
            acc += (isnull(extra) ? 0 : extra) + (isnull(bonus) ? 0 : bonus)
        return acc + 1

/datum/passer/wall
    density = 1
    pass_flags_self = 4

/datum/passer/grille
    density = 1
    pass_flags_self = 6

/proc/nullable_math(a, b, c = 10)
    var/acc = 0
    for(var/i = 1 to 2)
        if(isnull(a))
            acc += c
        else
            acc += a
        if(!isnull(b))
            acc += b
    return acc

/world/New()
    var/datum/passer/A = new
    var/datum/passer/wall/W = new
    var/datum/passer/grille/G = new
    // Shape 1 (default), Shape 2 (wall default), Shape 3 (grille default -> slow fallback without bailout)
    var/r1 = A.can_pass(null)
    var/r2 = W.can_pass(4)
    var/r3 = W.can_pass(2)
    var/r4 = G.can_pass(2, 5)
    // Default -> own transition on A, and null -> num -> null transition on extra
    A.density = 1
    A.extra = 7
    var/r5 = A.can_pass(2)
    var/r6 = A.can_pass(null)
    A.extra = null
    var/r7 = A.can_pass(2)
    // Nullable num params: null, 0, non-zero, omitted default
    var/n1 = nullable_math(null, null)
    var/n2 = nullable_math(0, null, 3)
    var/n3 = nullable_math(5, 2, 100)
    var/n4 = nullable_math(null, 4, 20)
    OUT = "[r1]|[r2]|[r3]|[r4]|[r5]|[r6]|[r7]|[n1]|[n2]|[n3]|[n4]"
"#;
        let (vm, _) = assert_three_tier_parity(
            happy_src,
            &["nullable_math"],
            &[("/datum/passer", "can_pass")],
            Some(0),
        );
        assert!(vm.vm_stats.jit_calls >= 11, "jit_calls={}", vm.vm_stats.jit_calls);

        // Bailout safety: non-num overwrite + deleted src must match interpreter identically.
        let bail_src = r#"
var/global/OUT = ""

/datum/box
    var/v = 5
    proc/read_v()
        var/acc = 0
        for(var/i = 1 to 2)
            acc += v
        return acc
    proc/del_then_read()
        var/datum/box/other = new
        other.v = 9
        var/a = other.read_v()
        other.v = "str"
        var/b = "err"
        try
            b = other.read_v()
        catch(var/exception/e)
            b = "caught"
        del(other)
        var/c = isnull(other) ? "null" : "alive"
        return "[a]|[b]|[c]"

/world/New()
    var/datum/box/B = new
    var/h1 = B.read_v()
    var/h2 = B.read_v()
    var/d = B.del_then_read()
    OUT = "[h1]|[h2]|[d]"
"#;
        assert_three_tier_parity(bail_src, &[], &[("/datum/box", "read_v")], Some(2));
    }

    #[test]
    fn d2_math_bitwise_equiv_and_slot_compound_parity() {
        let happy_src = r#"
var/global/OUT = ""

/proc/test_round2(x, step)
    var/r = 0
    for(var/i = 1 to 2)
        r = round(x, step)
    return r

/proc/test_minmax(a, b, c, d)
    var/m1 = min(a, b, c, d)
    var/m2 = max(a, b, c, d)
    if(isnull(m1))
        return isnull(m2) ? -999 : m2
    return isnull(m2) ? -888 : (m1 * 100 + m2)

/proc/test_minmax_raw(a, b, c)
    var/r = min(a, b, c)
    return r

/proc/test_max_raw(a, b, c)
    var/r = max(a, b, c)
    return r

/proc/test_trig_log(x, y, base)
    var/t = tan(x)
    var/a1 = arctan(y)
    var/a2 = arctan(x, y)
    var/l1 = log(base)
    var/l2 = log(base, 100)
    return round(t, 0.01) + round(a1, 0.01) + round(a2, 0.01) + round(l1, 0.01) + round(l2, 0.01)

/proc/test_atan2_only(x, y)
    var/r = 0
    for(var/i = 1 to 2)
        r = arctan(x, y)
    return r

/proc/test_tan_only(deg)
    var/r = 0
    for(var/i = 1 to 2)
        r = tan(deg)
    return r

/proc/test_bitnot(x)
    var/r = 0
    for(var/i = 1 to 2)
        r = ~x
    return r

/proc/test_equiv_num(a, b)
    var/e1 = (a ~= b)
    var/e2 = (a ~! b)
    return e1 * 10 + e2

/proc/test_equiv_obj(datum/A, datum/B)
    var/e1 = (A ~= B)
    var/e2 = (A ~! B)
    return e1 * 10 + e2

/proc/test_compound(x, y)
    var/a = x
    a += y
    a -= 3
    a *= 2
    a /= 4
    var/b = 17
    b %= 5
    var/c = -7.5
    c %%= 2
    var/d = 15
    d &= 6
    d |= 8
    d ^= 3
    var/e = 5
    e <<= 2
    var/f = -1
    f >>= 24
    var/g = null
    g |= 3.7
    var/h = 3.7
    h |= null
    var/k = 5
    k <<= 16777218
    return round(a, 0.01) + b * 10 + c + d * 100 + e + f + g + round(h, 0.1) + k

/world/New()
    // Round(x, step)
    var/r_pos = "[test_round2(2.5, 1)],[test_round2(-2.5, 1)],[test_round2(-0.5, 1)],[test_round2(0.25, 0.1)],[test_round2(1.15, 0.1)],[test_round2(8388607.5, 0.01)]"
    var/r_neg = "[test_round2(7, -5)],[test_round2(-7, -2)],[test_round2(null, 5)]"

    // Min / Max (3+ args + null vs 0 tie breaking + NaN)
    var/mm = "[test_minmax(5, 1, 9, 3)],[test_minmax(-5, -1, null, -2)]"
    var/mn1 = test_minmax_raw(1, null, 2)
    var/mn2 = test_minmax_raw(0, null, 2)
    var/mn3 = test_minmax_raw(null, 0, 2)
    var/mx1 = test_max_raw(null, -1, -2)
    var/mx2 = test_max_raw(null, 0, -2)
    var/mm_null = "[isnull(mn1)]/[mn1],[isnull(mn2)]/[mn2],[isnull(mn3)]/[mn3],[isnull(mx1)]/[mx1],[isnull(mx2)]/[mx2]"

    // Tan / ArcTan(1) / ArcTan(2) all 4 quadrants + zero + cardinals / Log(1) / Log(2)
    var/tl = "[test_trig_log(45, 1, 10)],[test_tan_only(0)],[test_tan_only(180)],[isinf(test_tan_only(90))],[isinf(test_tan_only(270))]"
    var/q = "[test_atan2_only(1, 1)],[test_atan2_only(-1, 1)],[test_atan2_only(-1, -1)],[test_atan2_only(1, -1)],[test_atan2_only(1, 0)],[test_atan2_only(0, 1)],[test_atan2_only(-1, 0)],[test_atan2_only(0, -1)],[test_atan2_only(0, 0)],[test_atan2_only(null, 1)]"

    // BitNot
    var/bn = "[test_bitnot(0)],[test_bitnot(-3)],[test_bitnot(255)],[test_bitnot(null)],[test_bitnot(16777215)]"

    // Equiv / NotEquiv on num/null and obj/matrix
    var/matrix/M_id = matrix()
    var/matrix/M_sc = matrix()
    M_sc.Scale(2, 2)
    var/datum/D1 = new
    var/datum/D2 = new
    var/eq = "[test_equiv_num(5, 5)],[test_equiv_num(5, 6)],[test_equiv_num(0, null)],[test_equiv_num(null, null)],[test_equiv_obj(M_id, null)],[test_equiv_obj(M_sc, null)],[test_equiv_obj(D1, D1)],[test_equiv_obj(D1, D2)],[test_equiv_obj(null, null)]"

    // SlotCompound
    var/sc = "[test_compound(10, 5)],[test_compound(null, 8)]"

    OUT = "[r_pos]|[r_neg]|[mm]|[mm_null]|[tl]|[q]|[bn]|[eq]|[sc]"
"#;
        assert_three_tier_parity(
            happy_src,
            &[
                "test_round2",
                "test_minmax",
                "test_minmax_raw",
                "test_max_raw",
                "test_trig_log",
                "test_atan2_only",
                "test_tan_only",
                "test_bitnot",
                "test_equiv_num",
                "test_equiv_obj",
                "test_compound",
            ],
            &[],
            Some(0),
        );

        // Runtime error bailout parity: round(x, 0), log(<=0), log(1, x), SlotCompound div/mod by 0, large ~x.
        let err_src = r#"
var/global/OUT = ""

/proc/jit_round_err(x, s)
    var/r = 0
    for(var/i = 1 to 2)
        r = round(x, s)
    return r

/proc/jit_log_err(a, b)
    var/r = 0
    for(var/i = 1 to 2)
        r = log(a, b)
    return r

/proc/jit_log1_err(a)
    var/r = 0
    for(var/i = 1 to 2)
        r = log(a)
    return r

/proc/jit_cdiv_err(a, b)
    var/x = a
    x /= b
    return x

/proc/jit_cmod_err(a, b)
    var/x = a
    x %= b
    return x

/proc/jit_bnot_big(a)
    var/r = 0
    for(var/i = 1 to 2)
        r = ~a
    return r

/world/New()
    // Warm up each proc so it compiles to JIT first.
    jit_round_err(5, 1)
    jit_log_err(10, 100)
    jit_log1_err(10)
    jit_cdiv_err(10, 2)
    jit_cmod_err(10, 3)
    jit_bnot_big(5)

    var/e1 = 0
    try
        jit_round_err(5, 0)
    catch(var/exception/e)
        e1 = 1
    var/e2 = 0
    try
        jit_round_err(5, null)
    catch(var/exception/e)
        e2 = 1
    var/e3 = 0
    try
        jit_log_err(1, 10)
    catch(var/exception/e)
        e3 = 1
    var/e4 = 0
    try
        jit_log_err(10, 0)
    catch(var/exception/e)
        e4 = 1
    var/e5 = 0
    try
        jit_log1_err(-1)
    catch(var/exception/e)
        e5 = 1
    var/e6 = 0
    try
        jit_cdiv_err(10, 0)
    catch(var/exception/e)
        e6 = 1
    var/e7 = 0
    try
        jit_cmod_err(10, 0)
    catch(var/exception/e)
        e7 = 1
    var/b_big = jit_bnot_big(2147483904)
    OUT = "[e1][e2][e3][e4][e5][e6][e7]|[b_big]"
"#;
        assert_three_tier_parity(
            err_src,
            &[
                "jit_round_err",
                "jit_log_err",
                "jit_log1_err",
                "jit_cdiv_err",
                "jit_cmod_err",
                "jit_bnot_big",
            ],
            &[],
            None,
        );
    }

    #[test]
    fn d3_nullable_obj_list_predicates_and_tg13_hot_procs() {
        let src = r#"
/world
    maxx = 3
    maxy = 3
    maxz = 1
    turf = /turf/floor

var/global/OUT = ""

/datum/gas_mixture
    var/list/gases = null
    var/temperature = 293.15
    var/volume = 2500
    proc/total_moles()
        var/m = values_sum(gases)
        return m
    proc/return_volume()
        var/v = volume
        return v
    proc/return_pressure()
        if(volume > 0)
            var/m = values_sum(gases)
            return m * 8.31 * temperature / volume
        return 0

/turf/floor
    var/datum/gas_mixture/air = null

/mob/living
/mob/living/silicon
/mob/living/silicon/ai
/mob/living/silicon/ai/malf
/mob/living/carbon/human
/obj/crate

/proc/dmrun_boxes_overlap(list/box_a, list/box_b)
    return box_a && box_b && box_a[1] < box_b[3] && box_b[1] < box_a[3] && box_a[2] < box_b[4] && box_b[2] < box_a[4]

/proc/dmrun_transform_is_non_identity(matrix/M)
    if(!M)
        return 0
    return M.a != 1 || M.b != 0 || M.c != 0 || M.d != 0 || M.e != 1 || M.f != 0

/proc/dmrun_effective_scale(matrix/M)
    if(!M)
        return 1
    var/sx = sqrt(M.a * M.a + M.d * M.d)
    var/sy = sqrt(M.b * M.b + M.e * M.e)
    return max(sx, sy)

/proc/dmrun_is_ai_mob(mob/M)
    var/r = istype(M, /mob/living/silicon/ai)
    return r

/proc/check_obj_ops(atom/A, atom/B)
    var/eq = (A == B)
    var/ne = (A != B)
    var/an = (A == null)
    var/nn = isnull(A)
    var/air_t = A?.loc ? 1 : 0
    return eq * 10000 + ne * 1000 + an * 100 + nn * 10 + air_t

/proc/check_turf_air_temp(turf/floor/T)
    var/datum/gas_mixture/G = T?.air
    if(!G)
        return -1
    return G.temperature

/proc/get_loc_obj(atom/A)
    if(!A)
        return null
    return A.loc

/proc/check_kind_preds(atom/A)
    return isturf(A) * 100000 + ismob(A) * 10000 + isobj(A) * 1000 + isarea(A) * 100 + isloc(A) * 10 + ismovable(A)

/proc/check_scalar_preds(list/L, num_v)
    return isnull(L) * 10000 + islist(L) * 1000 + isnum(num_v) * 100 + istext(num_v) * 10 + ispath(/mob/living)

/proc/check_istype_declared(mob/living/silicon/M, turf/floor/T)
    var/a = istype(M)
    var/b = istype(T.air)
    var/c = istype(M, /mob/living)
    return a * 100 + b * 10 + c

/proc/check_list_len_and_sum(list/L)
    var/n = length(L)
    var/s = values_sum(L)
    return n * 1000 + s

/proc/check_load_src_eq(atom/other)
    var/datum/gas_mixture/G = new
    return isnull(other) ? 0 : 1

/datum/node
    proc/is_same(datum/node/other)
        var/r = (src == other)
        return r

/world/New()
    // 1. dmrun_boxes_overlap (JumpIfFalseKeep on List -> Null vs 0 vs 1)
    var/list/b1 = list(0, 0, 10, 10)
    var/list/b2 = list(5, 5, 15, 15)
    var/list/b3 = list(20, 20, 30, 30)
    var/bo1 = dmrun_boxes_overlap(b1, b2)
    var/bo2 = dmrun_boxes_overlap(b1, b3)
    var/bo3 = dmrun_boxes_overlap(null, b2)
    var/bo4 = dmrun_boxes_overlap(b1, null)
    var/boxes_out = "[bo1],[bo2],[isnull(bo3)],[isnull(bo4)]"

    // 2. Matrix transform procs (nullable Obj + SlotJumpIfFalse + plain fields)
    var/matrix/M_id = matrix()
    var/matrix/M_sc = matrix()
    M_sc.Scale(2, 3)
    var/mat_out = "[dmrun_transform_is_non_identity(null)],[dmrun_transform_is_non_identity(M_id)],[dmrun_transform_is_non_identity(M_sc)],[dmrun_effective_scale(null)],[dmrun_effective_scale(M_sc)]"

    // 3. gas_mixture (LoadInstanceVar -> List -> ValuesSum + assoc/mixed/null/alist)
    var/datum/gas_mixture/GM = new
    GM.gases = list("o2" = 21, "n2" = 79, "bad" = "nope", "nil" = null)
    var/datum/gas_mixture/GM_empty = new
    GM_empty.gases = list()
    var/datum/gas_mixture/GM_null = new
    var/datum/gas_mixture/GM_alist = new
    GM_alist.gases = alist("co2" = 10, "o2" = 5)
    var/gas_out = "[GM.total_moles()],[GM.return_volume()],[round(GM.return_pressure(), 0.01)],[GM_empty.total_moles()],[GM_null.total_moles()],[GM_alist.total_moles()]"

    // 4. dmrun_is_ai_mob + istype (exact, subtype, unrelated, null, deleted)
    var/mob/living/silicon/ai/AI = new
    var/mob/living/silicon/ai/malf/MALF = new
    var/mob/living/carbon/human/HUM = new
    var/mob/living/silicon/ai/DEAD_AI = new
    del(DEAD_AI)
    var/ai_out = "[dmrun_is_ai_mob(AI)],[dmrun_is_ai_mob(MALF)],[dmrun_is_ai_mob(HUM)],[dmrun_is_ai_mob(null)],[dmrun_is_ai_mob(DEAD_AI)]"

    // 5. Obj equality, LoadSrc, Obj-returning field reads (T.air, M.loc), JIT_OK_OBJ return
    var/turf/floor/T1 = locate(1, 1, 1)
    var/turf/floor/T2 = locate(2, 1, 1)
    T1.air = GM
    AI.loc = T1
    var/obj/crate/CR = new(T1)
    var/atom/movable/MV = new(T1)
    var/area/AR = T1.loc
    var/datum/node/N1 = new
    var/datum/node/N2 = new
    var/obj_out = "[check_obj_ops(AI, AI)],[check_obj_ops(AI, HUM)],[check_obj_ops(null, AI)],[check_obj_ops(DEAD_AI, null)],[check_turf_air_temp(T1)],[check_turf_air_temp(T2)],[check_turf_air_temp(null)],[get_loc_obj(AI) == T1],[isnull(get_loc_obj(null))],[N1.is_same(N1)],[N1.is_same(N2)]"

    // 6. Kind predicates (turf, mob, obj, movable, area, datum, null, deleted) + scalar preds + istype(1)
    var/kp = "[check_kind_preds(T1)],[check_kind_preds(AI)],[check_kind_preds(CR)],[check_kind_preds(MV)],[check_kind_preds(AR)],[check_kind_preds(GM)],[check_kind_preds(null)],[check_kind_preds(DEAD_AI)]"
    var/sp = "[check_scalar_preds(b1, 5)],[check_scalar_preds(null, null)],[check_istype_declared(AI, T1)],[check_istype_declared(HUM, T2)],[check_istype_declared(null, T1)]"

    // 7. length(L) and values_sum(L) on plain list, alist, empty, null
    var/ls = "[check_list_len_and_sum(GM.gases)],[check_list_len_and_sum(GM_alist.gases)],[check_list_len_and_sum(list())],[check_list_len_and_sum(null)]"

    OUT = "[boxes_out]|[mat_out]|[gas_out]|[ai_out]|[obj_out]|[kp]|[sp]|[ls]"
"#;
        assert_three_tier_parity(
            src,
            &[
                "dmrun_boxes_overlap",
                "dmrun_transform_is_non_identity",
                "dmrun_effective_scale",
                "dmrun_is_ai_mob",
                "check_obj_ops",
                "check_turf_air_temp",
                "get_loc_obj",
                "check_kind_preds",
                "check_scalar_preds",
                "check_istype_declared",
                "check_list_len_and_sum",
            ],
            &[
                ("/datum/gas_mixture", "total_moles"),
                ("/datum/gas_mixture", "return_volume"),
                ("/datum/gas_mixture", "return_pressure"),
                ("/datum/node", "is_same"),
            ],
            Some(0),
        );
    }

    #[test]
    fn d4_switch_and_inline_coords_parity() {
        let src = r#"
/world
    maxx = 4
    maxy = 4
    maxz = 2

var/global/OUT = ""

/area/empty_room
/datum/point
    var/x = 42
    var/y = 99
    var/z = 7

/proc/switch_table_fn(dir)
    switch(dir)
        if(1)
            return 10
        if(2)
            return 20
        if(4)
            return 40
        if(8)
            return 80
        if(0)
            return 100
        if(null)
            return -1
        else
            return 999

/proc/switch_range_fn(v, lo, hi)
    switch(v)
        if(lo to hi)
            return 1
        if(-10 to -1)
            return 2
        if(100)
            return 3
        if(null)
            return 4
        else
            return 0

/proc/sum_turf_coords(list/turfs)
    var/acc = 0
    for(var/turf/T in turfs)
        acc += T.x * 100 + T.y * 10 + T.z
    return acc

/proc/read_any_xyz(atom/A)
    var/vx = A.x
    var/vy = A.y
    var/vz = A.z
    if(isnull(vx))
        return -1
    return vx * 100 + vy * 10 + vz

/world/New()
    // SwitchTable: dirs, 0, -0.0, null, unmatched, NaN
    var/neg_zero = -0.0
    var/inf = 1.#INF
    var/nan = inf - inf
    var/st = "[switch_table_fn(1)],[switch_table_fn(2)],[switch_table_fn(4)],[switch_table_fn(8)],[switch_table_fn(0)],[switch_table_fn(neg_zero)],[switch_table_fn(null)],[switch_table_fn(5)],[switch_table_fn(nan)]"

    // SwitchMatchExact + SwitchMatchRange: null must NOT match range even when 0 is inside [-5, 5]!
    var/sr = "[switch_range_fn(3, 1, 5)],[switch_range_fn(1, 1, 5)],[switch_range_fn(5, 1, 5)],[switch_range_fn(-3, 1, 5)],[switch_range_fn(100, 1, 5)],[switch_range_fn(null, -5, 5)],[switch_range_fn(0, null, 5)],[switch_range_fn(50, 1, 5)]"

    // Inline Turf x/y/z, Movable x/y/z (on turf + nullspace), Area x/y/z (populated + empty), Datum x/y/z
    var/turf/T1 = locate(2, 3, 1)
    var/turf/T2 = locate(4, 1, 2)
    var/list/ts = list(T1, T2)
    var/obj/O_on = new(T1)
    var/obj/O_nil = new
    var/area/A_pop = T1.loc
    var/area/empty_room/A_emp = new
    var/datum/point/P = new
    var/co = "[sum_turf_coords(ts)],[read_any_xyz(T1)],[read_any_xyz(T2)],[read_any_xyz(O_on)],[read_any_xyz(O_nil)],[read_any_xyz(A_pop)],[read_any_xyz(A_emp)],[read_any_xyz(P)]"

    OUT = "[st]|[sr]|[co]"
"#;
        assert_three_tier_parity(
            src,
            &[
                "switch_table_fn",
                "switch_range_fn",
                "sum_turf_coords",
                "read_any_xyz",
            ],
            &[],
            Some(0),
        );

        // Verify `null.x` bails and raises the exact DM runtime error!
        let err_src = r#"
/world
    maxx = 2
    maxy = 2
    maxz = 1
var/global/OUT = ""
/proc/read_x(atom/A)
    var/r = 0
    for(var/i = 1 to 2)
        r = A.x
    return r
/world/New()
    var/turf/T = locate(2, 1, 1)
    var/a = read_x(T)
    var/caught = 0
    try
        read_x(null)
    catch(var/exception/e)
        caught = 1
    OUT = "[a]|[caught]"
"#;
        assert_three_tier_parity(err_src, &["read_x"], &[], Some(2));
    }

    #[test]
    fn wave2_a1_scalar_numeric_field_writes_parity() {
        let src = r#"
/world
    maxx = 2
    maxy = 2
    maxz = 1

var/global/OUT = ""
var/global/datum/thing/G_THING = null
var/global/obj/counter/G_ATOM = null

/datum/thing
    var/n = 0
    var/const/k = 7

/datum/thing/proc/set_n(x)
    n = x

/datum/thing/proc/bump_pop(x)
    n += x

/datum/thing/proc/bump_ret(x)
    return (n += x)

/datum/thing/proc/sub_pop(x)
    n -= x

/datum/thing/proc/mul_pop(x)
    n *= x

/datum/thing/proc/div_pop(x)
    n /= x

/datum/thing/proc/mod_pop(x)
    n %= x

/datum/thing/proc/bump_then_div(d)
    n += 1
    var/r = 10 / d
    return r

/datum/thing/proc/write_const(x)
    k = x

/obj/counter
    var/n = 10
    var/light_range = 0

/obj/counter/proc/bump_pop(x)
    n += x

/obj/counter/proc/set_visual(x)
    alpha = x

/obj/counter/proc/set_light(x)
    light_range = x

/proc/ext_set_pop(datum/thing/T, x)
    T.n = x

/proc/ext_set_ret(datum/thing/T, x)
    return (T.n = x)

/proc/ext_add(datum/thing/T, x)
    return (T.n += x)

/proc/ext_sub(datum/thing/T, x)
    return (T.n -= x)

/proc/ext_mul(datum/thing/T, x)
    return (T.n *= x)

/proc/ext_div(datum/thing/T, x)
    return (T.n /= x)

/proc/ext_mod(datum/thing/T, x)
    return (T.n %= x)

/world/New()
    // 1. First-write default->own promotion + fast-path own writes across all 6 A1 ops
    var/datum/thing/T = new
    G_THING = T
    T.bump_pop(1)
    T.bump_pop(4)
    var/r1 = T.bump_ret(5)
    T.sub_pop(2)
    T.mul_pop(3)
    T.div_pop(4)
    T.mod_pop(5)
    var/after_self = "[r1],[T.n]"

    T.set_n(10)
    T.set_n(20)
    var/r2 = ext_set_ret(T, 30)
    ext_set_pop(T, 40)
    var/r3 = ext_add(T, 10)
    var/r4 = ext_sub(T, 5)
    var/r5 = ext_mul(T, 2)
    var/r6 = ext_div(T, 3)
    var/r7 = ext_mod(T, 7)
    var/after_ext = "[r2],[r3],[r4],[r5],[r6],[r7],[T.n]"

    // 2. Plain /atom counter (zero rev bump, compiles cleanly)
    var/obj/counter/A = new
    G_ATOM = A
    A.bump_pop(5)
    A.bump_pop(7)
    // Visual & light vars must be rejected from A1 JIT and still work identically
    A.set_visual(128)
    A.set_light(3)
    var/atom_out = "[A.n],[A.alpha],[A.light_range]"

    // 3. Zero-double-write guarantee: proc with fallible op after write
    var/datum/thing/D = new
    D.set_n(100)
    var/ok_div = D.bump_then_div(2)
    var/err_div = 0
    try
        D.bump_then_div(0)
    catch(var/exception/e)
        err_div = 1
    // Must be 102 (100 + 1 + 1), NEVER 103!
    var/zdw = "[ok_div],[err_div],[D.n]"

    // 4. Bail-before-mutate on div-by-zero, mod-by-zero, null.n, deleted src, const write
    var/datum/thing/E = new
    E.set_n(12)
    var/e_div0 = 0
    try
        E.div_pop(0)
    catch(var/exception/e1)
        e_div0 = 1
    var/e_mod0 = 0
    try
        E.mod_pop(0)
    catch(var/exception/e2)
        e_mod0 = 1
    var/e_null = 0
    try
        ext_set_pop(null, 5)
    catch(var/exception/e3)
        e_null = 1
    var/e_const = 0
    try
        E.write_const(9)
    catch(var/exception/e4)
        e_const = 1
    // Non-numeric field write bails cleanly to interpreter
    E.set_n("hello")
    var/e_str = E.n
    E.set_n(99)
    var/errs = "[e_div0],[e_mod0],[e_null],[e_const],[e_str],[E.n]"

    // 5. Matrix write excluded by PLAIN_DATUM_DISALLOWED_FLAGS (bails cleanly, preserves semantics)
    var/matrix/M = matrix()
    ext_set_pop(M, 42)

    OUT = "[after_self]|[after_ext]|[atom_out]|[zdw]|[errs]"
"#;
        let (mut vm, _out) = assert_three_tier_parity(
            src,
            &[
                "ext_set_pop",
                "ext_set_ret",
                "ext_add",
                "ext_sub",
                "ext_mul",
                "ext_div",
                "ext_mod",
            ],
            &[
                ("/datum/thing", "set_n"),
                ("/datum/thing", "bump_pop"),
                ("/datum/thing", "bump_ret"),
                ("/datum/thing", "sub_pop"),
                ("/datum/thing", "mul_pop"),
                ("/datum/thing", "div_pop"),
                ("/datum/thing", "mod_pop"),
                ("/obj/counter", "bump_pop"),
            ],
            None,
        );

        // Verify static rejections: post-write fallible op, var/const, visual, light.
        let ty_thing = vm.find_type("/datum/thing").unwrap();
        for &rej in &["bump_then_div", "write_const"] {
            let cp = vm.get_or_compile_proc(ty_thing, 0, rej).unwrap();
            assert_eq!(
                cp.jit_state.get(),
                JIT_STATE_REJECTED,
                "/datum/thing/proc/{rej} must NOT compile to A1 whole-proc JIT"
            );
        }
        let ty_counter = vm.find_type("/obj/counter").unwrap();
        for &rej in &["set_visual", "set_light"] {
            let cp = vm.get_or_compile_proc(ty_counter, 0, rej).unwrap();
            assert_eq!(
                cp.jit_state.get(),
                JIT_STATE_REJECTED,
                "/obj/counter/proc/{rej} must NOT compile to A1 JIT"
            );
        }

        // Verify datum rev bumps by +2 per JIT write, atom rev stays odd and unchanged,
        // and HUD watcher invalidates cleanly on datum write while atom stays on JIT fast path!
        with_jit_override(true, 1, || {
            let g_thing_sym = vm.intern("G_THING");
            let g_atom_sym = vm.intern("G_ATOM");
            let Value::Ref(thing_id) = vm.get_global_sym(g_thing_sym).unwrap().unwrap() else {
                panic!("expected G_THING ref");
            };
            let Value::Ref(atom_id) = vm.get_global_sym(g_atom_sym).unwrap().unwrap() else {
                panic!("expected G_ATOM ref");
            };

            let rev_datum_before = vm.obj(thing_id).unwrap().vars.rev;
            let rev_atom_before = vm.obj(atom_id).unwrap().vars.rev;
            assert_eq!(rev_datum_before & 1, 0, "datum rev must be even");
            assert_eq!(rev_atom_before & 1, 1, "atom rev must be odd");

            let bail_before = vm.vm_stats.jit_bailouts;
            vm.call_proc(
                Value::Ref(thing_id),
                "bump_pop",
                vec![(None, Value::Num(3.0))],
                Value::Null,
            )
            .unwrap();
            assert_eq!(
                vm.vm_stats.jit_bailouts, bail_before,
                "warmed datum bump_pop must run on inline JIT fast path with 0 bailouts"
            );
            assert_eq!(
                vm.obj(thing_id).unwrap().vars.rev,
                rev_datum_before.saturating_add(2),
                "datum JIT write must bump vars.rev by +2"
            );

            vm.call_proc(
                Value::Ref(atom_id),
                "bump_pop",
                vec![(None, Value::Num(4.0))],
                Value::Null,
            )
            .unwrap();
            assert_eq!(
                vm.vm_stats.jit_bailouts, bail_before,
                "warmed atom bump_pop must run on inline JIT fast path with 0 bailouts"
            );
            assert_eq!(
                vm.obj(atom_id).unwrap().vars.rev,
                rev_atom_before,
                "plain /atom JIT write must NOT bump vars.rev"
            );

            // Register a HUD watcher on the datum: atom JIT write must NOT bail;
            // datum JIT write MUST bail to interpreter and invalidate the watcher flag!
            let hud_valid = Rc::new(std::cell::Cell::new(true));
            vm.obj(thing_id).unwrap().vars.watch_hud(&hud_valid);
            assert!(!crate::interp::hud_watchers_empty());

            let b_atom = vm.vm_stats.jit_bailouts;
            vm.call_proc(
                Value::Ref(atom_id),
                "bump_pop",
                vec![(None, Value::Num(1.0))],
                Value::Null,
            )
            .unwrap();
            assert_eq!(
                vm.vm_stats.jit_bailouts, b_atom,
                "plain /atom write must stay on JIT fast path even when HUD watchers exist"
            );
            assert!(hud_valid.get(), "atom write must not invalidate datum HUD watcher");

            vm.call_proc(
                Value::Ref(thing_id),
                "bump_pop",
                vec![(None, Value::Num(2.0))],
                Value::Null,
            )
            .unwrap();
            assert!(
                vm.vm_stats.jit_bailouts > b_atom,
                "datum write must bail from JIT when HUD watchers are active"
            );
            assert!(
                !hud_valid.get(),
                "datum write via interpreter fallback must invalidate HUD watcher"
            );
            assert!(
                crate::interp::hud_watchers_empty(),
                "HUD watcher table must be clean after invalidation"
            );
        });
    }

    #[test]
    fn wave2_b1_speculative_inlining_and_invalidation() {
        let src = r#"
var/global/OUT = ""

/proc/leaf_add(a, b)
    return a + b

/proc/leaf_def(a, b = 10)
    return a + b

/proc/mid_calc(x, y)
    return leaf_add(x * 2, leaf_def(y))

/proc/top_nested(x, y)
    return mid_calc(x, y) + 1

/proc/hot_val(x)
    return x + 1

/proc/call_hot_val(x)
    return hot_val(x) * 2

/datum/base
    var/n = 0

/datum/base/proc/bump(x)
    n += x

/datum/base/proc/get_n()
    return n

/datum/base/proc/self_double()
    return get_n() * 2

/datum/sub
    parent_type = /datum/base

/datum/sub/proc/bump(x)
    n += x * 10

/proc/apply_bump(datum/base/B, x)
    B.bump(x)

/proc/read_slot_method0(datum/base/B)
    return B.get_n() + 5

/proc/rec_sum(n)
    if(n <= 0)
        return 0
    return n + rec_sum(n - 1)

/world/New()
    // Warm & run depth-2 nested inline + literal default args
    var/n1 = mid_calc(1, 2) + mid_calc(3, 4)
    for(var/i = 1 to 10)
        n1 += top_nested(i, i)
    var/d_def = "[leaf_def(5)],[leaf_def(5, null)],[leaf_def(5, 3)]"

    // Warm & run SelfMethod0, SlotMethod0, CallProcPos(A1 write)
    var/datum/base/A = new
    var/datum/sub/S = new
    for(var/i = 1 to 10)
        apply_bump(A, 1)
    var/a_self = A.self_double()
    a_self = A.self_double()
    var/a_slot = read_slot_method0(A)
    a_slot = read_slot_method0(A)

    // Polymorphic receiver switch: warmed on /datum/base, then called with /datum/sub, then /datum/base!
    apply_bump(S, 2)
    apply_bump(A, 3)
    apply_bump(S, 4)
    var/poly = "[A.n],[S.n]"

    // Hot-reload target warmed directly so `call_hot_val` itself compiles to JIT_STATE_READY
    var/hv = call_hot_val(10)
    hv = call_hot_val(10)
    hv = call_hot_val(10)

    // Recursive proc (must not blow up or mis-inline)
    var/rc = rec_sum(20)

    OUT = "[n1]|[d_def]|[a_self],[a_slot]|[poly]|[hv]|[rc]"
"#;
        let (mut vm, _out) = assert_three_tier_parity(
            src,
            &["top_nested", "mid_calc", "call_hot_val", "read_slot_method0"],
            &[("/datum/base", "self_double")],
            None,
        );
        assert!(
            vm.vm_stats.jit_inlined_calls > 0,
            "expected B1 inlined calls > 0, got {}",
            vm.vm_stats.jit_inlined_calls
        );

        // Verify hot-reload / proc-override invalidates inlined callers immediately!
        with_jit_override(true, 1, || {
            let mut f = Frame::new(Value::Null, Value::Null);
            let v_before = vm
                .call_global_pub(&mut f, "call_hot_val", vec![(None, Value::Num(10.0))])
                .unwrap();
            assert_eq!(v_before.as_num(), Some(22.0));

            let root = vm.tree.root().index();
            let hot_sym = vm.intern("hot_val");
            fn override_hot_val(
                _vm: &mut Vm,
                args: &[(Option<String>, Value)],
            ) -> crate::vm_exec::RtResult<Option<Value>> {
                let x = args.first().and_then(|(_, v)| v.as_num()).unwrap_or(0.0);
                Ok(Some(Value::Num(x + 100.0)))
            }
            vm.set_proc_override(root, hot_sym, override_hot_val);

            let v_after = vm
                .call_global_pub(&mut f, "call_hot_val", vec![(None, Value::Num(10.0))])
                .unwrap();
            assert_eq!(
                v_after.as_num(),
                Some(220.0),
                "set_proc_override must immediately invalidate stale inlined JIT code"
            );
        });
    }

    #[test]
    fn wave2_c_osr_bench_dme_and_side_exits() {
        // 1. Exact `examples/bench/bench.dme` pattern (10k for 3-tier AST==BC==JIT parity).
        let bench_template = |n: usize| {
            format!(
                r#"
var/global/OUT = ""

/proc/add(a, b)
    return a + b

/datum/thing
    var/n = 0

/datum/thing/proc/bump(x)
    n += x

/world/New()
    var/total = 0
    var/datum/thing/T = new
    var/list/L = list()
    var/s = ""
    for(var/i = 1 to {n})
        total = add(total, i % 7)
        T.bump(1)
        if(i % 100 == 0)
            L += i
        if(i % 1000 == 0)
            s = "[s][i % 10]"
    OUT = "total=[total] n=[T.n] len=[length(L)] s=[length(s)]"
"#
            )
        };
        let (vm_10k, out_10k) = assert_three_tier_parity(&bench_template(10_000), &[], &[], Some(0));
        assert_eq!(out_10k, "total=29998 n=10000 len=100 s=10");
        assert!(vm_10k.vm_stats.osr_compiled > 0, "expected OSR loop to compile");
        assert!(vm_10k.vm_stats.osr_entries > 0, "expected OSR loop entries > 0");
        assert!(
            vm_10k.vm_stats.jit_inlined_calls > 0,
            "expected add() and T.bump() to inline inside OSR loop"
        );
        assert_eq!(
            vm_10k.vm_stats.jit_bailouts, 0,
            "happy-path bench.dme must have 0 whole-proc bailouts"
        );

        // 2. Full 1,000,000-iteration `bench.dme` exact parity check (JIT with gc-verify).
        let (vm_1m, out_1m) = run_mode(&bench_template(1_000_000), true, true, 64, true);
        assert_eq!(
            out_1m, "total=2999998 n=1000000 len=10000 s=1000",
            "1M bench.dme OSR output must match BYOND exact result"
        );
        assert!(vm_1m.vm_stats.osr_compiled > 0);
        assert!(vm_1m.vm_stats.osr_entries > 0);
        assert!(vm_1m.vm_stats.jit_inlined_calls > 1_900_000);
        assert_eq!(vm_1m.vm_stats.jit_bailouts, 0);

        // 3. Edge cases: mid-loop polymorphic receiver swap, mid-statement fallible op
        // zero-double-write, break, continue, early return, negative & fractional steps,
        // while loop without RangeNextSlot, and hot-reload OSR invalidation!
        let edge_src = r#"
var/global/OUT = ""

/datum/acc
    var/n = 0

/datum/acc/proc/bump(x)
    n += x

/datum/acc_big
    parent_type = /datum/acc

/datum/acc_big/proc/bump(x)
    n += x * 10

/proc/test_early_return(limit)
    var/s = 0
    for(var/i = 1 to 500)
        s += i
        if(i == limit)
            return s
    return -1

/proc/test_poly_loop()
    var/datum/acc/A = new
    var/datum/acc_big/B = new
    var/datum/acc/cur = A
    var/list/log_hits = list()
    for(var/i = 1 to 200)
        cur.bump(1)
        if(i == 100)
            cur = B
            log_hits += i
    return A.n * 10000 + B.n + length(log_hits)

/proc/test_mid_stmt_zdw()
    var/datum/acc/A = new
    var/x = 0
    var/caught = 0
    for(var/i = 1 to 100)
        var/d = (i == 60 ? 0 : 1)
        try
            var/y = (A.n += 1) + (10 / d)
            x += y
        catch(var/exception/e)
            caught += 1
    // A.n must be 100 (NEVER 101!)
    return "[A.n],[caught],[x]"

/proc/test_control_flow_and_steps()
    var/sum_break = 0
    for(var/i = 1 to 500)
        if(i % 2 == 0)
            continue
        if(i > 99)
            break
        sum_break += i

    var/sum_neg = 0
    for(var/i = 200 to 1 step -3)
        sum_neg += i

    var/sum_frac = 0
    for(var/i = 0 to 50 step 0.5)
        sum_frac += i

    var/w = 0
    var/k = 1
    while(k <= 300)
        w += k
        if(k % 50 == 0)
            var/list/tmp = list(k)
            w += length(tmp)
        k += 1

    return "[sum_break],[sum_neg],[sum_frac],[w]"

/world/New()
    var/r1 = test_early_return(123)
    var/r2 = test_poly_loop()
    var/r3 = test_mid_stmt_zdw()
    var/r4 = test_control_flow_and_steps()
    OUT = "[r1]|[r2]|[r3]|[r4]"
"#;
        let (vm_edges, _) = assert_three_tier_parity(edge_src, &[], &[], None);
        assert!(vm_edges.vm_stats.osr_compiled >= 3);
        assert!(vm_edges.vm_stats.osr_entries > 0);

        // 4. Infinite loop / instruction budget limit inside OSR must stop cleanly without hanging!
        let inf_src = r#"
/proc/spin()
    var/x = 0
    while(1)
        x += 1
    return x
"#;
        with_jit_override(true, 1, || {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("inf_osr.dme");
            std::fs::write(&dme, inf_src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = true;
            vm.gc_verify_override = Some((1, true));
            vm.boot(&[]).unwrap();
            // Leave room for ~500 statements so OSR compiles, enters, and hits budget cap cleanly.
            vm.budget = 1_999_999_500;
            let mut f = Frame::new(Value::Null, Value::Null);
            let res = vm.call_global_pub(&mut f, "spin", vec![]);
            // Top-level uncaught runtime error is reported via `report_error` and returns Null,
            // leaving `vm.budget > 2_000_000_000`.
            assert!(res.is_ok() || res.as_ref().unwrap_err().msg.contains("too many instructions"));
            assert!(
                vm.budget > 2_000_000_000,
                "spin loop must exhaust instruction budget cleanly (budget={})",
                vm.budget
            );
            assert!(
                vm.vm_stats.osr_entries > 0 && vm.vm_stats.osr_side_exits > 0,
                "spin loop should have entered OSR and side-exited on budget exhaustion"
            );
        });

        // 5. Hot-reload / proc-override invalidation of an OSR loop's inlined callee!
        let osr_reload_src = r#"
/proc/step_val(x)
    return x + 1

/proc/sum_loop(n)
    var/acc = 0
    var/list/sink = list()
    for(var/i = 1 to n)
        acc += step_val(1)
        if(i == n)
            sink += acc
    return acc
"#;
        with_jit_override(true, 1, || {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("osr_reload.dme");
            std::fs::write(&dme, osr_reload_src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = true;
            vm.gc_verify_override = Some((1, true));
            vm.boot(&[]).unwrap();

            let mut f = Frame::new(Value::Null, Value::Null);
            let r1 = vm
                .call_global_pub(&mut f, "sum_loop", vec![(None, Value::Num(100.0))])
                .unwrap();
            assert_eq!(r1.as_num(), Some(200.0));
            assert!(vm.vm_stats.osr_entries > 0);

            let root = vm.tree.root().index();
            let sym = vm.intern("step_val");
            fn override_step(
                _vm: &mut Vm,
                args: &[(Option<String>, Value)],
            ) -> crate::vm_exec::RtResult<Option<Value>> {
                let x = args.first().and_then(|(_, v)| v.as_num()).unwrap_or(0.0);
                Ok(Some(Value::Num(x + 9.0)))
            }
            vm.set_proc_override(root, sym, override_step);

            let r2 = vm
                .call_global_pub(&mut f, "sum_loop", vec![(None, Value::Num(100.0))])
                .unwrap();
            assert_eq!(
                r2.as_num(),
                Some(1000.0),
                "set_proc_override must immediately invalidate OSR loop's stale inlined callee"
            );
        });
    }

    #[test]
    fn w1_lists_benchmark_whole_proc_jit_and_osr_parity() {
        let src = r#"
var/global/OUT = ""

/proc/work(n)
    var/list/L = list()
    for(var/i = 1 to n)
        L += i
    var/s = 0
    for(var/x in L)
        s += x
    for(var/i = 1 to L.len)
        s += L[i]
    return s

/proc/work_mutate_index(n)
    var/list/L = list()
    for(var/i = 1 to n)
        L += i
    for(var/i = 1 to L.len)
        L[i] = L[i] * 2
    var/s = 0
    for(var/x in L)
        s += x
    return s

/proc/osr_list_build_and_set(n)
    var/list/L = list()
    var/tag = ""
    for(var/i = 1 to n)
        L += i
        if(i == n)
            tag = "done"
    for(var/i = 1 to L.len)
        L[i] = L[i] + 1
        if(i == n)
            tag = "[tag]!"
    var/s = 0
    for(var/i = 1 to L.len)
        s += L[i]
    return "[tag]:[s]"

/world/New()
    var/r1 = 0
    var/r2 = 0
    for(var/k = 1 to 6)
        r1 = work(1000)
        r2 = work_mutate_index(500)
    var/r3 = osr_list_build_and_set(400)
    OUT = "[r1]|[r2]|[r3]"
"#;
        let (vm, out) = assert_three_tier_parity(src, &["work", "work_mutate_index"], &[], Some(0));
        // sum(1..1000) = 500500, doubled = 1001000; 2*sum(1..500) = 250500; sum(2..401) = 80600
        assert_eq!(out, "1001000|250500|done!:80600");
        assert!(vm.vm_stats.jit_calls >= 10, "expected whole-proc JIT calls on work & work_mutate_index");
        assert!(vm.vm_stats.osr_entries > 0, "expected OSR entries on osr_list_build_and_set");
    }

    #[test]
    fn w1_list_mutation_during_iteration_and_proxies_and_gc_parity() {
        // Covers:
        // 1. Mutation during `for(var/x in L)` (append, cut, overwrite, reassign, nested loops)
        //    for both small (<8) and large (>=16, exercising CoW LiveList & JIT snapshot).
        // 2. Proxy/alist/watched/non-plain lists (`alist`, `contents`, `vis_contents`, `args`, `vars`).
        // 3. `L += list(...)` flattening vs `L += scalar` vs `L += null` vs `L += L` vs `L.Add(...)`.
        // 4. Negative/zero/OOB indexing runtime error handling.
        // 5. GC refcount parity (`gc_verify_override = Some((1, true))`) on datum refs & nested lists.
        let src = r#"
var/global/OUT = ""

/datum/item
    var/val = 0
    New(v)
        val = v

/obj/box
    var/list/bag = list()

/proc/iter_append_local(n)
    var/list/L = list()
    for(var/i = 1 to n)
        L += i
    var/s = 0
    for(var/x in L)
        s += x
        L += x * 10
    return s + L.len

/proc/iter_cut_overwrite_reassign(n)
    var/list/L = list()
    for(var/i = 1 to n)
        L += i
    var/s1 = 0
    for(var/x in L)
        s1 += x
        if(x == 2)
            L[3] = 999
            L.Cut(5)
    var/list/L2 = list()
    for(var/i = 1 to n)
        L2 += i
    var/s2 = 0
    for(var/x in L2)
        s2 += x
        if(x == 3)
            L2 = list(100, 200)
    // Nested loops mutating the same list
    var/list/L3 = list()
    for(var/i = 1 to 12)
        L3 += i
    var/s3 = 0
    for(var/a in L3)
        for(var/b in L3)
            if(a == 1 && b == 2)
                L3 += 99
            if(b <= 2)
                s3 += a + b
    return "[s1]|[L.len]|[s2]|[L2.len]|[s3]|[L3.len]"

/proc/push_variants()
    var/list/L = list()
    L += 1
    L += null
    L += list(2, 3)
    L += L
    L.Add(4)
    L.Add(5, list(6, 7), null)
    var/s = 0
    var/nulls = 0
    for(var/x in L)
        if(isnull(x))
            nulls += 1
        else
            s += x
    return "[L.len]:[s]:[nulls]"

/proc/proxies_and_alist(a, b)
    var/alist/A = alist()
    A += 2
    A += 1
    A += 2
    A[1] = 10
    A[2] = 20
    var/asum = 0
    var/aord = ""
    for(var/k in A)
        aord += "[k],"
        asum += A[k]
    var/obj/box/B = new()
    var/obj/box/C = new()
    B.contents += C
    var/ccount = 0
    for(var/x in B.contents)
        ccount += 1
    var/args_sum = 0
    for(var/v in args)
        args_sum += v
    B.vars["name"] = "crate"
    var/vname = B.vars["name"]
    var/oob = 0
    var/list/P = list(10, 20)
    try
        var/bad = P[0]
        oob += bad
    catch
        oob += 1
    try
        var/bad2 = P[-1]
        oob += bad2
    catch
        oob += 10
    try
        var/bad3 = P[3]
        oob += bad3
    catch
        oob += 100
    try
        P[0] = 5
    catch
        oob += 1000
    try
        P[3] = 5
    catch
        oob += 10000
    return "[aord][asum]|[ccount]|[args_sum]|[vname]|[oob]"

/proc/gc_list_stress()
    var/obj/box/B = new()
    for(var/i = 1 to 20)
        var/datum/item/I = new(i)
        B.bag += I
    var/sum1 = 0
    for(var/datum/item/I in B.bag)
        sum1 += I.val
    // Overwrite datum refs with numbers and numbers with datum refs
    for(var/i = 1 to 10)
        B.bag[i] = i * 3
    for(var/i = 11 to 20)
        var/datum/item/J = new(i * 2)
        B.bag[i] = J
    var/sum2 = 0
    for(var/i = 1 to 10)
        sum2 += B.bag[i]
    for(var/i = 11 to 20)
        var/datum/item/J = B.bag[i]
        sum2 += J.val
    // Nested list GC + mutation during iteration
    var/list/outer = list()
    for(var/i = 1 to 10)
        var/list/inner = list(new /datum/item(i), i)
        outer += list(inner)
        outer[outer.len] = inner
    var/sum3 = 0
    for(var/list/sub in outer)
        var/datum/item/D = sub[1]
        sum3 += D.val
        outer += null
    B.bag = null
    return "[sum1]|[sum2]|[sum3]|[outer.len]"

/proc/assoc_insert_and_ops()
    var/list/M = list()
    for(var/i = 1 to 32)
        M["k[i]"] = i
    for(var/i = 1 to 16)
        M["k[i]"] = i * 10
    M[null] = 77
    M.Cut(1, 3)
    M.Swap(1, 2)
    M += "plain_tail"
    M["plain_tail"] = 500
    var/s = M[null] + M["plain_tail"] + M["k3"] + M["k32"]
    return "[M.len]:[s]"

/world/New()
    var/r1 = 0
    var/r2 = ""
    var/r3 = ""
    var/r4 = ""
    var/r5 = ""
    var/r6 = ""
    for(var/k = 1 to 4)
        r1 = iter_append_local(16)
        r2 = iter_cut_overwrite_reassign(12)
        r3 = push_variants()
        r4 = proxies_and_alist(7, 8)
        r5 = gc_list_stress()
        r6 = assoc_insert_and_ops()
    OUT = "[r1]#[r2]#[r3]#[r4]#[r5]#[r6]"
"#;
        assert_three_tier_parity(src, &["iter_append_local"], &[], None);
    }

    #[test]
    fn pixel_move_transform_spatial_and_cold_branch_jit_parity() {
        // Verifies:
        // 1. Plain-read FieldIC & JIT for `step_x`/`step_y`/`bound_width`/`bound_height` (while writes stay special).
        // 2. Native JIT `get_step`/`get_turf`/`get_dist`/`get_dir` (including `pixloc` bailout parity).
        // 3. Zero-alloc non-escaping `atom.transform` (`ValKind::Transform`) with identity, scaled,
        //    translated, null-field matrix, and non-atom custom `var/transform` bailout.
        // 4. Read-only WholeProc cold-branch bailout pruning (`dmrun_pixel_dist`-style + early-return
        //    `dmrun_is_generic_floor_trigger`-style + inlined cold lazy-init guard).
        let src = r#"
var/global/OUT = ""
var/global/ops_ver = 5

/world
    maxx = 10
    maxy = 10
    maxz = 1

/datum/custom_tf
    var/transform = 123

/obj/mover
    var/flag = 0
    var/list/tags = null

/proc/has_v5()
    if(!ops_ver)
        ops_ver = text2num("5")
    return ops_ver >= 5

/proc/is_oversized_tf(atom/A)
    if(!A)
        return 0
    var/matrix/M = A.transform
    if(!M || !istype(M))
        return 0
    return (M.a * M.a + M.d * M.d > 1.5625) || (M.b * M.b + M.e * M.e > 1.5625) || abs(M.c) > 8 || abs(M.f) > 8

/proc/carrier_of(atom/A)
    if(!A || isturf(A))
        return A
    var/atom/cur = A
    var/hops = 0
    while(cur && !isturf(cur.loc) && hops < 8)
        cur = cur.loc
        hops++
    return cur

/proc/slow_visual_box(atom/A)
    return list("tag" = "[A.x],[A.y]", "val" = A.x * 10 + A.y)

/proc/pixel_dist_like(atom/A, atom/B)
    if(!A || !B)
        return 999999
    if(A == B)
        return 0
    var/turf/TA = get_step(A, 0)
    var/turf/TB = get_step(B, 0)
    if(!TA || !TB || TA.z != TB.z)
        return 999999
    var/atom/CA = carrier_of(A)
    var/atom/CB = carrier_of(B)
    var/a_over = (!isturf(CA) && is_oversized_tf(CA))
    var/b_over = (!isturf(CB) && is_oversized_tf(CB))
    if(a_over || b_over)
        var/list/ba = slow_visual_box(CA)
        var/list/bb = slow_visual_box(CB)
        return ba["val"] + bb["val"] + 1000
    var/ax = (TA.x - 1) * 32
    var/ay = (TA.y - 1) * 32
    if(ismovable(CA))
        var/atom/movable/MA = CA
        ax += MA.step_x + (MA.bound_width > 32 ? MA.bound_width - 32 : 0)
        ay += MA.step_y + (MA.bound_height > 32 ? MA.bound_height - 32 : 0)
    var/bx = (TB.x - 1) * 32
    var/by = (TB.y - 1) * 32
    if(ismovable(CB))
        var/atom/movable/MB = CB
        bx += MB.step_x + (MB.bound_width > 32 ? MB.bound_width - 32 : 0)
        by += MB.step_y + (MB.bound_height > 32 ? MB.bound_height - 32 : 0)
    var/dx = bx - ax
    var/dy = by - ay
    return sqrt(dx * dx + dy * dy) + (has_v5() ? 0 : 10000)

/proc/early_filter_like(obj/mover/M)
    if(!M || !M.flag || !isturf(M.loc))
        return 0
    return M.tags["hit"] ? 1 : 0

/proc/spatial_pair(A, B)
    var/turf/T = get_step(A, 4)
    var/d1 = get_dist(A, B)
    var/d2 = get_dir(A, B)
    return (T ? T.x : -1) * 1000 + d1 * 10 + d2

/world/New()
    var/obj/mover/A = new(locate(2, 2, 1))
    var/obj/mover/B = new(locate(5, 6, 1))
    A.step_x = 4
    A.step_y = 0
    B.step_x = 4
    B.step_y = 0
    B.bound_width = 40
    B.bound_height = 32
    var/obj/mover/C = new(A)
    var/obj/mover/S = new(locate(3, 3, 1))
    S.transform = matrix(2, 0, 0, 0, 2, 0)
    var/obj/mover/T = new(locate(4, 4, 1))
    var/matrix/MN = matrix()
    MN.a = null
    MN.c = 12
    T.transform = MN
    var/obj/mover/F = new(locate(2, 2, 1))
    F.flag = 1
    F.tags = list("hit" = 1)
    var/datum/custom_tf/DT = new()

    // Warm up and exercise JIT hot paths (no bailouts)
    var/hot_d = 0
    var/hot_c = 0
    var/hot_sp = 0
    var/hot_ef = 0
    var/hot_tf = 0
    for(var/i = 1 to 10)
        hot_d = pixel_dist_like(A, B)
        hot_c = pixel_dist_like(C, B)
        hot_sp = spatial_pair(A, B)
        hot_ef += early_filter_like(A)
        hot_tf += is_oversized_tf(A)

    // Exercise cold-branch bailouts & edge cases (scaled transform, null matrix component,
    // custom datum transform, pixloc get_dist/get_dir, cold string-lookup path in early_filter_like)
    var/cold_s = pixel_dist_like(S, B)
    var/cold_t = is_oversized_tf(T)
    var/cold_dt = is_oversized_tf(DT)
    var/cold_ef = early_filter_like(F)
    var/pixloc/PA = new(A)
    var/pixloc/PB = new(B)
    var/cold_pix = spatial_pair(PA, PB)
    OUT = "[round(hot_d, 0.01)]|[round(hot_c, 0.01)]|[hot_sp]|[hot_ef]|[hot_tf]|[cold_s]|[cold_t]|[cold_dt]|[cold_ef]|[cold_pix]"
"#;
        let (vm, out) = assert_three_tier_parity(
            src,
            &[
                "is_oversized_tf",
                "carrier_of",
                "pixel_dist_like",
                "early_filter_like",
                "spatial_pair",
            ],
            &[],
            None,
        );
        assert!(vm.vm_stats.jit_calls >= 30, "expected hot JIT calls, got {}", vm.vm_stats.jit_calls);
        assert!(vm.vm_stats.jit_inlined_calls >= 20, "expected inlined calls in pixel_dist_like, got {}", vm.vm_stats.jit_inlined_calls);
        assert!(out.contains("|0|0|"), "expected hot_ef=0 and hot_tf=0 in {out}");

        // Verify zero `/matrix` heap allocations during 50 consecutive JIT calls to `is_oversized_tf`
        // on an atom with unset (identity) transform!
        let zero_src = r#"
/obj/mover
var/global/obj/mover/TEST_A
/world/New()
    TEST_A = new
/proc/is_oversized_tf(atom/A)
    if(!A)
        return 0
    var/matrix/M = A.transform
    if(!M || !istype(M))
        return 0
    return (M.a * M.a + M.d * M.d > 1.5625) || (M.b * M.b + M.e * M.e > 1.5625) || abs(M.c) > 8 || abs(M.f) > 8
"#;
        with_jit_override(true, 1, || {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("zero_alloc_tf.dme");
            std::fs::write(&dme, zero_src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = true;
            vm.boot(&[]).unwrap();
            let sym_a = vm.intern("TEST_A");
            let atom_val = vm.get_global_sym(sym_a).unwrap().unwrap();
            let mut f = Frame::new(Value::Null, Value::Null);
            // Warm up 2 calls so JIT is compiled
            for _ in 0..2 {
                let r = vm
                    .call_global_pub(&mut f, "is_oversized_tf", vec![(None, atom_val.clone())])
                    .unwrap();
                assert_eq!(r.as_num(), Some(0.0));
            }
            let objs_before = vm.objs.len();
            let calls_before = vm.vm_stats.jit_calls;
            let bailouts_before = vm.vm_stats.jit_bailouts;
            for _ in 0..50 {
                let r = vm
                    .call_global_pub(&mut f, "is_oversized_tf", vec![(None, atom_val.clone())])
                    .unwrap();
                assert_eq!(r.as_num(), Some(0.0));
            }
            assert_eq!(
                vm.vm_stats.jit_calls,
                calls_before + 50,
                "all 50 calls to is_oversized_tf must execute via Cranelift JIT"
            );
            assert_eq!(
                vm.objs.len(),
                objs_before,
                "JIT is_oversized_tf on identity transform must allocate ZERO /matrix objects"
            );
            assert_eq!(vm.vm_stats.jit_bailouts, bailouts_before);
        });
    }
}
