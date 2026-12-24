//! Pure-Rust Cranelift hot-proc JIT compiler (`--features jit`).
//!
//! Targets hot, side-effect-free, non-sleeping DM procedures dominated by
//! numeric arithmetic, bitwise math, branches, `for(var/i in a to b)` range
//! loops, `for(var/T in list)` field-scanning loops, and scalar math builtins.
//!
//! ## Deopt / Bailout Safety Guarantee
//! JIT-compiled procedures never mutate DM heap objects, globals, lists, GC
//! refcounts, or `Frame::slot_locals` prior to returning. On any dynamic guard
//! failure (non-`Num` operand, division/modulo by zero, field IC miss or non-`Num`
//! field, non-plain list, or tick budget exhaustion), the native code returns
//! `JIT_BAILOUT` (`0`), leaving the VM completely unmodified so the bytecode
//! interpreter executes the procedure from `pc = 0` with 100% BYOND 516.1689
//! parity (exact runtime errors, exceptions, operator overloads, and GC).

use std::cell::{RefCell, UnsafeCell};
use std::collections::VecDeque;
use std::rc::Rc;

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{
    types, AbiParam, Block, InstBuilder, MemFlagsData, StackSlotData, StackSlotKind,
    Value as ClifVal,
};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{FuncId, Linkage, Module};

use crate::interp::{Frame, Kind, Obj, ObjPage, OwnVars, TypeDefaults, VarLayout, VarStore, Vm};
use crate::value::{value_num_jit_layout, ObjId, Value};
use crate::vm_code::*;

const _: () = assert!(std::mem::size_of::<Option<Box<ObjPage>>>() == std::mem::size_of::<usize>());
const _: () = assert!(std::mem::size_of::<Option<Box<Obj>>>() == std::mem::size_of::<usize>());
const _: () = assert!(std::mem::size_of::<Rc<VarLayout>>() == std::mem::size_of::<usize>());
const _: () = assert!(std::mem::size_of::<Rc<TypeDefaults>>() == std::mem::size_of::<usize>());
const _: () = assert!(std::mem::size_of::<dm::objtree::NodeIndex>() == 4);
const _: () = assert!(std::mem::size_of::<Kind>() == 1);

const OBJ_PAGE_SHIFT: i64 = 12;
const OBJ_PAGE_MASK: i64 = (1 << 12) - 1;

const MONO_MODE_EMPTY: u8 = 0;
const MONO_MODE_OWN: u8 = 1;
const MONO_MODE_DEFAULT: u8 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
struct JitMonoFieldCache {
    /// Raw `Rc<VarLayout>` handle word (`0` = empty), pinned in `JitCompiled::pinned_layouts`.
    layout_word: usize,
    /// Raw `Rc<TypeDefaults>` handle word (used when `mode == MONO_MODE_DEFAULT`), pinned in `JitCompiled::pinned_defaults`.
    defaults_word: usize,
    /// Byte offset into `obj.vars.own.vals` (`mode == MONO_MODE_OWN`), or `f32::to_bits()` (`mode == MONO_MODE_DEFAULT`).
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
const MAX_JIT_OPS: usize = 2048;
const MAX_JIT_PROCS_PER_THREAD: usize = 4096;
const MAX_CONSECUTIVE_JIT_BAILOUTS: u8 = 8;

pub(super) const JIT_BAILOUT: i32 = 0;
pub(super) const JIT_OK_NUM: i32 = 1;
pub(super) const JIT_OK_NULL: i32 = 2;

const SLOT_KIND_UNUSED: u8 = 0;
const SLOT_KIND_NUM: u8 = 1;
const SLOT_KIND_OBJ: u8 = 2;
const SLOT_KIND_LIST: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ValKind {
    /// Unboxed `f32` value paired with `I8` tag (`1 = Num`, `0 = Null`).
    NumOrNull,
    /// Raw live `ObjId(u32)` handle (`I32`).
    Obj,
    /// Parameter slot index (`u16`) holding a `Value::List` in `Frame::slot_locals`.
    ListSlot(u16),
}

// Move the buffers out during execution so a nested call cannot alias them.
thread_local! {
    static JIT_ITERS: std::cell::Cell<[Vec<u32>; MAX_JIT_ITERS]> =
        const { std::cell::Cell::new([const { Vec::new() }; MAX_JIT_ITERS]) };
}

#[repr(C)]
struct JitCtx {
    vm: *mut Vm,
    cp: *const CProc,
    pos_args: *const Value,
    pos_args_len: usize,
    obj_pages_ptr: *const *const ObjPage,
    obj_pages_len: usize,
    mono_caches_ptr: *mut JitFieldICCache,
    compiled: *const JitCompiled,
    num_args: *const f32,
    obj_args: *const u32,
    iter_ptrs: [*const u32; MAX_JIT_ITERS],
    iter_lens: [u64; MAX_JIT_ITERS],
    max_budget: u64,
    budget_used: u64,
    src_obj: u32,
    out_num: f32,
    // Rust-only storage, never accessed directly by JIT IR.
    iter_storage: Option<[Vec<u32>; MAX_JIT_ITERS]>,
}

type JitEntryFn = unsafe extern "C" fn(*mut JitCtx) -> i32;

struct JitCompiled {
    entry: JitEntryFn,
    param_kinds: [u8; MAX_JIT_PARAMS],
    fixed_params: usize,
    needs_src_obj: bool,
    has_iters: bool,
    mono_caches: UnsafeCell<Box<[JitFieldICCache]>>,
    pinned_layouts: RefCell<Vec<Rc<VarLayout>>>,
    pinned_defaults: RefCell<Vec<Rc<TypeDefaults>>>,
}

// ---------------------------------------------------------------------------
// Extern "C" runtime helpers called from Cranelift native code
// ---------------------------------------------------------------------------

unsafe extern "C" fn jit_read_num_field(
    ctx: *mut JitCtx,
    obj_id: u32,
    ic_idx: u32,
    out_num: *mut f32,
) -> i32 {
    if obj_id == u32::MAX {
        return 0;
    }
    let ctx = &*ctx;
    let vm = &*ctx.vm;
    let cp = &*ctx.cp;
    let base = Value::Ref(ObjId(obj_id));
    if let Some(n) = vm.vm_read_num_field_ic(cp, ic_idx, &base) {
        *out_num = n;
        if !ctx.mono_caches_ptr.is_null() {
            let site = &mut *ctx.mono_caches_ptr.add(ic_idx as usize);
            let slot = if site.entries[0].mode == MONO_MODE_EMPTY {
                Some(0)
            } else if site.entries[1].mode == MONO_MODE_EMPTY {
                Some(1)
            } else {
                None
            };
            if let Some(slot) = slot {
                if let Some(obj) = vm.obj(ObjId(obj_id)) {
                    let layout_word = obj.vars.own.layout_raw_word();
                    let ty_idx = obj.ty.index() as u32;
                    let kind = obj.kind as u8;
                    let dup = slot == 1
                        && site.entries[0].layout_word == layout_word
                        && site.entries[0].ty_idx == ty_idx
                        && site.entries[0].kind == kind;
                    if !dup {
                        let name = cp.field_ics.read(ic_idx as usize, |ic| ic.sym);
                        let compiled = &*ctx.compiled;
                        let cache = &mut site.entries[slot];
                        if let Some(own_slot) = obj.vars.lookup_own_slot(name) {
                            compiled.pinned_layouts.borrow_mut().push(obj.vars.own.layout().clone());
                            cache.layout_word = layout_word;
                            cache.defaults_word = 0;
                            cache.val_offset_or_bits = (own_slot * std::mem::size_of::<Value>()) as u32;
                            cache.ty_idx = ty_idx;
                            cache.kind = kind;
                            cache.mode = MONO_MODE_OWN;
                        } else {
                            // Field came from immutable `TypeDefaults` and is absent from `obj.vars.own`.
                            compiled.pinned_layouts.borrow_mut().push(obj.vars.own.layout().clone());
                            compiled.pinned_defaults.borrow_mut().push(obj.vars.defaults.clone());
                            cache.layout_word = layout_word;
                            cache.defaults_word = obj.vars.defaults_raw_word();
                            cache.val_offset_or_bits = n.to_bits();
                            cache.ty_idx = ty_idx;
                            cache.kind = kind;
                            cache.mode = MONO_MODE_DEFAULT;
                        }
                    }
                }
            }
        }
        1
    } else {
        0
    }
}

unsafe extern "C" fn jit_read_global_num(
    ctx: *mut JitCtx,
    sym_idx: u32,
    out_num: *mut f32,
) -> i32 {
    let ctx = &*ctx;
    let vm = &*ctx.vm;
    let cp = &*ctx.cp;
    let sym = cp.syms[sym_idx as usize].0;
    match vm.globals.get(&sym) {
        Some(Value::Num(n)) => {
            *out_num = *n;
            1
        }
        Some(Value::Null) => 2,
        _ => 0,
    }
}

unsafe extern "C" fn jit_read_instance_num(
    ctx: *mut JitCtx,
    obj_id: u32,
    sym_idx: u32,
    out_num: *mut f32,
) -> i32 {
    if obj_id == u32::MAX {
        return 0;
    }
    let ctx = &*ctx;
    let vm = &*ctx.vm;
    let cp = &*ctx.cp;
    let Some(obj) = vm.obj(ObjId(obj_id)) else {
        return 0;
    };
    if obj.kind == crate::interp::Kind::World
        || vm.has_type_flag(
            obj.ty,
            crate::interp::tflags::PIXLOC
                | crate::interp::tflags::SAVEFILE
                | crate::interp::tflags::VECTOR,
        )
    {
        return 0;
    }
    let sym = cp.syms[sym_idx as usize].0;
    if let Some(Value::Num(n)) = obj.vars.get_sym(sym) {
        *out_num = *n;
        1
    } else {
        0
    }
}

unsafe extern "C" fn jit_iter_start(
    ctx: *mut JitCtx,
    list_slot: u32,
    spec_idx: u32,
    depth: u32,
) -> i32 {
    let depth = depth as usize;
    if depth >= MAX_JIT_ITERS {
        return 0;
    }
    let ctx = &mut *ctx;
    let vm = &*ctx.vm;
    let cp = &*ctx.cp;
    let spec = &cp.iter_lists[spec_idx as usize];
    if !spec.has_in_list {
        return 0;
    }
    let slot = list_slot as usize;
    if slot >= ctx.pos_args_len || ctx.pos_args.is_null() {
        return 0;
    }
    let Some(Value::List(list)) = ctx.pos_args.add(slot).as_ref() else {
        return 0;
    };
    let Ok(borrowed) = list.try_borrow() else {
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
                    if let Some(o) = vm.obj(*id) {
                        if o.ty == ty || vm.is_subtype(o.ty, ty) {
                            buf.push(id.0);
                        }
                    }
                }
            }
        } else {
            for item in &borrowed.items {
                match item {
                    Value::Ref(id) if vm.obj(*id).is_some() => buf.push(id.0),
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
                Value::Ref(id) if vm.obj(*id).is_some() => buf.push(id.0),
                _ => return 0,
            }
        }
    }
    ctx.iter_ptrs[depth] = buf.as_ptr();
    ctx.iter_lens[depth] = buf.len() as u64;
    1
}

unsafe extern "C" fn jit_list_get_num(
    ctx: *mut JitCtx,
    list_slot: u32,
    idx: f32,
    out_num: *mut f32,
) -> i32 {
    let ctx = &*ctx;
    let slot = list_slot as usize;
    if slot >= ctx.pos_args_len || ctx.pos_args.is_null() {
        return 0;
    }
    let Some(Value::List(list)) = ctx.pos_args.add(slot).as_ref() else {
        return 0;
    };
    let Ok(borrowed) = list.try_borrow() else {
        return 0;
    };
    if !borrowed.is_plain() || !(idx >= 1.0) {
        return 0;
    }
    let i = idx as usize;
    if i == 0 || i > borrowed.items.len() {
        return 0;
    }
    if let Value::Num(n) = borrowed.items[i - 1] {
        *out_num = n;
        1
    } else {
        0
    }
}

