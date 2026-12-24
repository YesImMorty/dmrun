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

use std::cell::RefCell;
use std::collections::VecDeque;

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{
    types, AbiParam, Block, InstBuilder, MemFlagsData, StackSlotData, StackSlotKind,
    Value as ClifVal,
};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{FuncId, Linkage, Module};

use crate::interp::{Frame, Vm};
use crate::value::{ObjId, Value};
use crate::vm_code::*;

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
    frame: *mut Frame,
    num_args: *const f32,
    obj_args: *const u32,
    iter_ptrs: [*const u32; MAX_JIT_ITERS],
    iter_lens: [u64; MAX_JIT_ITERS],
    max_budget: u64,
    budget_used: u64,
    src_obj: u32,
    out_num: f32,
    // Rust-only storage, never accessed directly by JIT IR.
    iter_storage: [Vec<u32>; MAX_JIT_ITERS],
}

type JitEntryFn = unsafe extern "C" fn(*mut JitCtx) -> i32;

struct JitCompiled {
    entry: JitEntryFn,
    param_kinds: [u8; MAX_JIT_PARAMS],
    fixed_params: usize,
    needs_src_obj: bool,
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
        1
    } else {
        0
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
    let frame = &*ctx.frame;
    let spec = &cp.iter_lists[spec_idx as usize];
    if !spec.has_in_list {
        return 0;
    }
    let Some(Value::List(list)) = frame.slot_locals.get(list_slot as usize) else {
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
    let buf = &mut ctx.iter_storage[depth];
    buf.clear();
    let filter_ty = spec.filter_ty;
    let input_type = spec.input_type;
    buf.reserve(borrowed.items.len());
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
    let frame = &*ctx.frame;
    let Some(Value::List(list)) = frame.slot_locals.get(list_slot as usize) else {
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
    let frame = &*ctx.frame;
    let Some(Value::List(list)) = frame.slot_locals.get(list_slot as usize) else {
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
    for (pc, &raw_op) in ops.iter().enumerate() {
        let op = canonical_op(raw_op);
        match op {
            Op::LoadNull | Op::LoadNum(_) | Op::Pop | Op::KeepExprRoot | Op::Stmt(_)
            | Op::StmtEnd | Op::NextStmt(_) | Op::PopStmtEnd | Op::PopNextStmt(_)
            | Op::LoadDot | Op::StoreDot | Op::StoreDotPop | Op::Ret | Op::RetVoid
            | Op::RangeInit | Op::RangePop(_) | Op::IterPop(_) => {}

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
                        | NativeOp::Cos,
                        1,
                    ) => true,
                    (NativeOp::Min | NativeOp::Max, 2) => true,
                    (NativeOp::Clamp, 3) => true,
                    _ => false,
                };
                if !ok {
                    return None;
                }
                has_interesting_work = true;
            }

            // Any other opcode (calls, allocations, strings, globals, mutations, etc.) -> not JITted.
            _ => return None,
        }
    }

    if !has_interesting_work {
        return None;
    }

    // Refine List parameter classification: if `LoadSlot(p)` immediately feeds `IterStart`
    // or `GetIndex` (base), mark `p` as `SLOT_KIND_LIST`.
    for pc in 0..n {
        if let Op::IterStart(_) = canonical_op(ops[pc]) {
            if pc > 0 {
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
    for &raw_op in ops {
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
    // Check if any `GetIndex` uses a parameter slot as base: detect in Pass 2 by checking
    // if `slot_kinds` is `List`. To support `L[i]` where `L` is a param never used in `IterStart`,
    // check pattern `LoadSlot(p) ... GetIndex` via abstract interpretation below; first mark
    // declared `/list` param slots that are never used arithmetically as `SLOT_KIND_LIST` if `GetIndex` exists!
    let has_get_index = ops.iter().any(|&o| matches!(canonical_op(o), Op::GetIndex));
    if has_get_index {
        for p in 0..cp.fixed_params {
            if slot_kinds[p] == SLOT_KIND_NUM {
                // If this param slot is never written and only ever read by LoadSlot/LoadSlotRoot
                // (never arithmetic/inc/compare directly), check if it feeds GetIndex base.
                let mut used_as_num_slot_op = false;
                for &raw_op in ops {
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
                    // Check if any `LoadSlot(p)` / `LoadSlotRoot(p)` precedes `GetIndex` within 2 ops.
                    for pc in 0..n {
                        if let Op::LoadSlot(s) | Op::LoadSlotRoot(s) = canonical_op(ops[pc]) {
                            if s as usize == p {
                                let feeds_index = (pc + 1 < n && matches!(canonical_op(ops[pc + 1]), Op::GetIndex))
                                    || (pc + 2 < n && matches!(canonical_op(ops[pc + 2]), Op::GetIndex))
                                    || (pc + 3 < n && matches!(canonical_op(ops[pc + 3]), Op::GetIndex) && matches!(canonical_op(ops[pc + 1]), Op::KeepExprRoot));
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
            Op::LoadNull | Op::LoadNum(_) | Op::LoadDot => {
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

    let off_num_args = std::mem::offset_of!(JitCtx, num_args) as i32;
    let off_obj_args = std::mem::offset_of!(JitCtx, obj_args) as i32;
    let off_iter_ptrs = std::mem::offset_of!(JitCtx, iter_ptrs) as i32;
    let off_iter_lens = std::mem::offset_of!(JitCtx, iter_lens) as i32;
    let off_max_budget = std::mem::offset_of!(JitCtx, max_budget) as i32;
    let off_budget_used = std::mem::offset_of!(JitCtx, budget_used) as i32;
    let off_src_obj = std::mem::offset_of!(JitCtx, src_obj) as i32;
    let off_out_num = std::mem::offset_of!(JitCtx, out_num) as i32;
    let ptr_bytes = ptr_ty.bytes() as i32;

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
                Op::LoadNull => {
                    let fz = b.ins().f32const(0.0);
                    let z8 = b.ins().iconst(types::I8, 0);
                    push_val_tag(&mut b, sp, fz, z8);
                }
                Op::LoadNum(num) => {
                    let v = b.ins().f32const(num);
                    push_num(&mut b, sp, v);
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
                    let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                    let ok = if analyzed.slot_kinds[idx] == SLOT_KIND_LIST {
                        let s_val = b.ins().iconst(types::I32, idx as i64);
                        let call = b.ins().call(fn_list_len, &[ctx_ptr, s_val, out_addr]);
                        b.inst_results(call)[0]
                    } else {
                        let obj_id = b.use_var(slot_obj[idx]);
                        let ic_val = b.ins().iconst(types::I32, ic as i64);
                        let call = b.ins().call(fn_read_field, &[ctx_ptr, obj_id, ic_val, out_addr]);
                        b.inst_results(call)[0]
                    };
                    let cont = b.create_block();
                    let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                    b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                    b.switch_to_block(cont);
                    let loaded = b.ins().load(types::F32, MemFlagsData::trusted(), out_addr, 0);
                    push_num(&mut b, sp, loaded);
                }
                Op::AddSlotField(s, ic) => {
                    let idx = s as usize;
                    let top_t = b.use_var(stack_tag[sp - 1]);
                    require_num(&mut b, top_t, bailout_block);
                    let obj_id = b.use_var(slot_obj[idx]);
                    let ic_val = b.ins().iconst(types::I32, ic as i64);
                    let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                    let call = b.ins().call(fn_read_field, &[ctx_ptr, obj_id, ic_val, out_addr]);
                    let ok = b.inst_results(call)[0];
                    let cont = b.create_block();
                    let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                    b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                    b.switch_to_block(cont);
                    let loaded = b.ins().load(types::F32, MemFlagsData::trusted(), out_addr, 0);
                    let top_v = b.use_var(stack_val[sp - 1]);
                    let sum = b.ins().fadd(top_v, loaded);
                    push_num(&mut b, sp - 1, sum);
                }
                Op::LoadSelfField(ic) => {
                    let obj_id = b.use_var(src_obj_var);
                    let ic_val = b.ins().iconst(types::I32, ic as i64);
                    let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                    let call = b.ins().call(fn_read_field, &[ctx_ptr, obj_id, ic_val, out_addr]);
                    let ok = b.inst_results(call)[0];
                    let cont = b.create_block();
                    let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                    b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                    b.switch_to_block(cont);
                    let loaded = b.ins().load(types::F32, MemFlagsData::trusted(), out_addr, 0);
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
                    let ic_val = b.ins().iconst(types::I32, ic as i64);
                    let out_addr = b.ins().stack_addr(ptr_ty, out_slot, 0);
                    let call = b.ins().call(fn_read_field, &[ctx_ptr, obj_id, ic_val, out_addr]);
                    let ok = b.inst_results(call)[0];
                    let cont = b.create_block();
                    let ok_flag = b.ins().icmp_imm_s(IntCC::NotEqual, ok, 0);
                    b.ins().brif(ok_flag, cont, &[], bailout_block, &[]);
                    b.switch_to_block(cont);
                    let loaded = b.ins().load(types::F32, MemFlagsData::trusted(), out_addr, 0);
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
                    let ia = b.ins().fcvt_to_sint_sat(types::I64, a);
                    let ib = b.ins().fcvt_to_sint_sat(types::I64, r);
                    let is_zero = b.ins().icmp_imm_s(IntCC::Equal, ib, 0);
                    let is_min = b.ins().icmp_imm_s(IntCC::Equal, ia, i64::MIN);
                    let is_neg1 = b.ins().icmp_imm_s(IntCC::Equal, ib, -1);
                    let ovf = b.ins().band(is_min, is_neg1);
                    let bad = b.ins().bor(is_zero, ovf);
                    let cont = b.create_block();
                    b.ins().brif(bad, bailout_block, &[], cont, &[]);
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
                        let count = b.ins().fcvt_to_uint_sat(types::I32, r);
                        let count = b.ins().band_imm_s(count, 31);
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
                        NativeOp::Sqrt => b.ins().sqrt(a0),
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
                    let neg_step = b.ins().fcmp(FloatCC::LessThan, step, fz);
                    let le_end = b.ins().fcmp(FloatCC::LessThanOrEqual, cur, end);
                    let ge_end = b.ins().fcmp(FloatCC::GreaterThanOrEqual, cur, end);
                    let ok_pos = b.ins().band(pos_step, le_end);
                    let ok_neg = b.ins().band(neg_step, ge_end);
                    let active = b.ins().bor(ok_pos, ok_neg);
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

    Some(Box::new(JitCompiled {
        entry,
        param_kinds: analyzed.param_kinds,
        fixed_params: cp.fixed_params,
        needs_src_obj: analyzed.needs_src_obj,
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

/// Attempt to compile (once hot) and execute `cp` via Cranelift native code.
/// Returns `true` if JIT completed execution and wrote `f.dot`; returns `false`
/// if `cp` is cold, ineligible, or bailed out (zero VM state modified).
pub(super) fn try_exec_jit(vm: &mut Vm, f: &mut Frame, cp: &CProc) -> bool {
    if !jit_enabled()
        || vm.has_gc_pending()
        || f.dead_catch.is_some()
        || f.args_used.get()
        || !f.locals.is_empty()
        || !f.statics.is_empty()
    {
        return false;
    }

    let state = cp.jit_state.get();
    if state == JIT_STATE_REJECTED {
        return false;
    }

    let compiled_ptr: *const JitCompiled = if state == JIT_STATE_READY {
        cp.jit_code_ptr.get() as *const JitCompiled
    } else {
        let thresh = jit_threshold();
        if cp.call_count.get() < thresh && cp.heat.get() < thresh {
            return false;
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
                raw
            }
            None => {
                cp.jit_state.set(JIT_STATE_REJECTED);
                return false;
            }
        }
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

    let mut jit_ctx = JitCtx {
        vm: vm as *mut Vm,
        cp: cp as *const CProc,
        frame: f as *mut Frame,
        num_args: num_args.as_ptr(),
        obj_args: obj_args.as_ptr(),
        iter_ptrs: [std::ptr::null(); MAX_JIT_ITERS],
        iter_lens: [0; MAX_JIT_ITERS],
        max_budget,
        budget_used: 0,
        src_obj,
        out_num: 0.0,
        iter_storage: JIT_ITERS.take(),
    };

    // SAFETY: `jit_ctx` pointers remain valid for the duration of this non-reentrant call.
    let status = unsafe { (compiled.entry)(&mut jit_ctx) };
    JIT_ITERS.set(jit_ctx.iter_storage);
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