unsafe extern "C" fn jit_list_len(ctx: *mut JitCtx, list_slot: u32, out_num: *mut f32) -> i32 {
    let ctx = &*ctx;
    let slot = list_slot as usize;
    if slot >= ctx.pos_args_len || ctx.pos_args.is_null() {
        return 0;
    }
    let Some(Value::List(list)) = ctx.pos_args.add(slot).as_ref() else {
        return 0;
    };
    let Ok(borrowed) = list.try_borrow() else {
        return 0;
    };
    if borrowed.contents_of().is_some()
        || borrowed.args_of().is_some()
        || borrowed.has_index_hooks()
        || !borrowed.is_plain()
    {
        return 0;
    }
    *out_num = borrowed.items.len() as f32;
    1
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

// ---------------------------------------------------------------------------
// Thread-local Cranelift JIT engine
// ---------------------------------------------------------------------------

struct HelperIds {
    read_num_field: FuncId,
    read_global_num: FuncId,
    read_instance_num: FuncId,
    iter_start: FuncId,
    list_get_num: FuncId,
    list_len: FuncId,
    fmodf: FuncId,
    powf: FuncId,
    clamp: FuncId,
    sin: FuncId,
    cos: FuncId,
}

struct JitEngine {
    module: JITModule,
    fbx: FunctionBuilderContext,
    helpers: HelperIds,
    next_id: u64,
    compiled: Vec<Box<JitCompiled>>,
}

impl JitEngine {
    fn new() -> Option<Self> {
        let mut flag_builder = settings::builder();
        flag_builder.set("opt_level", "speed").ok()?;
        flag_builder.set("use_colocated_libcalls", "false").ok()?;
        let is_pic = if cfg!(target_arch = "x86_64") { "true" } else { "false" };
        flag_builder.set("is_pic", is_pic).ok()?;
        let isa_builder = cranelift_native::builder().ok()?;
        let isa = isa_builder.finish(settings::Flags::new(flag_builder)).ok()?;
        let mut builder = JITBuilder::with_isa(isa, cranelift_module::default_libcall_names());
        builder.symbol("dmrun_jit_read_num_field", jit_read_num_field as *const u8);
        builder.symbol("dmrun_jit_read_global_num", jit_read_global_num as *const u8);
        builder.symbol("dmrun_jit_read_instance_num", jit_read_instance_num as *const u8);
        builder.symbol("dmrun_jit_iter_start", jit_iter_start as *const u8);
        builder.symbol("dmrun_jit_list_get_num", jit_list_get_num as *const u8);
        builder.symbol("dmrun_jit_list_len", jit_list_len as *const u8);
        builder.symbol("dmrun_jit_fmodf", jit_fmodf as *const u8);
        builder.symbol("dmrun_jit_powf", jit_powf as *const u8);
        builder.symbol("dmrun_jit_clamp", jit_clamp as *const u8);
        builder.symbol("dmrun_jit_sin", jit_sin as *const u8);
        builder.symbol("dmrun_jit_cos", jit_cos as *const u8);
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
                &[ptr_ty, types::I32, types::I32, ptr_ty],
                types::I32,
            )?,
            read_global_num: decl(
                &mut module,
                "dmrun_jit_read_global_num",
                &[ptr_ty, types::I32, ptr_ty],
                types::I32,
            )?,
            read_instance_num: decl(
                &mut module,
                "dmrun_jit_read_instance_num",
                &[ptr_ty, types::I32, types::I32, ptr_ty],
                types::I32,
            )?,
            iter_start: decl(
                &mut module,
                "dmrun_jit_iter_start",
                &[ptr_ty, types::I32, types::I32, types::I32],
                types::I32,
            )?,
            list_get_num: decl(
                &mut module,
                "dmrun_jit_list_get_num",
                &[ptr_ty, types::I32, types::F32, ptr_ty],
                types::I32,
            )?,
            list_len: decl(
                &mut module,
                "dmrun_jit_list_len",
                &[ptr_ty, types::I32, ptr_ty],
                types::I32,
            )?,
            fmodf: decl(&mut module, "dmrun_jit_fmodf", &[types::F32, types::F32], types::F32)?,
            powf: decl(&mut module, "dmrun_jit_powf", &[types::F32, types::F32], types::F32)?,
            clamp: decl(
                &mut module,
                "dmrun_jit_clamp",
                &[types::F32, types::F32, types::F32],
                types::F32,
            )?,
            sin: decl(&mut module, "dmrun_jit_sin", &[types::F32], types::F32)?,
            cos: decl(&mut module, "dmrun_jit_cos", &[types::F32], types::F32)?,
        };

        Some(Self {
            module,
            fbx: FunctionBuilderContext::new(),
            helpers,
            next_id: 0,
            compiled: Vec::new(),
        })
    }
}

thread_local! {
    static JIT_ENGINE: RefCell<Option<Option<JitEngine>>> = const { RefCell::new(None) };
}

// ---------------------------------------------------------------------------
// Static Bytecode Analysis & Abstract Stack/Type Verification
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct PcState {
    stack: Vec<ValKind>,
    range_depth: usize,
    iter_depth: usize,
}

struct AnalyzedProc {
    slot_kinds: Vec<u8>,
    param_kinds: [u8; MAX_JIT_PARAMS],
    needs_src_obj: bool,
    max_stack: usize,
    max_ranges: usize,
    max_iters: usize,
    leaders: Vec<bool>,
    entry_states: Vec<Option<PcState>>,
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

/// Normalize quickened opcodes back to their canonical semantic form for analysis.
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
        Op::SlotAddNumFast(s) => Op::SlotAddNum(s),
        Op::SlotSubNumFast(s) => Op::SlotSubNum(s),
        Op::SlotAddConstNum(s, k) => Op::SlotAddConst(s, k),
        Op::IncrSlotPopNum(s, d) => Op::IncrSlotPop(s, d),
        Op::LtNumJump(t) => Op::JumpIfNotLess(t),
        Op::LeNumJump(t) => Op::JumpIfNotLessEq(t),
        Op::GtNumJump(t) => Op::JumpIfNotGreater(t),
        Op::GeNumJump(t) => Op::JumpIfNotGreaterEq(t),
        Op::EqNumJump(t) => Op::JumpIfEq(t),
        Op::NeNumJump(t) => Op::JumpIfNotEq(t),
        Op::GetFieldNumIC(ic) => Op::GetField(ic),
        Op::LoadSlotFieldNumIC(s, ic) => Op::LoadSlotField(s, ic),
        Op::AddSlotFieldNumIC(s, ic) => Op::AddSlotField(s, ic),
        Op::LoadSelfFieldNumIC(ic) => Op::LoadSelfField(ic),
        other => other,
    }
}

fn analyze_proc(cp: &CProc, ops: &[Op]) -> Option<AnalyzedProc> {
    let n = ops.len();
    if n == 0
        || n > MAX_JIT_OPS
        || cp.num_slots as usize > MAX_JIT_SLOTS
        || cp.fixed_params > MAX_JIT_PARAMS
        || !cp.spawns.is_empty()
        || !cp.try_handlers.is_empty()
        || !cp.static_vars.is_empty()
        || is_operator_dot_src(cp.pname)
    {
        return None;
    }

    let num_slots = cp.num_slots as usize;
    let mut slot_kinds = vec![SLOT_KIND_UNUSED; num_slots];
    let mut needs_src_obj = false;
    let mut has_interesting_work = false;
    let mut dead_mask = vec![false; n];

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

    // Pass 1: quick opcode eligibility + slot kind classification.
    // Note: slots written by `IterNextSlot` are Obj; slots read by `LoadSlotField`/`AddSlotField`
    // are Obj (or List if `ic.sym == sym::LEN`); param slots feeding `IterStart`/`GetIndex` are List.
    // Dead savefile arms guarded by `Op::SavefileCheck(not_sf_pc)` are skipped here and rejected if
    // ever reached in Pass 2.
    let mut pc = 0usize;
    while pc < n {
        let op = canonical_op(ops[pc]);
        match op {
            Op::SavefileCheck(not_sf_pc) => {
                let target = not_sf_pc as usize;
                if target <= pc || target >= n {
                    return None;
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
            | Op::RangeInit | Op::RangePop(_) | Op::IterPop(_) => {}

            Op::LoadGlobal(_) => {
                has_interesting_work = true;
            }

            Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Pow | Op::Mod | Op::FloatMod
            | Op::BitAnd | Op::BitOr | Op::BitXor | Op::LShift | Op::RShift
            | Op::Eq | Op::NotEq | Op::Less | Op::Greater | Op::LessEq | Op::GreaterEq
            | Op::LessOrGreater | Op::InRange | Op::Neg | Op::Not => {
                has_interesting_work = true;
            }

            Op::Jump(t) => {
                if (t as usize) >= n {
                    return None;
                }
                if (t as usize) <= pc {
                    has_interesting_work = true;
                }
            }
            Op::JumpIfFalse(t) | Op::JumpIfFalseKeep(t) | Op::JumpIfTrueKeep(t)
            | Op::JumpIfNullKeep(t) | Op::NotJumpIfFalse(t) | Op::JumpIfEq(t)
            | Op::JumpIfNotEq(t) | Op::JumpIfNotLess(t) | Op::JumpIfNotLessEq(t)
            | Op::JumpIfNotGreater(t) | Op::JumpIfNotGreaterEq(t) | Op::RangeNext(t) => {
                if (t as usize) >= n {
                    return None;
                }
                has_interesting_work = true;
            }

            Op::SlotJumpIfFalse(s, t) => {
                if (t as usize) >= n {
                    return None;
                }
                set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_NUM)?;
                has_interesting_work = true;
            }
            Op::RangeNextSlot(s, t) => {
                if (t as usize) >= n {
                    return None;
                }
                set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_NUM)?;
                has_interesting_work = true;
            }
            Op::IncrSlot(s, _) | Op::IncrSlotPop(s, _) | Op::SlotAddConst(s, _)
            | Op::SlotAddNum(s) | Op::SlotSubNum(s) => {
                set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_NUM)?;
                has_interesting_work = true;
            }

            Op::LoadSlot(s) | Op::LoadSlotRoot(s) => {
                if (s as usize) >= num_slots {
                    return None;
                }
            }
            Op::StoreSlot(s) | Op::InitSlot(s) | Op::StoreSlotKeep(s) => {
                if (s as usize) >= num_slots {
                    return None;
                }
            }

            Op::IterStart(spec_idx) => {
                let spec = cp.iter_lists.get(spec_idx as usize)?;
                if !spec.has_in_list {
                    return None;
                }
                has_interesting_work = true;
            }
            Op::IterNextSlot(s, t) => {
                if (t as usize) >= n {
                    return None;
                }
                set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_OBJ)?;
                has_interesting_work = true;
            }

            Op::LoadSlotField(s, ic) | Op::AddSlotField(s, ic) => {
                let (sym, flags) = cp.field_ics.read(ic as usize, |x| (x.sym, x.flags));
                if sym == crate::interp::sym::LEN && matches!(op, Op::LoadSlotField(_, _)) && (s as usize) < cp.fixed_params {
                    // Could be `list.len` on a list parameter; resolved in Pass 2 if slot is List.
                    if slot_kinds[s as usize] != SLOT_KIND_LIST {
                        if (flags & FIELD_IC_PLAIN_READ) == 0 {
                            set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_LIST)?;
                        } else {
                            set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_OBJ)?;
                        }
                    }
                } else {
                    if (flags & FIELD_IC_PLAIN_READ) == 0 {
                        return None;
                    }
                    set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_OBJ)?;
                }
                has_interesting_work = true;
            }
            Op::LoadSelfField(ic) => {
                let flags = cp.field_ics.read(ic as usize, |x| x.flags);
                if (flags & FIELD_IC_PLAIN_READ) == 0 {
                    return None;
                }
                needs_src_obj = true;
                has_interesting_work = true;
            }
            Op::LoadInstanceVar(_) => {
                needs_src_obj = true;
                has_interesting_work = true;
            }
            Op::GetField(ic) => {
                let flags = cp.field_ics.read(ic as usize, |x| x.flags);
                if (flags & FIELD_IC_PLAIN_READ) == 0 {
                    return None;
                }
                has_interesting_work = true;
            }
            Op::GetIndex => {
                has_interesting_work = true;
            }

            Op::CallNative(nop, argc) => {
                let ok = match (nop, argc) {
                    (
                        NativeOp::Abs
                        | NativeOp::Floor
                        | NativeOp::Ceil
                        | NativeOp::Round
                        | NativeOp::Sqrt
                        | NativeOp::Sin
                        | NativeOp::Cos
                        | NativeOp::Sign
                        | NativeOp::Trunc
                        | NativeOp::Fract
                        | NativeOp::IsInf
                        | NativeOp::IsNan,
                        1,
                    ) => true,
                    (NativeOp::Min | NativeOp::Max, 2) => true,
                    (NativeOp::Clamp | NativeOp::Lerp, 3) => true,
                    _ => false,
                };
                if !ok {
                    return None;
                }
                has_interesting_work = true;
            }

            // Any other opcode (calls, allocations, strings, mutations, etc.) -> not JITted.
            _ => return None,
        }
        pc += 1;
    }

    if !has_interesting_work {
        return None;
    }

    // Refine List parameter classification: if `LoadSlot(p)` immediately feeds `IterStart`
    // or `GetIndex` (base), mark `p` as `SLOT_KIND_LIST`.
    for pc in 0..n {
        if dead_mask[pc] {
            continue;
        }
        if let Op::IterStart(_) = canonical_op(ops[pc]) {
            if pc > 0 && !dead_mask[pc - 1] {
                if let Op::LoadSlot(s) | Op::LoadSlotRoot(s) = canonical_op(ops[pc - 1]) {
                    if (s as usize) < cp.fixed_params {
                        set_slot_kind(&mut slot_kinds, s as usize, SLOT_KIND_LIST)?;
                    } else {
                        return None;
                    }
                } else {
                    return None;
                }
            } else {
                return None;
            }
        }
    }

    // Any remaining unclassified non-list, non-obj slot defaults to Num if touched by LoadSlot/StoreSlot.
    for (pc, &raw_op) in ops.iter().enumerate() {
        if dead_mask[pc] {
            continue;
        }
        match canonical_op(raw_op) {
            Op::LoadSlot(s) | Op::LoadSlotRoot(s) | Op::StoreSlot(s) | Op::InitSlot(s) | Op::StoreSlotKeep(s) => {
                let idx = s as usize;
                if slot_kinds[idx] == SLOT_KIND_UNUSED {
                    slot_kinds[idx] = SLOT_KIND_NUM;
                }
            }
            _ => {}
        }
    }
    // Check if any `GetIndex` uses a parameter slot as base.
    let has_get_index = ops.iter().enumerate().any(|(pc, &o)| !dead_mask[pc] && matches!(canonical_op(o), Op::GetIndex));
    if has_get_index {
        for p in 0..cp.fixed_params {
            if slot_kinds[p] == SLOT_KIND_NUM {
                let mut used_as_num_slot_op = false;
                for (pc, &raw_op) in ops.iter().enumerate() {
                    if dead_mask[pc] {
                        continue;
                    }
                    match canonical_op(raw_op) {
                        Op::StoreSlot(s) | Op::InitSlot(s) | Op::StoreSlotKeep(s)
                        | Op::IncrSlot(s, _) | Op::IncrSlotPop(s, _) | Op::SlotAddConst(s, _)
                        | Op::SlotAddNum(s) | Op::SlotSubNum(s) | Op::RangeNextSlot(s, _)
                        | Op::SlotJumpIfFalse(s, _) if s as usize == p => {
                            used_as_num_slot_op = true;
                        }
                        _ => {}
                    }
                }
                if !used_as_num_slot_op {
                    for pc in 0..n {
                        if dead_mask[pc] {
                            continue;
                        }
                        if let Op::LoadSlot(s) | Op::LoadSlotRoot(s) = canonical_op(ops[pc]) {
                            if s as usize == p {
                                let feeds_index = (pc + 1 < n && !dead_mask[pc + 1] && matches!(canonical_op(ops[pc + 1]), Op::GetIndex))
                                    || (pc + 2 < n && !dead_mask[pc + 2] && matches!(canonical_op(ops[pc + 2]), Op::GetIndex))
                                    || (pc + 3 < n && !dead_mask[pc + 3] && matches!(canonical_op(ops[pc + 3]), Op::GetIndex) && matches!(canonical_op(ops[pc + 1]), Op::KeepExprRoot))
                                    || (pc + 2 < n && match canonical_op(ops[pc + 2]) {
                                        Op::SavefileCheck(t) => {
                                            let t = t as usize;
                                            (t + 1 < n && matches!(canonical_op(ops[t + 1]), Op::GetIndex))
                                                || (t + 2 < n && matches!(canonical_op(ops[t + 2]), Op::GetIndex))
                                        }
                                        _ => false,
                                    });
                                if feeds_index {
                                    slot_kinds[p] = SLOT_KIND_LIST;
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Pass 2: worklist abstract interpretation to verify exact stack depths, value kinds,
    // range/iter nesting depths, and collect CFG block leaders.
    let mut leaders = vec![false; n];
    leaders[0] = true;
    let mut entry_states: Vec<Option<PcState>> = vec![None; n];
    let init_state = PcState {
        stack: Vec::new(),
        range_depth: 0,
        iter_depth: 0,
    };
    entry_states[0] = Some(init_state);
    let mut worklist = VecDeque::new();
    worklist.push_back(0usize);

    let mut max_stack = 0usize;
    let mut max_ranges = 0usize;
    let mut max_iters = 0usize;

    let merge_edge = |target: usize,
                      st: &PcState,
                      entry_states: &mut [Option<PcState>],
                      worklist: &mut VecDeque<usize>|
     -> Option<()> {
        if target >= n || st.stack.len() > MAX_JIT_STACK || st.range_depth > MAX_JIT_RANGES || st.iter_depth > MAX_JIT_ITERS {
            return None;
        }
        match &entry_states[target] {
            None => {
                entry_states[target] = Some(st.clone());
                worklist.push_back(target);
                Some(())
            }
            Some(existing) if existing == st => Some(()),
            Some(_) => None,
        }
    };

    while let Some(pc) = worklist.pop_front() {
        if dead_mask[pc] {
            return None;
        }
        let mut st = entry_states[pc].clone().unwrap();
        let op = canonical_op(ops[pc]);
        let next_pc = pc + 1;

        let pop_num = |st: &mut PcState| -> Option<()> {
            match st.stack.pop()? {
                ValKind::NumOrNull => Some(()),
                _ => None,
            }
        };

        match op {
            Op::SavefileCheck(not_sf_pc) => {
                match *st.stack.last()? {
                    ValKind::NumOrNull | ValKind::ListSlot(_) => {
                        let t = not_sf_pc as usize;
                        leaders[t] = true;
                        if next_pc < n {
                            leaders[next_pc] = true;
                        }
                        merge_edge(t, &st, &mut entry_states, &mut worklist)?;
                        continue;
                    }
                    ValKind::Obj => return None,
                }
            }
            Op::LoadNull | Op::LoadNum(_) | Op::LoadDot | Op::LoadGlobal(_) => {
                st.stack.push(ValKind::NumOrNull);
            }
            Op::LoadSlot(s) | Op::LoadSlotRoot(s) => match slot_kinds[s as usize] {
                SLOT_KIND_NUM => st.stack.push(ValKind::NumOrNull),
                SLOT_KIND_OBJ => st.stack.push(ValKind::Obj),
                SLOT_KIND_LIST => st.stack.push(ValKind::ListSlot(s)),
                _ => return None,
            },
            Op::StoreSlot(s) | Op::InitSlot(s) => {
                let v = st.stack.pop()?;
                match (slot_kinds[s as usize], v) {
                    (SLOT_KIND_NUM, ValKind::NumOrNull) => {}
                    (SLOT_KIND_OBJ, ValKind::Obj) => {}
                    // `for(var/T in list)` emits `LoadNull; InitSlot(T)` before `IterNextSlot`?
                    // Actually `ForList` uses `IterNextSlot`, never `LoadNull; InitSlot(T)`.
                    // If a proc explicitly writes `LoadNull` to an Obj slot, bail from JIT.
                    _ => return None,
                }
            }
            Op::StoreSlotKeep(s) => {
                let v = *st.stack.last()?;
                match (slot_kinds[s as usize], v) {
                    (SLOT_KIND_NUM, ValKind::NumOrNull) => {}
                    (SLOT_KIND_OBJ, ValKind::Obj) => {}
                    _ => return None,
                }
            }
            Op::StoreDot => {
                if !matches!(st.stack.last()?, ValKind::NumOrNull) {
                    return None;
                }
            }
            Op::StoreDotPop => {
                pop_num(&mut st)?;
            }
            Op::IncrSlot(_, _) => {
                st.stack.push(ValKind::NumOrNull);
            }
            Op::IncrSlotPop(_, _) | Op::SlotAddConst(_, _) => {}
            Op::SlotAddNum(_) | Op::SlotSubNum(_) => {
                pop_num(&mut st)?;
            }
            Op::Pop | Op::PopStmtEnd | Op::PopNextStmt(_) => {
                st.stack.pop()?;
            }
            Op::KeepExprRoot | Op::Stmt(_) | Op::StmtEnd | Op::NextStmt(_) => {}

            Op::LoadSlotField(s, ic) => {
                let sym = cp.field_ics.read(ic as usize, |x| x.sym);
                match slot_kinds[s as usize] {
                    SLOT_KIND_OBJ => st.stack.push(ValKind::NumOrNull),
                    SLOT_KIND_LIST if sym == crate::interp::sym::LEN => st.stack.push(ValKind::NumOrNull),
                    _ => return None,
                }
            }
            Op::AddSlotField(s, _) => {
                if slot_kinds[s as usize] != SLOT_KIND_OBJ {
                    return None;
                }
                if !matches!(st.stack.last()?, ValKind::NumOrNull) {
                    return None;
                }
            }
            Op::LoadSelfField(_) | Op::LoadInstanceVar(_) => {
                st.stack.push(ValKind::NumOrNull);
            }
            Op::GetField(_) => {
                match st.stack.pop()? {
                    ValKind::Obj => st.stack.push(ValKind::NumOrNull),
                    _ => return None,
                }
            }
            Op::GetIndex => {
                pop_num(&mut st)?;
                match st.stack.pop()? {
                    ValKind::ListSlot(_) => st.stack.push(ValKind::NumOrNull),
                    _ => return None,
                }
            }

            Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Pow | Op::Mod | Op::FloatMod
            | Op::BitAnd | Op::BitOr | Op::BitXor | Op::LShift | Op::RShift
            | Op::Eq | Op::NotEq | Op::Less | Op::Greater | Op::LessEq | Op::GreaterEq
            | Op::LessOrGreater => {
                pop_num(&mut st)?;
                pop_num(&mut st)?;
                st.stack.push(ValKind::NumOrNull);
            }
            Op::InRange => {
                pop_num(&mut st)?;
                pop_num(&mut st)?;
                pop_num(&mut st)?;
                st.stack.push(ValKind::NumOrNull);
            }
            Op::Neg | Op::Not => {
                pop_num(&mut st)?;
                st.stack.push(ValKind::NumOrNull);
            }

            Op::CallNative(_, argc) => {
                for _ in 0..argc {
                    pop_num(&mut st)?;
                }
                st.stack.push(ValKind::NumOrNull);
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
                leaders[exit] = true;
                if next_pc < n {
                    leaders[next_pc] = true;
                }
                merge_edge(exit, &st, &mut entry_states, &mut worklist)?;
                st.stack.push(ValKind::NumOrNull);
                max_stack = max_stack.max(st.stack.len());
                merge_edge(next_pc, &st, &mut entry_states, &mut worklist)?;
                continue;
            }
            Op::RangeNextSlot(_, exit_pc) => {
                if st.range_depth == 0 {
                    return None;
                }
                let exit = exit_pc as usize;
                leaders[exit] = true;
                if next_pc < n {
                    leaders[next_pc] = true;
                }
                merge_edge(exit, &st, &mut entry_states, &mut worklist)?;
                merge_edge(next_pc, &st, &mut entry_states, &mut worklist)?;
                continue;
            }

            Op::IterStart(_) => {
                match st.stack.pop()? {
                    ValKind::ListSlot(_) => {}
                    _ => return None,
                }
                st.iter_depth += 1;
                max_iters = max_iters.max(st.iter_depth);
            }
            Op::IterPop(cnt) => {
                st.iter_depth = st.iter_depth.checked_sub(cnt as usize)?;
            }
            Op::IterNextSlot(_, exit_pc) => {
                if st.iter_depth == 0 {
                    return None;
                }
                let exit = exit_pc as usize;
                leaders[exit] = true;
                if next_pc < n {
                    leaders[next_pc] = true;
                }
                merge_edge(exit, &st, &mut entry_states, &mut worklist)?;
                merge_edge(next_pc, &st, &mut entry_states, &mut worklist)?;
                continue;
            }

            Op::Jump(target) => {
                let t = target as usize;
                leaders[t] = true;
                if next_pc < n {
                    leaders[next_pc] = true;
                }
                merge_edge(t, &st, &mut entry_states, &mut worklist)?;
                continue;
            }
            Op::JumpIfFalse(target) | Op::NotJumpIfFalse(target) => {
                pop_num(&mut st)?;
                let t = target as usize;
                leaders[t] = true;
                if next_pc < n {
                    leaders[next_pc] = true;
                }
                merge_edge(t, &st, &mut entry_states, &mut worklist)?;
                merge_edge(next_pc, &st, &mut entry_states, &mut worklist)?;
                continue;
            }
            Op::SlotJumpIfFalse(_, target) => {
                let t = target as usize;
                leaders[t] = true;
                if next_pc < n {
                    leaders[next_pc] = true;
                }
                merge_edge(t, &st, &mut entry_states, &mut worklist)?;
                merge_edge(next_pc, &st, &mut entry_states, &mut worklist)?;
                continue;
            }
            Op::JumpIfFalseKeep(target) | Op::JumpIfTrueKeep(target) => {
                if !matches!(st.stack.last()?, ValKind::NumOrNull) {
                    return None;
                }
                let t = target as usize;
                leaders[t] = true;
                if next_pc < n {
                    leaders[next_pc] = true;
                }
                // Taken branch keeps top of stack; fallthrough pops it!
                merge_edge(t, &st, &mut entry_states, &mut worklist)?;
                st.stack.pop()?;
                merge_edge(next_pc, &st, &mut entry_states, &mut worklist)?;
                continue;
            }
            Op::JumpIfNullKeep(target) => {
                if !matches!(st.stack.last()?, ValKind::NumOrNull) {
                    return None;
                }
                let t = target as usize;
                leaders[t] = true;
                if next_pc < n {
                    leaders[next_pc] = true;
                }
                merge_edge(t, &st, &mut entry_states, &mut worklist)?;
                merge_edge(next_pc, &st, &mut entry_states, &mut worklist)?;
                continue;
            }
            Op::JumpIfEq(target)
            | Op::JumpIfNotEq(target)
            | Op::JumpIfNotLess(target)
            | Op::JumpIfNotLessEq(target)
            | Op::JumpIfNotGreater(target)
            | Op::JumpIfNotGreaterEq(target) => {
                pop_num(&mut st)?;
                pop_num(&mut st)?;
                let t = target as usize;
                leaders[t] = true;
                if next_pc < n {
                    leaders[next_pc] = true;
                }
                merge_edge(t, &st, &mut entry_states, &mut worklist)?;
                merge_edge(next_pc, &st, &mut entry_states, &mut worklist)?;
                continue;
            }

            Op::Ret => {
                pop_num(&mut st)?;
                if next_pc < n {
                    leaders[next_pc] = true;
                }
                continue;
            }
            Op::RetVoid => {
                if next_pc < n {
                    leaders[next_pc] = true;
                }
                continue;
            }

            _ => return None,
        }

        max_stack = max_stack.max(st.stack.len());
        if next_pc < n {
            merge_edge(next_pc, &st, &mut entry_states, &mut worklist)?;
        }
    }

    let mut param_kinds = [SLOT_KIND_UNUSED; MAX_JIT_PARAMS];
    for (i, slot_kind) in slot_kinds.iter().take(cp.fixed_params).enumerate() {
        param_kinds[i] = *slot_kind;
    }

    Some(AnalyzedProc {
        slot_kinds,
        param_kinds,
        needs_src_obj,
        max_stack,
        max_ranges,
        max_iters,
        leaders,
        entry_states,
    })
}

// ---------------------------------------------------------------------------
// Cranelift IR Emitter
// ---------------------------------------------------------------------------

fn compile_to_native(engine: &mut JitEngine, cp: &CProc) -> Option<Box<JitCompiled>> {
    if engine.compiled.len() >= MAX_JIT_PROCS_PER_THREAD {
        return None;
    }
    let ops: Vec<Op> = cp.main.code.read_slice(|s| s.to_vec());
    let analyzed = analyze_proc(cp, &ops)?;

    let ptr_ty = engine.module.target_config().pointer_type();
    let mut sig = engine.module.make_signature();
    sig.params.push(AbiParam::new(ptr_ty));
    sig.returns.push(AbiParam::new(types::I32));

    let fn_id_num = engine.next_id;
    engine.next_id += 1;
    let sym_name = format!("dmrun_jit_p{fn_id_num}");
    let func_id = engine
        .module
        .declare_function(&sym_name, Linkage::Local, &sig)
        .ok()?;

    let mut ctx = engine.module.make_context();
    ctx.func.signature = sig;

    let fn_read_field = engine
        .module
        .declare_func_in_func(engine.helpers.read_num_field, &mut ctx.func);
    let fn_read_global = engine
        .module
        .declare_func_in_func(engine.helpers.read_global_num, &mut ctx.func);
    let fn_read_inst = engine
        .module
        .declare_func_in_func(engine.helpers.read_instance_num, &mut ctx.func);
    let fn_iter_start = engine
        .module
        .declare_func_in_func(engine.helpers.iter_start, &mut ctx.func);
    let fn_list_get_num = engine
        .module
        .declare_func_in_func(engine.helpers.list_get_num, &mut ctx.func);
    let fn_list_len = engine
        .module
        .declare_func_in_func(engine.helpers.list_len, &mut ctx.func);
    let fn_fmodf = engine
        .module
        .declare_func_in_func(engine.helpers.fmodf, &mut ctx.func);
    let fn_powf = engine
        .module
        .declare_func_in_func(engine.helpers.powf, &mut ctx.func);
    let fn_clamp = engine
        .module
        .declare_func_in_func(engine.helpers.clamp, &mut ctx.func);
    let fn_sin = engine
        .module
        .declare_func_in_func(engine.helpers.sin, &mut ctx.func);
    let fn_cos = engine
        .module
        .declare_func_in_func(engine.helpers.cos, &mut ctx.func);

    let off_obj_pages_ptr = std::mem::offset_of!(JitCtx, obj_pages_ptr) as i32;
    let off_obj_pages_len = std::mem::offset_of!(JitCtx, obj_pages_len) as i32;
    let off_mono_caches_ptr = std::mem::offset_of!(JitCtx, mono_caches_ptr) as i32;
    let off_num_args = std::mem::offset_of!(JitCtx, num_args) as i32;
    let off_obj_args = std::mem::offset_of!(JitCtx, obj_args) as i32;
    let off_iter_ptrs = std::mem::offset_of!(JitCtx, iter_ptrs) as i32;
    let off_iter_lens = std::mem::offset_of!(JitCtx, iter_lens) as i32;
    let off_max_budget = std::mem::offset_of!(JitCtx, max_budget) as i32;
    let off_budget_used = std::mem::offset_of!(JitCtx, budget_used) as i32;
    let off_src_obj = std::mem::offset_of!(JitCtx, src_obj) as i32;
    let off_out_num = std::mem::offset_of!(JitCtx, out_num) as i32;
    let ptr_bytes = ptr_ty.bytes() as i32;

    // Struct offsets for inline monomorphic VarStore numeric field reads.
    let off_obj_ty = std::mem::offset_of!(Obj, ty) as i32;
    let off_obj_kind = std::mem::offset_of!(Obj, kind) as i32;
    let off_obj_own_layout =
        (std::mem::offset_of!(Obj, vars) + std::mem::offset_of!(VarStore, own) + std::mem::offset_of!(OwnVars, layout))
            as i32;
    let off_obj_own_vals =
        (std::mem::offset_of!(Obj, vars) + std::mem::offset_of!(VarStore, own) + std::mem::offset_of!(OwnVars, vals))
            as i32;
    let off_obj_defaults =
        (std::mem::offset_of!(Obj, vars) + std::mem::offset_of!(VarStore, defaults)) as i32;
    let site_stride = std::mem::size_of::<JitFieldICCache>() as i64;
    let entry_stride = std::mem::size_of::<JitMonoFieldCache>() as i64;
    let off_mc_layout = std::mem::offset_of!(JitMonoFieldCache, layout_word) as i32;
    let off_mc_defaults = std::mem::offset_of!(JitMonoFieldCache, defaults_word) as i32;
    let off_mc_val_off = std::mem::offset_of!(JitMonoFieldCache, val_offset_or_bits) as i32;
    let off_mc_ty = std::mem::offset_of!(JitMonoFieldCache, ty_idx) as i32;
    let off_mc_kind = std::mem::offset_of!(JitMonoFieldCache, kind) as i32;
    let off_mc_mode = std::mem::offset_of!(JitMonoFieldCache, mode) as i32;

    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut engine.fbx);

        let entry_block = b.create_block();
        b.append_block_params_for_function_params(entry_block);
        let bailout_block = b.create_block();

        let n = ops.len();
        let mut pc_blocks: Vec<Option<Block>> = vec![None; n];
        for pc in 0..n {
            if analyzed.leaders[pc] && analyzed.entry_states[pc].is_some() {
                pc_blocks[pc] = Some(b.create_block());
            }
        }

        // Declare SSA variables for local slots, operand stack, range loops, list iters, dot, budget.
        let num_slots = analyzed.slot_kinds.len();
        let mut slot_val: Vec<Variable> = Vec::with_capacity(num_slots);
        let mut slot_tag: Vec<Variable> = Vec::with_capacity(num_slots);
        let mut slot_obj: Vec<Variable> = Vec::with_capacity(num_slots);
        for &kind in &analyzed.slot_kinds {
            slot_val.push(b.declare_var(types::F32));
            slot_tag.push(b.declare_var(types::I8));
            slot_obj.push(b.declare_var(types::I32));
            let _ = kind;
        }

        let mut stack_val: Vec<Variable> = Vec::with_capacity(analyzed.max_stack);
        let mut stack_tag: Vec<Variable> = Vec::with_capacity(analyzed.max_stack);
        let mut stack_obj: Vec<Variable> = Vec::with_capacity(analyzed.max_stack);
        for _ in 0..analyzed.max_stack {
            stack_val.push(b.declare_var(types::F32));
            stack_tag.push(b.declare_var(types::I8));
            stack_obj.push(b.declare_var(types::I32));
        }

        let mut r_cur: Vec<Variable> = Vec::with_capacity(analyzed.max_ranges);
        let mut r_end: Vec<Variable> = Vec::with_capacity(analyzed.max_ranges);
        let mut r_step: Vec<Variable> = Vec::with_capacity(analyzed.max_ranges);
        for _ in 0..analyzed.max_ranges {
            r_cur.push(b.declare_var(types::F32));
            r_end.push(b.declare_var(types::F32));
            r_step.push(b.declare_var(types::F32));
        }

        let mut it_ptr: Vec<Variable> = Vec::with_capacity(analyzed.max_iters);
        let mut it_len: Vec<Variable> = Vec::with_capacity(analyzed.max_iters);
        let mut it_idx: Vec<Variable> = Vec::with_capacity(analyzed.max_iters);
        for _ in 0..analyzed.max_iters {
            it_ptr.push(b.declare_var(ptr_ty));
            it_len.push(b.declare_var(types::I64));
            it_idx.push(b.declare_var(types::I64));
        }

        let dot_val = b.declare_var(types::F32);
        let dot_tag = b.declare_var(types::I8);
        let budget_var = b.declare_var(types::I64);
        let backedge_var = b.declare_var(types::I64);
        let max_budget_var = b.declare_var(types::I64);
        let src_obj_var = b.declare_var(types::I32);
        let obj_pages_ptr_var = b.declare_var(ptr_ty);
        let obj_pages_len_var = b.declare_var(types::I64);
        let mono_caches_ptr_var = b.declare_var(ptr_ty);
        let field_tmp_var = b.declare_var(types::F32);
        let out_slot = b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 4, 2));

        // --- Entry block ---
        b.switch_to_block(entry_block);
        let ctx_ptr = b.block_params(entry_block)[0];
        let fzero = b.ins().f32const(0.0);
        let fone = b.ins().f32const(1.0);
        let zero8 = b.ins().iconst(types::I8, 0);
        let one8 = b.ins().iconst(types::I8, 1);
        let zero32 = b.ins().iconst(types::I32, 0);
        let zero64 = b.ins().iconst(types::I64, 0);
        let zero_ptr = b.ins().iconst(ptr_ty, 0);

        let max_b = b.ins().load(types::I64, MemFlagsData::trusted(), ctx_ptr, off_max_budget);
        b.def_var(max_budget_var, max_b);
        b.def_var(budget_var, zero64);
        b.def_var(backedge_var, zero64);
        b.def_var(dot_val, fzero);
        b.def_var(dot_tag, zero8);
        let src_obj_init = b.ins().load(types::I32, MemFlagsData::trusted(), ctx_ptr, off_src_obj);
        b.def_var(src_obj_var, src_obj_init);
        let pages_ptr_init = b.ins().load(ptr_ty, MemFlagsData::trusted(), ctx_ptr, off_obj_pages_ptr);
        let pages_len_init = b.ins().load(types::I64, MemFlagsData::trusted(), ctx_ptr, off_obj_pages_len);
        let mono_ptr_init = b.ins().load(ptr_ty, MemFlagsData::trusted(), ctx_ptr, off_mono_caches_ptr);
        b.def_var(obj_pages_ptr_var, pages_ptr_init);
        b.def_var(obj_pages_len_var, pages_len_init);
        b.def_var(mono_caches_ptr_var, mono_ptr_init);
        b.def_var(field_tmp_var, fzero);

        let num_args_ptr = b.ins().load(ptr_ty, MemFlagsData::trusted(), ctx_ptr, off_num_args);
        let obj_args_ptr = b.ins().load(ptr_ty, MemFlagsData::trusted(), ctx_ptr, off_obj_args);
        for s in 0..num_slots {
            if s < cp.fixed_params {
                match analyzed.slot_kinds[s] {
                    SLOT_KIND_NUM => {
                        let v = b.ins().load(types::F32, MemFlagsData::trusted(), num_args_ptr, (s * 4) as i32);
                        b.def_var(slot_val[s], v);
                        b.def_var(slot_tag[s], one8);
                        b.def_var(slot_obj[s], zero32);
                    }
                    SLOT_KIND_OBJ => {
                        let id = b.ins().load(types::I32, MemFlagsData::trusted(), obj_args_ptr, (s * 4) as i32);
                        b.def_var(slot_val[s], fzero);
                        b.def_var(slot_tag[s], zero8);
                        b.def_var(slot_obj[s], id);
                    }
                    _ => {
                        b.def_var(slot_val[s], fzero);
                        b.def_var(slot_tag[s], zero8);
                        b.def_var(slot_obj[s], zero32);
                    }
                }
            } else {
                b.def_var(slot_val[s], fzero);
                b.def_var(slot_tag[s], zero8);
                b.def_var(slot_obj[s], zero32);
            }
        }
        for d in 0..analyzed.max_stack {
            b.def_var(stack_val[d], fzero);
            b.def_var(stack_tag[d], zero8);
            b.def_var(stack_obj[d], zero32);
        }
        for d in 0..analyzed.max_ranges {
            b.def_var(r_cur[d], fzero);
            b.def_var(r_end[d], fzero);
            b.def_var(r_step[d], fone);
        }
        for d in 0..analyzed.max_iters {
            b.def_var(it_ptr[d], zero_ptr);
            b.def_var(it_len[d], zero64);
            b.def_var(it_idx[d], zero64);
        }
        b.ins().jump(pc_blocks[0].unwrap(), &[]);

        // --- Bailout block ---
        b.switch_to_block(bailout_block);
        let bail_code = b.ins().iconst(types::I32, JIT_BAILOUT as i64);
        b.ins().return_(&[bail_code]);

        // Helper closure-style macros for common guards.
        let require_num = |b: &mut FunctionBuilder<'_>, tag: ClifVal, bail: Block| {
            let cont = b.create_block();
            let is_num = b.ins().icmp_imm_s(IntCC::NotEqual, tag, 0);
            b.ins().brif(is_num, cont, &[], bail, &[]);
            b.switch_to_block(cont);
        };

        let require_both_num = |b: &mut FunctionBuilder<'_>, t1: ClifVal, t2: ClifVal, bail: Block| {
            let cont = b.create_block();
            let both = b.ins().band(t1, t2);
            let is_num = b.ins().icmp_imm_s(IntCC::NotEqual, both, 0);
            b.ins().brif(is_num, cont, &[], bail, &[]);
            b.switch_to_block(cont);
        };

        let emit_truthy = |b: &mut FunctionBuilder<'_>, val: ClifVal, tag: ClifVal| -> ClifVal {
            let fz = b.ins().f32const(0.0);
            let nonzero = b.ins().fcmp(FloatCC::NotEqual, val, fz);
            let is_num = b.ins().icmp_imm_s(IntCC::NotEqual, tag, 0);
            b.ins().band(is_num, nonzero)
        };

        let num_layout = value_num_jit_layout();
        // Emit inline 2-way polymorphic paged-ObjTable + VarStore numeric field read
        // (supporting both `own` slots and immutable `TypeDefaults` constants across
        // up to 2 object shapes per site), falling back to `jit_read_num_field` on miss.
        let emit_read_field_inline = |b: &mut FunctionBuilder<'_>, obj_id: ClifVal, ic: u32| -> ClifVal {
            let slow_blk = b.create_block();
            let check_obj_blk = b.create_block();
            let load_obj_blk = b.create_block();
            let check_e0_blk = b.create_block();
            let check_e1_blk = b.create_block();
            let done_blk = b.create_block();

            let id64 = b.ins().uextend(types::I64, obj_id);
            let page_idx = b.ins().ushr_imm_u(id64, OBJ_PAGE_SHIFT);
            let pages_len = b.use_var(obj_pages_len_var);
            let in_pages = b.ins().icmp(IntCC::UnsignedLessThan, page_idx, pages_len);
            b.ins().brif(in_pages, check_obj_blk, &[], slow_blk, &[]);

            b.switch_to_block(check_obj_blk);
            let pages_ptr = b.use_var(obj_pages_ptr_var);
            let page_byte_off = b.ins().ishl_imm_u(page_idx, 3);
            let page_slot_ptr = b.ins().iadd(pages_ptr, page_byte_off);
            let page_ptr = b.ins().load(ptr_ty, MemFlagsData::trusted(), page_slot_ptr, 0);
            let page_ok = b.ins().icmp_imm_s(IntCC::NotEqual, page_ptr, 0);
            b.ins().brif(page_ok, load_obj_blk, &[], slow_blk, &[]);

            b.switch_to_block(load_obj_blk);
            let slot_idx = b.ins().band_imm_s(id64, OBJ_PAGE_MASK);
            let obj_byte_off = b.ins().ishl_imm_u(slot_idx, 3);
            let obj_slot_ptr = b.ins().iadd(page_ptr, obj_byte_off);
            let obj_ptr = b.ins().load(ptr_ty, MemFlagsData::trusted(), obj_slot_ptr, 0);
            let obj_ok = b.ins().icmp_imm_s(IntCC::NotEqual, obj_ptr, 0);
            b.ins().brif(obj_ok, check_e0_blk, &[], slow_blk, &[]);

            b.switch_to_block(check_e0_blk);
            let mono_base = b.use_var(mono_caches_ptr_var);
            let site_ptr = b.ins().iadd_imm_s(mono_base, (ic as i64) * site_stride);
            let obj_layout = b.ins().load(ptr_ty, MemFlagsData::trusted(), obj_ptr, off_obj_own_layout);
            let obj_ty = b.ins().load(types::I32, MemFlagsData::trusted(), obj_ptr, off_obj_ty);
            let obj_kind = b.ins().load(types::I8, MemFlagsData::trusted(), obj_ptr, off_obj_kind);

            let emit_probe_entry = |b: &mut FunctionBuilder<'_>,
                                    cache_ptr: ClifVal,
                                    miss_blk: Block| {
                // `obj_layout` (`Rc<VarLayout>`) is always non-null, so an empty entry
                // (`layout_word == 0`) automatically fails this single comparison.
                let cached_layout = b.ins().load(ptr_ty, MemFlagsData::trusted(), cache_ptr, off_mc_layout);
                let layout_eq = b.ins().icmp(IntCC::Equal, obj_layout, cached_layout);
                let meta_blk = b.create_block();
                b.ins().brif(layout_eq, meta_blk, &[], miss_blk, &[]);

                b.switch_to_block(meta_blk);
                let cached_ty = b.ins().load(types::I32, MemFlagsData::trusted(), cache_ptr, off_mc_ty);
                let ty_eq = b.ins().icmp(IntCC::Equal, obj_ty, cached_ty);
                let cached_kind = b.ins().load(types::I8, MemFlagsData::trusted(), cache_ptr, off_mc_kind);
                let kind_eq = b.ins().icmp(IntCC::Equal, obj_kind, cached_kind);
                let meta_ok = b.ins().band(ty_eq, kind_eq);
                let mode_blk = b.create_block();
                b.ins().brif(meta_ok, mode_blk, &[], miss_blk, &[]);

                b.switch_to_block(mode_blk);
                let mode = b.ins().load(types::I8, MemFlagsData::trusted(), cache_ptr, off_mc_mode);
                let is_own = b.ins().icmp_imm_s(IntCC::Equal, mode, MONO_MODE_OWN as i64);
                let own_blk = b.create_block();
                let def_blk = b.create_block();
                b.ins().brif(is_own, own_blk, &[], def_blk, &[]);

                b.switch_to_block(own_blk);
                if let Some((tag_off, num_tag, f32_off)) = num_layout {
                    let vals_ptr = b.ins().load(ptr_ty, MemFlagsData::trusted(), obj_ptr, off_obj_own_vals);
                    let val_off32 = b.ins().load(types::I32, MemFlagsData::trusted(), cache_ptr, off_mc_val_off);
                    let val_off = b.ins().uextend(ptr_ty, val_off32);
                    let val_ptr = b.ins().iadd(vals_ptr, val_off);
                    let vtag = b.ins().load(types::I8, MemFlagsData::trusted(), val_ptr, tag_off as i32);
                    let is_num_tag = b.ins().icmp_imm_s(IntCC::Equal, vtag, num_tag as i64);
                    let load_num_blk = b.create_block();
                    b.ins().brif(is_num_tag, load_num_blk, &[], slow_blk, &[]);

                    b.switch_to_block(load_num_blk);
                    let own_num = b.ins().load(
                        types::F32,
                        MemFlagsData::trusted(),
                        val_ptr,
                        f32_off as i32,
                    );
                    b.def_var(field_tmp_var, own_num);
                    b.ins().jump(done_blk, &[]);
                } else {
                    b.ins().jump(slow_blk, &[]);
                }

                b.switch_to_block(def_blk);
                let obj_defs = b.ins().load(ptr_ty, MemFlagsData::trusted(), obj_ptr, off_obj_defaults);
                let cached_defs = b.ins().load(ptr_ty, MemFlagsData::trusted(), cache_ptr, off_mc_defaults);
                let defs_eq = b.ins().icmp(IntCC::Equal, obj_defs, cached_defs);
                let load_def_blk = b.create_block();
                b.ins().brif(defs_eq, load_def_blk, &[], miss_blk, &[]);

                b.switch_to_block(load_def_blk);
                let def_num = b.ins().load(types::F32, MemFlagsData::trusted(), cache_ptr, off_mc_val_off);
                b.def_var(field_tmp_var, def_num);
                b.ins().jump(done_blk, &[]);
            };

            emit_probe_entry(b, site_ptr, check_e1_blk);

            b.switch_to_block(check_e1_blk);
            let e1_ptr = b.ins().iadd_imm_s(site_ptr, entry_stride);
            emit_probe_entry(b, e1_ptr, slow_blk);

            b.switch_to_block(slow_blk);
            let ic_val = b.ins().iconst(types::I32, ic as i64);
            let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
            let call = b.ins().call(fn_read_field, &[ctx_ptr, obj_id, ic_val, out_addr]);
            let ok = b.inst_results(call)[0];
            let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
            let slow_ok_blk = b.create_block();
            b.ins().brif(ok_flag, slow_ok_blk, &[], bailout_block, &[]);

            b.switch_to_block(slow_ok_blk);
            let slow_num = b.ins().load(types::F32, MemFlagsData::trusted(), out_addr, 0);
            b.def_var(field_tmp_var, slow_num);
            b.ins().jump(done_blk, &[]);

            b.switch_to_block(done_blk);
            b.use_var(field_tmp_var)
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
            let next_pc = pc + 1;

            let push_num = |b: &mut FunctionBuilder<'_>, d: usize, v: ClifVal| {
                let o8 = b.ins().iconst(types::I8, 1);
                b.def_var(stack_val[d], v);
                b.def_var(stack_tag[d], o8);
            };
            let push_val_tag = |b: &mut FunctionBuilder<'_>, d: usize, v: ClifVal, t: ClifVal| {
                b.def_var(stack_val[d], v);
                b.def_var(stack_tag[d], t);
            };

            match op {
                Op::SavefileCheck(not_sf_pc) => {
                    b.ins().jump(pc_blocks[not_sf_pc as usize].unwrap(), &[]);
                    terminated = true;
                }
                Op::LoadNull => {
                    let fz = b.ins().f32const(0.0);
                    let z8 = b.ins().iconst(types::I8, 0);
                    push_val_tag(&mut b, sp, fz, z8);
                }
                Op::LoadNum(num) => {
                    let v = b.ins().f32const(num);
                    push_num(&mut b, sp, v);
                }
                Op::LoadGlobal(si) => {
                    let si_val = b.ins().iconst(types::I32, si as i64);
                    let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                    let call = b.ins().call(fn_read_global, &[ctx_ptr, si_val, out_addr]);
                    let kind_code = b.inst_results(call)[0];
                    let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, kind_code, 0);
                    let cont = b.create_block();
                    b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                    b.switch_to_block(cont);
                    let is_num = b.ins().icmp_imm_s(IntCC::Equal, kind_code, 1);
                    let loaded = b.ins().load(types::F32, MemFlagsData::trusted(), out_addr, 0);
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
                Op::StoreDot => {
                    let v = b.use_var(stack_val[sp - 1]);
                    let t = b.use_var(stack_tag[sp - 1]);
                    b.def_var(dot_val, v);
                    b.def_var(dot_tag, t);
                }
                Op::StoreDotPop => {
                    let v = b.use_var(stack_val[sp - 1]);
                    let t = b.use_var(stack_tag[sp - 1]);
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
                        SLOT_KIND_OBJ => {
                            let id = b.use_var(slot_obj[idx]);
                            b.def_var(stack_obj[sp], id);
                        }
                        SLOT_KIND_LIST => {}
                        _ => unreachable!(),
                    }
                }
                Op::StoreSlot(s) | Op::InitSlot(s) | Op::StoreSlotKeep(s) => {
                    let idx = s as usize;
                    match analyzed.slot_kinds[idx] {
                        SLOT_KIND_NUM => {
                            let v = b.use_var(stack_val[sp - 1]);
                            let t = b.use_var(stack_tag[sp - 1]);
                            b.def_var(slot_val[idx], v);
                            b.def_var(slot_tag[idx], t);
                        }
                        SLOT_KIND_OBJ => {
                            let id = b.use_var(stack_obj[sp - 1]);
                            b.def_var(slot_obj[idx], id);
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
                    if matches!(op, Op::IncrSlot(..)) {
                        push_num(&mut b, sp, if delta.abs() == 1 { new_v } else { old });
                    }
                }
                Op::SlotAddConst(s, k) => {
                    let idx = s as usize;
                    let old = b.use_var(slot_val[idx]);
                    let t = b.use_var(slot_tag[idx]);
                    let rhs = b.ins().f32const(k as f32);
                    let added = b.ins().fadd(old, rhs);
                    let is_num = b.ins().icmp_imm_s(IntCC::NotEqual, t, 0);
                    let res = b.ins().select(is_num, added, rhs);
                    let o8 = b.ins().iconst(types::I8, 1);
                    b.def_var(slot_val[idx], res);
                    b.def_var(slot_tag[idx], o8);
                }
                Op::SlotAddNum(s) | Op::SlotSubNum(s) => {
                    let idx = s as usize;
                    let add = matches!(op, Op::SlotAddNum(_));
                    let rv = b.use_var(stack_val[sp - 1]);
                    let rt = b.use_var(stack_tag[sp - 1]);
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
                }

                Op::Pop | Op::PopStmtEnd | Op::KeepExprRoot | Op::StmtEnd => {}
                Op::Stmt(_) | Op::NextStmt(_) | Op::PopNextStmt(_) => {
                    let cur_b = b.use_var(budget_var);
                    let inc_b = b.ins().iadd_imm_s(cur_b, 1);
                    b.def_var(budget_var, inc_b);
                }

                Op::LoadSlotField(s, ic) => {
                    let idx = s as usize;
                    if analyzed.slot_kinds[idx] == SLOT_KIND_LIST {
                        let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                        let s_val = b.ins().iconst(types::I32, idx as i64);
                        let call = b.ins().call(fn_list_len, &[ctx_ptr, s_val, out_addr]);
                        let ok = b.inst_results(call)[0];
                        let cont = b.create_block();
                        let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                        b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                        b.switch_to_block(cont);
                        let loaded = b.ins().load(types::F32, MemFlagsData::trusted(), out_addr, 0);
                        push_num(&mut b, sp, loaded);
                    } else {
                        let obj_id = b.use_var(slot_obj[idx]);
                        let loaded = emit_read_field_inline(&mut b, obj_id, ic);
                        push_num(&mut b, sp, loaded);
                    }
                }
                Op::AddSlotField(s, ic) => {
                    let idx = s as usize;
                    let top_t = b.use_var(stack_tag[sp - 1]);
                    require_num(&mut b, top_t, bailout_block);
                    let obj_id = b.use_var(slot_obj[idx]);
                    let loaded = emit_read_field_inline(&mut b, obj_id, ic);
                    let top_v = b.use_var(stack_val[sp - 1]);
                    let sum = b.ins().fadd(top_v, loaded);
                    push_num(&mut b, sp - 1, sum);
                }
                Op::LoadSelfField(ic) => {
                    let obj_id = b.use_var(src_obj_var);
                    let loaded = emit_read_field_inline(&mut b, obj_id, ic);
                    push_num(&mut b, sp, loaded);
                }
                Op::LoadInstanceVar(si) => {
                    let obj_id = b.use_var(src_obj_var);
                    let si_val = b.ins().iconst(types::I32, si as i64);
                    let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                    let call = b.ins().call(fn_read_inst, &[ctx_ptr, obj_id, si_val, out_addr]);
                    let ok = b.inst_results(call)[0];
                    let cont = b.create_block();
                    let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                    b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                    b.switch_to_block(cont);
                    let loaded = b.ins().load(types::F32, MemFlagsData::trusted(), out_addr, 0);
                    push_num(&mut b, sp, loaded);
                }
                Op::GetField(ic) => {
                    let obj_id = b.use_var(stack_obj[sp - 1]);
                    let loaded = emit_read_field_inline(&mut b, obj_id, ic);
                    push_num(&mut b, sp - 1, loaded);
                }
                Op::GetIndex => {
                    let idx_t = b.use_var(stack_tag[sp - 1]);
                    require_num(&mut b, idx_t, bailout_block);
                    let idx_v = b.use_var(stack_val[sp - 1]);
                    let ValKind::ListSlot(list_slot) = entry_st.stack[sp - 2] else {
                        unreachable!();
                    };
                    let ls_val = b.ins().iconst(types::I32, list_slot as i64);
                    let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                    let call = b.ins().call(fn_list_get_num, &[ctx_ptr, ls_val, idx_v, out_addr]);
                    let ok = b.inst_results(call)[0];
                    let cont = b.create_block();
                    let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                    b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                    b.switch_to_block(cont);
                    let loaded = b.ins().load(types::F32, MemFlagsData::trusted(), out_addr, 0);
                    push_num(&mut b, sp - 2, loaded);
                }

                Op::Add | Op::Sub | Op::Mul => {
                    let lt = b.use_var(stack_tag[sp - 2]);
                    let rt = b.use_var(stack_tag[sp - 1]);
                    require_both_num(&mut b, lt, rt, bailout_block);
                    let a = b.use_var(stack_val[sp - 2]);
                    let r = b.use_var(stack_val[sp - 1]);
                    let out = match op {
                        Op::Add => b.ins().fadd(a, r),
                        Op::Sub => b.ins().fsub(a, r),
                        _ => b.ins().fmul(a, r),
                    };
                    push_num(&mut b, sp - 2, out);
                }
                Op::Div => {
                    let lt = b.use_var(stack_tag[sp - 2]);
                    let rt = b.use_var(stack_tag[sp - 1]);
                    require_both_num(&mut b, lt, rt, bailout_block);
                    let a = b.use_var(stack_val[sp - 2]);
                    let r = b.use_var(stack_val[sp - 1]);
                    let fz = b.ins().f32const(0.0);
                    let is_zero = b.ins().fcmp(FloatCC::Equal, r, fz);
                    let cont = b.create_block();
                    b.ins().brif(is_zero, bailout_block, &[], cont, &[]);
                    b.switch_to_block(cont);
                    let out = b.ins().fdiv(a, r);
                    push_num(&mut b, sp - 2, out);
                }
                Op::Mod => {
                    let lt = b.use_var(stack_tag[sp - 2]);
                    let rt = b.use_var(stack_tag[sp - 1]);
                    require_both_num(&mut b, lt, rt, bailout_block);
                    let a = b.use_var(stack_val[sp - 2]);
                    let r = b.use_var(stack_val[sp - 1]);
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
                    let lt = b.use_var(stack_tag[sp - 2]);
                    let rt = b.use_var(stack_tag[sp - 1]);
                    require_both_num(&mut b, lt, rt, bailout_block);
                    let a = b.use_var(stack_val[sp - 2]);
                    let r = b.use_var(stack_val[sp - 1]);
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
                    let lt = b.use_var(stack_tag[sp - 2]);
                    let rt = b.use_var(stack_tag[sp - 1]);
                    require_both_num(&mut b, lt, rt, bailout_block);
                    let a = b.use_var(stack_val[sp - 2]);
                    let r = b.use_var(stack_val[sp - 1]);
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
                    let lt = b.use_var(stack_tag[sp - 2]);
                    let rt = b.use_var(stack_tag[sp - 1]);
                    require_both_num(&mut b, lt, rt, bailout_block);
                    let a = b.use_var(stack_val[sp - 2]);
                    let r = b.use_var(stack_val[sp - 1]);
                    let shift = matches!(op, Op::LShift | Op::RShift);
                    let ia64 = b.ins().fcvt_to_sint_sat(types::I64, a);
                    let ib64 = b.ins().fcvt_to_sint_sat(types::I64, r);
                    // Operands outside i32 saturate, which `bits::int24` in the interpreter handles.
                    let mut biased = b.ins().iadd_imm_s(ia64, 1 << 31);
                    if !shift {
                        let biased_r = b.ins().iadd_imm_s(ib64, 1 << 31);
                        biased = b.ins().bor(biased, biased_r);
                    }
                    let out_of_range = b.ins().ushr_imm_u(biased, 32);
                    let cont = b.create_block();
                    b.ins().brif(out_of_range, bailout_block, &[], cont, &[]);
                    b.switch_to_block(cont);
                    let ia = b.ins().ireduce(types::I32, ia64);
                    let ia = b.ins().band_imm_s(ia, 0xFF_FFFF);
                    let res = if shift {
                        // Exact match to `bits::shift_count(r)`:
                        // r <= 0 || NaN -> 0; r <= u32::MAX as f32 -> (r as i64 as u32) & 31; else -> 31.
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
                        if matches!(op, Op::LShift) {
                            let sh = b.ins().ishl(ia, count);
                            b.ins().band_imm_s(sh, 0xFF_FFFF)
                        } else {
                            b.ins().sshr(ia, count)
                        }
                    } else {
                        let ib = b.ins().ireduce(types::I32, ib64);
                        let ib = b.ins().band_imm_s(ib, 0xFF_FFFF);
                        match op {
                            Op::BitAnd => b.ins().band(ia, ib),
                            Op::BitOr => b.ins().bor(ia, ib),
                            _ => b.ins().bxor(ia, ib),
                        }
                    };
                    let out = b.ins().fcvt_from_sint(types::F32, res);
                    push_num(&mut b, sp - 2, out);
                }
                Op::Eq | Op::NotEq | Op::Less | Op::Greater | Op::LessEq | Op::GreaterEq => {
                    let lt = b.use_var(stack_tag[sp - 2]);
                    let rt = b.use_var(stack_tag[sp - 1]);
                    require_both_num(&mut b, lt, rt, bailout_block);
                    let a = b.use_var(stack_val[sp - 2]);
                    let r = b.use_var(stack_val[sp - 1]);
                    let cc = match op {
                        Op::Eq => FloatCC::Equal,
                        Op::NotEq => FloatCC::NotEqual,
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
                    let lt = b.use_var(stack_tag[sp - 2]);
                    let rt = b.use_var(stack_tag[sp - 1]);
                    require_both_num(&mut b, lt, rt, bailout_block);
                    let a = b.use_var(stack_val[sp - 2]);
                    let r = b.use_var(stack_val[sp - 1]);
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
                    let t0 = b.use_var(stack_tag[sp - 3]);
                    let t1 = b.use_var(stack_tag[sp - 2]);
                    let t2 = b.use_var(stack_tag[sp - 1]);
                    let all_t = b.ins().band(t0, t1);
                    let all_t = b.ins().band(all_t, t2);
                    require_num(&mut b, all_t, bailout_block);
                    let val = b.use_var(stack_val[sp - 3]);
                    let lo = b.use_var(stack_val[sp - 2]);
                    let hi = b.use_var(stack_val[sp - 1]);
                    let ge = b.ins().fcmp(FloatCC::GreaterThanOrEqual, val, lo);
                    let le = b.ins().fcmp(FloatCC::LessThanOrEqual, val, hi);
                    let ok = b.ins().band(ge, le);
                    let f1 = b.ins().f32const(1.0);
                    let f0 = b.ins().f32const(0.0);
                    let out = b.ins().select(ok, f1, f0);
                    push_num(&mut b, sp - 3, out);
                }
                Op::Neg => {
                    let t = b.use_var(stack_tag[sp - 1]);
                    require_num(&mut b, t, bailout_block);
                    let v = b.use_var(stack_val[sp - 1]);
                    let out = b.ins().fneg(v);
                    push_num(&mut b, sp - 1, out);
                }
                Op::Not => {
                    let v = b.use_var(stack_val[sp - 1]);
                    let t = b.use_var(stack_tag[sp - 1]);
                    let truthy = emit_truthy(&mut b, v, t);
                    let f0 = b.ins().f32const(0.0);
                    let f1 = b.ins().f32const(1.0);
                    let out = b.ins().select(truthy, f0, f1);
                    push_num(&mut b, sp - 1, out);
                }

                Op::CallNative(nop, argc) => {
                    let base = sp - argc as usize;
                    let mut all_t = b.use_var(stack_tag[base]);
                    for k in 1..argc as usize {
                        let tk = b.use_var(stack_tag[base + k]);
                        all_t = b.ins().band(all_t, tk);
                    }
                    require_num(&mut b, all_t, bailout_block);
                    let a0 = b.use_var(stack_val[base]);
                    let out = match nop {
                        NativeOp::Abs => b.ins().fabs(a0),
                        NativeOp::Floor | NativeOp::Round => b.ins().floor(a0),
                        NativeOp::Ceil => b.ins().ceil(a0),
                        NativeOp::Trunc => b.ins().trunc(a0),
                        NativeOp::Fract => {
                            let abs_x = b.ins().fabs(a0);
                            let inf = b.ins().f32const(f32::INFINITY);
                            let is_inf = b.ins().fcmp(FloatCC::Equal, abs_x, inf);
                            let tr = b.ins().trunc(a0);
                            let frac = b.ins().fsub(a0, tr);
                            let fz = b.ins().f32const(0.0);
                            b.ins().select(is_inf, fz, frac)
                        }
                        NativeOp::Sign => {
                            let fz = b.ins().f32const(0.0);
                            let f1 = b.ins().f32const(1.0);
                            let fm1 = b.ins().f32const(-1.0);
                            let gt = b.ins().fcmp(FloatCC::GreaterThan, a0, fz);
                            let lt = b.ins().fcmp(FloatCC::LessThan, a0, fz);
                            let neg_or_zero = b.ins().select(lt, fm1, fz);
                            b.ins().select(gt, f1, neg_or_zero)
                        }
                        NativeOp::IsInf => {
                            let abs_x = b.ins().fabs(a0);
                            let inf = b.ins().f32const(f32::INFINITY);
                            let is_inf = b.ins().fcmp(FloatCC::Equal, abs_x, inf);
                            let f1 = b.ins().f32const(1.0);
                            let f0 = b.ins().f32const(0.0);
                            b.ins().select(is_inf, f1, f0)
                        }
                        NativeOp::IsNan => {
                            let is_nan = b.ins().fcmp(FloatCC::Unordered, a0, a0);
                            let f1 = b.ins().f32const(1.0);
                            let f0 = b.ins().f32const(0.0);
                            b.ins().select(is_nan, f1, f0)
                        }
                        NativeOp::Sqrt => {
                            let fz = b.ins().f32const(0.0);
                            let neg = b.ins().fcmp(FloatCC::LessThan, a0, fz);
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
                        NativeOp::Min => {
                            let a1 = b.use_var(stack_val[base + 1]);
                            let lt = b.ins().fcmp(FloatCC::LessThan, a0, a1);
                            b.ins().select(lt, a0, a1)
                        }
                        NativeOp::Max => {
                            let a1 = b.use_var(stack_val[base + 1]);
                            let gt = b.ins().fcmp(FloatCC::GreaterThan, a0, a1);
                            b.ins().select(gt, a0, a1)
                        }
                        NativeOp::Clamp => {
                            let a1 = b.use_var(stack_val[base + 1]);
                            let a2 = b.use_var(stack_val[base + 2]);
                            let call = b.ins().call(fn_clamp, &[a0, a1, a2]);
                            b.inst_results(call)[0]
                        }
                        NativeOp::Lerp => {
                            let a1 = b.use_var(stack_val[base + 1]);
                            let t = b.use_var(stack_val[base + 2]);
                            let fz = b.ins().f32const(0.0);
                            let f1 = b.ins().f32const(1.0);
                            let diff = b.ins().fsub(a1, a0);
                            let scaled = b.ins().fmul(diff, t);
                            let mid = b.ins().fadd(a0, scaled);
                            let is_one = b.ins().fcmp(FloatCC::Equal, t, f1);
                            let r1 = b.ins().select(is_one, a1, mid);
                            let is_zero = b.ins().fcmp(FloatCC::Equal, t, fz);
                            b.ins().select(is_zero, a0, r1)
                        }
                        _ => unreachable!(),
                    };
                    push_num(&mut b, base, out);
                }

                Op::RangeInit => {
                    let t0 = b.use_var(stack_tag[sp - 3]);
                    let t1 = b.use_var(stack_tag[sp - 2]);
                    let t2 = b.use_var(stack_tag[sp - 1]);
                    let all_t = b.ins().band(t0, t1);
                    let all_t = b.ins().band(all_t, t2);
                    require_num(&mut b, all_t, bailout_block);
                    let start = b.use_var(stack_val[sp - 3]);
                    let end = b.use_var(stack_val[sp - 2]);
                    let step = b.use_var(stack_val[sp - 1]);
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
                    let pos_step = b.ins().fcmp(FloatCC::GreaterThan, step, fz);
                    let nz_step = b.ins().fcmp(FloatCC::NotEqual, step, fz);
                    let o8 = b.ins().iconst(types::I8, 1);
                    let not_pos = b.ins().bxor(pos_step, o8);
                    let else_step = b.ins().band(nz_step, not_pos);
                    let le_end = b.ins().fcmp(FloatCC::LessThanOrEqual, cur, end);
                    let ge_end = b.ins().fcmp(FloatCC::GreaterThanOrEqual, cur, end);
                    let ok_pos = b.ins().band(pos_step, le_end);
                    let ok_else = b.ins().band(else_step, ge_end);
                    let active = b.ins().bor(ok_pos, ok_else);
                    let body_prep = b.create_block();
                    b.ins().brif(active, body_prep, &[], pc_blocks[exit_pc as usize].unwrap(), &[]);
                    b.switch_to_block(body_prep);
                    let next_cur = b.ins().fadd(cur, step);
                    b.def_var(r_cur[d], next_cur);
                    if let Op::RangeNextSlot(slot, _) = op {
                        let o8 = b.ins().iconst(types::I8, 1);
                        b.def_var(slot_val[slot as usize], cur);
                        b.def_var(slot_tag[slot as usize], o8);
                    } else {
                        push_num(&mut b, sp, cur);
                    }
                    b.ins().jump(pc_blocks[next_pc].unwrap(), &[]);
                    terminated = true;
                }

                Op::IterStart(spec_idx) => {
                    let ValKind::ListSlot(list_slot) = entry_st.stack[sp - 1] else {
                        unreachable!();
                    };
                    let ls_val = b.ins().iconst(types::I32, list_slot as i64);
                    let sp_val = b.ins().iconst(types::I32, spec_idx as i64);
                    let d_val = b.ins().iconst(types::I32, idepth as i64);
                    let call = b.ins().call(fn_iter_start, &[ctx_ptr, ls_val, sp_val, d_val]);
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
                    let body_prep = b.create_block();
                    b.ins().brif(has_more, body_prep, &[], pc_blocks[exit_pc as usize].unwrap(), &[]);
                    b.switch_to_block(body_prep);
                    let base_ptr = b.use_var(it_ptr[d]);
                    let byte_off = b.ins().ishl_imm_u(idx, 2);
                    let elem_ptr = b.ins().iadd(base_ptr, byte_off);
                    let obj_id = b.ins().load(types::I32, MemFlagsData::trusted(), elem_ptr, 0);
                    let next_idx = b.ins().iadd_imm_s(idx, 1);
                    b.def_var(it_idx[d], next_idx);
                    b.def_var(slot_obj[slot as usize], obj_id);
                    b.ins().jump(pc_blocks[next_pc].unwrap(), &[]);
                    terminated = true;
                }

                Op::Jump(target) => {
                    let t = target as usize;
                    if t <= pc {
                        // Loop backedge budget & empty-loop guard guarantees infinite loops bail out cleanly.
                        let cur_b = b.use_var(budget_var);
                        let cur_be = b.use_var(backedge_var);
                        let next_be = b.ins().iadd_imm_s(cur_be, 1);
                        b.def_var(backedge_var, next_be);
                        let max_b = b.use_var(max_budget_var);
                        let ex_b = b.ins().icmp(IntCC::UnsignedGreaterThan, cur_b, max_b);
                        let ex_be = b.ins().icmp(IntCC::UnsignedGreaterThan, next_be, max_b);
                        let exceeded = b.ins().bor(ex_b, ex_be);
                        b.ins().brif(exceeded, bailout_block, &[], pc_blocks[t].unwrap(), &[]);
                    } else {
                        b.ins().jump(pc_blocks[t].unwrap(), &[]);
                    }
                    terminated = true;
                }
                Op::JumpIfFalse(target) | Op::NotJumpIfFalse(target) => {
                    let v = b.use_var(stack_val[sp - 1]);
                    let t = b.use_var(stack_tag[sp - 1]);
                    let truthy = emit_truthy(&mut b, v, t);
                    let target_blk = pc_blocks[target as usize].unwrap();
                    let next_blk = pc_blocks[next_pc].unwrap();
                    if matches!(op, Op::JumpIfFalse(_)) {
                        b.ins().brif(truthy, next_blk, &[], target_blk, &[]);
                    } else {
                        b.ins().brif(truthy, target_blk, &[], next_blk, &[]);
                    }
                    terminated = true;
                }
                Op::SlotJumpIfFalse(slot, target) => {
                    let v = b.use_var(slot_val[slot as usize]);
                    let t = b.use_var(slot_tag[slot as usize]);
                    let truthy = emit_truthy(&mut b, v, t);
                    let target_blk = pc_blocks[target as usize].unwrap();
                    let next_blk = pc_blocks[next_pc].unwrap();
                    b.ins().brif(truthy, next_blk, &[], target_blk, &[]);
                    terminated = true;
                }
                Op::JumpIfFalseKeep(target) | Op::JumpIfTrueKeep(target) => {
                    let v = b.use_var(stack_val[sp - 1]);
                    let t = b.use_var(stack_tag[sp - 1]);
                    let truthy = emit_truthy(&mut b, v, t);
                    let target_blk = pc_blocks[target as usize].unwrap();
                    let next_blk = pc_blocks[next_pc].unwrap();
                    if matches!(op, Op::JumpIfFalseKeep(_)) {
                        b.ins().brif(truthy, next_blk, &[], target_blk, &[]);
                    } else {
                        b.ins().brif(truthy, target_blk, &[], next_blk, &[]);
                    }
                    terminated = true;
                }
                Op::JumpIfNullKeep(target) => {
                    let t = b.use_var(stack_tag[sp - 1]);
                    let is_null = b.ins().icmp_imm_s(IntCC::Equal, t, 0);
                    let target_blk = pc_blocks[target as usize].unwrap();
                    let next_blk = pc_blocks[next_pc].unwrap();
                    b.ins().brif(is_null, target_blk, &[], next_blk, &[]);
                    terminated = true;
                }
                Op::JumpIfEq(target) | Op::JumpIfNotEq(target) => {
                    let lt = b.use_var(stack_tag[sp - 2]);
                    let rt = b.use_var(stack_tag[sp - 1]);
                    require_both_num(&mut b, lt, rt, bailout_block);
                    let a = b.use_var(stack_val[sp - 2]);
                    let r = b.use_var(stack_val[sp - 1]);
                    let eq = b.ins().fcmp(FloatCC::Equal, a, r);
                    let target_blk = pc_blocks[target as usize].unwrap();
                    let next_blk = pc_blocks[next_pc].unwrap();
                    if matches!(op, Op::JumpIfEq(_)) {
                        b.ins().brif(eq, target_blk, &[], next_blk, &[]);
                    } else {
                        b.ins().brif(eq, next_blk, &[], target_blk, &[]);
                    }
                    terminated = true;
                }
                Op::JumpIfNotLess(target)
                | Op::JumpIfNotLessEq(target)
                | Op::JumpIfNotGreater(target)
                | Op::JumpIfNotGreaterEq(target) => {
                    let lt = b.use_var(stack_tag[sp - 2]);
                    let rt = b.use_var(stack_tag[sp - 1]);
                    require_both_num(&mut b, lt, rt, bailout_block);
                    let a = b.use_var(stack_val[sp - 2]);
                    let r = b.use_var(stack_val[sp - 1]);
                    let cc = match op {
                        Op::JumpIfNotLess(_) => FloatCC::LessThan,
                        Op::JumpIfNotLessEq(_) => FloatCC::LessThanOrEqual,
                        Op::JumpIfNotGreater(_) => FloatCC::GreaterThan,
                        _ => FloatCC::GreaterThanOrEqual,
                    };
                    let ok = b.ins().fcmp(cc, a, r);
                    let target_blk = pc_blocks[target as usize].unwrap();
                    let next_blk = pc_blocks[next_pc].unwrap();
                    // Jump when `!ok` (exact NaN match to `vm_exec.rs`).
                    b.ins().brif(ok, next_blk, &[], target_blk, &[]);
                    terminated = true;
                }

                Op::Ret => {
                    let v = b.use_var(stack_val[sp - 1]);
                    let t = b.use_var(stack_tag[sp - 1]);
                    let used = b.use_var(budget_var);
                    b.ins().store(MemFlagsData::trusted(), used, ctx_ptr, off_budget_used);
                    b.ins().store(MemFlagsData::trusted(), v, ctx_ptr, off_out_num);
                    let is_num = b.ins().icmp_imm_s(IntCC::NotEqual, t, 0);
                    let ok_num = b.ins().iconst(types::I32, JIT_OK_NUM as i64);
                    let ok_null = b.ins().iconst(types::I32, JIT_OK_NULL as i64);
                    let code = b.ins().select(is_num, ok_num, ok_null);
                    b.ins().return_(&[code]);
                    terminated = true;
                }
                Op::RetVoid => {
                    let v = b.use_var(dot_val);
                    let t = b.use_var(dot_tag);
                    let used = b.use_var(budget_var);
                    b.ins().store(MemFlagsData::trusted(), used, ctx_ptr, off_budget_used);
                    b.ins().store(MemFlagsData::trusted(), v, ctx_ptr, off_out_num);
                    let is_num = b.ins().icmp_imm_s(IntCC::NotEqual, t, 0);
                    let ok_num = b.ins().iconst(types::I32, JIT_OK_NUM as i64);
                    let ok_null = b.ins().iconst(types::I32, JIT_OK_NULL as i64);
                    let code = b.ins().select(is_num, ok_num, ok_null);
                    b.ins().return_(&[code]);
                    terminated = true;
                }

                _ => unreachable!("unexpected op in JIT emitter: {op:?}"),
            }
        }

        if !terminated {
            let v = b.use_var(dot_val);
            let t = b.use_var(dot_tag);
            let used = b.use_var(budget_var);
            b.ins().store(MemFlagsData::trusted(), used, ctx_ptr, off_budget_used);
            b.ins().store(MemFlagsData::trusted(), v, ctx_ptr, off_out_num);
            let is_num = b.ins().icmp_imm_s(IntCC::NotEqual, t, 0);
            let ok_num = b.ins().iconst(types::I32, JIT_OK_NUM as i64);
            let ok_null = b.ins().iconst(types::I32, JIT_OK_NULL as i64);
            let code = b.ins().select(is_num, ok_num, ok_null);
            b.ins().return_(&[code]);
        }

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

    let mono_caches = vec![JitFieldICCache::empty(); cp.field_ics.len()].into_boxed_slice();
    Some(Box::new(JitCompiled {
        entry,
        param_kinds: analyzed.param_kinds,
        fixed_params: cp.fixed_params,
        needs_src_obj: analyzed.needs_src_obj,
        has_iters: analyzed.max_iters > 0,
        mono_caches: UnsafeCell::new(mono_caches),
        pinned_layouts: RefCell::new(Vec::new()),
        pinned_defaults: RefCell::new(Vec::new()),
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
fn resolve_or_compile_jit(vm: &mut Vm, cp: &CProc, next_call_delta: u32) -> Option<*const JitCompiled> {
    let state = cp.jit_state.get();
    if state == JIT_STATE_READY {
        return Some(cp.jit_code_ptr.get() as *const JitCompiled);
    }
    if state == JIT_STATE_REJECTED {
        return None;
    }
    let thresh = jit_threshold();
    if cp.call_count.get().saturating_add(next_call_delta) < thresh
        && cp.heat.get().saturating_add(next_call_delta) < thresh
    {
        return None;
    }
    let ptr_opt = JIT_ENGINE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let engine_opt = guard.get_or_insert_with(JitEngine::new);
        let engine = engine_opt.as_mut()?;
        let compiled = compile_to_native(engine, cp)?;
        let raw = (&*compiled) as *const JitCompiled;
        engine.compiled.push(compiled);
        Some(raw)
    });
    match ptr_opt {
        Some(raw) => {
            cp.jit_code_ptr.set(raw as usize);
            cp.jit_state.set(JIT_STATE_READY);
            vm.vm_stats.jit_compiled += 1;
            Some(raw)
        }
        None => {
            cp.jit_state.set(JIT_STATE_REJECTED);
            None
        }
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

    let mut num_args = [0.0f32; MAX_JIT_PARAMS];
    let mut obj_args = [0u32; MAX_JIT_PARAMS];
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
        match kind {
            SLOT_KIND_NUM => match slot_val {
                Value::Num(n) => num_args[i] = *n,
                _ => {
                    record_jit_bailout(vm, cp);
                    return None;
                }
            },
            SLOT_KIND_OBJ => match slot_val {
                Value::Ref(id) if vm.obj(*id).is_some() => obj_args[i] = id.0,
                _ => {
                    record_jit_bailout(vm, cp);
                    return None;
                }
            },
            SLOT_KIND_LIST => match slot_val {
                Value::List(_) => {}
                _ => {
                    record_jit_bailout(vm, cp);
                    return None;
                }
            },
            _ => return None,
        }
    }

    let src_obj = if compiled.needs_src_obj {
        match src {
            Value::Ref(id) if vm.obj(*id).is_some() => id.0,
            _ => {
                record_jit_bailout(vm, cp);
                return None;
            }
        }
    } else {
        u32::MAX
    };

    let max_budget = 2_000_000_000u64.saturating_sub(vm.budget);
    if max_budget == 0 {
        return None;
    }

    let mono_caches_ptr = unsafe { (*compiled.mono_caches.get()).as_mut_ptr() };
    let mut jit_ctx = JitCtx {
        vm: vm as *mut Vm,
        cp: cp as *const CProc,
        pos_args: pos.as_ptr(),
        pos_args_len: pos.len(),
        obj_pages_ptr: vm.objs.pages_as_ptr(),
        obj_pages_len: vm.objs.pages_len(),
        mono_caches_ptr,
        compiled: compiled_ptr,
        num_args: num_args.as_ptr(),
        obj_args: obj_args.as_ptr(),
        iter_ptrs: [std::ptr::null(); MAX_JIT_ITERS],
        iter_lens: [0; MAX_JIT_ITERS],
        max_budget,
        budget_used: 0,
        src_obj,
        out_num: 0.0,
        iter_storage: compiled.has_iters.then(|| JIT_ITERS.take()),
    };

    // SAFETY: `jit_ctx` pointers remain valid for the duration of this non-reentrant call.
    let status = unsafe { (compiled.entry)(&mut jit_ctx) };
    if let Some(storage) = jit_ctx.iter_storage {
        JIT_ITERS.set(storage);
    }
    match status {
        JIT_OK_NUM | JIT_OK_NULL => {
            let _ = Frame::next_id();
            cp.call_count.set(cp.call_count.get().saturating_add(1));
            cp.jit_bailouts.set(0);
            vm.budget = vm.budget.saturating_add(jit_ctx.budget_used);
            vm.vm_stats.vm_calls += 1;
            vm.vm_stats.jit_calls += 1;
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
            Some(if status == JIT_OK_NUM {
                Value::Num(jit_ctx.out_num)
            } else {
                Value::Null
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

    // Validate & unbox fixed parameter slots before entering native code.
    let mut num_args = [0.0f32; MAX_JIT_PARAMS];
    let mut obj_args = [0u32; MAX_JIT_PARAMS];
    for i in 0..compiled.fixed_params {
        let slot_val = match f.slot_locals.get(i) {
            Some(v) => v,
            None => return false,
        };
        match compiled.param_kinds[i] {
            SLOT_KIND_UNUSED => {}
            SLOT_KIND_NUM => match slot_val {
                Value::Num(n) => num_args[i] = *n,
                _ => {
                    record_jit_bailout(vm, cp);
                    return false;
                }
            },
            SLOT_KIND_OBJ => match slot_val {
                Value::Ref(id) if vm.obj(*id).is_some() => obj_args[i] = id.0,
                _ => {
                    record_jit_bailout(vm, cp);
                    return false;
                }
            },
            SLOT_KIND_LIST => match slot_val {
                Value::List(_) => {}
                _ => {
                    record_jit_bailout(vm, cp);
                    return false;
                }
            },
            _ => return false,
        }
    }

    let src_obj = if compiled.needs_src_obj {
        match f.src {
            Value::Ref(id) if vm.obj(id).is_some() => id.0,
            _ => {
                record_jit_bailout(vm, cp);
                return false;
            }
        }
    } else {
        u32::MAX
    };

    let max_budget = 2_000_000_000u64.saturating_sub(vm.budget);
    if max_budget == 0 {
        return false;
    }

    let mono_caches_ptr = unsafe { (*compiled.mono_caches.get()).as_mut_ptr() };
    let mut jit_ctx = JitCtx {
        vm: vm as *mut Vm,
        cp: cp as *const CProc,
        pos_args: f.slot_locals.as_ptr(),
        pos_args_len: f.slot_locals.len(),
        obj_pages_ptr: vm.objs.pages_as_ptr(),
        obj_pages_len: vm.objs.pages_len(),
        mono_caches_ptr,
        compiled: compiled_ptr,
        num_args: num_args.as_ptr(),
        obj_args: obj_args.as_ptr(),
        iter_ptrs: [std::ptr::null(); MAX_JIT_ITERS],
        iter_lens: [0; MAX_JIT_ITERS],
        max_budget,
        budget_used: 0,
        src_obj,
        out_num: 0.0,
        iter_storage: compiled.has_iters.then(|| JIT_ITERS.take()),
    };

    // SAFETY: `jit_ctx` pointers remain valid for the duration of this non-reentrant call.
    let status = unsafe { (compiled.entry)(&mut jit_ctx) };
    if let Some(storage) = jit_ctx.iter_storage {
        JIT_ITERS.set(storage);
    }
    match status {
        JIT_OK_NUM => {
            cp.jit_bailouts.set(0);
            vm.budget = vm.budget.saturating_add(jit_ctx.budget_used);
            vm.vm_stats.vm_calls += 1;
            vm.vm_stats.jit_calls += 1;
            let old = std::mem::replace(&mut f.dot, Value::Num(jit_ctx.out_num));
            if old.is_gc() {
                vm.gc_release(&old);
            }
            true
        }
        JIT_OK_NULL => {
            cp.jit_bailouts.set(0);
            vm.budget = vm.budget.saturating_add(jit_ctx.budget_used);
            vm.vm_stats.vm_calls += 1;
            vm.vm_stats.jit_calls += 1;
            let old = std::mem::replace(&mut f.dot, Value::Null);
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
