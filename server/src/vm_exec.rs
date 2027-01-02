use std::cell::RefCell;
use std::rc::Rc;

use dm::ast::{AssignOp, BinaryOp, UnaryOp};
use dm::bits;

use crate::interp::{err, sym, CallArgs, DatumLoop, Frame, Kind, Obj, Place, RtResult, Special, Sym, Vm, tflags};
use crate::savefile::savefile_key;
use crate::text::Text;
use crate::value::{DmList, ListCell, ObjId, Value};
use crate::vm_code::*;

#[cfg(feature = "jit")]
#[path = "vm_jit.rs"]
mod vm_jit;

fn increment_op(delta: i8) -> UnaryOp {
    match delta {
        1 => UnaryOp::PreIncr,
        2 => UnaryOp::PostIncr,
        -1 => UnaryOp::PreDecr,
        _ => UnaryOp::PostDecr,
    }
}

#[inline]
fn clear_slot_declared(f: &mut Frame, idx: usize) {
    f.clear_slot_declared(idx);
}

#[inline]
fn rebind_slot_declared(f: &mut Frame, cp: &CProc, slot: usize) {
    let sym = cp.slot_syms[slot];
    for (i, &other_sym) in cp.slot_syms.iter().enumerate() {
        if i != slot && i >= cp.fixed_params && other_sym == sym {
            clear_slot_declared(f, i);
        }
    }
    f.remove_local_type(sym);
}

type NamedArgs = Vec<(Option<String>, Value)>;

fn take_named_args(spec: &NamedCallSpec, stack: &mut Vec<Value>, groups: &mut Vec<NamedArgs>) -> NamedArgs {
    match &spec.keys {
        Some(keys) => keys.iter().zip(stack.drain(stack.len() - keys.len()..))
            .map(|(key, value)| (key.map(str::to_owned), value)).collect(),
        None => groups.pop().unwrap(),
    }
}

#[derive(Clone, Debug)]
struct ActiveTry {
    catch_pc: usize,
    stack_len: usize,
    arg_depth: usize,
    place_depth: usize,
    implied_depth: usize,
    implied: Option<dm::objtree::NodeIndex>,
    iter_depth: usize,
    range_depth: usize,
    switch_depth: usize,
    interp_depth: usize,
    in_try: bool,
}

#[derive(Clone, Debug)]
enum IterState {
    Empty,
    List { items: Vec<Value>, idx: usize },
    Shared { items: Rc<[Value]>, idx: usize },
    LiveList { list: crate::value::ListRef, detach: Rc<crate::value::LiveIterDetach>, idx: usize, len: usize },
    Kv(std::vec::IntoIter<(Value, Value)>),
    World(std::vec::IntoIter<ObjId>),
    Datums { ty: dm::objtree::NodeIndex, next: usize, clear_slot: Option<u16> },
    SmallIds { buf: [ObjId; 25], len: u8, idx: u8 },
    Ids { items: Vec<ObjId>, idx: usize },
}

const INLINE_RANGES_CAP: usize = 4;

#[derive(Clone, Copy, Debug)]
pub(super) struct RangeState {
    pub(super) cur: f32,
    pub(super) end: f32,
    pub(super) step: f32,
}

/// Inline stack of up to 4 nested `for(var/i = a to b)` range states so common loops
/// never touch TLS `BLOCK_STATES` or heap-allocate a `BlockState`.
struct InlineRanges {
    inline: [RangeState; INLINE_RANGES_CAP],
    len: usize,
    overflow: Vec<RangeState>,
}

impl InlineRanges {
    #[inline(always)]
    fn new() -> Self {
        Self {
            inline: [RangeState { cur: 0.0, end: 0.0, step: 0.0 }; INLINE_RANGES_CAP],
            len: 0,
            overflow: Vec::new(),
        }
    }

    #[inline(always)]
    fn len(&self) -> usize {
        self.len
    }

    #[inline(always)]
    fn push(&mut self, state: RangeState) {
        if self.len < INLINE_RANGES_CAP {
            self.inline[self.len] = state;
        } else {
            self.overflow.push(state);
        }
        self.len += 1;
    }

    #[inline(always)]
    fn last_mut(&mut self) -> &mut RangeState {
        debug_assert!(self.len > 0);
        if self.len <= INLINE_RANGES_CAP {
            &mut self.inline[self.len - 1]
        } else {
            self.overflow.last_mut().unwrap()
        }
    }

    #[cfg(feature = "jit")]
    #[inline(always)]
    fn last_mut_opt(&mut self) -> Option<&mut RangeState> {
        if self.len == 0 {
            None
        } else {
            Some(self.last_mut())
        }
    }

    #[inline(always)]
    fn pop_n(&mut self, n: usize) {
        let target = self.len.saturating_sub(n);
        self.truncate(target);
    }

    #[inline(always)]
    fn truncate(&mut self, target: usize) {
        if target < self.len {
            if self.len > INLINE_RANGES_CAP {
                self.overflow.truncate(target.saturating_sub(INLINE_RANGES_CAP));
            }
            self.len = target;
        }
    }
}

#[derive(Default)]
struct BlockState {
    arg_groups: Vec<NamedArgs>,
    places: Vec<Place>,
    implied_types: Vec<Option<dm::objtree::NodeIndex>>,
    iters: Vec<IterState>,
    switch_vals: Vec<((usize, usize, usize), Value)>,
    scope_marks: Vec<(usize, usize, usize)>,
    interp_marks: Vec<(usize, usize, usize)>,
    try_stack: Vec<ActiveTry>,
}

thread_local! {
    static BLOCK_STATES: RefCell<Vec<Box<BlockState>>> = const { RefCell::new(Vec::new()) };
}

// Most calls only need their operand stack. Nested calls and suspended
// coroutines keep their own state until this lease is dropped.
#[derive(Default)]
struct BlockLease(Option<Box<BlockState>>);

impl BlockLease {
    #[inline]
    fn get(&mut self) -> &mut BlockState {
        self.0.get_or_insert_with(Self::acquire)
    }

    #[cold]
    fn acquire() -> Box<BlockState> {
        BLOCK_STATES.with(|pool| pool.borrow_mut().pop().unwrap_or_default())
    }
}

impl Drop for BlockLease {
    fn drop(&mut self) {
        let Some(mut state) = self.0.take() else { return };
        // Large transient blocks should release their backing allocations.
        fn allocated<T>(items: &Vec<T>) -> usize {
            items.capacity() * std::mem::size_of::<T>()
        }
        let bytes = allocated(&state.arg_groups)
            + allocated(&state.places)
            + allocated(&state.implied_types)
            + allocated(&state.iters)
            + allocated(&state.switch_vals)
            + allocated(&state.scope_marks)
            + allocated(&state.interp_marks)
            + allocated(&state.try_stack);
        if bytes > 32 * 1024 { return; }
        state.arg_groups.clear();
        state.places.clear();
        state.implied_types.clear();
        state.iters.clear();
        state.switch_vals.clear();
        state.scope_marks.clear();
        state.interp_marks.clear();
        state.try_stack.clear();
        let _ = BLOCK_STATES.try_with(|pool| {
            let mut pool = pool.borrow_mut();
            if pool.len() < 64 { pool.push(state); }
        });
    }
}

#[inline]
fn iter_root_ids_state(vm: &mut Vm, id: ObjId, items: Vec<ObjId>) -> IterState {
    vm.gc_push_id_root(id);
    for &item_id in &items {
        vm.gc_push_id_root(item_id);
    }
    IterState::Ids { items, idx: 0 }
}

/// Snapshot an atom's direct contents into `IterState::SmallIds` when `<= 25` items
/// (avoiding `Vec` allocation on empty/small turfs), or `IterState::Ids` otherwise.
fn iter_atom_contents_state(
    vm: &mut Vm,
    id: ObjId,
    filter_ty: Option<dm::objtree::NodeIndex>,
    input_type: Option<dm::ast::InputType>,
) -> IterState {
    if let Some(o) = vm.obj(id) {
        if o.kind != Kind::Area && o.kind != Kind::World {
            if o.contents.is_empty() {
                vm.gc_push_id_root(id);
                return IterState::SmallIds { buf: [ObjId(0); 25], len: 0, idx: 0 };
            }
            if o.contents.len() <= 25 {
                let mut buf = [ObjId(0); 25];
                let mut len = 0u8;
                let unfiltered = filter_ty.is_none() && input_type.is_none();
                for c in o.contents.iter() {
                    if unfiltered
                        || vm.obj(c).is_some_and(|co| vm.obj_matches_filter(co, filter_ty, input_type))
                    {
                        buf[len as usize] = c;
                        len += 1;
                    }
                }
                vm.gc_push_id_root(id);
                for &item_id in &buf[..len as usize] {
                    vm.gc_push_id_root(item_id);
                }
                return IterState::SmallIds { buf, len, idx: 0 };
            }
        }
    }
    let ids = vm.filtered_atom_contents(id, filter_ty, input_type);
    iter_root_ids_state(vm, id, ids)
}

#[inline]
fn native_op_name(op: NativeOp) -> &'static str {
    match op {
        NativeOp::ValuesSum => "values_sum",
        NativeOp::GetStep => "get_step",
        NativeOp::IsNull => "isnull",
        NativeOp::IsText => "istext",
        NativeOp::IsNum => "isnum",
        NativeOp::IsList => "islist",
        NativeOp::IsPath => "ispath",
        NativeOp::IsMob => "ismob",
        NativeOp::IsObj => "isobj",
        NativeOp::IsTurf => "isturf",
        NativeOp::IsArea => "isarea",
        NativeOp::IsLoc => "isloc",
        NativeOp::IsMovable => "ismovable",
        NativeOp::Length => "length",
        NativeOp::LowerText => "lowertext",
        NativeOp::UpperText => "uppertext",
        NativeOp::TrimText => "trimtext",
        NativeOp::FindText => "findtext",
        NativeOp::FindTextEx => "findtextEx",
        NativeOp::SpanText => "spantext",
        NativeOp::CopyText => "copytext",
        NativeOp::JoinText => "jointext",
        NativeOp::ReplaceText => "replacetext",
        NativeOp::ReplaceTextEx => "replacetextEx",
        NativeOp::SplitText => "splittext",
        NativeOp::Text2Num => "text2num",
        NativeOp::Num2Text => "num2text",
        NativeOp::IsType => "istype",
        NativeOp::GetDist => "get_dist",
        NativeOp::GetDir => "get_dir",
        NativeOp::Min => "min",
        NativeOp::Max => "max",
        NativeOp::Abs => "abs",
        NativeOp::Floor => "floor",
        NativeOp::Ceil => "ceil",
        NativeOp::Round => "round",
        NativeOp::Clamp => "clamp",
        NativeOp::Sin => "sin",
        NativeOp::Cos => "cos",
        NativeOp::Sqrt => "sqrt",
        NativeOp::Sign => "sign",
        NativeOp::Lerp => "lerp",
        NativeOp::Trunc => "trunc",
        NativeOp::Fract => "fract",
        NativeOp::Tan => "tan",
        NativeOp::ArcTan => "arctan",
        NativeOp::Log => "log",
        NativeOp::IsInf => "isinf",
        NativeOp::IsNan => "isnan",
    }
}

/// Fields whose *reads* require special handling in `get_var_sym` on atoms,
/// clients, or plain datums. Write-only special fields (`step_x`/`step_y`,
/// `bound_*`, `client`/`mob`/`key`/`ckey`) are plain reads on atoms/clients/plain
/// datums (and `PIXLOC` datums are already excluded from plain-read fast paths),
/// so they qualify for `FIELD_IC_PLAIN_READ`, `Load*FieldNumIC`, and JIT reads.
#[inline]
pub(crate) fn is_special_read_field_sym(sym: Sym) -> bool {
    matches!(
        sym,
        sym::TYPE
            | sym::PARENT_TYPE
            | sym::LOC
            | sym::LOCS
            | sym::BOUNDS
            | sym::CONTENTS
            | sym::VARS
            | sym::X
            | sym::Y
            | sym::Z
            | sym::PIXLOC
            | sym::APPEARANCE
            | sym::ALPHA
            | sym::COLOR
            | sym::FILTERS
            | sym::OVERLAYS
            | sym::UNDERLAYS
            | sym::VIS_CONTENTS
            | sym::VIS_LOCS
            | sym::SCREEN
            | sym::IMAGES
            | sym::VERBS
            | sym::TRANSFORM
            | sym::MAPTEXT_WIDTH
            | sym::MAPTEXT_HEIGHT
            | sym::CALLER
            | sym::SIZE
            | sym::LEN
            | sym::VIEW
            | sym::INACTIVITY
    )
}

#[inline]
pub(crate) fn is_special_field_sym(sym: Sym) -> bool {
    is_special_read_field_sym(sym)
        || matches!(
            sym,
            sym::STEP_X
                | sym::STEP_Y
                | sym::BOUND_X
                | sym::BOUND_Y
                | sym::BOUND_WIDTH
                | sym::BOUND_HEIGHT
                | sym::CLIENT
                | sym::MOB
                | sym::KEY
                | sym::CKEY
        )
}

pub(crate) const PLAIN_DATUM_DISALLOWED_FLAGS: u16 = tflags::IMAGE
    | tflags::DM_FILTER
    | tflags::PIXLOC
    | tflags::VECTOR
    | tflags::MATRIX
    | tflags::SAVEFILE
    | tflags::PARTICLES
    | tflags::GENERATOR
    | tflags::ICON
    | tflags::MUTABLE_APPEARANCE;

#[inline(always)]
fn apply_pure_num_assign(cur: f32, rhs: f32, op: Option<AssignOp>) -> Option<f32> {
    match op {
        None => Some(rhs),
        Some(AssignOp::AddAssign) => Some(cur + rhs),
        Some(AssignOp::SubAssign) => Some(cur - rhs),
        Some(AssignOp::MulAssign) => Some(cur * rhs),
        Some(AssignOp::DivAssign) if rhs != 0.0 => Some(cur / rhs),
        Some(AssignOp::BitAndAssign) => Some(bits::and(cur, rhs)),
        Some(AssignOp::BitOrAssign) => Some(bits::or(cur, rhs)),
        Some(AssignOp::BitXorAssign) => Some(bits::xor(cur, rhs)),
        _ => None,
    }
}

#[inline]
pub(crate) fn is_plain_writable_field_sym(sym: Sym) -> bool {
    !is_special_field_sym(sym)
        && !matches!(sym, sym::DIR | sym::ICON | sym::TAG | sym::OPACITY | sym::GENDER | sym::EYE)
}

impl Vm {
    /// Speculate only on plain numeric operands. On a type mismatch, excess
    /// stack depth or arithmetic error, the ordinary frame executes the whole
    /// body and retains source locations and overload dispatch.
    pub(crate) fn numeric_leaf_result(&self, cp: &CProc, obj: &Obj) -> Option<(Value, u64)> {
        cp.main.code.read_slice(|code| {
            let mut stack = [0.0_f32; 8];
            let (mut sp, mut pc, mut statements) = (0usize, 0usize, 0u64);
            while let Some(&op) = code.get(pc) {
                pc += 1;
                let number = match op {
                    Op::LoadNum(value) => value,
                    Op::LoadInstanceVar(index) => {
                        let value = obj.vars.get_sym(cp.syms[index as usize].0)?;
                        if matches!(code.get(pc), Some(Op::CallNative(NativeOp::ValuesSum, 1))) {
                            let Value::List(list) = value else { return None };
                            if list.try_borrow().ok()?.has_index_hooks() { return None; }
                            pc += 1;
                            value.values_sum()
                        } else {
                            let Value::Num(n) = value else { return None };
                            *n
                        }
                    }
                    Op::Stmt(_) | Op::NextStmt(_) => { statements += 1; continue; }
                    Op::StmtEnd | Op::KeepExprRoot => continue,
                    Op::Jump(target) => { pc = target as usize; continue; }
                    Op::JumpIfFalse(target) => {
                        sp = sp.checked_sub(1)?;
                        if stack[sp] == 0.0 { pc = target as usize; }
                        continue;
                    }
                    Op::Ret if sp == 1 => return Some((Value::Num(stack[0]), statements)),
                    Op::Add | Op::AddNum | Op::Sub | Op::SubNum | Op::Mul | Op::MulNum | Op::Div | Op::DivNum => {
                        sp = sp.checked_sub(2)?;
                        let (a, b) = (stack[sp], stack[sp + 1]);
                        match op {
                            Op::Add | Op::AddNum => a + b,
                            Op::Sub | Op::SubNum => a - b,
                            Op::Mul | Op::MulNum => a * b,
                            Op::Div | Op::DivNum if b != 0.0 => a / b,
                            _ => return None,
                        }
                    }
                    _ => return None,
                };
                *stack.get_mut(sp)? = number;
                sp += 1;
            }
            None
        })
    }

    /// Unboxed `[f32; 8]` speculative fast path for `pure_numeric_leaf` procs:
    /// avoids `[Value::Null; 8]` init/drop overhead when all inputs and intermediates are `Num`.
    #[inline]
    fn pure_leaf_num_result(&self, cp: &CProc, src: &Value, pos: &[Value]) -> Option<(Value, u64)> {
        cp.main.code.read_slice(|code| {
            let mut stack = [0.0f32; 8];
            let mut dot: Option<f32> = None;
            let (mut sp, mut pc, mut statements) = (0usize, 0usize, 0u64);
            while let Some(&op) = code.get(pc) {
                pc += 1;
                match op {
                    Op::LoadNum(n) => {
                        if sp >= stack.len() { return None; }
                        stack[sp] = n;
                        sp += 1;
                    }
                    Op::LoadSlot(s) => {
                        if sp >= stack.len() { return None; }
                        let Value::Num(n) = pos.get(s as usize)? else { return None };
                        stack[sp] = *n;
                        sp += 1;
                    }
                    Op::LoadDot => {
                        if sp >= stack.len() { return None; }
                        stack[sp] = dot?;
                        sp += 1;
                    }
                    Op::StoreDot => {
                        if sp == 0 { return None; }
                        dot = Some(stack[sp - 1]);
                    }
                    Op::StoreDotPop => {
                        sp = sp.checked_sub(1)?;
                        dot = Some(stack[sp]);
                    }
                    Op::LoadInstanceVar(i) => {
                        if sp >= stack.len() { return None; }
                        let Value::Ref(id) = src else { return None };
                        let o = self.obj(*id)?;
                        if o.kind == Kind::World
                            || self.has_type_flag(o.ty, tflags::PIXLOC | tflags::SAVEFILE | tflags::VECTOR)
                        {
                            return None;
                        }
                        let Value::Num(n) = o.vars.get_sym(cp.syms[i as usize].0)? else { return None };
                        stack[sp] = *n;
                        sp += 1;
                    }
                    Op::Add | Op::AddNum | Op::Sub | Op::SubNum | Op::Mul | Op::MulNum | Op::Div | Op::DivNum
                    | Op::BitAnd | Op::BitAndNum | Op::BitOr | Op::BitOrNum | Op::BitXor | Op::BitXorNum => {
                        sp = sp.checked_sub(2)?;
                        let (a, b) = (stack[sp], stack[sp + 1]);
                        stack[sp] = match op {
                            Op::Add | Op::AddNum => a + b,
                            Op::Sub | Op::SubNum => a - b,
                            Op::Mul | Op::MulNum => a * b,
                            Op::Div | Op::DivNum if b != 0.0 => a / b,
                            Op::BitAnd | Op::BitAndNum => bits::and(a, b),
                            Op::BitOr | Op::BitOrNum => bits::or(a, b),
                            Op::BitXor | Op::BitXorNum => bits::xor(a, b),
                            _ => return None,
                        };
                        sp += 1;
                    }
                    Op::Eq | Op::NotEq | Op::Less | Op::Greater | Op::LessEq | Op::GreaterEq => {
                        sp = sp.checked_sub(2)?;
                        let (a, b) = (stack[sp], stack[sp + 1]);
                        let hit = match op {
                            Op::Eq => a == b,
                            Op::NotEq => a != b,
                            Op::Less => a < b,
                            Op::Greater => a > b,
                            Op::LessEq => a <= b,
                            _ => a >= b,
                        };
                        stack[sp] = if hit { 1.0 } else { 0.0 };
                        sp += 1;
                    }
                    Op::Neg => {
                        if sp == 0 { return None; }
                        stack[sp - 1] = -stack[sp - 1];
                    }
                    Op::Not => {
                        if sp == 0 { return None; }
                        stack[sp - 1] = if stack[sp - 1] == 0.0 { 1.0 } else { 0.0 };
                    }
                    Op::Jump(target) => {
                        let target = target as usize;
                        if target <= pc { return None; }
                        pc = target;
                    }
                    Op::SlotJumpIfFalse(s, target) => {
                        let target = target as usize;
                        if target <= pc { return None; }
                        let Value::Num(n) = pos.get(s as usize)? else { return None };
                        if *n == 0.0 { pc = target; }
                    }
                    Op::JumpIfFalse(target) => {
                        let target = target as usize;
                        if target <= pc { return None; }
                        sp = sp.checked_sub(1)?;
                        if stack[sp] == 0.0 { pc = target; }
                    }
                    Op::NotJumpIfFalse(target) => {
                        let target = target as usize;
                        if target <= pc { return None; }
                        sp = sp.checked_sub(1)?;
                        if stack[sp] != 0.0 { pc = target; }
                    }
                    Op::JumpIfFalseKeep(target) => {
                        let target = target as usize;
                        if target <= pc || sp == 0 { return None; }
                        if stack[sp - 1] == 0.0 {
                            pc = target;
                        } else {
                            sp -= 1;
                        }
                    }
                    Op::JumpIfTrueKeep(target) => {
                        let target = target as usize;
                        if target <= pc || sp == 0 { return None; }
                        if stack[sp - 1] != 0.0 {
                            pc = target;
                        } else {
                            sp -= 1;
                        }
                    }
                    Op::JumpIfEq(target) | Op::JumpIfNotEq(target) | Op::EqNumJump(target) | Op::NeNumJump(target) => {
                        let target = target as usize;
                        if target <= pc { return None; }
                        sp = sp.checked_sub(2)?;
                        let eq = stack[sp] == stack[sp + 1];
                        if eq == matches!(op, Op::JumpIfEq(_) | Op::EqNumJump(_)) { pc = target; }
                    }
                    Op::JumpIfNotLess(target)
                    | Op::JumpIfNotLessEq(target)
                    | Op::JumpIfNotGreater(target)
                    | Op::JumpIfNotGreaterEq(target)
                    | Op::LtNumJump(target)
                    | Op::LeNumJump(target)
                    | Op::GtNumJump(target)
                    | Op::GeNumJump(target) => {
                        let target = target as usize;
                        if target <= pc { return None; }
                        sp = sp.checked_sub(2)?;
                        let (a, b) = (stack[sp], stack[sp + 1]);
                        let ok = match op {
                            Op::JumpIfNotLess(_) | Op::LtNumJump(_) => a < b,
                            Op::JumpIfNotLessEq(_) | Op::LeNumJump(_) => a <= b,
                            Op::JumpIfNotGreater(_) | Op::GtNumJump(_) => a > b,
                            _ => a >= b,
                        };
                        if !ok { pc = target; }
                    }
                    Op::Pop | Op::PopStmtEnd => {
                        sp = sp.checked_sub(1)?;
                    }
                    Op::PopNextStmt(_) => {
                        sp = sp.checked_sub(1)?;
                        statements += 1;
                        if statements > 64 { return None; }
                    }
                    Op::Stmt(_) | Op::NextStmt(_) => {
                        statements += 1;
                        if statements > 64 { return None; }
                    }
                    Op::StmtEnd => {}
                    Op::Ret => {
                        sp = sp.checked_sub(1)?;
                        return Some((Value::Num(stack[sp]), statements));
                    }
                    Op::RetVoid => return Some((dot.map_or(Value::Null, Value::Num), statements)),
                    _ => return None,
                }
            }
            Some((dot.map_or(Value::Null, Value::Num), statements))
        })
    }

    /// Frameless speculative evaluator for small `pure_leaf` procs (no mutations,
    /// no nested calls, no backward jumps, stack depth <= 8). On any runtime error,
    /// special list hook, lazy global, or stack overflow, returns `None` so the
    /// standard frame runs the body and preserves diagnostics.
    pub(crate) fn pure_leaf_result(&self, cp: &CProc, src: &Value, usr: &Value, pos: &[Value]) -> Option<(Value, u64)> {
        if cp.pure_numeric_leaf {
            if let Some(res) = self.pure_leaf_num_result(cp, src, pos) {
                return Some(res);
            }
        }
        cp.main.code.read_slice(|code| {
        let mut stack = [const { Value::Null }; 8];
        let mut dot = Value::Null;
        let (mut sp, mut pc, mut statements) = (0usize, 0usize, 0u64);
        while let Some(&op) = code.get(pc) {
            pc += 1;
            match op {
                Op::LoadNull => {
                    if sp >= stack.len() { return None; }
                    stack[sp] = Value::Null;
                    sp += 1;
                }
                Op::LoadNum(n) => {
                    if sp >= stack.len() { return None; }
                    stack[sp] = Value::Num(n);
                    sp += 1;
                }
                Op::LoadConst(i) => {
                    if sp >= stack.len() { return None; }
                    stack[sp] = cp.consts[i as usize].value();
                    sp += 1;
                }
                Op::LoadSlot(s) => {
                    if sp >= stack.len() { return None; }
                    let val = pos.get(s as usize).map_or(Value::Null, |v| self.vm_load_slot(v));
                    stack[sp] = val;
                    sp += 1;
                }
                Op::LoadDot => {
                    if sp >= stack.len() { return None; }
                    stack[sp] = self.live(dot.clone());
                    sp += 1;
                }
                Op::StoreDot => {
                    if sp == 0 { return None; }
                    dot = stack[sp - 1].clone();
                }
                Op::StoreDotPop => {
                    sp = sp.checked_sub(1)?;
                    dot = std::mem::replace(&mut stack[sp], Value::Null);
                }
                Op::LoadSrc => {
                    if sp >= stack.len() { return None; }
                    stack[sp] = self.live(src.clone());
                    sp += 1;
                }
                Op::LoadUsr => {
                    if sp >= stack.len() { return None; }
                    stack[sp] = self.live(usr.clone());
                    sp += 1;
                }
                Op::LoadWorld => {
                    if sp >= stack.len() { return None; }
                    stack[sp] = Value::Ref(self.world);
                    sp += 1;
                }
                Op::LoadGlobalObj => {
                    if sp >= stack.len() { return None; }
                    stack[sp] = Value::Global;
                    sp += 1;
                }
                Op::LoadGlobal(i) => {
                    if sp >= stack.len() { return None; }
                    let v = self.globals.get(&cp.syms[i as usize].0)?;
                    stack[sp] = self.live(v.clone());
                    sp += 1;
                }
                Op::LoadInstanceVar(i) => {
                    if sp >= stack.len() { return None; }
                    let Value::Ref(id) = src else { return None };
                    let o = self.obj(*id)?;
                    if o.kind == Kind::World || self.has_type_flag(o.ty, tflags::PIXLOC | tflags::SAVEFILE | tflags::VECTOR) {
                        return None;
                    }
                    let v = o.vars.get_sym(cp.syms[i as usize].0)?;
                    if matches!(v, Value::LazyEmptyList) { return None; }
                    stack[sp] = if v.is_gc() { self.live(v.clone()) } else { v.clone() };
                    sp += 1;
                }
                Op::GetIndex => {
                    sp = sp.checked_sub(2)?;
                    let idx = std::mem::replace(&mut stack[sp + 1], Value::Null);
                    let base = std::mem::replace(&mut stack[sp], Value::Null);
                    let Value::List(ref l) = base else { return None };
                    let b = l.try_borrow().ok()?;
                    if b.has_index_hooks() || (b.alist && !b.is_clean_alist(self.obj_del_epoch)) {
                        return None;
                    }
                    let out = self.list_get_plain(&b, &idx).ok()?;
                    drop(b);
                    stack[sp] = out;
                    sp += 1;
                }
                Op::LoadSlotIndex(list_slot, idx_slot) => {
                    if sp >= stack.len() { return None; }
                    let base = pos.get(list_slot as usize).unwrap_or(&Value::Null);
                    let idx = pos.get(idx_slot as usize).unwrap_or(&Value::Null);
                    let Value::List(ref l) = base else { return None };
                    if l.is_atom_view() { return None; }
                    let b = l.try_borrow().ok()?;
                    if b.has_index_hooks() || (b.alist && !b.is_clean_alist(self.obj_del_epoch)) {
                        return None;
                    }
                    let out = self.list_get_plain(&b, idx).ok()?;
                    drop(b);
                    stack[sp] = out;
                    sp += 1;
                }
                Op::Add | Op::AddNum | Op::Sub | Op::SubNum | Op::Mul | Op::MulNum | Op::Div | Op::DivNum
                | Op::BitAnd | Op::BitAndNum | Op::BitOr | Op::BitOrNum | Op::BitXor | Op::BitXorNum => {
                    sp = sp.checked_sub(2)?;
                    let (Value::Num(a), Value::Num(b)) = (&stack[sp], &stack[sp + 1]) else { return None };
                    let (a, b) = (*a, *b);
                    let out = match op {
                        Op::Add | Op::AddNum => a + b,
                        Op::Sub | Op::SubNum => a - b,
                        Op::Mul | Op::MulNum => a * b,
                        Op::Div | Op::DivNum if b != 0.0 => a / b,
                        Op::BitAnd | Op::BitAndNum => bits::and(a, b),
                        Op::BitOr | Op::BitOrNum => bits::or(a, b),
                        Op::BitXor | Op::BitXorNum => bits::xor(a, b),
                        _ => return None,
                    };
                    stack[sp + 1] = Value::Null;
                    stack[sp] = Value::Num(out);
                    sp += 1;
                }
                Op::Eq | Op::NotEq => {
                    sp = sp.checked_sub(2)?;
                    let eq = stack[sp].dm_eq(&stack[sp + 1]);
                    stack[sp + 1] = Value::Null;
                    stack[sp] = Value::bool(if matches!(op, Op::Eq) { eq } else { !eq });
                    sp += 1;
                }
                Op::Less | Op::Greater | Op::LessEq | Op::GreaterEq => {
                    sp = sp.checked_sub(2)?;
                    let (Value::Num(a), Value::Num(b)) = (&stack[sp], &stack[sp + 1]) else { return None };
                    let hit = match op {
                        Op::Less => *a < *b,
                        Op::Greater => *a > *b,
                        Op::LessEq => *a <= *b,
                        _ => *a >= *b,
                    };
                    stack[sp + 1] = Value::Null;
                    stack[sp] = Value::bool(hit);
                    sp += 1;
                }
                Op::Neg => {
                    if sp == 0 { return None; }
                    let out = match stack[sp - 1] {
                        Value::Num(n) => Value::Num(-n),
                        Value::Null => Value::Num(-0.0),
                        _ => return None,
                    };
                    stack[sp - 1] = out;
                }
                Op::Not => {
                    if sp == 0 { return None; }
                    let t = stack[sp - 1].truthy();
                    stack[sp - 1] = Value::bool(!t);
                }
                Op::NotJumpIfFalse(target) => {
                    let target = target as usize;
                    if target <= pc { return None; }
                    sp = sp.checked_sub(1)?;
                    let cond = std::mem::replace(&mut stack[sp], Value::Null);
                    if cond.truthy() { pc = target; }
                }
                Op::JumpIfEq(target) | Op::JumpIfNotEq(target) | Op::EqNumJump(target) | Op::NeNumJump(target) => {
                    let target = target as usize;
                    if target <= pc { return None; }
                    sp = sp.checked_sub(2)?;
                    let eq = stack[sp].dm_eq(&stack[sp + 1]);
                    stack[sp] = Value::Null;
                    stack[sp + 1] = Value::Null;
                    if eq == matches!(op, Op::JumpIfEq(_) | Op::EqNumJump(_)) { pc = target; }
                }
                Op::JumpIfNotLess(target)
                | Op::JumpIfNotLessEq(target)
                | Op::JumpIfNotGreater(target)
                | Op::JumpIfNotGreaterEq(target)
                | Op::LtNumJump(target)
                | Op::LeNumJump(target)
                | Op::GtNumJump(target)
                | Op::GeNumJump(target) => {
                    let target = target as usize;
                    if target <= pc { return None; }
                    sp = sp.checked_sub(2)?;
                    let (Value::Num(a), Value::Num(b)) = (&stack[sp], &stack[sp + 1]) else { return None };
                    let ok = match op {
                        Op::JumpIfNotLess(_) | Op::LtNumJump(_) => *a < *b,
                        Op::JumpIfNotLessEq(_) | Op::LeNumJump(_) => *a <= *b,
                        Op::JumpIfNotGreater(_) | Op::GtNumJump(_) => *a > *b,
                        _ => *a >= *b,
                    };
                    stack[sp] = Value::Null;
                    stack[sp + 1] = Value::Null;
                    if !ok { pc = target; }
                }
                Op::Pop | Op::PopStmtEnd => {
                    sp = sp.checked_sub(1)?;
                    stack[sp] = Value::Null;
                }
                Op::PopNextStmt(_) => {
                    sp = sp.checked_sub(1)?;
                    stack[sp] = Value::Null;
                    statements += 1;
                    if statements > 64 { return None; }
                }
                Op::Stmt(_) | Op::NextStmt(_) => {
                    statements += 1;
                    if statements > 64 { return None; }
                }
                Op::StmtEnd => {}
                Op::Jump(target) => {
                    let target = target as usize;
                    if target <= pc { return None; }
                    pc = target;
                }
                Op::SlotJumpIfFalse(s, target) => {
                    let target = target as usize;
                    if target <= pc { return None; }
                    let truthy = pos.get(s as usize).is_some_and(|v| self.vm_load_slot(v).truthy());
                    if !truthy { pc = target; }
                }
                Op::JumpIfFalse(target) => {
                    let target = target as usize;
                    if target <= pc { return None; }
                    sp = sp.checked_sub(1)?;
                    let cond = std::mem::replace(&mut stack[sp], Value::Null);
                    if !cond.truthy() { pc = target; }
                }
                Op::JumpIfFalseKeep(target) => {
                    let target = target as usize;
                    if target <= pc || sp == 0 { return None; }
                    if !stack[sp - 1].truthy() {
                        pc = target;
                    } else {
                        sp -= 1;
                        stack[sp] = Value::Null;
                    }
                }
                Op::JumpIfTrueKeep(target) => {
                    let target = target as usize;
                    if target <= pc || sp == 0 { return None; }
                    if stack[sp - 1].truthy() {
                        pc = target;
                    } else {
                        sp -= 1;
                        stack[sp] = Value::Null;
                    }
                }
                Op::JumpIfNullKeep(target) => {
                    let target = target as usize;
                    if target <= pc || sp == 0 { return None; }
                    if matches!(stack[sp - 1], Value::Null) { pc = target; }
                }
                Op::Ret => {
                    sp = sp.checked_sub(1)?;
                    return Some((std::mem::replace(&mut stack[sp], Value::Null), statements));
                }
                Op::RetVoid => return Some((dot, statements)),
                _ => return None,
            }
        }
        Some((dot, statements))
        })
    }

    #[cfg(feature = "jit")]
    #[inline]
    pub(crate) fn try_exec_jit_frameless(
        &mut self,
        cp: &CProc,
        src: &Value,
        usr: &Value,
        pos: &[Value],
    ) -> Option<Value> {
        vm_jit::try_exec_jit_frameless(self, cp, src, usr, pos)
    }

    pub(crate) fn exec_cproc(&mut self, f: &mut Frame, cp: &Rc<CProc>) -> RtResult<()> {
        let calls = cp.call_count.get().saturating_add(1);
        cp.call_count.set(calls);
        let heat = cp.heat.get().saturating_add(1);
        cp.heat.set(heat);
        #[cfg(feature = "jit")]
        if vm_jit::try_exec_jit(self, f, cp) {
            return Ok(());
        }
        self.exec_cblock(f, cp, &cp.main)
    }

    pub(crate) fn exec_spawned_compiled(
        &mut self,
        f: &mut Frame,
        cp: &Rc<CProc>,
        spawn_idx: u16,
    ) -> RtResult<Value> {
        if self.frame_src_deleted(f) { return Ok(Value::Null); }
        let blk = &cp.spawns[spawn_idx as usize];
        let frame_guard = crate::interp::LiveFrameGuard::register(self, f);
        self.depth += 1;
        let caller = f.proc.map_or((self.tree.root().index(), ""), |(ty, _, name)| (ty, name));
        self.call_stack.push(caller);
        let res = self.exec_cblock(f, cp, blk);
        self.call_stack.pop();
        self.depth -= 1;
        frame_guard.unregister();
        match res {
            Ok(()) => self.end_proc(Value::Null),
            Err(e) => self.end_failed_spawn(f, e),
        }
    }

    fn exec_cblock(&mut self, f: &mut Frame, cp: &Rc<CProc>, blk: &CBlock) -> RtResult<()> {
        self.vm_stats.vm_calls += 1;
        let (task, base_roots) = self.gc_current_root_lens();
        let entry_try_depth = self.try_depth;
        let entry_implied = f.implied;
        let res = self.exec_cblock_inner(f, cp, blk, task, base_roots, entry_try_depth, None);
        f.implied = entry_implied;
        self.try_depth = entry_try_depth;
        self.gc_truncate_roots(task, base_roots.0, base_roots.1, base_roots.2);
        res
    }

    pub(crate) fn vm_default_arg(&mut self, f: &mut Frame, cp: &Rc<CProc>, default: &ParamDefault) -> RtResult<Value> {
        match default {
            ParamDefault::Literal(value) => Ok(value.clone()),
            ParamDefault::Code(blk) => {
                let (task, roots) = self.gc_current_root_lens();
                let mut result = None;
                // The binding frame is live here. Its caller's statement owns
                // expression roots left by default evaluation, including across sleep.
                self.exec_cblock_inner(f, cp, blk, task, roots, self.try_depth, Some(&mut result))?;
                result.ok_or_else(|| Box::new(crate::interp::RtError { deleted_src_return: true, ..Default::default() }))
            }
        }
    }

    #[inline]
    fn write_slot(&mut self, f: &mut Frame, slot: usize, val: Value) {
        if val.is_gc() {
            self.gc_retain(&val);
        }
        let old = std::mem::replace(&mut f.slot_locals[slot], val);
        if old.is_gc() {
            self.gc_release(&old);
        }
        f.set_slot_declared(slot);
        if slot < f.arg_params {
            self.sync_arg_item(f, slot, &f.slot_locals[slot]);
        }
    }

    #[cold]
    #[inline(never)]
    fn vm_weighted_pick(stack: &mut Vec<Value>, count: usize) -> usize {
        let start = stack.len() - count;
        let weights = &stack[start..];
        let mut roll = crate::natives::rand_unit()
            * weights.iter().map(|v| v.as_num().unwrap_or(0.0)).sum::<f32>();
        let choice = weights.iter().position(|v| {
            roll -= v.as_num().unwrap_or(0.0);
            roll < 0.0
        }).unwrap_or(weights.len() - 1);
        stack.truncate(start);
        choice
    }

    #[cold]
    #[inline(never)]
    fn vm_input(&mut self, f: &mut Frame, cp: &CProc, idx: usize,
                stack: &mut Vec<Value>, lease: &mut BlockLease) -> RtResult<Value> {
        let extra = lease.get();
        let spec = &cp.inputs[idx];
        let in_list_val = spec.has_in_list.then(|| stack.pop().unwrap());
        let arg_pairs = take_named_args(&cp.named_calls[spec.arg_spec as usize], stack, &mut extra.arg_groups);
        let vals: Vec<Value> = arg_pairs.into_iter().map(|(_, v)| v).collect();
        let (target, rest) = match vals.first() {
            Some(v @ Value::Ref(_)) if vals.len() >= 2 => (v.clone(), &vals[1..]),
            _ => (f.usr.clone(), &vals[..]),
        };
        let msg = rest.first().cloned().unwrap_or(Value::Null);
        let title = rest.get(1).cloned().unwrap_or(Value::Null);
        let default = rest.get(2).filter(|v| !matches!(v, Value::Null)).map(|v| self.flat(v).to_string());
        let cancelable = spec.input_type.is_some_and(|t| t.contains(dm::ast::InputType::NULL));
        let out = match in_list_val {
            Some(lval) => {
                let options: Vec<Value> = match self.live(lval) {
                    Value::List(l) => self.list_items_vec(&l),
                    _ => Vec::new(),
                };
                let labels: Vec<String> = options.iter().map(|o| self.flat(o).to_string()).collect();
                let pick = self.prompt(&target, "list", &msg, &title, &labels, default, cancelable)?;
                if matches!(pick, Value::Null) {
                    Value::Null
                } else {
                    let chosen = self.flat(&pick);
                    options.into_iter().zip(labels).find(|(_, l)| **l == *chosen).map(|(o, _)| o).unwrap_or(Value::Null)
                }
            }
            None => {
                let kind = crate::natives::input_prompt_kind(spec.input_type);
                self.prompt(&target, kind, &msg, &title, &[], default, cancelable)?
            }
        };
        Ok(out)
    }

    fn exec_cblock_inner(
        &mut self,
        f: &mut Frame,
        cp: &Rc<CProc>,
        blk: &CBlock,
        task: Option<u64>,
        base_roots: (usize, usize, usize),
        entry_try_depth: usize,
        mut default_result: Option<&mut Option<Value>>,
    ) -> RtResult<()> {
        let mut stack = self.take_value_vec(16);
        let mut lease = BlockLease::default();
        let mut ranges = InlineRanges::new();
        let mut pending_exc: Option<Value> = None;
        let mut stmt_base = base_roots;
        let mut cur_loc_idx: Option<u32> = None;
        let mut pc: usize = 0;
        let mut deletions = self.deleted_count;

        let code_ptr = blk.code.as_mut_ptr();
        let code_len = blk.code.len();
        let quicken_on = quicken_enabled();
        let mut hot = cp.heat.get() >= QUICKEN_HEAT_THRESHOLD;
        loop {
            if pc >= code_len {
                self.recycle_value_vec(stack);
                return Ok(());
            }
            let op_pc = pc;
            // SAFETY: `op_pc < code_len` and `Vm` is single-threaded with no live `&[Op]`.
            let op = unsafe { *code_ptr.add(op_pc) };
            pc += 1;

            let step_res: RtResult<bool> = 'step: {
                macro_rules! try_quicken {
                    ($new_op:expr) => {
                        if quicken_on && hot && cp.can_quicken_site(op_pc) {
                            // SAFETY: `op_pc < code_len` and no `&[Op]` borrow is alive.
                            unsafe { *code_ptr.add(op_pc) = $new_op; }
                            if vm_stats_enabled() {
                                self.vm_stats.quickened_sites += 1;
                            }
                        }
                    };
                }
                macro_rules! deopt_op {
                    ($generic_op:expr) => {{
                        // SAFETY: `op_pc < code_len` and no `&[Op]` borrow is alive.
                        unsafe { *code_ptr.add(op_pc) = $generic_op; }
                        cp.mark_deopt_site(op_pc);
                        if vm_stats_enabled() {
                            self.vm_stats.deopt_sites += 1;
                        }
                    }};
                }
                macro_rules! vtry {
                    ($expr:expr) => {
                        match $expr {
                            Ok(v) => {
                                // Fallible helpers include DM calls, overloaded
                                // operators, allocation/Del and suspension points.
                                // Plain bytecodes do not poll the deletion count.
                                if deletions != self.deleted_count || f.dead_catch().is_some() {
                                    if self.returned_to_deleted_src(f, deletions) { break 'step Ok(true); }
                                    deletions = self.deleted_count;
                                }
                                v
                            }
                            Err(e) if e.deleted_src_return => break 'step Ok(true),
                            Err(e) => break 'step Err(e),
                        }
                    };
                }
                match op {
                    Op::LoadNull => stack.push(Value::Null),
                    Op::LoadNum(n) => stack.push(Value::Num(n)),
                    Op::LoadConst(idx) => {
                        stack.push(cp.consts[idx as usize].value());
                    }

                    Op::LoadSlot(s) | Op::LoadSlotRoot(s) => {
                        let v = self.vm_load_slot(&f.slot_locals[s as usize]);
                        if matches!(op, Op::LoadSlotRoot(_)) && v.is_gc() {
                            self.gc_push_expression_root(v.clone());
                        }
                        stack.push(v);
                    }
                    Op::LoadSlotField(slot, ic) => {
                        let base = &f.slot_locals[slot as usize];
                        let val = vtry!(self.vm_frame_field(cp, ic, base));
                        if matches!(val, Value::Num(_))
                            && (cp.field_ics.read(ic as usize, |x| x.flags) & FIELD_IC_PLAIN_READ) != 0
                            && self.vm_is_plain_field_obj(&f.slot_locals[slot as usize])
                        {
                            try_quicken!(Op::LoadSlotFieldNumIC(slot, ic));
                        }
                        stack.push(val);
                    }
                    Op::LoadSlotFieldNumIC(slot, ic) => {
                        let base = &f.slot_locals[slot as usize];
                        if let Some(num) = self.vm_read_num_field_ic(cp, ic, base) {
                            stack.push(Value::Num(num));
                        } else {
                            deopt_op!(Op::LoadSlotField(slot, ic));
                            let base = &f.slot_locals[slot as usize];
                            stack.push(vtry!(self.vm_frame_field(cp, ic, base)));
                        }
                    }
                    Op::AddSlotField(slot, ic) => {
                        let base = &f.slot_locals[slot as usize];
                        let r = vtry!(self.vm_frame_field(cp, ic, base));
                        let top = stack.last_mut().unwrap();
                        if let (Value::Num(a), Value::Num(b)) = (&mut *top, &r) {
                            *a += *b;
                            if (cp.field_ics.read(ic as usize, |x| x.flags) & FIELD_IC_PLAIN_READ) != 0
                                && self.vm_is_plain_field_obj(&f.slot_locals[slot as usize])
                            {
                                try_quicken!(Op::AddSlotFieldNumIC(slot, ic));
                            }
                        } else {
                            let l = std::mem::replace(top, Value::Null);
                            *top = match (&l, &r) {
                                (Value::Text(a), Value::Text(b)) => Value::Text(Text::concat(a, b)),
                                _ => vtry!(self.binop(BinaryOp::Add, l, r)),
                            };
                        }
                    }
                    Op::AddSlotFieldNumIC(slot, ic) => {
                        let base = &f.slot_locals[slot as usize];
                        if let (Some(b), Some(Value::Num(a))) = (self.vm_read_num_field_ic(cp, ic, base), stack.last_mut()) {
                            *a += b;
                        } else {
                            deopt_op!(Op::AddSlotField(slot, ic));
                            let base = &f.slot_locals[slot as usize];
                            let r = vtry!(self.vm_frame_field(cp, ic, base));
                            let top = stack.last_mut().unwrap();
                            if let (Value::Num(a), Value::Num(b)) = (&mut *top, &r) {
                                *a += *b;
                            } else {
                                let l = std::mem::replace(top, Value::Null);
                                *top = match (&l, &r) {
                                    (Value::Text(a), Value::Text(b)) => Value::Text(Text::concat(a, b)),
                                    _ => vtry!(self.binop(BinaryOp::Add, l, r)),
                                };
                            }
                        }
                    }
                    Op::LoadSelfField(ic) => {
                        let value = if f.dead_catch().is_some() {
                            let base = self.read_frame_src(f);
                            vtry!(self.vm_get_field_ic(cp, ic, &base))
                        } else {
                            let val = vtry!(self.vm_frame_field(cp, ic, &f.src));
                            if matches!(val, Value::Num(_))
                                && (cp.field_ics.read(ic as usize, |x| x.flags) & FIELD_IC_PLAIN_READ) != 0
                                && self.vm_is_plain_field_obj(&f.src)
                            {
                                try_quicken!(Op::LoadSelfFieldNumIC(ic));
                            }
                            val
                        };
                        stack.push(value);
                    }
                    Op::LoadSelfFieldNumIC(ic) => {
                        if f.dead_catch().is_none() {
                            if let Some(num) = self.vm_read_num_field_ic(cp, ic, &f.src) {
                                stack.push(Value::Num(num));
                                break 'step Ok(false);
                            }
                        }
                        deopt_op!(Op::LoadSelfField(ic));
                        let value = if f.dead_catch().is_some() {
                            let base = self.read_frame_src(f);
                            vtry!(self.vm_get_field_ic(cp, ic, &base))
                        } else {
                            vtry!(self.vm_frame_field(cp, ic, &f.src))
                        };
                        stack.push(value);
                    }
                    Op::StoreSlot(s) | Op::InitSlot(s) => {
                        let v = stack.pop().unwrap();
                        self.write_slot(f, s as usize, v);
                    }
                    Op::RebindSlot(s) => {
                        let slot = s as usize;
                        let v = stack.pop().unwrap();
                        rebind_slot_declared(f, cp, slot);
                        self.write_slot(f, slot, v);
                    }
                    Op::StoreSlotKeep(s) => {
                        let v = stack.last().unwrap().clone();
                        self.write_slot(f, s as usize, v);
                    }
                    Op::IncrSlot(s, delta) | Op::IncrSlotPop(s, delta) => {
                        let slot = s as usize;
                        let step = if delta > 0 { 1.0 } else { -1.0 };
                        let keep = matches!(op, Op::IncrSlot(..));
                        if let Value::Num(n) = &mut f.slot_locals[slot] {
                            let old = *n;
                            *n += step;
                            let new_v = *n;
                            if slot < f.arg_params && f.args_used.get() {
                                self.sync_arg_item(f, slot, &f.slot_locals[slot]);
                            } else if !keep {
                                try_quicken!(Op::IncrSlotPopNum(s, delta));
                            }
                            if keep {
                                stack.push(Value::Num(if delta.abs() == 1 { new_v } else { old }));
                            }
                        } else {
                            let value = self.vm_load_slot(&f.slot_locals[slot]);
                            let place = Place::LocalSlot(s, cp.slot_syms[slot]);
                            let out = vtry!(self.unary(f, increment_op(delta), value, Some(place)));
                            if keep {
                                stack.push(out);
                            }
                        }
                    }
                    Op::IncrSlotPopNum(s, delta) => {
                        let slot = s as usize;
                        let step = if delta > 0 { 1.0 } else { -1.0 };
                        if let Value::Num(n) = &mut f.slot_locals[slot] {
                            if slot >= f.arg_params || !f.args_used.get() {
                                *n += step;
                                break 'step Ok(false);
                            }
                        }
                        deopt_op!(Op::IncrSlotPop(s, delta));
                        if let Value::Num(n) = &mut f.slot_locals[slot] {
                            *n += step;
                            if slot < f.arg_params && f.args_used.get() {
                                self.sync_arg_item(f, slot, &f.slot_locals[slot]);
                            }
                        } else {
                            let value = self.vm_load_slot(&f.slot_locals[slot]);
                            let place = Place::LocalSlot(s, cp.slot_syms[slot]);
                            vtry!(self.unary(f, increment_op(delta), value, Some(place)));
                        }
                    }
                    Op::SlotAddConst(s, k) => {
                        let slot = s as usize;
                        let rhs = k as f32;
                        match &mut f.slot_locals[slot] {
                            Value::Num(a) => {
                                *a += rhs;
                                if slot < f.arg_params && f.args_used.get() {
                                    self.sync_arg_item(f, slot, &f.slot_locals[slot]);
                                } else {
                                    try_quicken!(Op::SlotAddConstNum(s, k));
                                }
                            }
                            Value::Null => {
                                self.write_slot(f, slot, Value::Num(rhs));
                            }
                            Value::List(l) if !l.is_atom_view() && l.borrow_mut().try_push_plain(Value::Num(rhs)).is_ok() => {}
                            _ => {
                                let value = self.vm_load_slot(&f.slot_locals[slot]);
                                let place = Place::LocalSlot(s, cp.slot_syms[slot]);
                                vtry!(self.apply_compound_place(f, &place, AssignOp::AddAssign, value, Value::Num(rhs)));
                            }
                        }
                    }
                    Op::SlotAddConstNum(s, k) => {
                        let slot = s as usize;
                        let rhs = k as f32;
                        if let Value::Num(a) = &mut f.slot_locals[slot] {
                            if slot >= f.arg_params || !f.args_used.get() {
                                *a += rhs;
                                break 'step Ok(false);
                            }
                        }
                        deopt_op!(Op::SlotAddConst(s, k));
                        match &mut f.slot_locals[slot] {
                            Value::Num(a) => {
                                *a += rhs;
                                if slot < f.arg_params && f.args_used.get() {
                                    self.sync_arg_item(f, slot, &f.slot_locals[slot]);
                                }
                            }
                            Value::Null => {
                                self.write_slot(f, slot, Value::Num(rhs));
                            }
                            Value::List(l) if !l.is_atom_view() && l.borrow_mut().try_push_plain(Value::Num(rhs)).is_ok() => {}
                            _ => {
                                let value = self.vm_load_slot(&f.slot_locals[slot]);
                                let place = Place::LocalSlot(s, cp.slot_syms[slot]);
                                vtry!(self.apply_compound_place(f, &place, AssignOp::AddAssign, value, Value::Num(rhs)));
                            }
                        }
                    }
                    Op::SlotAddNum(s) | Op::SlotSubNum(s) => {
                        let slot = s as usize;
                        let rhs = stack.pop().unwrap();
                        let add = matches!(op, Op::SlotAddNum(_));
                        match (&mut f.slot_locals[slot], &rhs) {
                            (Value::Num(a), Value::Num(b)) => {
                                *a = if add { *a + *b } else { *a - *b };
                                if slot < f.arg_params && f.args_used.get() {
                                    self.sync_arg_item(f, slot, &f.slot_locals[slot]);
                                } else {
                                    try_quicken!(if add { Op::SlotAddNumFast(s) } else { Op::SlotSubNumFast(s) });
                                }
                            }
                            (Value::Num(_), Value::Null) => {}
                            (Value::Null, Value::Num(b)) => {
                                self.write_slot(f, slot, Value::Num(if add { *b } else { -*b }));
                            }
                            (Value::List(_), _) if add => {
                                if let Some(qop) = vtry!(self.vm_slot_add_list_slow(f, cp, s, rhs)) {
                                    try_quicken!(qop);
                                }
                            }
                            _ => {
                                let op = if add { AssignOp::AddAssign } else { AssignOp::SubAssign };
                                vtry!(self.vm_slot_compound_slow(f, cp, s, op, rhs));
                            }
                        }
                    }
                    Op::SlotListPush(s) => {
                        let slot = s as usize;
                        let n = stack.len();
                        if let Value::List(l) = &f.slot_locals[slot] {
                            let rhs_ref = &stack[n - 1];
                            if !matches!(rhs_ref, Value::List(_)) && !rhs_ref.is_gc() && !l.is_atom_view() {
                                let mut lm = l.borrow_mut();
                                if lm.is_plain() {
                                    // SAFETY: `stack[n - 1]` is moved out and `set_len(n - 1)` forgets the slot.
                                    let val = unsafe {
                                        let v = std::ptr::read(stack.as_ptr().add(n - 1));
                                        stack.set_len(n - 1);
                                        v
                                    };
                                    let _ = lm.try_push_plain(val);
                                    break 'step Ok(false);
                                }
                            }
                        }
                        deopt_op!(Op::SlotAddNum(s));
                        let rhs = stack.pop().unwrap();
                        vtry!(self.vm_slot_compound_slow(f, cp, s, AssignOp::AddAssign, rhs));
                    }
                    Op::SlotAddSlot(dst, src) => {
                        if let Some(qop) = vtry!(self.vm_slot_add_slot(f, cp, dst, src)) {
                            try_quicken!(qop);
                        }
                    }
                    Op::SlotAddSlotNum(dst, src) => {
                        let d = dst as usize;
                        let s = src as usize;
                        if let Value::Num(b) = f.slot_locals[s] {
                            if let Value::Num(a) = &mut f.slot_locals[d] {
                                if d >= f.arg_params || !f.args_used.get() {
                                    *a += b;
                                    break 'step Ok(false);
                                }
                            }
                        }
                        deopt_op!(Op::SlotAddSlot(dst, src));
                        let rhs = self.vm_load_slot(&f.slot_locals[s]);
                        vtry!(self.vm_slot_compound_slow(f, cp, dst, AssignOp::AddAssign, rhs));
                    }
                    Op::SlotListPushSlot(dst, src) => {
                        let d = dst as usize;
                        let s = src as usize;
                        if d != s {
                            let val_opt = match &f.slot_locals[s] {
                                Value::Num(n) => Some(Value::Num(*n)),
                                Value::Null => Some(Value::Null),
                                Value::Path(p) => Some(Value::Path(*p)),
                                Value::Text(t) => Some(Value::Text(t.clone())),
                                _ => None,
                            };
                            if let (Some(val), Value::List(l)) = (val_opt, &f.slot_locals[d]) {
                                if !l.is_atom_view() && l.borrow_mut().try_push_plain(val).is_ok() {
                                    break 'step Ok(false);
                                }
                            }
                        }
                        deopt_op!(Op::SlotAddSlot(dst, src));
                        let rhs = self.vm_load_slot(&f.slot_locals[s]);
                        vtry!(self.vm_slot_compound_slow(f, cp, dst, AssignOp::AddAssign, rhs));
                    }
                    Op::SlotAddNumFast(s) | Op::SlotSubNumFast(s) => {
                        let slot = s as usize;
                        let add = matches!(op, Op::SlotAddNumFast(_));
                        let n = stack.len();
                        if let (Value::Num(a), Value::Num(b)) = (&mut f.slot_locals[slot], &stack[n - 1]) {
                            if slot >= f.arg_params || !f.args_used.get() {
                                *a = if add { *a + *b } else { *a - *b };
                                // SAFETY: `stack[n - 1]` is `Value::Num` (no Drop work).
                                unsafe { stack.set_len(n - 1); }
                                break 'step Ok(false);
                            }
                        }
                        deopt_op!(if add { Op::SlotAddNum(s) } else { Op::SlotSubNum(s) });
                        let rhs = stack.pop().unwrap();
                        match (&mut f.slot_locals[slot], &rhs) {
                            (Value::Num(a), Value::Num(b)) => {
                                *a = if add { *a + *b } else { *a - *b };
                                if slot < f.arg_params && f.args_used.get() {
                                    self.sync_arg_item(f, slot, &f.slot_locals[slot]);
                                }
                            }
                            (Value::Num(_), Value::Null) => {}
                            (Value::Null, Value::Num(b)) => {
                                self.write_slot(f, slot, Value::Num(if add { *b } else { -*b }));
                            }
                            _ => {
                                let value = self.vm_load_slot(&f.slot_locals[slot]);
                                let place = Place::LocalSlot(s, cp.slot_syms[slot]);
                                let aop = if add { AssignOp::AddAssign } else { AssignOp::SubAssign };
                                vtry!(self.apply_compound_place(f, &place, aop, value, rhs));
                            }
                        }
                    }
                    Op::SlotCompound(packed) => {
                        let (slot, aop) = unpack_slot_op(packed);
                        let rhs = stack.pop().unwrap();
                        let cur = self.live(f.slot_locals[slot].clone());
                        let place = Place::LocalSlot(slot as u16, cp.slot_syms[slot]);
                        let out = vtry!(self.apply_compound_place(f, &place, aop, cur, rhs));
                        stack.push(out);
                    }
                    Op::GlobalCompound(packed) => {
                        let (si, aop) = unpack_slot_op(packed);
                        let (sym, _) = cp.syms[si];
                        let rhs = stack.pop().unwrap();
                        let cur = vtry!(self.get_global_sym(sym)).unwrap_or(Value::Null);
                        let out = vtry!(self.apply_compound_place(f, &Place::Global(sym), aop, cur, rhs));
                        stack.push(out);
                    }
                    Op::IdentCompound(packed) => {
                        let (si, aop) = unpack_slot_op(packed);
                        let (sym, _) = cp.syms[si];
                        let rhs = stack.pop().unwrap();
                        let place = vtry!(self.ident_place_sym(f, sym));
                        let cur = vtry!(self.read(f, &place));
                        let out = vtry!(self.apply_compound_place(f, &place, aop, cur, rhs));
                        stack.push(out);
                    }
                    Op::FieldCompound(packed) => {
                        let (ic_idx, aop) = unpack_slot_op(packed);
                        let base = stack.pop().unwrap();
                        let rhs = stack.pop().unwrap();
                        let (sym, flags) = cp.field_ics.read(ic_idx, |ic| (ic.sym, ic.flags));
                        if (flags & FIELD_IC_PURE_DATA) != 0 {
                            if let (Value::Ref(id), Value::Num(b)) = (&base, &rhs) {
                                if let Some(val) = self.vm_try_pure_num_field_update(cp, ic_idx, *id, *b, Some(aop)) {
                                    try_quicken!(Op::FieldCompoundNumIC(packed));
                                    stack.push(Value::Num(val));
                                    break 'step Ok(false);
                                }
                            }
                        } else if (flags & (FIELD_IC_PLAIN_WRITE | FIELD_IC_NOT_CONST | FIELD_IC_CONVERTS))
                            == (FIELD_IC_PLAIN_WRITE | FIELD_IC_NOT_CONST)
                            && matches!(aop, AssignOp::AddAssign | AssignOp::SubAssign | AssignOp::MulAssign)
                            && !crate::interp::trace_write_active()
                        {
                            if let (Value::Ref(id), Value::Num(b)) = (&base, &rhs) {
                                let id = *id;
                                let b = *b;
                                let is_light = crate::interp::VarStore::is_light_sym(sym);
                                let type_flags_slice = &self.type_flags;
                                let obj_opt = {
                                    let o = self.objs.get_mut(id.0 as usize);
                                    #[cfg(test)]
                                    let o = o.or_else(|| self.test_high_objs.get_mut(&id).map(|x| x.as_mut()));
                                    o
                                };
                                let mut fast_out: Option<(f32, Kind)> = None;
                                if let Some(obj) = obj_opt {
                                    let kind = obj.kind;
                                    let plain_obj = kind.is_atom()
                                        || (kind == Kind::Datum
                                            && (type_flags_slice.get(obj.ty.index()).copied().unwrap_or(0)
                                                & PLAIN_DATUM_DISALLOWED_FLAGS)
                                                == 0);
                                    if plain_obj {
                                        let next = obj.vars.try_update_own_num(sym, !is_light, |a| match aop {
                                            AssignOp::AddAssign => a + b,
                                            AssignOp::SubAssign => a - b,
                                            _ => a * b,
                                        });
                                        if let Some(val) = next {
                                            fast_out = Some((val, kind));
                                        }
                                    }
                                }
                                if let Some((val, kind)) = fast_out {
                                    if vm_stats_enabled() { self.vm_stats.field_ic_hits += 1; }
                                    if is_light && kind.is_atom() {
                                        if let Some(pos) = self.coords(id) {
                                            self.grid.bump_chunk_light_rev(pos);
                                        }
                                    }
                                    if crate::interp::VarStore::is_visual_sym(sym) {
                                        self.mark_replay_dirty(id);
                                    }
                                    if kind.is_movable()
                                        && matches!(sym, sym::PIXEL_X | sym::PIXEL_Y | sym::PIXEL_W | sym::PIXEL_Z)
                                        && !self.ext.oversized_entries.is_empty()
                                        && self.ext.oversized_entries.contains_key(&id)
                                    {
                                        self.sync_oversized_transform(id);
                                    }
                                    stack.push(Value::Num(val));
                                    break 'step Ok(false);
                                }
                            }
                        }
                        let cur = vtry!(self.vm_get_field_ic(cp, ic_idx as u32, &base));
                        let place = Place::Var(base, sym);
                        let out = vtry!(self.apply_compound_place(f, &place, aop, cur, rhs));
                        stack.push(out);
                    }
                    Op::FieldCompoundNumIC(packed) => {
                        let (ic_idx, aop) = unpack_slot_op(packed);
                        let n = stack.len();
                        if let (Value::Num(b), Value::Ref(id)) = (&stack[n - 2], &stack[n - 1]) {
                            let (id, b) = (*id, *b);
                            if let Some(val) = self.vm_try_pure_num_field_update(cp, ic_idx, id, b, Some(aop)) {
                                // SAFETY: both `stack[n - 2]` (`Num`) and `stack[n - 1]` (`Ref`) are Copy/no-Drop.
                                unsafe {
                                    std::ptr::write(stack.as_mut_ptr().add(n - 2), Value::Num(val));
                                    stack.set_len(n - 1);
                                }
                                break 'step Ok(false);
                            }
                        }
                        deopt_op!(Op::FieldCompound(packed));
                        let base = stack.pop().unwrap();
                        let rhs = stack.pop().unwrap();
                        let sym = cp.field_ics.read(ic_idx, |ic| ic.sym);
                        let cur = vtry!(self.vm_get_field_ic(cp, ic_idx as u32, &base));
                        let place = Place::Var(base, sym);
                        let out = vtry!(self.apply_compound_place(f, &place, aop, cur, rhs));
                        stack.push(out);
                    }
                    Op::SelfFieldCompound(ic16, aop) | Op::SelfFieldCompoundPop(ic16, aop) => {
                        let ic_idx = ic16 as usize;
                        let discard = matches!(op, Op::SelfFieldCompoundPop(..));
                        let rhs = stack.pop().unwrap();
                        if f.dead_catch().is_none() {
                            if let (Value::Ref(id), Value::Num(b)) = (&f.src, &rhs) {
                                if let Some(val) = self.vm_try_pure_num_field_update(cp, ic_idx, *id, *b, Some(aop)) {
                                    if discard {
                                        try_quicken!(Op::SelfFieldCompoundPopNumIC(ic16, aop));
                                    } else {
                                        stack.push(Value::Num(val));
                                    }
                                    break 'step Ok(false);
                                }
                            }
                        }
                        let sym = cp.field_ics.read(ic_idx, |ic| ic.sym);
                        let base = self.read_frame_src(f);
                        let cur = vtry!(self.vm_get_field_ic(cp, ic_idx as u32, &base));
                        let place = Place::Var(base, sym);
                        let out = vtry!(self.apply_compound_place(f, &place, aop, cur, rhs));
                        if !discard {
                            stack.push(out);
                        }
                    }
                    Op::SelfFieldCompoundPopNumIC(ic16, aop) => {
                        let ic_idx = ic16 as usize;
                        let n = stack.len();
                        if f.dead_catch().is_none() {
                            if let (Value::Ref(id), Value::Num(b)) = (&f.src, &stack[n - 1]) {
                                let (id, b) = (*id, *b);
                                if self.vm_try_pure_num_field_update(cp, ic_idx, id, b, Some(aop)).is_some() {
                                    // SAFETY: `stack[n - 1]` is `Value::Num` (no Drop work).
                                    unsafe { stack.set_len(n - 1); }
                                    break 'step Ok(false);
                                }
                            }
                        }
                        deopt_op!(Op::SelfFieldCompoundPop(ic16, aop));
                        let rhs = stack.pop().unwrap();
                        let sym = cp.field_ics.read(ic_idx, |ic| ic.sym);
                        let base = self.read_frame_src(f);
                        let cur = vtry!(self.vm_get_field_ic(cp, ic_idx as u32, &base));
                        let place = Place::Var(base, sym);
                        vtry!(self.apply_compound_place(f, &place, aop, cur, rhs));
                    }
                    Op::IndexCompound(op_byte) => {
                        let aop = unpack_assign_op(op_byte);
                        let idx = stack.pop().unwrap();
                        let base = stack.pop().unwrap();
                        let rhs = stack.pop().unwrap();
                        if let (Value::List(l), Value::Num(r)) = (&base, &rhs) {
                            let r = *r;
                            let can_arith = match aop {
                                AssignOp::AddAssign | AssignOp::SubAssign | AssignOp::MulAssign => true,
                                AssignOp::DivAssign => r != 0.0,
                                _ => false,
                            };
                            if can_arith {
                                let apply = |cur: f32| match aop {
                                    AssignOp::AddAssign => cur + r,
                                    AssignOp::SubAssign => cur - r,
                                    AssignOp::MulAssign => cur * r,
                                    AssignOp::DivAssign => cur / r,
                                    _ => unreachable!(),
                                };
                                let updated = match &idx {
                                    Value::Num(n) => {
                                        let n = *n;
                                        let mut b = l.borrow_mut();
                                        if b.is_plain() {
                                            let i = n as usize;
                                            if b.assoc.is_empty()
                                                && n >= 1.0
                                                && i <= b.items.len()
                                                && matches!(b.items[i - 1], Value::Num(_))
                                            {
                                                if let Value::Num(cur) = &mut b.items[i - 1] {
                                                    let next = apply(*cur);
                                                    *cur = next;
                                                    Some(next)
                                                } else {
                                                    None
                                                }
                                            } else {
                                                None
                                            }
                                        } else if b.is_clean_alist(self.obj_del_epoch) {
                                            b.try_update_assoc_num(&idx, apply)
                                        } else {
                                            None
                                        }
                                    }
                                    Value::Text(_) | Value::Ref(_) | Value::Path(_) => {
                                        let mut b = l.borrow_mut();
                                        if b.is_plain() || b.is_clean_alist(self.obj_del_epoch) {
                                            b.try_update_assoc_num(&idx, apply)
                                        } else {
                                            None
                                        }
                                    }
                                    _ => {
                                        let mut b = l.borrow_mut();
                                        if b.is_clean_alist(self.obj_del_epoch) {
                                            b.try_update_assoc_num(&idx, apply)
                                        } else {
                                            None
                                        }
                                    }
                                };
                                if let Some(next) = updated {
                                    stack.push(Value::Num(next));
                                    break 'step Ok(false);
                                }
                            }
                        }
                        let place = match base {
                            Value::List(l) => Place::ListIdx(l, idx),
                            other @ Value::Ref(_)
                                if self.savefile_id(&other).is_some()
                                    || self.overload(&other, "operator[]")
                                    || self.overload(&other, "operator[]=") =>
                            {
                                Place::OverloadIdx(other, idx)
                            }
                            _ => vtry!(err("cannot write to indexed value in this type of list")),
                        };
                        let _idx_roots = match &place {
                            Place::OverloadIdx(_, key) if key.is_gc() => {
                                let roots = crate::gc::TemporaryRoots::new(self);
                                self.gc_push_expression_root(key.clone());
                                Some(roots)
                            }
                            _ => None,
                        };
                        let cur = vtry!(self.read(f, &place));
                        let out = vtry!(self.apply_compound_place(f, &place, aop, cur, rhs));
                        drop(_idx_roots);
                        stack.push(out);
                    }

                    Op::PlaceSlot(s) => {
                        lease.get().places.push(Place::LocalSlot(s, cp.slot_syms[s as usize]));
                    }
                    Op::PlaceIdent(idx) => {
                        let extra = lease.get();
                        extra.places.push(vtry!(self.ident_place_sym(f, cp.syms[idx as usize].0)));
                    }
                    Op::PlaceGlobal(idx) => lease.get().places.push(Place::Global(cp.syms[idx as usize].0)),
                    Op::PlaceField(idx) => {
                        let extra = lease.get();
                        let base = stack.pop().unwrap();
                        let field = cp.syms[idx as usize].0;
                        if base.is_gc() { self.gc_push_expression_root(base.clone()); }
                        extra.places.push(match base {
                            Value::List(l) if field == sym::LEN => Place::ListLen(l),
                            base => Place::Var(base, field),
                        });
                    }
                    Op::PlaceStaticField(idx) => {
                        let extra = lease.get();
                        let base = stack.pop().unwrap();
                        let (sym, name) = cp.syms[idx as usize];
                        let Some(t) = self.type_of_value(&base) else {
                            break 'step err("::assignment on a non-type");
                        };
                        match self.static_owner_sym(t, sym) {
                            Some(owner) => extra.places.push(Place::Static(owner, sym)),
                            None => break 'step err(format!("{}::{name} is not a static var", self.type_path(t))),
                        }
                    }
                    Op::ReadMember(id, ic) => {
                        let (sym, name) = cp.syms[id as usize];
                        let field = cp.field_ics.read(ic as usize, |ic| ic.sym);
                        let base = vtry!(self.ident_read_sym(f, sym, name));
                        let value = if let Some(owner) = self.vm_member_owner(f, name, field) {
                            vtry!(self.get_static_sym(owner, field))
                        } else {
                            vtry!(self.vm_get_field_ic(cp, ic, &base))
                        };
                        stack.push(value);
                    }
                    Op::ReadMemberSafe(spec_idx, null_pc) => {
                        let spec = &cp.member_safes[spec_idx as usize];
                        let ic = spec.field_ic_or_sym;
                        let field = cp.field_ics.read(ic as usize, |ic| ic.sym);
                        if let Some(owner) = self.vm_member_owner(f, spec.base_name, field) {
                            stack.push(vtry!(self.get_static_sym(owner, field)));
                        } else {
                            let base = vtry!(self.ident_read_sym(f, spec.base_sym, spec.base_name));
                            if matches!(base, Value::Null) {
                                stack.push(Value::Null);
                                pc = null_pc as usize;
                            } else {
                                stack.push(vtry!(self.vm_get_field_ic(cp, ic, &base)));
                            }
                        }
                    }
                    Op::PlaceMember(id, field) => {
                        let extra = lease.get();
                        let (sym, name) = cp.syms[id as usize];
                        let field = cp.syms[field as usize].0;
                        if let Some(owner) = self.vm_member_owner(f, name, field) {
                            extra.places.push(Place::Static(owner, field));
                        } else {
                            let base = vtry!(self.ident_read_sym(f, sym, name));
                            if base.is_gc() { self.gc_push_expression_root(base.clone()); }
                            extra.places.push(match base {
                                Value::List(l) if field == sym::LEN => Place::ListLen(l),
                                base => Place::Var(base, field),
                            });
                        }
                    }
                    Op::PlaceMemberSafe(spec_idx, null_pc) => {
                        let extra = lease.get();
                        let spec = &cp.member_safes[spec_idx as usize];
                        let field = cp.syms[spec.field_ic_or_sym as usize].0;
                        if let Some(owner) = self.vm_member_owner(f, spec.base_name, field) {
                            extra.places.push(Place::Static(owner, field));
                        } else {
                            let base = vtry!(self.ident_read_sym(f, spec.base_sym, spec.base_name));
                            if matches!(base, Value::Null) {
                                stack.push(Value::Null);
                                pc = null_pc as usize;
                            } else {
                                if base.is_gc() { self.gc_push_expression_root(base.clone()); }
                                extra.places.push(match base {
                                    Value::List(l) if field == sym::LEN => Place::ListLen(l),
                                    base => Place::Var(base, field),
                                });
                            }
                        }
                    }
                    Op::ProcRef(idx) => {
                        let (sym, name) = cp.syms[idx as usize];
                        let base = stack.pop().unwrap();
                        stack.push(vtry!(self.proc_reference(&base, sym, name)));
                    }
                    Op::ApplyPlace(op) => {
                        let extra = lease.get();
                        let place = extra.places.pop().unwrap();
                        let rhs = stack.pop().unwrap();
                        let cur = vtry!(self.read(f, &place));
                        stack.push(vtry!(self.apply_compound_place(f, &place, op, cur, rhs)));
                    }
                    Op::Swap => {
                        let n = stack.len();
                        stack.swap(n - 1, n - 2);
                    }
                    Op::AddressPlace => {
                        let extra = lease.get();
                        let place = extra.places.pop().unwrap();
                        let value = vtry!(self.read(f, &place));
                        stack.push(vtry!(self.unary(f, UnaryOp::Reference, value, Some(place))));
                    }
                    Op::PrepareVarsPlace => {
                        let base = stack.last_mut().unwrap();
                        if !matches!(base, Value::Ref(_) | Value::Global) {
                            *base = vtry!(self.get_var_sym(base, sym::VARS));
                        }
                    }
                    Op::VarsPlace => {
                        let extra = lease.get();
                        let key = stack.pop().unwrap();
                        let base = stack.pop().unwrap();
                        let field = match (&base, &key) {
                            (Value::Ref(_) | Value::Global, Value::Text(name)) => Some(self.intern(name.as_str())),
                            _ => None,
                        };
                        if let Some(field) = field.filter(|&s| s != sym::VARS || !matches!(base, Value::Global)) {
                            extra.places.push(Place::Var(base, field));
                        } else {
                            let container = match base {
                                Value::Ref(_) | Value::Global => vtry!(self.get_var_sym(&base, sym::VARS)),
                                other => other,
                            };
                            let Value::List(list) = container else {
                                break 'step err(format!("cannot index {}", container.type_name()));
                            };
                            if key.is_gc() { self.gc_push_expression_root(key.clone()); }
                            extra.places.push(Place::ListIdx(list, key));
                        }
                    }
                    Op::SrcVarsPlace => {
                        let extra = lease.get();
                        let key = stack.pop().unwrap();
                        if !f.has_local(sym::VARS)
                            && !f.has_static(sym::VARS)
                            && matches!(f.src, Value::Ref(_))
                        {
                            let src = f.src.clone();
                            if let Value::Text(name) = &key {
                                let field = self.intern(name.as_str());
                                extra.places.push(Place::Var(src, field));
                            } else {
                                let vars = vtry!(self.get_var_sym(&src, sym::VARS));
                                let Value::List(list) = vars else {
                                    break 'step err(format!("cannot index {}", vars.type_name()));
                                };
                                if key.is_gc() { self.gc_push_expression_root(key.clone()); }
                                extra.places.push(Place::ListIdx(list, key));
                            }
                        } else {
                            let base = vtry!(self.ident_read_sym(f, sym::VARS, "vars"));
                            if key.is_gc() { self.gc_push_expression_root(key.clone()); }
                            extra.places.push(match base {
                                Value::List(list) => Place::ListIdx(list, key),
                                base if self.takes_index(&base) => Place::OverloadIdx(base, key),
                                _ => break 'step err("cannot write to indexed value in this type of list"),
                            });
                        }
                    }
                    Op::IsSavedPlace => {
                        let extra = lease.get();
                        stack.push(Value::bool(self.saved_place(&extra.places.pop().unwrap())));
                    }
                    Op::PlaceDeref => match stack.pop().unwrap() {
                        Value::Pointer(target) => {
                            self.gc_push_expression_root(Value::Pointer(target.clone()));
                            lease.get().places.push(Place::Deref(target));
                        }
                        value => break 'step err(format!("cannot dereference {}", value.type_name())),
                    },
                    Op::ImpliedType(ty) => {
                        let extra = lease.get();
                        extra.implied_types.push(f.implied);
                        f.implied = (ty != dm::objtree::NodeIndex::end()).then_some(ty);
                    }
                    Op::ImpliedForLhs(i) => {
                        let extra = lease.get();
                        extra.implied_types.push(f.implied);
                        f.implied = self.expr_decl_type(f, cp.exprs[i as usize]);
                    }
                    Op::ImpliedForPlace => {
                        let extra = lease.get();
                        extra.implied_types.push(f.implied);
                        f.implied = self.vm_place_type(f, extra.places.last().unwrap());
                    }
                    Op::RestoreImplied => f.implied = lease.get().implied_types.pop().unwrap(),
                    Op::LoadImplied(required) => {
                        let value = match f.implied {
                            Some(ty) => Value::Path(ty),
                            None if required => break 'step err("new() without a known type"),
                            None => Value::Null,
                        };
                        stack.push(value);
                    }
                    Op::PlaceIndex => {
                        let extra = lease.get();
                        let key = stack.pop().unwrap();
                        let base = stack.pop().unwrap();
                        if key.is_gc() { self.gc_push_expression_root(key.clone()); }
                        extra.places.push(match base {
                            Value::List(list) => Place::ListIdx(list, key),
                            base if self.takes_index(&base) => Place::OverloadIdx(base, key),
                            _ => break 'step err("cannot write to indexed value in this type of list"),
                        });
                    }
                    Op::PlaceAnd(target) | Op::PlaceOr(target) => {
                        let extra = lease.get();
                        let value = vtry!(self.read(f, extra.places.last().unwrap()));
                        if value.truthy() == matches!(op, Op::PlaceOr(_)) {
                            extra.places.pop();
                            stack.push(value);
                            pc = target as usize;
                        }
                    }
                    Op::WritePlace => {
                        let extra = lease.get();
                        let place = extra.places.pop().unwrap();
                        let is_del_direct = pc + 1 < code_len
                            && matches!(unsafe { *code_ptr.add(pc) }, Op::Pop)
                            && matches!(unsafe { *code_ptr.add(pc + 1) }, Op::Del)
                            && op_pc > 0
                            && !matches!(
                                unsafe { *code_ptr.add(op_pc - 1) },
                                Op::PlaceIndex | Op::VarsPlace | Op::SrcVarsPlace
                            );
                        if is_del_direct {
                            vtry!(self.clear_del_place(f, &place));
                        } else {
                            vtry!(self.write(f, &place, stack.last().unwrap().clone()));
                        }
                    }
                    Op::IncrPlace(delta) => {
                        let extra = lease.get();
                        let place = extra.places.pop().unwrap();
                        let value = vtry!(self.read(f, &place));
                        stack.push(vtry!(self.unary(f, increment_op(delta), value, Some(place))));
                    }
                    Op::IncrIndex(delta) => {
                        let key = stack.pop().unwrap();
                        let base = stack.pop().unwrap();
                        let _key_roots = if key.is_gc() && !matches!(base, Value::List(_)) && self.takes_index(&base) {
                            let roots = crate::gc::TemporaryRoots::new(self);
                            self.gc_push_expression_root(key.clone());
                            Some(roots)
                        } else {
                            None
                        };
                        let value = vtry!(self.index_value(&base, &key));
                        let place = match base {
                            Value::List(list) => Some(Place::ListIdx(list, key)),
                            obj if self.takes_index(&obj) => Some(Place::OverloadIdx(obj, key)),
                            _ => None,
                        };
                        let out = vtry!(self.unary(f, increment_op(delta), value, place));
                        drop(_key_roots);
                        stack.push(out);
                    }

                    Op::BindProcStatic(idx) => {
                        let spec = &cp.static_vars[idx as usize];
                        vtry!(self.bind_frame_static(f, spec.sym, spec.key, spec.var_stmt));
                    }
                    Op::LoadProcStatic(idx) => {
                        let spec = &cp.static_vars[idx as usize];
                        let val = vtry!(self.get_proc_static(f, spec.key, spec.var_stmt));
                        stack.push(self.live(val));
                    }
                    Op::StoreProcStatic(idx) => {
                        let spec = &cp.static_vars[idx as usize];
                        let val = stack.pop().unwrap();
                        self.set_proc_static(spec.key, val);
                    }
                    Op::StoreProcStaticKeep(idx) => {
                        let spec = &cp.static_vars[idx as usize];
                        let val = stack.last().unwrap().clone();
                        self.set_proc_static(spec.key, val);
                    }

                    Op::LoadSrc => stack.push(self.read_frame_src(f)),
                    Op::LoadUsr => stack.push(self.live(f.usr.clone())),
                    Op::LoadWorld => stack.push(Value::Ref(self.world)),
                    Op::LoadGlobalObj => stack.push(Value::Global),
                    Op::LoadArgs => {
                        let v = vtry!(self.read(f, &Place::Special(Special::Args)));
                        stack.push(v);
                    }
                    Op::LoadDot => stack.push(self.live(f.dot.clone())),
                    Op::StoreDot => {
                        let v = stack.last().unwrap().clone();
                        self.gc_retain(&v);
                        let old = std::mem::replace(&mut f.dot, v);
                        self.gc_release(&old);
                    }
                    Op::StoreDotPop => {
                        let v = stack.pop().unwrap();
                        self.gc_retain(&v);
                        let old = std::mem::replace(&mut f.dot, v);
                        self.gc_release(&old);
                    }
                    Op::LoadCallee => {
                        let v = vtry!(self.read(f, &Place::Special(Special::Callee)));
                        stack.push(v);
                    }
                    Op::LoadCaller => {
                        let v = vtry!(self.read(f, &Place::Special(Special::Caller)));
                        stack.push(v);
                    }
                    Op::StoreSrc => {
                        let v = stack.last().unwrap().clone();
                        vtry!(self.write(f, &Place::Special(Special::Src), v));
                    }
                    Op::StoreSrcPop => {
                        let v = stack.pop().unwrap();
                        vtry!(self.write(f, &Place::Special(Special::Src), v));
                    }
                    Op::StoreUsr => {
                        let v = stack.last().unwrap().clone();
                        vtry!(self.write(f, &Place::Special(Special::Usr), v));
                    }
                    Op::StoreUsrPop => {
                        let v = stack.pop().unwrap();
                        vtry!(self.write(f, &Place::Special(Special::Usr), v));
                    }

                    Op::LoadInstanceVar(si) => {
                        let (sym, name) = cp.syms[si as usize];
                        let direct = match f.src {
                            Value::Ref(id) if !f.has_locals() && !f.has_statics() => self.obj(id).and_then(|o| {
                                (o.kind != Kind::World && !self.has_type_flag(o.ty, tflags::PIXLOC | tflags::SAVEFILE | tflags::VECTOR))
                                    .then(|| o.vars.get_sym(sym)).flatten()
                            }),
                            _ => None,
                        };
                        let value = match direct {
                            Some(v) if !v.is_gc() && !matches!(v, Value::LazyEmptyList) => v.clone(),
                            Some(v) if !matches!(v, Value::LazyEmptyList) => self.live(v.clone()),
                            _ => vtry!(self.ident_read_sym(f, sym, name)),
                        };
                        stack.push(value);
                    }
                    Op::LoadIdent(si) => {
                        let (sym, name) = cp.syms[si as usize];
                        let v = vtry!(self.ident_read_sym(f, sym, name));
                        stack.push(v);
                    }
                    Op::StoreIdent(si) => {
                        let (sym, _) = cp.syms[si as usize];
                        let v = stack.pop().unwrap();
                        let p = vtry!(self.ident_place_sym(f, sym));
                        vtry!(self.write(f, &p, v));
                    }
                    Op::StoreIdentKeep(si) => {
                        let (sym, _) = cp.syms[si as usize];
                        let v = stack.last().unwrap().clone();
                        let p = vtry!(self.ident_place_sym(f, sym));
                        vtry!(self.write(f, &p, v));
                    }
                    Op::LoadGlobal(si) => {
                        let (sym, _) = cp.syms[si as usize];
                        stack.push(vtry!(self.get_global_sym(sym)).unwrap_or(Value::Null));
                    }
                    Op::StoreGlobal(si) => {
                        let (sym, _) = cp.syms[si as usize];
                        let v = stack.pop().unwrap();
                        vtry!(self.write(f, &Place::Global(sym), v));
                    }
                    Op::StoreGlobalKeep(si) => {
                        let (sym, _) = cp.syms[si as usize];
                        let v = stack.last().unwrap().clone();
                        vtry!(self.write(f, &Place::Global(sym), v));
                    }
                    Op::LoadTypeStatic(idx) => {
                        let sp = &cp.static_members[idx as usize];
                        let val = if sp.from_base_expr {
                            let base = stack.pop().unwrap();
                            vtry!(self.eval_static_field(sp.owner, &base, sp.sym, sp.name))
                        } else {
                            match sp.owner {
                                Some(o) => vtry!(self.get_static_sym(o, sp.sym)),
                                None => Value::Null,
                            }
                        };
                        stack.push(val);
                    }
                    Op::Pop => {
                        stack.pop();
                    }
                    Op::KeepExprRoot => {
                        if let Some(v) = stack.last() {
                            if v.is_gc() {
                                self.gc_push_expression_root(v.clone());
                            }
                        }
                    }
                    Op::KeepRoot => {
                        if let Some(v) = stack.last() {
                            if v.is_gc() {
                                self.gc_push_root(v.clone());
                            }
                        }
                    }
                    Op::PushInterpScope => {
                        let extra = lease.get();
                        extra.interp_marks.push(self.gc_root_lens(task));
                    }

                    Op::GetField(ic_idx) | Op::GetFieldRoot(ic_idx) => {
                        let base = stack.pop().unwrap();
                        let val = vtry!(self.vm_get_field_ic(cp, ic_idx, &base));
                        if matches!(op, Op::GetField(_))
                            && matches!(val, Value::Num(_))
                            && (cp.field_ics.read(ic_idx as usize, |x| x.flags) & FIELD_IC_PLAIN_READ) != 0
                            && self.vm_is_plain_field_obj(&base)
                        {
                            try_quicken!(Op::GetFieldNumIC(ic_idx));
                        } else if matches!(op, Op::GetFieldRoot(_)) && val.is_gc() {
                            self.gc_push_expression_root(val.clone());
                        }
                        stack.push(val);
                    }
                    Op::GetFieldNumIC(ic_idx) => {
                        let n = stack.len();
                        if let Some(num) = self.vm_read_num_field_ic(cp, ic_idx, &stack[n - 1]) {
                            // SAFETY: `stack[n - 1]` is `Value::Ref(ObjId)` (no Drop work).
                            unsafe { std::ptr::write(stack.as_mut_ptr().add(n - 1), Value::Num(num)); }
                        } else {
                            deopt_op!(Op::GetField(ic_idx));
                            let base = stack.pop().unwrap();
                            let val = vtry!(self.vm_get_field_ic(cp, ic_idx, &base));
                            stack.push(val);
                        }
                    }
                    Op::StoreSelfField(ic) => {
                        let val = stack.pop().unwrap();
                        if f.dead_catch().is_none() {
                            if let (Value::Ref(id), Value::Num(b)) = (&f.src, &val) {
                                if self.vm_try_pure_num_field_update(cp, ic as usize, *id, *b, None).is_some() {
                                    try_quicken!(Op::StoreSelfFieldNumIC(ic));
                                    break 'step Ok(false);
                                }
                            }
                        }
                        let base = self.read_frame_src(f);
                        vtry!(self.vm_set_field_ic(cp, ic, base, val));
                    }
                    Op::StoreSelfFieldNumIC(ic) => {
                        let n = stack.len();
                        if f.dead_catch().is_none() {
                            if let (Value::Ref(id), Value::Num(b)) = (&f.src, &stack[n - 1]) {
                                let (id, b) = (*id, *b);
                                if self.vm_try_pure_num_field_update(cp, ic as usize, id, b, None).is_some() {
                                    // SAFETY: `stack[n - 1]` is `Value::Num` (no Drop work).
                                    unsafe { stack.set_len(n - 1); }
                                    break 'step Ok(false);
                                }
                            }
                        }
                        deopt_op!(Op::StoreSelfField(ic));
                        let base = self.read_frame_src(f);
                        vtry!(self.vm_set_field_ic(cp, ic, base, stack.pop().unwrap()));
                    }
                    Op::SlotJumpIfFalse(slot, target) => {
                        let v = &f.slot_locals[slot as usize];
                        let truth = match v {
                            Value::Null | Value::DeletedSrc(_) => false,
                            Value::Num(n) => *n != 0.0,
                            Value::Ref(id) => self.obj(*id).is_some(),
                            Value::List(_) => self.live(v.clone()).truthy(),
                            other => other.truthy(),
                        };
                        if !truth { pc = target as usize; }
                    }
                    Op::SetField(ic_idx) => {
                        let base = stack.pop().unwrap();
                        let val = stack.last().unwrap().clone();
                        vtry!(self.vm_set_field_ic(cp, ic_idx, base, val));
                    }
                    Op::SetFieldPop(ic_idx) => {
                        let base = stack.pop().unwrap();
                        let val = stack.pop().unwrap();
                        if let (Value::Ref(id), Value::Num(b)) = (&base, &val) {
                            if self.vm_try_pure_num_field_update(cp, ic_idx as usize, *id, *b, None).is_some() {
                                try_quicken!(Op::SetFieldPopNumIC(ic_idx));
                                break 'step Ok(false);
                            }
                        }
                        vtry!(self.vm_set_field_ic(cp, ic_idx, base, val));
                    }
                    Op::SetFieldPopNumIC(ic_idx) => {
                        let n = stack.len();
                        if let (Value::Num(b), Value::Ref(id)) = (&stack[n - 2], &stack[n - 1]) {
                            let (id, b) = (*id, *b);
                            if self.vm_try_pure_num_field_update(cp, ic_idx as usize, id, b, None).is_some() {
                                // SAFETY: both `stack[n - 2]` (`Num`) and `stack[n - 1]` (`Ref`) have no Drop work.
                                unsafe { stack.set_len(n - 2); }
                                break 'step Ok(false);
                            }
                        }
                        deopt_op!(Op::SetFieldPop(ic_idx));
                        let base = stack.pop().unwrap();
                        let val = stack.pop().unwrap();
                        vtry!(self.vm_set_field_ic(cp, ic_idx, base, val));
                    }
                    Op::GetIndex => {
                        let idx = stack.pop().unwrap();
                        let base = stack.pop().unwrap();
                        let fast = match (&base, &idx) {
                            (Value::List(l), Value::Num(n)) => {
                                let b = l.borrow();
                                if b.is_plain() {
                                    let i = *n as usize;
                                    (*n >= 1.0 && i <= b.items.len())
                                        .then(|| b.items[i - 1].clone())
                                } else if b.is_clean_alist(self.obj_del_epoch) {
                                    Some(b.get_plain_assoc(&idx).cloned().unwrap_or(Value::Null))
                                } else {
                                    None
                                }
                            }
                            (Value::List(l), Value::Text(_) | Value::Ref(_) | Value::Path(_)) => {
                                let b = l.borrow();
                                (b.is_plain() || b.is_clean_alist(self.obj_del_epoch))
                                    .then(|| b.get_plain_assoc(&idx).cloned().unwrap_or(Value::Null))
                            }
                            (Value::List(l), _) => {
                                let b = l.borrow();
                                b.is_clean_alist(self.obj_del_epoch)
                                    .then(|| b.get_plain_assoc(&idx).cloned().unwrap_or(Value::Null))
                            }
                            _ => None,
                        };
                        let v = match fast {
                            Some(v) => if v.is_gc() { self.live(v) } else { v },
                            None => vtry!(self.index_value(&base, &idx)),
                        };
                        stack.push(v);
                    }
                    Op::LoadSlotIndex(list_slot, idx_slot) => {
                        let l_s = list_slot as usize;
                        let i_s = idx_slot as usize;
                        if let (Value::List(l), Value::Num(n)) = (&f.slot_locals[l_s], &f.slot_locals[i_s]) {
                            if !l.is_atom_view() && *n >= 1.0 {
                                let b = l.borrow();
                                let i = *n as usize;
                                if b.is_plain() && i <= b.items.len() {
                                    let v = match &b.items[i - 1] {
                                        Value::Num(x) => Value::Num(*x),
                                        Value::Null => Value::Null,
                                        other => {
                                            let c = other.clone();
                                            drop(b);
                                            stack.push(if c.is_gc() { self.live(c) } else { c });
                                            break 'step Ok(false);
                                        }
                                    };
                                    stack.push(v);
                                    break 'step Ok(false);
                                }
                            }
                        }
                        let v = vtry!(self.vm_load_slot_index_slow(f, l_s, i_s));
                        stack.push(v);
                    }
                    Op::SetIndex => {
                        let idx = stack.pop().unwrap();
                        let base = stack.pop().unwrap();
                        let val = stack.last().unwrap().clone();
                        vtry!(self.vm_set_index(f, base, idx, val));
                    }
                    Op::SetIndexPop => {
                        let idx = stack.pop().unwrap();
                        let base = stack.pop().unwrap();
                        let val = stack.pop().unwrap();
                        vtry!(self.vm_set_index(f, base, idx, val));
                    }
                    Op::SetSlotIndexPop(list_slot, idx_slot) => {
                        let val = stack.pop().unwrap();
                        let l_s = list_slot as usize;
                        let i_s = idx_slot as usize;
                        if !val.is_gc() {
                            if let (Value::List(l), Value::Num(n)) = (&f.slot_locals[l_s], &f.slot_locals[i_s]) {
                                if !l.is_atom_view() && *n >= 1.0 {
                                    let mut b = l.borrow_mut();
                                    let i = *n as usize;
                                    if b.is_plain() && b.assoc.is_empty() && i <= b.items.len() {
                                        let old = std::mem::replace(&mut b.items[i - 1], val);
                                        drop(b);
                                        if old.is_gc() {
                                            let mode = self.gc_list_mode(l);
                                            self.gc_release_in_mode(mode, &old);
                                        }
                                        break 'step Ok(false);
                                    }
                                }
                            }
                        }
                        vtry!(self.vm_set_slot_index_slow(f, l_s, i_s, val));
                    }
                    Op::GetVarsIndex => {
                        let idx = stack.pop().unwrap();
                        let base = stack.pop().unwrap();
                        let v = vtry!(self.vars_index_get(&base, &idx));
                        stack.push(v);
                    }
                    Op::SetVarsIndex => {
                        let idx = stack.pop().unwrap();
                        let base = stack.pop().unwrap();
                        let val = stack.last().unwrap().clone();
                        vtry!(self.vars_index_set(f, base, idx, val));
                    }
                    Op::SetVarsIndexPop => {
                        let idx = stack.pop().unwrap();
                        let base = stack.pop().unwrap();
                        let val = stack.pop().unwrap();
                        vtry!(self.vars_index_set(f, base, idx, val));
                    }
                    Op::GetSrcVarsIndex => {
                        let idx = stack.pop().unwrap();
                        let v = vtry!(self.vars_src_index_get(f, &idx));
                        stack.push(v);
                    }
                    Op::SetSrcVarsIndex => {
                        let idx = stack.pop().unwrap();
                        let val = stack.last().unwrap().clone();
                        vtry!(self.vars_src_index_set(f, idx, val));
                    }
                    Op::SetSrcVarsIndexPop => {
                        let idx = stack.pop().unwrap();
                        let val = stack.pop().unwrap();
                        vtry!(self.vars_src_index_set(f, idx, val));
                    }

                    Op::JumpIfNullKeep(target) => {
                        if matches!(stack.last(), Some(Value::Null) | None) {
                            pc = target as usize;
                        }
                    }

                    Op::Add => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) => {
                                try_quicken!(Op::AddNum);
                                Value::Num(*a + *b)
                            }
                            (Value::Text(a), Value::Text(b)) => Value::Text(Text::concat(a, b)),
                            _ => vtry!(self.binop(BinaryOp::Add, l, r)),
                        };
                        stack.push(out);
                    }
                    Op::AddNum => {
                        let n = stack.len();
                        if let (Value::Num(a), Value::Num(b)) = (&stack[n - 2], &stack[n - 1]) {
                            let res = *a + *b;
                            // SAFETY: Both slots are `Value::Num` (no Drop work).
                            unsafe {
                                std::ptr::write(stack.as_mut_ptr().add(n - 2), Value::Num(res));
                                stack.set_len(n - 1);
                            }
                        } else {
                            deopt_op!(Op::Add);
                            let r = stack.pop().unwrap();
                            let l = stack.pop().unwrap();
                            let out = match (&l, &r) {
                                (Value::Text(a), Value::Text(b)) => Value::Text(Text::concat(a, b)),
                                _ => vtry!(self.binop(BinaryOp::Add, l, r)),
                            };
                            stack.push(out);
                        }
                    }
                    Op::Sub => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) => {
                                try_quicken!(Op::SubNum);
                                Value::Num(*a - *b)
                            }
                            _ => vtry!(self.binop(BinaryOp::Sub, l, r)),
                        };
                        stack.push(out);
                    }
                    Op::SubNum => {
                        let n = stack.len();
                        if let (Value::Num(a), Value::Num(b)) = (&stack[n - 2], &stack[n - 1]) {
                            let res = *a - *b;
                            unsafe {
                                std::ptr::write(stack.as_mut_ptr().add(n - 2), Value::Num(res));
                                stack.set_len(n - 1);
                            }
                        } else {
                            deopt_op!(Op::Sub);
                            let r = stack.pop().unwrap();
                            let l = stack.pop().unwrap();
                            stack.push(vtry!(self.binop(BinaryOp::Sub, l, r)));
                        }
                    }
                    Op::Mul => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) => {
                                try_quicken!(Op::MulNum);
                                Value::Num(*a * *b)
                            }
                            _ => vtry!(self.binop(BinaryOp::Mul, l, r)),
                        };
                        stack.push(out);
                    }
                    Op::MulNum => {
                        let n = stack.len();
                        if let (Value::Num(a), Value::Num(b)) = (&stack[n - 2], &stack[n - 1]) {
                            let res = *a * *b;
                            unsafe {
                                std::ptr::write(stack.as_mut_ptr().add(n - 2), Value::Num(res));
                                stack.set_len(n - 1);
                            }
                        } else {
                            deopt_op!(Op::Mul);
                            let r = stack.pop().unwrap();
                            let l = stack.pop().unwrap();
                            stack.push(vtry!(self.binop(BinaryOp::Mul, l, r)));
                        }
                    }
                    Op::Div => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) if *b != 0.0 => {
                                try_quicken!(Op::DivNum);
                                Value::Num(*a / *b)
                            }
                            _ => vtry!(self.binop(BinaryOp::Div, l, r)),
                        };
                        stack.push(out);
                    }
                    Op::DivNum => {
                        let n = stack.len();
                        if let (Value::Num(a), Value::Num(b)) = (&stack[n - 2], &stack[n - 1]) {
                            if *b != 0.0 {
                                let res = *a / *b;
                                unsafe {
                                    std::ptr::write(stack.as_mut_ptr().add(n - 2), Value::Num(res));
                                    stack.set_len(n - 1);
                                }
                                break 'step Ok(false);
                            }
                        }
                        deopt_op!(Op::Div);
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        stack.push(vtry!(self.binop(BinaryOp::Div, l, r)));
                    }
                    Op::Pow => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        stack.push(vtry!(self.binop(BinaryOp::Pow, l, r)));
                    }
                    Op::Mod => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) => {
                                let rem = if a.abs() < 2147483648.0 && b.abs() < 2147483648.0 {
                                    let (ia, ib) = (*a as i32, *b as i32);
                                    (ib != 0).then(|| (ia % ib) as f32)
                                } else {
                                    bits::rem(*a, *b)
                                };
                                if let Some(rem) = rem {
                                    try_quicken!(Op::ModNum);
                                    Value::Num(rem)
                                } else {
                                    vtry!(self.binop(BinaryOp::Mod, l, r))
                                }
                            }
                            _ => vtry!(self.binop(BinaryOp::Mod, l, r)),
                        };
                        stack.push(out);
                    }
                    Op::ModNum => {
                        let n = stack.len();
                        if let (Value::Num(a), Value::Num(b)) = (&stack[n - 2], &stack[n - 1]) {
                            let res = if a.abs() < 2147483648.0 && b.abs() < 2147483648.0 {
                                let (ia, ib) = (*a as i32, *b as i32);
                                (ib != 0).then(|| (ia % ib) as f32)
                            } else {
                                bits::rem(*a, *b)
                            };
                            if let Some(res) = res {
                                unsafe {
                                    std::ptr::write(stack.as_mut_ptr().add(n - 2), Value::Num(res));
                                    stack.set_len(n - 1);
                                }
                                break 'step Ok(false);
                            }
                        }
                        deopt_op!(Op::Mod);
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        stack.push(vtry!(self.binop(BinaryOp::Mod, l, r)));
                    }
                    Op::FloatMod => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        stack.push(vtry!(self.binop(BinaryOp::FloatMod, l, r)));
                    }
                    Op::BitAnd => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) => {
                                try_quicken!(Op::BitAndNum);
                                Value::Num(bits::and(*a, *b))
                            }
                            _ => vtry!(self.binop(BinaryOp::BitAnd, l, r)),
                        };
                        stack.push(out);
                    }
                    Op::BitAndNum => {
                        let n = stack.len();
                        if let (Value::Num(a), Value::Num(b)) = (&stack[n - 2], &stack[n - 1]) {
                            let res = bits::and(*a, *b);
                            unsafe {
                                std::ptr::write(stack.as_mut_ptr().add(n - 2), Value::Num(res));
                                stack.set_len(n - 1);
                            }
                        } else {
                            deopt_op!(Op::BitAnd);
                            let r = stack.pop().unwrap();
                            let l = stack.pop().unwrap();
                            stack.push(vtry!(self.binop(BinaryOp::BitAnd, l, r)));
                        }
                    }
                    Op::BitXor => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) => {
                                try_quicken!(Op::BitXorNum);
                                Value::Num(bits::xor(*a, *b))
                            }
                            _ => vtry!(self.binop(BinaryOp::BitXor, l, r)),
                        };
                        stack.push(out);
                    }
                    Op::BitXorNum => {
                        let n = stack.len();
                        if let (Value::Num(a), Value::Num(b)) = (&stack[n - 2], &stack[n - 1]) {
                            let res = bits::xor(*a, *b);
                            unsafe {
                                std::ptr::write(stack.as_mut_ptr().add(n - 2), Value::Num(res));
                                stack.set_len(n - 1);
                            }
                        } else {
                            deopt_op!(Op::BitXor);
                            let r = stack.pop().unwrap();
                            let l = stack.pop().unwrap();
                            stack.push(vtry!(self.binop(BinaryOp::BitXor, l, r)));
                        }
                    }
                    Op::BitOr => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) => {
                                try_quicken!(Op::BitOrNum);
                                Value::Num(bits::or(*a, *b))
                            }
                            _ => vtry!(self.binop(BinaryOp::BitOr, l, r)),
                        };
                        stack.push(out);
                    }
                    Op::BitOrNum => {
                        let n = stack.len();
                        if let (Value::Num(a), Value::Num(b)) = (&stack[n - 2], &stack[n - 1]) {
                            let res = bits::or(*a, *b);
                            unsafe {
                                std::ptr::write(stack.as_mut_ptr().add(n - 2), Value::Num(res));
                                stack.set_len(n - 1);
                            }
                        } else {
                            deopt_op!(Op::BitOr);
                            let r = stack.pop().unwrap();
                            let l = stack.pop().unwrap();
                            stack.push(vtry!(self.binop(BinaryOp::BitOr, l, r)));
                        }
                    }
                    Op::LShift => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) => {
                                Value::Num(bits::shl(*a, *b))
                            }
                            _ => vtry!(self.binop(BinaryOp::LShift, l, r)),
                        };
                        stack.push(out);
                    }
                    Op::LShiftIndexPrep => {
                        let n = stack.len();
                        let is_sf = matches!(stack[n - 2], Value::Ref(_)) && self.savefile_id(&stack[n - 2]).is_some();
                        if is_sf {
                            stack.push(Value::Num(1.0));
                        } else {
                            let idx = stack.pop().unwrap();
                            let base = stack.pop().unwrap();
                            let l = vtry!(self.index_value(&base, &idx));
                            if l.is_gc() { self.gc_push_expression_root(l.clone()); }
                            stack.push(l);
                            stack.push(Value::Null);
                        }
                    }
                    Op::LShiftIndexFinish => {
                        let r = stack.pop().unwrap();
                        let flag = stack.pop().unwrap();
                        if matches!(flag, Value::Num(_)) {
                            let idx = stack.pop().unwrap();
                            let base = stack.pop().unwrap();
                            let sf = self.savefile_id(&base).unwrap();
                            if let Some(key) = savefile_key(&idx) {
                                vtry!(self.savefile_write(sf, Some(&key), &r));
                            }
                            stack.push(Value::Null);
                        } else {
                            let l = stack.pop().unwrap();
                            let out = match (&l, &r) {
                                (Value::Num(a), Value::Num(b)) => {
                                    Value::Num(bits::shl(*a, *b))
                                }
                                _ => vtry!(self.binop(BinaryOp::LShift, l, r)),
                            };
                            stack.push(out);
                        }
                    }
                    Op::RShift => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) => {
                                Value::Num(bits::shr(*a, *b))
                            }
                            _ => vtry!(self.binop(BinaryOp::RShift, l, r)),
                        };
                        stack.push(out);
                    }
                    Op::SavefileCheck(not_sf_pc) => {
                        let is_sf = matches!(stack.last(), Some(Value::Ref(_)))
                            && self.savefile_id(stack.last().unwrap()).is_some();
                        if !is_sf {
                            pc = not_sf_pc as usize;
                        }
                    }
                    Op::SavefileRead => {
                        let base = stack.pop().unwrap();
                        let sf = self.savefile_id(&base).unwrap();
                        let v = vtry!(self.savefile_read(sf, None));
                        if v.is_gc() { self.gc_push_expression_root(v.clone()); }
                        stack.push(v);
                    }
                    Op::SavefileReadKey => {
                        let idx = stack.pop().unwrap();
                        let base = stack.pop().unwrap();
                        let sf = self.savefile_id(&base).unwrap();
                        let Some(key) = savefile_key(&idx) else { break 'step err("bad input src") };
                        let v = vtry!(self.savefile_read(sf, Some(&key)));
                        if v.is_gc() { self.gc_push_expression_root(v.clone()); }
                        stack.push(v);
                    }
                    Op::Eq => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) => Value::bool(*a == *b),
                            (Value::Text(a), Value::Text(b)) => Value::bool(a.dm_eq(b)),
                            (Value::Null, Value::Null) => Value::bool(true),
                            _ => Value::bool(l.dm_eq(&r)),
                        };
                        stack.push(out);
                    }
                    Op::NotEq => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) => Value::bool(*a != *b),
                            (Value::Text(a), Value::Text(b)) => Value::bool(!a.dm_eq(b)),
                            (Value::Null, Value::Null) => Value::bool(false),
                            _ => Value::bool(!l.dm_eq(&r)),
                        };
                        stack.push(out);
                    }
                    Op::LessOrGreater => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) => {
                                use std::cmp::Ordering as O;
                                Value::Num(match a.partial_cmp(b).unwrap_or(O::Equal) {
                                    O::Less => -1.0,
                                    O::Equal => 0.0,
                                    O::Greater => 1.0,
                                })
                            }
                            _ => vtry!(self.binop(BinaryOp::LessOrGreater, l, r)),
                        };
                        stack.push(out);
                    }
                    Op::Less => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) => Value::bool(*a < *b),
                            _ => vtry!(self.binop(BinaryOp::Less, l, r)),
                        };
                        stack.push(out);
                    }
                    Op::Greater => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) => Value::bool(*a > *b),
                            _ => vtry!(self.binop(BinaryOp::Greater, l, r)),
                        };
                        stack.push(out);
                    }
                    Op::LessEq => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) => Value::bool(*a <= *b),
                            _ => vtry!(self.binop(BinaryOp::LessEq, l, r)),
                        };
                        stack.push(out);
                    }
                    Op::GreaterEq => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) => Value::bool(*a >= *b),
                            _ => vtry!(self.binop(BinaryOp::GreaterEq, l, r)),
                        };
                        stack.push(out);
                    }
                    Op::Equiv => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = if matches!(l, Value::Ref(_)) {
                            vtry!(self.binop(BinaryOp::Equiv, l, r))
                        } else {
                            Value::bool(self.equiv(&l, &r))
                        };
                        stack.push(out);
                    }
                    Op::NotEquiv => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = if matches!(l, Value::Ref(_)) {
                            vtry!(self.binop(BinaryOp::NotEquiv, l, r))
                        } else {
                            Value::bool(!self.equiv(&l, &r))
                        };
                        stack.push(out);
                    }
                    Op::InList => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let out = vtry!(self.eval_in(l, r));
                        stack.push(out);
                    }
                    Op::InRange => {
                        let hi = stack.pop().unwrap();
                        let lo = stack.pop().unwrap();
                        let val = stack.pop().unwrap();
                        let hit = match (&val, &lo, &hi) {
                            (Value::Num(v), Value::Num(a), Value::Num(b)) => {
                                Value::bool(*v >= *a && *v <= *b)
                            }
                            (Value::Null, Value::Num(a), Value::Num(b)) => {
                                Value::bool(0.0 >= *a && 0.0 <= *b)
                            }
                            _ => {
                                let _roots = hi.is_gc().then(|| {
                                    let roots = crate::gc::TemporaryRoots::new(self);
                                    self.gc_push_expression_root(hi.clone());
                                    roots
                                });
                                let ok = vtry!(self.binop(BinaryOp::LessEq, lo, val.clone())).truthy()
                                    && vtry!(self.binop(BinaryOp::LessEq, val, hi)).truthy();
                                Value::bool(ok)
                            }
                        };
                        stack.push(hit);
                    }
                    Op::Neg => {
                        let v = stack.pop().unwrap();
                        let out = match v {
                            Value::Num(n) => Value::Num(-n),
                            Value::Null => Value::Num(-0.0),
                            other => vtry!(self.unary(f, UnaryOp::Neg, other, None)),
                        };
                        stack.push(out);
                    }
                    Op::Not | Op::NotJumpIfFalse(_) => {
                        let value = stack.pop().unwrap();
                        let truth = value.truthy();
                        // The unfused unary helper checks for a deleted caller on object operands.
                        if matches!(value, Value::Ref(_)) { vtry!(RtResult::Ok(())); }
                        if let Op::NotJumpIfFalse(target) = op {
                            if truth { pc = target as usize; }
                        } else {
                            stack.push(Value::bool(!truth));
                        }
                    }
                    Op::BitNot => {
                        let v = stack.pop().unwrap();
                        stack.push(vtry!(self.unary(f, UnaryOp::BitNot, v, None)));
                    }
                    Op::Deref => {
                        let v = stack.pop().unwrap();
                        stack.push(vtry!(self.unary(f, UnaryOp::Dereference, v, None)));
                    }

                    Op::Jump(target) => pc = target as usize,
                    Op::JumpIfFalse(target) => {
                        let v = stack.pop().unwrap();
                        if !v.truthy() {
                            pc = target as usize;
                        }
                    }
                    Op::JumpIfFalseKeep(target) => {
                        if !stack.last().unwrap().truthy() {
                            pc = target as usize;
                        } else {
                            stack.pop();
                        }
                    }
                    Op::JumpIfTrueKeep(target) => {
                        if stack.last().unwrap().truthy() {
                            pc = target as usize;
                        } else {
                            stack.pop();
                        }
                    }
                    Op::JumpIfEq(target) | Op::JumpIfNotEq(target) => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let is_eq = matches!(op, Op::JumpIfEq(_));
                        let eq = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) => {
                                try_quicken!(if is_eq { Op::EqNumJump(target) } else { Op::NeNumJump(target) });
                                *a == *b
                            }
                            (Value::Text(a), Value::Text(b)) => a.dm_eq(b),
                            (Value::Null, Value::Null) => true,
                            _ => l.dm_eq(&r),
                        };
                        if eq == is_eq {
                            pc = target as usize;
                        }
                    }
                    Op::EqNumJump(target) | Op::NeNumJump(target) => {
                        let is_eq = matches!(op, Op::EqNumJump(_));
                        let n = stack.len();
                        if let (Value::Num(a), Value::Num(b)) = (&stack[n - 2], &stack[n - 1]) {
                            let eq = *a == *b;
                            // SAFETY: Both slots are `Value::Num` (no Drop work).
                            unsafe { stack.set_len(n - 2); }
                            if eq == is_eq {
                                pc = target as usize;
                            }
                        } else {
                            deopt_op!(if is_eq { Op::JumpIfEq(target) } else { Op::JumpIfNotEq(target) });
                            let r = stack.pop().unwrap();
                            let l = stack.pop().unwrap();
                            let eq = l.dm_eq(&r);
                            if eq == is_eq {
                                pc = target as usize;
                            }
                        }
                    }
                    Op::JumpIfNotLess(target)
                    | Op::JumpIfNotLessEq(target)
                    | Op::JumpIfNotGreater(target)
                    | Op::JumpIfNotGreaterEq(target) => {
                        let r = stack.pop().unwrap();
                        let l = stack.pop().unwrap();
                        let ok = match (&l, &r) {
                            (Value::Num(a), Value::Num(b)) => {
                                let (q, ok) = match op {
                                    Op::JumpIfNotLess(_) => (Op::LtNumJump(target), *a < *b),
                                    Op::JumpIfNotLessEq(_) => (Op::LeNumJump(target), *a <= *b),
                                    Op::JumpIfNotGreater(_) => (Op::GtNumJump(target), *a > *b),
                                    _ => (Op::GeNumJump(target), *a >= *b),
                                };
                                try_quicken!(q);
                                ok
                            }
                            _ => {
                                let bop = match op {
                                    Op::JumpIfNotLess(_) => BinaryOp::Less,
                                    Op::JumpIfNotLessEq(_) => BinaryOp::LessEq,
                                    Op::JumpIfNotGreater(_) => BinaryOp::Greater,
                                    _ => BinaryOp::GreaterEq,
                                };
                                vtry!(self.binop(bop, l, r)).truthy()
                            }
                        };
                        if !ok {
                            pc = target as usize;
                        }
                    }
                    Op::LtNumJump(target)
                    | Op::LeNumJump(target)
                    | Op::GtNumJump(target)
                    | Op::GeNumJump(target) => {
                        let n = stack.len();
                        if let (Value::Num(a), Value::Num(b)) = (&stack[n - 2], &stack[n - 1]) {
                            let ok = match op {
                                Op::LtNumJump(_) => *a < *b,
                                Op::LeNumJump(_) => *a <= *b,
                                Op::GtNumJump(_) => *a > *b,
                                _ => *a >= *b,
                            };
                            // SAFETY: Both slots are `Value::Num` (no Drop work).
                            unsafe { stack.set_len(n - 2); }
                            if !ok {
                                pc = target as usize;
                            }
                        } else {
                            let (gen_op, bop) = match op {
                                Op::LtNumJump(_) => (Op::JumpIfNotLess(target), BinaryOp::Less),
                                Op::LeNumJump(_) => (Op::JumpIfNotLessEq(target), BinaryOp::LessEq),
                                Op::GtNumJump(_) => (Op::JumpIfNotGreater(target), BinaryOp::Greater),
                                _ => (Op::JumpIfNotGreaterEq(target), BinaryOp::GreaterEq),
                            };
                            deopt_op!(gen_op);
                            let r = stack.pop().unwrap();
                            let l = stack.pop().unwrap();
                            if !vtry!(self.binop(bop, l, r)).truthy() {
                                pc = target as usize;
                            }
                        }
                    }

                    Op::Stmt(_) | Op::StmtEnd | Op::NextStmt(_) | Op::PopNextStmt(_) | Op::PopStmtEnd => {
                        if !matches!(op, Op::Stmt(_)) {
                            if matches!(op, Op::PopStmtEnd | Op::PopNextStmt(_)) { stack.pop(); }
                            if self.gc_root_lens(task) != stmt_base {
                                self.gc_truncate_roots(task, stmt_base.0, stmt_base.1, stmt_base.2);
                            }
                            if self.has_runnable_gc() {
                                vtry!(self.collect_garbage_for_tick());
                            }
                        }
                        if let Op::Stmt(loc_idx) | Op::NextStmt(loc_idx) | Op::PopNextStmt(loc_idx) = op {
                            cur_loc_idx = Some(loc_idx);
                            self.budget += 1;
                            if self.budget % 65_536 == 0 {
                                self.slow_report();
                            }
                            if self.budget > 2_000_000_000 {
                                break 'step err("too many instructions this tick (infinite loop?)");
                            }
                        }
                    }
                    Op::EnterTry(idx) => {
                        let extra = lease.get();
                        let spec = &cp.try_handlers[idx as usize];
                        extra.try_stack.push(ActiveTry {
                            catch_pc: spec.catch_pc as usize,
                            stack_len: stack.len(),
                            arg_depth: extra.arg_groups.len(),
                            place_depth: extra.places.len(),
                            implied_depth: extra.implied_types.len(),
                            implied: f.implied,
                            iter_depth: extra.iters.len(),
                            range_depth: ranges.len(),
                            switch_depth: extra.switch_vals.len(),
                            interp_depth: extra.interp_marks.len(),
                            in_try: std::mem::replace(&mut f.in_try, true),
                        });
                        self.try_depth += 1;
                    }
                    Op::LeaveTry => {
                        let extra = lease.get();
                        if let Some(left) = extra.try_stack.pop() {
                            f.in_try = left.in_try;
                            self.try_depth = entry_try_depth + extra.try_stack.len();
                        }
                    }
                    Op::Throw => {
                        let v = stack.pop().unwrap();
                        break 'step Err(self.throw_value(v));
                    }
                    Op::CatchBindSlot(slot) => {
                        let exc = pending_exc.take().unwrap_or(Value::Null);
                        rebind_slot_declared(f, cp, slot as usize);
                        self.write_slot(f, slot as usize, exc);
                    }

                    Op::IterStart(spec_idx) => {
                        let extra = lease.get();
                        let spec = &cp.iter_lists[spec_idx as usize];
                        let cont = stack.pop().unwrap();
                        let mark = self.gc_root_lens(task);
                        let state = if !spec.has_in_list {
                            match self.datum_loop_plan(spec.filter_ty, spec.input_type) {
                                DatumLoop::Scan(ty) => {
                                    let clear_slot = match cont {
                                        Value::Num(n) => Some(n as u16),
                                        _ => None,
                                    };
                                    IterState::Datums { ty, next: 0, clear_slot }
                                }
                                DatumLoop::Empty => IterState::Empty,
                                DatumLoop::World => {
                                    let ids = self.implicit_loop_objects(spec.filter_ty, spec.input_type);
                                    IterState::World(ids.into_iter())
                                }
                            }
                        } else {
                            match self.live(cont) {
                            Value::List(l) => {
                                let contents_id = if l.is_atom_view() {
                                    l.borrow().contents_of()
                                } else {
                                    None
                                };
                                if let Some(id) = contents_id {
                                    if id == self.world {
                                        let ids = self.filtered_world_objects(spec.filter_ty, spec.input_type);
                                        IterState::World(ids.into_iter())
                                    } else {
                                        iter_atom_contents_state(self, id, spec.filter_ty, spec.input_type)
                                    }
                                } else {
                                    let backing = self.resolve_args_list(&l);
                                    let lr = backing.as_ref().unwrap_or(&l);
                                    self.prune_alist_dead_refs(lr);
                                    let unfiltered = spec.filter_ty.is_none() && spec.input_type.is_none();
                                    let live_state = if unfiltered {
                                        let (is_plain, len, cached_snap) = {
                                            let b = lr.borrow();
                                            (b.is_plain(), b.items.len(), b.cached_iter_snap_ref().cloned())
                                        };
                                        if let Some((items, has_gc)) = cached_snap {
                                            if has_gc {
                                                for it in items.iter() {
                                                    if it.is_gc() {
                                                        self.gc_push_root(it.clone());
                                                    }
                                                }
                                            }
                                            Some(IterState::Shared { items, idx: 0 })
                                        } else if is_plain && len >= 8 {
                                            let (has_gc, has_list) = {
                                                let b = lr.borrow();
                                                let mut hg = false;
                                                let mut hl = false;
                                                for it in &b.items {
                                                    if it.is_gc() {
                                                        hg = true;
                                                        if matches!(it, Value::List(_)) {
                                                            hl = true;
                                                            break;
                                                        }
                                                    }
                                                }
                                                (hg, hl)
                                            };
                                            if !has_list {
                                                if has_gc {
                                                    let b = lr.borrow();
                                                    for it in &b.items {
                                                        if it.is_gc() {
                                                            self.gc_push_root(it.clone());
                                                        }
                                                    }
                                                }
                                                let detach = lr.borrow_mut().attach_live_iter();
                                                Some(IterState::LiveList {
                                                    list: lr.clone(),
                                                    detach,
                                                    idx: 0,
                                                    len,
                                                })
                                            } else {
                                                None
                                            }
                                        } else {
                                            None
                                        }
                                    } else {
                                        None
                                    };
                                    if let Some(st) = live_state {
                                        st
                                    } else {
                                        let shared = if unfiltered {
                                            if lr.iterated_once() {
                                                let cached = {
                                                    let b = lr.borrow();
                                                    if !b.has_index_hooks() && b.items.len() >= 4 {
                                                        Some(b.cached_iter_snap_ref().cloned())
                                                    } else {
                                                        None
                                                    }
                                                };
                                                match cached {
                                                    Some(Some(hit)) => Some(hit),
                                                    Some(None) => Some(lr.borrow_mut().cache_iter_snap()),
                                                    None => None,
                                                }
                                            } else {
                                                lr.mark_iterated_once();
                                                None
                                            }
                                        } else {
                                            None
                                        };
                                        if let Some((items, has_gc)) = shared {
                                            if has_gc {
                                                for it in items.iter() {
                                                    if it.is_gc() {
                                                        self.gc_push_root(it.clone());
                                                    }
                                                }
                                            }
                                            IterState::Shared { items, idx: 0 }
                                        } else {
                                            let len = lr.borrow().items.len();
                                            let mut items = self.take_value_vec(len);
                                            lr.borrow().iter_order_into(&mut items);
                                            if !unfiltered {
                                                items.retain(|it| {
                                                    spec.filter_ty.is_none_or(|ty| self.istype(it, ty))
                                                        && spec.input_type.is_none_or(|ty| self.matches_input_type(it, ty))
                                                });
                                            }
                                            for it in &items {
                                                if it.is_gc() {
                                                    self.gc_push_root(it.clone());
                                                }
                                            }
                                            IterState::List { items, idx: 0 }
                                        }
                                    }
                                }
                            }
                            Value::Ref(id) => {
                                if id == self.world {
                                    let ids = self.filtered_world_objects(spec.filter_ty, spec.input_type);
                                    IterState::World(ids.into_iter())
                                } else {
                                    iter_atom_contents_state(self, id, spec.filter_ty, spec.input_type)
                                }
                            }
                            _ => IterState::Empty,
                            }
                        };
                        extra.scope_marks.push(mark);
                        stmt_base = self.gc_root_lens(task);
                        extra.iters.push(state);
                    }
                    Op::IterStartRangeTurfs(spec_idx) => {
                        let extra = lease.get();
                        let spec = &cp.iter_range_turfs[spec_idx as usize];
                        let arg_count = spec.arg_count as usize;
                        let mut args = [Value::Null, Value::Null];
                        for i in (0..arg_count).rev() {
                            args[i] = stack.pop().unwrap();
                        }
                        let (mut dist, center_val) = vtry!(self.parse_spatial_args(&args[..arg_count], &f.usr));
                        let mark = self.gc_root_lens(task);
                        let mut center = center_val.and_then(|v| match v {
                            Value::Ref(id) if self.obj(id).is_some_and(|o| o.kind.is_atom() || o.kind == Kind::Client) => Some(id),
                            _ => None,
                        });
                        let mut empty = center.is_none();
                        if let Some(c) = center {
                            if self.obj(c).is_some_and(|o| o.kind == Kind::Client) {
                                if dist.is_none() {
                                    dist = Some(self.default_query_box(Some(c)));
                                }
                                center = self.obj(c).and_then(|o| o.vars.get_sym(sym::MOB)).and_then(Value::as_ref);
                                if center.is_none() {
                                    empty = true;
                                }
                            }
                        }
                        let mut buf = [ObjId(0); 25];
                        let mut small_len = 0u8;
                        let mut big: Option<Vec<ObjId>> = None;
                        let all_turfs = self.ty_turf == Some(spec.filter_ty);
                        if !empty {
                            let c = center.unwrap();
                            if let Some(origin) = self.obj(c) {
                                let loc = origin.loc;
                                if origin.kind == Kind::Area {
                                    let area_matches: Vec<ObjId> = origin.contents.iter().filter(|&tid| {
                                        self.obj(tid).is_some_and(|o| {
                                            o.kind == Kind::Turf
                                                && (all_turfs || self.is_subtype(o.ty, spec.filter_ty))
                                        }) && self.atom_invisibility(tid) <= 100.0
                                    }).collect();
                                    if area_matches.len() > buf.len() {
                                        big = Some(area_matches.clone());
                                    } else {
                                        for (i, &tid) in area_matches.iter().enumerate() {
                                            buf[i] = tid;
                                        }
                                        small_len = area_matches.len() as u8;
                                    }
                                    for tid in area_matches {
                                        self.gc_push_id_root(tid);
                                    }
                                } else if origin.kind != Kind::Turf
                                    && loc.and_then(|id| self.obj(id)).is_some_and(|obj| obj.kind != Kind::Turf)
                                {
                                    let parent = loc.unwrap();
                                    let area_matches: Vec<ObjId> = self.obj(parent)
                                        .filter(|pobj| pobj.kind == Kind::Area)
                                        .map(|pobj| {
                                            pobj.contents.iter().filter(|&tid| {
                                                (!spec.exclude_center || tid != c)
                                                    && self.obj(tid).is_some_and(|o| {
                                                        o.kind == Kind::Turf
                                                            && (all_turfs || self.is_subtype(o.ty, spec.filter_ty))
                                                    })
                                                    && self.atom_invisibility(tid) <= 100.0
                                            }).collect()
                                        })
                                        .unwrap_or_default();
                                    if area_matches.len() > buf.len() {
                                        big = Some(area_matches.clone());
                                    } else {
                                        for (i, &tid) in area_matches.iter().enumerate() {
                                            buf[i] = tid;
                                        }
                                        small_len = area_matches.len() as u8;
                                    }
                                    for tid in area_matches {
                                        self.gc_push_id_root(tid);
                                    }
                                } else if let Some((cx, cy, cz)) = self.coords(c) {
                                    self.gc_push_id_root(c);
                                    let tiles = dist
                                        .unwrap_or_else(|| self.default_query_box(None))
                                        .clipped((cx, cy), self.maxx, self.maxy);
                                    let count_bound = ((tiles.west + tiles.east + 1).max(0)
                                        * (tiles.south + tiles.north + 1).max(0)) as usize;
                                    if count_bound > buf.len() {
                                        big = Some(Vec::with_capacity(count_bound));
                                    }
                                    let try_push = |x: i32, y: i32| {
                                        if let Some(&tid) = self.grid.get(&(cx + x, cy + y, cz)) {
                                            if spec.exclude_center && tid == c {
                                                return;
                                            }
                                            let ok = (all_turfs
                                                || self.obj(tid).is_some_and(|o| self.is_subtype(o.ty, spec.filter_ty)))
                                                && self.atom_invisibility(tid) <= 100.0;
                                            if ok {
                                                self.gc_push_id_root(tid);
                                                if let Some(v) = &mut big {
                                                    v.push(tid);
                                                } else {
                                                    buf[small_len as usize] = tid;
                                                    small_len += 1;
                                                }
                                            }
                                        }
                                    };
                                    tiles.for_each_ring(try_push);
                                }
                            }
                        }
                        extra.scope_marks.push(mark);
                        stmt_base = self.gc_root_lens(task);
                        extra.iters.push(match big {
                            Some(items) => IterState::Ids { items, idx: 0 },
                            None => IterState::SmallIds { buf, len: small_len, idx: 0 },
                        });
                    }
                    Op::IterStartViewTurfs(spec_idx) => {
                        let extra = lease.get();
                        let spec = &cp.iter_range_turfs[spec_idx as usize];
                        let arg_count = spec.arg_count as usize;
                        let mut args = [Value::Null, Value::Null];
                        for i in (0..arg_count).rev() {
                            args[i] = stack.pop().unwrap();
                        }
                        let (mut dist, center_val) = vtry!(self.parse_spatial_args(&args[..arg_count], &f.usr));
                        let mark = self.gc_root_lens(task);
                        let mut center = center_val.and_then(|v| match v {
                            Value::Ref(id) if self.obj(id).is_some_and(|o| o.kind.is_atom() || o.kind == Kind::Client) => Some(id),
                            _ => None,
                        });
                        let mut empty = center.is_none();
                        if let Some(c) = center {
                            if self.obj(c).is_some_and(|o| o.kind == Kind::Client) {
                                if dist.is_none() {
                                    dist = Some(self.default_query_box(Some(c)));
                                }
                                center = self.obj(c).and_then(|o| o.vars.get_sym(sym::MOB)).and_then(Value::as_ref);
                                if center.is_none() {
                                    empty = true;
                                }
                            }
                        }
                        let mut buf = [ObjId(0); 25];
                        let mut small_len = 0u8;
                        let mut big: Option<Vec<ObjId>> = None;
                        let all_turfs = self.ty_turf == Some(spec.filter_ty);
                        if !empty {
                            let c = center.unwrap();
                            if let Some((bypass_los, see_invis, see_turfs)) = self.view_turf_sight(c) {
                                let turf_visible = |o: &Obj| {
                                    let inv = o.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).unwrap_or(0.0);
                                    inv <= see_invis || (see_turfs && inv <= 100.0)
                                };
                                let origin_meta = self.obj(c).map(|o| (o.kind, o.loc, o.ty, turf_visible(o)));
                                if let Some((origin_kind, loc, origin_ty, origin_vis)) = origin_meta {
                                    if origin_kind == Kind::Area {
                                        let area_matches: Vec<ObjId> = self.obj(c)
                                            .map(|origin| {
                                                origin.contents.iter().filter(|&tid| {
                                                    self.obj(tid).is_some_and(|o| {
                                                        o.kind == Kind::Turf
                                                            && (all_turfs || self.is_subtype(o.ty, spec.filter_ty))
                                                            && turf_visible(o)
                                                    })
                                                }).collect()
                                            })
                                            .unwrap_or_default();
                                        if area_matches.len() > buf.len() {
                                            big = Some(area_matches.clone());
                                        } else {
                                            for (i, &tid) in area_matches.iter().enumerate() {
                                                buf[i] = tid;
                                            }
                                            small_len = area_matches.len() as u8;
                                        }
                                        for tid in area_matches {
                                            self.gc_push_id_root(tid);
                                        }
                                    } else if origin_kind != Kind::Turf
                                        && loc.and_then(|id| self.obj(id)).is_some_and(|obj| obj.kind != Kind::Turf)
                                    {
                                        let parent = loc.unwrap();
                                        let area_matches: Vec<ObjId> = self.obj(parent)
                                            .filter(|pobj| pobj.kind == Kind::Area)
                                            .map(|pobj| {
                                                pobj.contents.iter().filter(|&tid| {
                                                    (!spec.exclude_center || tid != c)
                                                        && self.obj(tid).is_some_and(|o| {
                                                            o.kind == Kind::Turf
                                                                && (all_turfs || self.is_subtype(o.ty, spec.filter_ty))
                                                                && turf_visible(o)
                                                        })
                                                }).collect()
                                            })
                                            .unwrap_or_default();
                                        if area_matches.len() > buf.len() {
                                            big = Some(area_matches.clone());
                                        } else {
                                            for (i, &tid) in area_matches.iter().enumerate() {
                                                buf[i] = tid;
                                            }
                                            small_len = area_matches.len() as u8;
                                        }
                                        for tid in area_matches {
                                            self.gc_push_id_root(tid);
                                        }
                                    } else if let Some((cx, cy, cz)) = self.coords(c) {
                                        self.gc_push_id_root(c);
                                        let area = dist.unwrap_or_else(|| self.default_query_box(None));
                                        let tiles = area.clipped((cx, cy), self.maxx, self.maxy);
                                        if !area.is_empty() && !tiles.is_empty() {
                                            let (rx, ry) = (area.west, area.south);
                                            let width = 2 * rx + 1;
                                            let seen = (!bypass_los).then(|| self.line_of_sight(cx, cy, cz, area));
                                            let count_bound = ((tiles.west + tiles.east + 1).max(0)
                                                * (tiles.south + tiles.north + 1).max(0)) as usize;
                                            if count_bound > buf.len() {
                                                big = Some(Vec::with_capacity(count_bound));
                                            }
                                            let try_push = |dx: i32, dy: i32| {
                                                if let Some(ref s) = seen {
                                                    if !s[((dy + ry) * width + (dx + rx)) as usize] {
                                                        return;
                                                    }
                                                }
                                                if let Some(&tid) = self.grid.get(&(cx + dx, cy + dy, cz)) {
                                                    if spec.exclude_center && tid == c {
                                                        return;
                                                    }
                                                    let ok = self.obj(tid).is_some_and(|o| {
                                                        (all_turfs || self.is_subtype(o.ty, spec.filter_ty))
                                                            && turf_visible(o)
                                                    });
                                                    if ok {
                                                        self.gc_push_id_root(tid);
                                                        if let Some(v) = &mut big {
                                                            v.push(tid);
                                                        } else {
                                                            buf[small_len as usize] = tid;
                                                            small_len += 1;
                                                        }
                                                    }
                                                }
                                            };
                                            tiles.for_each_ring(try_push);
                                        }
                                    } else if origin_kind == Kind::Turf
                                        && !spec.exclude_center
                                        && (all_turfs || self.is_subtype(origin_ty, spec.filter_ty))
                                        && origin_vis
                                    {
                                        self.gc_push_id_root(c);
                                        buf[0] = c;
                                        small_len = 1;
                                    }
                                }
                            }
                        }
                        extra.scope_marks.push(mark);
                        stmt_base = self.gc_root_lens(task);
                        extra.iters.push(match big {
                            Some(items) => IterState::Ids { items, idx: 0 },
                            None => IterState::SmallIds { buf, len: small_len, idx: 0 },
                        });
                    }
                    Op::IterStartKv(spec_idx) => {
                        let extra = lease.get();
                        let spec = &cp.iter_kvs[spec_idx as usize];
                        let cont = stack.pop().unwrap();
                        let mark = self.gc_root_lens(task);
                        let mut pairs = Vec::new();
                        if let Value::List(l) = self.live(cont) {
                            if let Some(id) = l.borrow().contents_of() {
                                for item_id in self.atom_contents(id) {
                                    let k = Value::Ref(item_id);
                                    if let Some(ty) = spec.decl_ty {
                                        if !self.istype(&k, ty) {
                                            continue;
                                        }
                                    }
                                    self.gc_push_id_root(item_id);
                                    pairs.push((k, Value::Null));
                                }
                            } else {
                                let backing = self.resolve_args_list(&l);
                                let lr = backing.as_ref().unwrap_or(&l);
                                self.prune_alist_dead_refs(lr);
                                let borrowed = lr.borrow();
                                for k in borrowed.iter_order() {
                                    if let Some(ty) = spec.decl_ty {
                                        if !self.istype(&k, ty) {
                                            continue;
                                        }
                                    }
                                    let v = borrowed.assoc.get(&k.key()).cloned().unwrap_or(Value::Null);
                                    if k.is_gc() {
                                        self.gc_push_root(k.clone());
                                    }
                                    if v.is_gc() {
                                        self.gc_push_root(v.clone());
                                    }
                                    pairs.push((k, v));
                                }
                            }
                        }
                        extra.scope_marks.push(mark);
                        stmt_base = self.gc_root_lens(task);
                        extra.iters.push(IterState::Kv(pairs.into_iter()));
                    }
                    Op::IterNext(exit_pc) | Op::IterNextSlot(_, exit_pc) => {
                        let extra = lease.get();
                        let value = match extra.iters.last_mut().unwrap() {
                            IterState::Empty => None,
                            // The world snapshot preserves order without retaining atoms.
                            IterState::World(ids) => ids.find(|id| self.obj(*id).is_some()).map(Value::Ref),
                            IterState::Datums { ty, next, clear_slot } => {
                                match self.next_loop_datum(*ty, next) {
                                    Some(id) => Some(Value::Ref(id)),
                                    None => {
                                        if let Some(slot) = *clear_slot {
                                            let s = slot as usize;
                                            let old = std::mem::replace(&mut f.slot_locals[s], Value::Null);
                                            if old.is_gc() {
                                                self.gc_release(&old);
                                            }
                                            f.clear_slot_declared(s);
                                        }
                                        None
                                    }
                                }
                            }
                            IterState::List { items, idx } if *idx < items.len() => {
                                let v = std::mem::replace(&mut items[*idx], Value::Null);
                                *idx += 1;
                                Some(v)
                            }
                            IterState::Shared { items, idx } if *idx < items.len() => {
                                let v = match &items[*idx] {
                                    Value::Num(n) => Value::Num(*n),
                                    Value::Null => Value::Null,
                                    other => other.clone(),
                                };
                                *idx += 1;
                                Some(v)
                            }
                            state @ IterState::LiveList { .. } => {
                                let mut upgraded: Option<(Rc<[Value]>, usize, Value)> = None;
                                let val = match state {
                                    IterState::LiveList { list, detach, idx, len } if *idx < *len => {
                                        let cur = *idx;
                                        *idx = cur + 1;
                                        if !detach.is_detached() {
                                            let b = list.borrow();
                                            Some(match &b.items[cur] {
                                                Value::Num(n) => Value::Num(*n),
                                                Value::Null => Value::Null,
                                                other => other.clone(),
                                            })
                                        } else {
                                            let snap = detach.take_snap().unwrap();
                                            let v = snap[cur].clone();
                                            upgraded = Some((snap, cur + 1, v));
                                            None
                                        }
                                    }
                                    _ => None,
                                };
                                if let Some((items, next_idx, v)) = upgraded {
                                    *state = IterState::Shared { items, idx: next_idx };
                                    Some(v)
                                } else {
                                    val
                                }
                            }
                            IterState::Kv(pairs) => pairs.next().map(|(k, v)| { stack.push(k); v }),
                            IterState::SmallIds { buf, len, idx } if *idx < *len => {
                                let id = buf[*idx as usize];
                                *idx += 1;
                                Some(Value::Ref(id))
                            }
                            IterState::Ids { items, idx } if *idx < items.len() => {
                                let id = items[*idx];
                                *idx += 1;
                                Some(Value::Ref(id))
                            }
                            _ => None,
                        };
                        match (value, op) {
                            (Some(v), Op::IterNextSlot(slot, _)) => {
                                let s = slot as usize;
                                if !v.is_gc()
                                    && !f.slot_locals[s].is_gc()
                                    && (s >= f.arg_params || !f.args_used.get())
                                {
                                    f.slot_locals[s] = v;
                                    f.set_slot_declared(s);
                                } else {
                                    self.write_slot(f, s, v);
                                }
                            }
                            (Some(v), _) => stack.push(v),
                            (None, _) => pc = exit_pc as usize,
                        }
                    }
                    Op::IterPop(n) => {
                        let extra = lease.get();
                        let mut earliest = None;
                        for _ in 0..n {
                            match extra.iters.pop() {
                                Some(IterState::List { items, .. }) => self.recycle_value_vec(items),
                                Some(IterState::Datums { clear_slot: Some(slot), .. }) => {
                                    f.clear_slot_declared(slot as usize);
                                }
                                _ => {}
                            }
                            earliest = extra.scope_marks.pop();
                        }
                        if let Some(m) = earliest {
                            self.gc_truncate_roots(task, m.0, m.1, m.2);
                            stmt_base = m;
                        }
                    }

                    Op::RangeInit => {
                        let Value::Num(step) = stack.pop().unwrap() else { break 'step err("bad number"); };
                        let Value::Num(end) = stack.pop().unwrap() else { break 'step err("bad number"); };
                        let Value::Num(start) = stack.pop().unwrap() else { break 'step err("bad number"); };
                        ranges.push(RangeState { cur: start, end, step });
                    }
                    Op::RangeNext(exit_pc) | Op::RangeNextSlot(_, exit_pc) => {
                        let r = ranges.last_mut();
                        let cur = r.cur;
                        let step = r.step;
                        let active = if step > 0.0 {
                            cur <= r.end
                        } else if step < 0.0 {
                            cur >= r.end
                        } else {
                            false
                        };
                        if active {
                            r.cur = cur + step;
                            if let Op::RangeNextSlot(slot, _) = op {
                                let s = slot as usize;
                                if let Value::Num(n) = &mut f.slot_locals[s] {
                                    *n = cur;
                                    if s < f.arg_params && f.args_used.get() {
                                        self.sync_arg_item(f, s, &f.slot_locals[s]);
                                    }
                                } else {
                                    self.write_slot(f, s, Value::Num(cur));
                                }
                            } else {
                                stack.push(Value::Num(cur));
                            }
                        } else {
                            pc = exit_pc as usize;
                        }
                    }
                    Op::RangePop(n) => {
                        ranges.pop_n(n as usize);
                    }

                    Op::SwitchPush => {
                        let extra = lease.get();
                        let v = stack.pop().unwrap();
                        let mark = stmt_base;
                        if v.is_gc() {
                            self.gc_retain(&v);
                        }
                        if self.gc_root_lens(task) != stmt_base {
                            self.gc_truncate_roots(task, stmt_base.0, stmt_base.1, stmt_base.2);
                        }
                        if v.is_gc() {
                            self.gc_push_root(v.clone());
                            self.gc_release(&v);
                        }
                        extra.switch_vals.push((mark, v));
                        stmt_base = self.gc_root_lens(task);
                        if self.has_runnable_gc() {
                            vtry!(self.collect_garbage_for_tick());
                        }
                    }
                    Op::SwitchMatchExact(target) => {
                        let extra = lease.get();
                        let case_v = stack.pop().unwrap();
                        let input = &extra.switch_vals.last().unwrap().1;
                        if input.dm_eq(&case_v) {
                            let (mark, _) = extra.switch_vals.pop().unwrap();
                            self.gc_truncate_roots(task, mark.0, mark.1, mark.2);
                            stmt_base = mark;
                            pc = target as usize;
                        }
                    }
                    Op::SwitchMatchRange(target) => {
                        let extra = lease.get();
                        let hi = stack.pop().unwrap();
                        let lo = stack.pop().unwrap();
                        let input = extra.switch_vals.last().unwrap().1.clone();
                        let in_range = match (&input, lo.as_num(), hi.as_num()) {
                            (Value::Num(x), Some(a), Some(b)) => *x >= a && *x <= b,
                            _ => false,
                        };
                        if in_range {
                            let (mark, _) = extra.switch_vals.pop().unwrap();
                            self.gc_truncate_roots(task, mark.0, mark.1, mark.2);
                            stmt_base = mark;
                            pc = target as usize;
                        }
                    }
                    Op::SwitchTable(idx) => {
                        let extra = lease.get();
                        let (mark, input) = extra.switch_vals.pop().unwrap();
                        let tab = &cp.switch_tables[idx as usize];
                        let target = match &input {
                            Value::Null => tab.null_target.unwrap_or(tab.default_target),
                            Value::Num(n) => {
                                let bits = if *n == 0.0 { 0.0f32.to_bits() } else { n.to_bits() };
                                tab.nums.get(&bits).copied().unwrap_or(tab.default_target)
                            }
                            Value::Text(t) => {
                                tab.strs.get(t.as_str()).copied().unwrap_or(tab.default_target)
                            }
                            _ => tab.default_target,
                        };
                        self.gc_truncate_roots(task, mark.0, mark.1, mark.2);
                        stmt_base = mark;
                        pc = target as usize;
                    }
                    Op::SwitchPop => {
                        let extra = lease.get();
                        let (mark, _) = extra.switch_vals.pop().unwrap();
                        self.gc_truncate_roots(task, mark.0, mark.1, mark.2);
                        stmt_base = mark;
                    }

                    Op::Spawn(spec_idx) => {
                        let sp = &cp.spawn_specs[spec_idx as usize];
                        let delay = if sp.has_delay {
                            stack.pop().unwrap().as_num().unwrap_or(0.0)
                        } else {
                            0.0
                        };
                        if !(delay < 0.0) && !(delay > 0.0) && self.should_queue_same_tick() {
                            self.queue_same_tick_spawn_compiled(f, cp, sp.block_idx, sp.ast_block);
                        } else {
                            vtry!(self.vm_spawn_compiled(f, cp, sp.block_idx, sp.ast_block, delay));
                            if delay < 0.0 && self.frame_src_deleted(f) { break 'step Ok(true); }
                        }
                    }
                    Op::Del => {
                        let v = stack.pop().unwrap();
                        vtry!(self.check_del_operand(&v));
                        if let Value::Ref(id) = self.live(v) {
                            let usr = f.usr.clone();
                            vtry!(self.delete_with_usr(id, usr));
                            if self.frame_src_deleted(f) { break 'step Ok(true); }
                        }
                    }
                    Op::DelSrc => {
                        let v = stack.pop().unwrap();
                        vtry!(self.check_del_operand(&v));
                        if let Value::Ref(id) = self.live(v) {
                            let usr = f.usr.clone();
                            vtry!(self.delete_with_usr(id, usr));
                            break 'step Ok(true);
                        }
                    }
                    Op::Crash(has_msg) => {
                        let msg = if has_msg {
                            self.flat(&stack.pop().unwrap()).to_string()
                        } else {
                            String::new()
                        };
                        break 'step err(msg);
                    }

                    Op::CallNative(nop, argc) => {
                        let base = stack.len() - argc as usize;
                        let out = vtry!(self.exec_native_op(f, nop, &stack[base..]));
                        stack.truncate(base);
                        stack.push(out);
                    }
                    Op::CallBuiltinSlice(packed) => {
                        let (si, argc) = unpack_u24_u8(packed);
                        let (_, name) = cp.syms[si];
                        let base = stack.len() - argc;
                        let out = vtry!(self.native_global_pos(f, name, &stack[base..]));
                        stack.truncate(base);
                        stack.push(out);
                    }
                    Op::CallGlobalPos(packed) => {
                        let (ic_idx, argc) = unpack_u24_u8(packed);
                        let base = stack.len() - argc;
                        let out = vtry!(self.vm_call_global_ic(f, cp, ic_idx, &stack[base..]));
                        stack.truncate(base);
                        stack.push(out);
                    }
                    Op::CallUnscopedPos(packed) => {
                        let (ic_idx, argc) = unpack_u24_u8(packed);
                        let base = stack.len() - argc;
                        let out = vtry!(self.vm_call_unscoped_ic(f, cp, ic_idx, &stack[base..]));
                        stack.truncate(base);
                        stack.push(out);
                    }
                    Op::SelfMethod0(ic) | Op::SlotMethod0(_, ic) => {
                        let recv = match op {
                            Op::SlotMethod0(slot, _) => self.vm_load_slot(&f.slot_locals[slot as usize]),
                            _ => self.read_frame_src(f),
                        };
                        stack.push(vtry!(self.vm_call_ic(cp, ic, recv, &[], f.usr.clone())));
                    }
                    Op::CallProcPos(packed) => {
                        let (ic_idx, argc) = unpack_u24_u8(packed);
                        let base = stack.len() - argc;
                        let recv = std::mem::replace(&mut stack[base - 1], Value::Null);
                        let out = vtry!(self.vm_call_ic(cp, ic_idx as u32, recv, &stack[base..], f.usr.clone()));
                        stack.truncate(base - 1);
                        stack.push(out);
                    }
                    Op::CallSelfPos(argc) => {
                        let base = stack.len() - argc as usize;
                        let out = vtry!(self.call_self_pos(f, &stack[base..]));
                        stack.truncate(base);
                        stack.push(out);
                    }
                    Op::CallParentPos(argc) => {
                        let out = if argc == 0xFF {
                            vtry!(self.call_compiled_parent(cp, f, None))
                        } else {
                            let base = stack.len() - argc as usize;
                            let res = vtry!(self.call_compiled_parent(cp, f, Some(&stack[base..])));
                            stack.truncate(base);
                            res
                        };
                        stack.push(out);
                    }
                    Op::BeginArgs => lease.get().arg_groups.push(Vec::new()),
                    Op::AppendArg(name) => {
                        let extra = lease.get();
                        let key = name.checked_sub(1).map(|idx| cp.syms[idx as usize].1.to_owned());
                        extra.arg_groups.last_mut().unwrap().push((key, stack.pop().unwrap()));
                    }
                    Op::SpreadArgs => {
                        let extra = lease.get();
                        self.vm_expand_args(stack.pop().unwrap(), extra.arg_groups.last_mut().unwrap());
                    }
                    Op::SaveArgs(idx) => {
                        let extra = lease.get();
                        let args = take_named_args(&cp.named_calls[idx as usize], &mut stack, &mut extra.arg_groups);
                        extra.arg_groups.push(args);
                    }
                    Op::ExternalLibrary => {
                        let value = stack.pop().unwrap();
                        stack.push(Value::str(&self.flat(&value)));
                    }
                    Op::ExternalTarget(has_library) => {
                        let func = stack.pop().unwrap();
                        let target = if has_library {
                            let library = stack.pop().unwrap();
                            Value::External(Rc::new((self.flat(&library).to_string(), self.flat(&func).to_string())))
                        } else if matches!(func, Value::External(_)) {
                            func
                        } else {
                            break 'step err("Invalid external function reference");
                        };
                        stack.push(target);
                    }
                    Op::DynamicCall(idx) => {
                        let sp = &cp.named_calls[idx as usize];
                        let out = match &sp.keys {
                            Some(keys) if keys.iter().all(Option::is_none) => {
                                let selector = lease.get().arg_groups.pop().unwrap();
                                let base = stack.len() - keys.len();
                                let res = self.dynamic_call_pos(f, &selector, &stack[base..]);
                                stack.truncate(base);
                                res
                            }
                            Some(_) => {
                                let args = take_named_args(sp, &mut stack, &mut lease.get().arg_groups);
                                let selector = lease.get().arg_groups.pop().unwrap();
                                self.dynamic_call(f, &selector, args)
                            }
                            None => {
                                let args = lease.get().arg_groups.pop().unwrap();
                                let selector = lease.get().arg_groups.pop().unwrap();
                                if args.iter().all(|(k, _)| k.is_none()) {
                                    let pos: smallvec::SmallVec<[Value; 8]> =
                                        args.into_iter().map(|(_, v)| v).collect();
                                    self.dynamic_call_pos(f, &selector, &pos)
                                } else {
                                    self.dynamic_call(f, &selector, args)
                                }
                            }
                        };
                        stack.push(vtry!(out));
                    }
                    Op::CallUnscopedNamed(idx) | Op::CallGlobalNamed(idx) | Op::CallProcNamed(idx)
                    | Op::CallSelfNamed(idx) | Op::CallParentNamed(idx)
                    | Op::ExternalCall(idx) | Op::NewMiniNamed(idx) => {
                        let sp = &cp.named_calls[idx as usize];
                        let args = take_named_args(sp, &mut stack, &mut lease.get().arg_groups);
                        let out = match op {
                            Op::CallUnscopedNamed(_) => self.call_unscoped_named(f, sp.sym, sp.name, args),
                            Op::CallGlobalNamed(_) => self.call_global_pub(f, sp.name, args),
                            Op::CallSelfNamed(_) => self.invoke(cp.ty, cp.idx, cp.pname, f.src.clone(), f.usr.clone(), args),
                            Op::CallParentNamed(_) => match self.parent_proc(cp.ty, cp.idx, cp.pname) {
                                Some((ty, idx)) => self.invoke(ty, idx, cp.pname, f.src.clone(), f.usr.clone(), args),
                                None => Ok(Value::Null),
                            },
                            Op::ExternalCall(_) => {
                                let Value::External(target) = stack.pop().unwrap() else { unreachable!() };
                                let values: Vec<_> = args.into_iter().map(|(_, v)| v).collect();
                                self.call_ext(&target.0, &target.1, &values, f.usr.clone())
                            }
                            Op::NewMiniNamed(_) => {
                                let target = stack.pop().unwrap();
                                match self.resolve_new_type(&target) {
                                    Ok(ty) => self.new_value(ty, CallArgs::Named(args), f.usr.clone(), None),
                                    Err(e) => Err(e),
                                }
                            }
                            _ => self.call_proc_args(stack.pop().unwrap(), sp.sym, sp.name, CallArgs::Named(args), f.usr.clone()),
                        };
                        stack.push(vtry!(out));
                    }

                    Op::CopyLiteralList(idx) => {
                        let list = cp.literal_lists[idx as usize].copy();
                        stack.push(Value::List(ListCell::new_rc(list)));
                    }
                    Op::MakeListPos(0) => {
                        stack.push(Value::List(ListCell::new_rc(DmList::default())));
                    }
                    Op::MakeListPos(1) => {
                        let item = stack.pop().unwrap();
                        let mut list = DmList::default();
                        list.items.push(item);
                        stack.push(Value::List(ListCell::new_rc(list)));
                    }
                    Op::MakeListPos(n) => {
                        let base = stack.len() - n as usize;
                        let mut list = DmList::default();
                        list.items.extend(stack.drain(base..));
                        stack.push(Value::List(ListCell::new_rc(list)));
                    }
                    Op::MakeListSpec(idx) => {
                        let spec = &cp.list_specs[idx as usize];
                        let total: usize = spec.is_assoc.iter().map(|&a| if a { 2 } else { 1 }).sum();
                        let base = stack.len() - total;
                        let mut drained = stack.drain(base..);
                        let mut list = DmList::default();
                        list.items = smallvec::SmallVec::with_capacity(spec.is_assoc.len());
                        if spec.is_alist {
                            let mut has_refs = false;
                            let mut all_refs_live = true;
                            list.init_alist(false, self.obj_del_epoch);
                            for &is_assoc in spec.is_assoc.iter() {
                                if is_assoc {
                                    let k = drained.next().unwrap();
                                    let v = drained.next().unwrap();
                                    let key_is_live = match &k {
                                        Value::Ref(id) => {
                                            has_refs = true;
                                            let live = self.obj(*id).is_some();
                                            all_refs_live &= live;
                                            live
                                        }
                                        _ => true,
                                    };
                                    list.put_alist_assoc(&k, v, key_is_live, || {});
                                } else {
                                    let v = drained.next().unwrap();
                                    if !list.contains(&v) {
                                        let key_is_live = match &v {
                                            Value::Ref(id) => {
                                                has_refs = true;
                                                let live = self.obj(*id).is_some();
                                                all_refs_live &= live;
                                                live
                                            }
                                            _ => true,
                                        };
                                        list.push_alist_entry_unchecked(v, Value::Null, key_is_live);
                                    }
                                }
                            }
                            list.init_alist(
                                has_refs,
                                if !has_refs || all_refs_live { self.obj_del_epoch } else { 0 },
                            );
                            drop(drained);
                            let lr = ListCell::new_rc(list);
                            if has_refs {
                                let ref_keys: Vec<Value> = lr
                                    .borrow()
                                    .items
                                    .iter()
                                    .filter(|v| matches!(v, Value::Ref(_)))
                                    .cloned()
                                    .collect();
                                for k in &ref_keys {
                                    self.register_alist_ref_key(&lr, k);
                                }
                            }
                            stack.push(Value::List(lr));
                        } else {
                            for &is_assoc in spec.is_assoc.iter() {
                                if is_assoc {
                                    let k = drained.next().unwrap();
                                    let v = drained.next().unwrap();
                                    let full_index = !matches!(k, Value::Pointer(_)) && list.fully_indexed();
                                    if list.assoc.upsert_value(&k, v).is_none()
                                        && (full_index || !list.items.iter().any(|item| item.list_eq(&k)))
                                    {
                                        list.items.push(k);
                                    }
                                } else {
                                    let v = drained.next().unwrap();
                                    list.items.push(v);
                                }
                            }
                            drop(drained);
                            stack.push(Value::List(ListCell::new_rc(list)));
                        }
                    }
                    Op::InterpIcon => {
                        let v = stack.last_mut().unwrap();
                        *v = Value::Text(self.inline_icon(v));
                    }
                    Op::InterpStr(idx) | Op::PlainText(idx) => {
                        let is_interp = matches!(op, Op::InterpStr(_));
                        let extra = lease.get();
                        let spec = &cp.interps[idx as usize];
                        if is_interp && spec.count == 1 && !spec.pop_scope {
                            if let Some(Value::Text(input)) = stack.last_mut() {
                                if input.is_short_plain() {
                                    *input = spec.render_text(input.clone());
                                    break 'step Ok(false);
                                }
                            }
                        }
                        let base = stack.len() - spec.count;
                        let (overloaded, _roots) = if self.any_op_stringify && spec.count > 1 {
                            self.root_stringified(&stack[base..], &spec.template)
                        } else {
                            (self.any_op_stringify, None)
                        };
                        let mut args = Vec::with_capacity(spec.count);
                        for (i, v) in stack.drain(base..).enumerate() {
                            if overloaded && spec.template.shows_text(i) {
                                if let Value::Ref(id) = v {
                                    if let Some(ty) = self.obj(id).map(|o| o.ty) {
                                        if let Some((pt, pidx)) = self.find_proc(ty, "operator\"\"") {
                                            let t = vtry!(self.call_operator_text(pt, pidx, v.clone(), f.usr.clone()));
                                            if let Value::Text(txt) = t {
                                                args.push(self.interpolated_arg(&spec.template, &v, Some(txt)));
                                                continue;
                                            }
                                        }
                                    }
                                }
                            }
                            args.push(self.interpolated_arg(&spec.template, &v, None));
                        }
                        drop(_roots);
                        if spec.pop_scope {
                            if let Some(m) = extra.interp_marks.pop() {
                                self.gc_truncate_roots(task, m.0, m.1, m.2);
                            }
                        }
                        stack.push(Value::Text(Text::interp(spec.template.clone(), args)));
                    }
                    Op::NewPrefab(idx) | Op::NewImplicit(idx) => {
                        let extra = lease.get();
                        let sp = &cp.news[idx as usize];
                        let ov_base = stack.len() - sp.overrides.len();
                        if !sp.overrides.is_empty() {
                            let ovs: Vec<Value> = stack.drain(ov_base..).collect();
                            for (_, old) in std::mem::take(&mut self.prefab_overrides) {
                                self.gc_release(&old);
                            }
                            for ((sym, _), v) in sp.overrides.iter().zip(ovs) {
                                self.gc_retain(&v);
                                self.prefab_overrides.push((*sym, v));
                            }
                        }
                        let ty = sp.ty.unwrap();
                        let out = if let Some(idx) = sp.named {
                            let args = take_named_args(&cp.named_calls[idx as usize], &mut stack, &mut extra.arg_groups);
                            vtry!(self.new_value(ty, CallArgs::Named(args), f.usr.clone(), None))
                        } else {
                            let arg_base = stack.len() - sp.argc as usize;
                            let out = vtry!(self.new_value(ty, CallArgs::Pos(&stack[arg_base..]), f.usr.clone(), None));
                            stack.truncate(arg_base);
                            out
                        };
                        stack.push(out);
                    }
                    Op::NewMiniExpr(argc) => {
                        let base = stack.len() - usize::from(argc) - 1;
                        let ty = match self.resolve_new_type(&stack[base]) {
                            Ok(ty) => ty,
                            Err(e) => break 'step Err(e),
                        };
                        let out = vtry!(self.new_value(ty, CallArgs::Pos(&stack[base + 1..]), f.usr.clone(), None));
                        stack.truncate(base);
                        stack.push(out);
                    }
                    Op::PickBranch(count) => {
                        pc += crate::natives::rand_below(count) as usize;
                    }
                    Op::PickWeighted(count) => {
                        pc += Self::vm_weighted_pick(&mut stack, count as usize);
                    }
                    Op::PickOne => {
                        let value = stack.pop().unwrap();
                        stack.push(vtry!(self.vm_pick_one(value)));
                    }
                    Op::Input(idx) => {
                        let out = vtry!(self.vm_input(f, cp, idx as usize, &mut stack, &mut lease));
                        stack.push(out);
                    }
                    Op::Locate(has_container) => {
                        let container = has_container.then(|| stack.pop().unwrap());
                        let needle = stack.pop().unwrap();
                        stack.push(self.vm_locate(&needle, container));
                    }
                    Op::LocateArgs(spec) | Op::LocateArgsIn(spec) => {
                        let extra = lease.get();
                        let args = take_named_args(&cp.named_calls[spec as usize], &mut stack, &mut extra.arg_groups);
                        let implied = stack.pop().unwrap();
                        let coords = args.len() == 3;
                        let value = if coords {
                            let coord = |i: usize| args[i].1.as_num().unwrap_or(0.0) as i32;
                            self.grid.get(&(coord(0), coord(1), coord(2))).copied().map_or(Value::Null, Value::Ref)
                        } else {
                            let mut values = args.into_iter().map(|(_, v)| v);
                            let first = values.next().unwrap_or(implied);
                            if matches!(op, Op::LocateArgsIn(_)) { first } else { self.vm_locate(&first, values.next()) }
                        };
                        stack.push(value);
                        if matches!(op, Op::LocateArgsIn(_)) { stack.push(Value::bool(!coords)); }
                    }
                    Op::LocateCoords => {
                        let z = stack.pop().unwrap().as_num().unwrap_or(0.0) as i32;
                        let y = stack.pop().unwrap().as_num().unwrap_or(0.0) as i32;
                        let x = stack.pop().unwrap().as_num().unwrap_or(0.0) as i32;
                        stack.push(self.grid.get(&(x, y, z)).map_or(Value::Null, |id| Value::Ref(*id)));
                    }

                    Op::EvalExpr(idx) => {
                        if vm_stats_enabled() { self.vm_stats.count("ast", expr_reason(cp.exprs[idx as usize])); }
                        let out = vtry!(self.eval(f, cp.exprs[idx as usize]));
                        stack.push(out);
                    }
                    Op::ExecAssign(idx) => {
                        let sp = &cp.assigns[idx as usize];
                        if vm_stats_enabled() {
                            let reason = match sp.op {
                                AssignOp::AndAssign => "&&=",
                                AssignOp::OrAssign => "||=",
                                AssignOp::AssignInto => ":=",
                                _ => "assignment",
                            };
                            self.vm_stats.count("ast", reason);
                        }
                        let out = vtry!(self.assign(f, sp.op, sp.lhs, sp.rhs));
                        stack.push(out);
                    }
                    Op::InitialField(idx) => {
                        let base = stack.pop().unwrap();
                        let (sym, name) = cp.syms[idx as usize];
                        let value = match base {
                            Value::Path(_) => vtry!(self.get_var_sym(&base, sym)),
                            Value::Null => Value::Null,
                            Value::List(ref l) => vtry!(self.initial_list_var(l, name)),
                            _ => match self.type_of_value(&base) {
                                Some(t) => vtry!(self.initial_type_var(t, name)),
                                None => Value::Null,
                            },
                        };
                        stack.push(value);
                    }
                    Op::InitialIdent(idx) => {
                        let (sym, name) = cp.syms[idx as usize];
                        let value = match vtry!(self.initial_src_var(f, sym)) {
                            Some(value) => value,
                            None => {
                                let place = vtry!(self.ident_place_read_sym(f, sym, name));
                                vtry!(self.read(f, &place))
                            }
                        };
                        stack.push(value);
                    }
                    Op::InitialIndex => {
                        let idx = stack.pop().unwrap();
                        let base = stack.pop().unwrap();
                        stack.push(vtry!(self.initial_index(&base, &idx)));
                    }
                    Op::AstIssaved(idx) => {
                        self.vm_stats.count("ast", "issaved");
                        let e = cp.exprs[idx as usize];
                        let p = vtry!(self.place_of(f, e));
                        let b = self.saved_place(&p);
                        stack.push(Value::bool(b));
                    }
                    Op::IsTypeDeclared(idx) => {
                        let value = stack.pop().unwrap();
                        let found = match self.expr_decl_type(f, cp.exprs[idx as usize]) {
                            Some(ty) => self.istype(&value, ty),
                            None => !matches!(value, Value::Null),
                        };
                        stack.push(Value::bool(found));
                    }
                    Op::SavefileRShift(idx) => {
                        self.vm_stats.count("ast", "savefile-shift");
                        let sp = &cp.assigns[idx as usize];
                        let out = vtry!(self.eval_rshift_or_savefile(f, sp.lhs, sp.rhs));
                        stack.push(out);
                    }

                    Op::ReturnDefault => {
                        *default_result.take().expect("parameter default block") = stack.pop();
                        break 'step Ok(true);
                    }
                    Op::Ret => {
                        let v = stack.pop().unwrap_or(Value::Null);
                        if v.is_gc() {
                            self.gc_retain(&v);
                        }
                        let old = std::mem::replace(&mut f.dot, v);
                        if old.is_gc() {
                            self.gc_release(&old);
                        }
                        break 'step Ok(true);
                    }
                    Op::RetVoid => {
                        break 'step Ok(true);
                    }
                }
                Ok(false)
            };

            match step_res {
                Ok(true) => {
                    self.recycle_value_vec(stack);
                    return Ok(());
                }
                Ok(false) => {
                    // Include conditional back edges and heat gained by nested calls.
                    // JIT compilation has its own threshold, often higher than
                    // the quickening threshold. Keep counting even after quickening.
                    if pc <= op_pc && (cfg!(feature = "jit") || !hot) {
                        let heat = cp.heat.get();
                        if heat < 1_000_000 {
                            cp.heat.set(heat + 1);
                        }
                        hot = cp.heat.get() >= QUICKEN_HEAT_THRESHOLD;
                        #[cfg(feature = "jit")]
                        if std::ptr::eq(blk, &cp.main)
                            && stack.is_empty()
                            && (pc >= 64 || (cp.osr_rejected_mask.get() & (1u64 << pc)) == 0)
                            && jit_enabled()
                            && cp.heat.get() >= jit_threshold()
                            && lease.0.as_ref().is_none_or(|extra| {
                                extra.try_stack.is_empty()
                                    && extra.places.is_empty()
                                    && extra.arg_groups.is_empty()
                                    && extra.implied_types.is_empty()
                                    && extra.iters.is_empty()
                                    && extra.switch_vals.is_empty()
                                    && extra.scope_marks.is_empty()
                                    && extra.interp_marks.is_empty()
                            })
                            && self.gc_root_lens(task) == stmt_base
                        {
                            if let Some((exit_pc, out_loc)) = vm_jit::try_exec_osr(
                                self,
                                f,
                                cp,
                                pc,
                                op_pc,
                                ranges.last_mut_opt(),
                                cur_loc_idx,
                            ) {
                                pc = exit_pc;
                                cur_loc_idx = out_loc;
                                deletions = self.deleted_count;
                            }
                        }
                    }
                }
                Err(mut e) => {
                    if e.loc.is_none() {
                        if let Some(li) = cur_loc_idx {
                            e.loc = Some(blk.locs[li as usize]);
                        }
                    }
                    if let Some(handler) = lease.0.as_mut().filter(|_| !e.reported).and_then(|state| state.try_stack.pop()) {
                        let extra = lease.get();
                        self.enter_frame_catch(f);
                        let exc = self.make_exception(&e);
                        pending_exc = Some(exc);
                        self.try_depth = entry_try_depth + extra.try_stack.len();

                        // Unwind stack & scopes to catch handler entry depth.
                        stack.truncate(handler.stack_len);
                        extra.arg_groups.truncate(handler.arg_depth);
                        extra.places.truncate(handler.place_depth);
                        extra.implied_types.truncate(handler.implied_depth);
                        f.implied = handler.implied;
                        f.in_try = handler.in_try;
                        ranges.truncate(handler.range_depth);
                        if extra.iters.len() > handler.iter_depth
                            || extra.switch_vals.len() > handler.switch_depth
                            || extra.interp_marks.len() > handler.interp_depth
                        {
                            // Pop all scopes back down to earliest popped root mark.
                            let mut earliest: Option<(usize, usize, usize)> = None;
                            while extra.switch_vals.len() > handler.switch_depth {
                                let (m, _) = extra.switch_vals.pop().unwrap();
                                earliest = Some(earliest.map_or(m, |cur| (cur.0.min(m.0), cur.1.min(m.1), cur.2.min(m.2))));
                            }
                            while extra.iters.len() > handler.iter_depth {
                                match extra.iters.pop() {
                                    Some(IterState::List { items, .. }) => self.recycle_value_vec(items),
                                    Some(IterState::Datums { clear_slot: Some(slot), .. }) => {
                                        f.clear_slot_declared(slot as usize);
                                    }
                                    _ => {}
                                }
                                if let Some(m) = extra.scope_marks.pop() {
                                    earliest = Some(earliest.map_or(m, |cur| (cur.0.min(m.0), cur.1.min(m.1), cur.2.min(m.2))));
                                }
                            }
                            while extra.interp_marks.len() > handler.interp_depth {
                                let m = extra.interp_marks.pop().unwrap();
                                earliest = Some(earliest.map_or(m, |cur| (cur.0.min(m.0), cur.1.min(m.1), cur.2.min(m.2))));
                            }
                            if let Some(m) = earliest {
                                self.gc_truncate_roots(task, m.0, m.1, m.2);
                                stmt_base = m;
                            }
                        }
                        pc = handler.catch_pc;
                        continue;
                    }
                    self.recycle_value_vec(stack);
                    return Err(e);
                }
            }
        }
    }

    /// Whether any value has `operator""`. Temporarily roots waiting GC values while earlier ones run.
    #[inline(never)]
    fn root_stringified(&mut self, values: &[Value], template: &crate::text::Template) -> (bool, Option<crate::gc::TemporaryRoots>) {
        let Some(first) = values.iter().enumerate().position(|(i, v)| template.shows_text(i) && self.overload(v, "operator\"\"")) else {
            return (false, None);
        };
        let tail = &values[first + 1..];
        if !tail.iter().any(Value::is_gc) {
            return (true, None);
        }
        let roots = crate::gc::TemporaryRoots::new(self);
        for v in tail {
            if v.is_gc() {
                self.gc_push_expression_root(v.clone());
            }
        }
        (true, Some(roots))
    }

    #[inline]
    fn vm_set_index(&mut self, f: &mut Frame, base: Value, idx: Value, mut val: Value) -> RtResult<()> {
        if let (Value::List(l), Value::Num(n)) = (&base, &idx) {
            if val.is_gc() {
                let ok = {
                    let b = l.borrow();
                    let i = *n as usize;
                    b.is_plain() && b.assoc.is_empty() && *n >= 1.0 && i <= b.items.len()
                };
                if ok {
                    let mode = self.gc_list_mode(l);
                    self.gc_retain_in_mode(l, mode, &val);
                    let old = std::mem::replace(&mut l.borrow_mut().items[*n as usize - 1], val);
                    if old.is_gc() {
                        self.gc_release_in_mode(mode, &old);
                    }
                    return Ok(());
                }
            } else {
                let replaced = {
                    let mut b = l.borrow_mut();
                    let i = *n as usize;
                    if b.is_plain() && b.assoc.is_empty() && *n >= 1.0 && i <= b.items.len() {
                        Some(std::mem::replace(
                            &mut b.items[i - 1],
                            std::mem::replace(&mut val, Value::Null),
                        ))
                    } else {
                        None
                    }
                };
                if let Some(old) = replaced {
                    if old.is_gc() {
                        let mode = self.gc_list_mode(l);
                        self.gc_release_in_mode(mode, &old);
                    }
                    return Ok(());
                }
            }
        }
        match base {
            // Keep the interpreter as the fallback for owners and
            // keys whose GC retention can recursively traverse containers.
            Value::List(l) if matches!(&idx, Value::Text(_) | Value::Ref(_) | Value::Path(_) | Value::Null)
                && l.borrow().is_plain() =>
            {
                self.gc_list_retain_item(&l, &val);
                let old = l.borrow_mut().put_plain_assoc(&idx, val, || self.gc_list_retain_item(&l, &idx));
                // A replaced value may alias the list. Release it after dropping RefMut.
                if let Some(old) = old {
                    if old.is_gc() {
                        self.gc_list_release_item(&l, &old);
                    }
                }
                Ok(())
            }
            Value::List(l) if l.borrow().is_clean_alist(self.obj_del_epoch) => {
                let key_is_live = match &idx {
                    Value::Ref(id) => self.obj(*id).is_some(),
                    _ => true,
                };
                self.gc_list_retain_item(&l, &val);
                let old = l.borrow_mut().put_alist_assoc(&idx, val, key_is_live, || {
                    self.gc_list_retain_item(&l, &idx);
                });
                if matches!(&idx, Value::Ref(_)) {
                    self.register_alist_ref_key(&l, &idx);
                }
                if let Some(old) = old {
                    self.gc_list_release_item(&l, &old);
                }
                Ok(())
            }
            Value::List(l) => self.write(f, &Place::ListIdx(l, idx), val),
            other @ Value::Ref(_)
                if self.savefile_id(&other).is_some() || self.overload(&other, "operator[]=") =>
            {
                self.write(f, &Place::OverloadIdx(other, idx), val)
            }
            _ => err("cannot write to indexed value in this type of list"),
        }
    }

    #[cold]
    #[inline(never)]
    fn vm_slot_compound_slow(
        &mut self,
        f: &mut Frame,
        cp: &CProc,
        s: u16,
        op: AssignOp,
        rhs: Value,
    ) -> RtResult<()> {
        let slot = s as usize;
        let value = self.vm_load_slot(&f.slot_locals[slot]);
        let place = Place::LocalSlot(s, cp.slot_syms[slot]);
        self.apply_compound_place(f, &place, op, value, rhs)?;
        Ok(())
    }

    #[inline(never)]
    fn vm_slot_add_list_slow(
        &mut self,
        f: &mut Frame,
        cp: &CProc,
        s: u16,
        rhs: Value,
    ) -> RtResult<Option<Op>> {
        let slot = s as usize;
        let rhs = if let Value::List(l) = &f.slot_locals[slot] {
            if !matches!(rhs, Value::List(_)) && !l.is_atom_view() {
                if !rhs.is_gc() {
                    let push_res = l.borrow_mut().try_push_plain(rhs);
                    match push_res {
                        Ok(()) => return Ok(Some(Op::SlotListPush(s))),
                        Err(rhs) => rhs,
                    }
                } else if l.borrow().is_plain() {
                    let mode = self.gc_list_mode(l);
                    if mode != crate::gc::GcListMode::None {
                        let l_ref = l.clone();
                        self.gc_retain_in_mode(&l_ref, mode, &rhs);
                        l_ref.borrow_mut().items.push(rhs);
                    } else {
                        l.borrow_mut().items.push(rhs);
                    }
                    return Ok(None);
                } else {
                    rhs
                }
            } else {
                rhs
            }
        } else {
            rhs
        };
        self.vm_slot_compound_slow(f, cp, s, AssignOp::AddAssign, rhs)?;
        Ok(None)
    }

    #[inline(never)]
    fn vm_slot_add_slot(
        &mut self,
        f: &mut Frame,
        cp: &CProc,
        dst: u16,
        src: u16,
    ) -> RtResult<Option<Op>> {
        let d = dst as usize;
        let s = src as usize;
        match &f.slot_locals[s] {
            Value::Num(b) => {
                let b = *b;
                match &mut f.slot_locals[d] {
                    Value::Num(a) => {
                        *a += b;
                        if d < f.arg_params && f.args_used.get() {
                            self.sync_arg_item(f, d, &f.slot_locals[d]);
                            return Ok(None);
                        }
                        return Ok(Some(Op::SlotAddSlotNum(dst, src)));
                    }
                    Value::Null => {
                        self.write_slot(f, d, Value::Num(b));
                        return Ok(None);
                    }
                    Value::List(l) if !l.is_atom_view() => {
                        if l.borrow_mut().try_push_plain(Value::Num(b)).is_ok() {
                            return Ok(Some(Op::SlotListPushSlot(dst, src)));
                        }
                    }
                    _ => {}
                }
                self.vm_slot_compound_slow(f, cp, dst, AssignOp::AddAssign, Value::Num(b))?;
                Ok(None)
            }
            Value::Null => {
                match &f.slot_locals[d] {
                    Value::Num(_) | Value::Null => return Ok(None),
                    Value::List(l)
                        if !l.is_atom_view()
                            && l.borrow_mut().try_push_plain(Value::Null).is_ok() =>
                    {
                        return Ok(Some(Op::SlotListPushSlot(dst, src)));
                    }
                    _ => {}
                }
                self.vm_slot_compound_slow(f, cp, dst, AssignOp::AddAssign, Value::Null)?;
                Ok(None)
            }
            _ => {
                let rhs = self.vm_load_slot(&f.slot_locals[s]);
                let rhs = if let Value::List(l) = &f.slot_locals[d] {
                    if !matches!(rhs, Value::List(_)) && !l.is_atom_view() {
                        if !rhs.is_gc() {
                            let push_res = l.borrow_mut().try_push_plain(rhs);
                            match push_res {
                                Ok(()) => return Ok(Some(Op::SlotListPushSlot(dst, src))),
                                Err(rhs) => rhs,
                            }
                        } else if l.borrow().is_plain() {
                            let mode = self.gc_list_mode(l);
                            if mode != crate::gc::GcListMode::None {
                                let l_ref = l.clone();
                                self.gc_retain_in_mode(&l_ref, mode, &rhs);
                                l_ref.borrow_mut().items.push(rhs);
                            } else {
                                l.borrow_mut().items.push(rhs);
                            }
                            return Ok(None);
                        } else {
                            rhs
                        }
                    } else {
                        rhs
                    }
                } else {
                    rhs
                };
                self.vm_slot_compound_slow(f, cp, dst, AssignOp::AddAssign, rhs)?;
                Ok(None)
            }
        }
    }

    #[inline(never)]
    fn vm_load_slot_index_slow(&mut self, f: &Frame, l_s: usize, i_s: usize) -> RtResult<Value> {
        let fast = match (&f.slot_locals[l_s], &f.slot_locals[i_s]) {
            (Value::List(l), Value::Num(_)) if !l.is_atom_view() => {
                let b = l.borrow();
                b.is_clean_alist(self.obj_del_epoch)
                    .then(|| b.get_plain_assoc(&f.slot_locals[i_s]).cloned().unwrap_or(Value::Null))
            }
            (Value::List(l), idx @ (Value::Text(_) | Value::Path(_))) if !l.is_atom_view() => {
                let b = l.borrow();
                (b.is_plain() || b.is_clean_alist(self.obj_del_epoch))
                    .then(|| b.get_plain_assoc(idx).cloned().unwrap_or(Value::Null))
            }
            (Value::List(l), idx @ Value::Ref(id)) if !l.is_atom_view() && self.obj(*id).is_some() => {
                let b = l.borrow();
                (b.is_plain() || b.is_clean_alist(self.obj_del_epoch))
                    .then(|| b.get_plain_assoc(idx).cloned().unwrap_or(Value::Null))
            }
            _ => None,
        };
        match fast {
            Some(v) => Ok(if v.is_gc() { self.live(v) } else { v }),
            None => {
                let base = self.vm_load_slot(&f.slot_locals[l_s]);
                let idx = self.vm_load_slot(&f.slot_locals[i_s]);
                self.index_value(&base, &idx)
            }
        }
    }

    #[inline(never)]
    fn vm_set_slot_index_slow(
        &mut self,
        f: &mut Frame,
        l_s: usize,
        i_s: usize,
        val: Value,
    ) -> RtResult<()> {
        if !val.is_gc() {
            if let (Value::List(l), idx @ (Value::Text(_) | Value::Path(_) | Value::Null)) =
                (&f.slot_locals[l_s], &f.slot_locals[i_s])
            {
                if !l.is_atom_view() && l.borrow().is_plain() {
                    let old = l.borrow_mut().put_plain_assoc(idx, val, || {});
                    if let Some(old) = old {
                        if old.is_gc() {
                            self.gc_list_release_item(l, &old);
                        }
                    }
                    return Ok(());
                }
            }
        }
        let base = self.vm_load_slot(&f.slot_locals[l_s]);
        let idx = self.vm_load_slot(&f.slot_locals[i_s]);
        self.vm_set_index(f, base, idx, val)
    }

    #[inline(always)]
    fn vm_load_slot(&self, value: &Value) -> Value {
        match value {
            Value::Num(n) => Value::Num(*n),
            Value::Null => Value::Null,
            Value::Path(p) => Value::Path(*p),
            Value::Ref(id) if self.obj(*id).is_some() => Value::Ref(*id),
            Value::Ref(_) => Value::Null,
            Value::List(l) if !l.is_atom_view() => Value::List(l.clone()),
            Value::List(_) => self.live(value.clone()),
            other => other.clone(),
        }
    }

    #[inline(always)]
    fn vm_is_plain_field_obj(&self, base: &Value) -> bool {
        let Value::Ref(id) = base else { return false };
        let Some(obj) = self.obj(*id) else {
            return false;
        };
        obj.kind.is_atom()
            || obj.kind == Kind::Client
            || (obj.kind == Kind::Datum
                && (self.type_flags.get(obj.ty.index()).copied().unwrap_or(0)
                    & (tflags::PIXLOC | tflags::SAVEFILE | tflags::VECTOR | tflags::DM_FILTER))
                    == 0)
    }

    /// Ultra-fast unboxed `f32` plain-field read using the FieldIC monomorphic head.
    /// Returns `Some(n)` iff receiver is a live plain atom/client/datum whose field value is `Value::Num(n)`.
    #[inline(always)]
    pub(crate) fn vm_read_num_field_ic(&self, cp: &CProc, ic_idx: u32, base: &Value) -> Option<f32> {
        let Value::Ref(id) = base else { return None };
        let obj = self.obj(*id)?;
        if !obj.kind.is_atom()
            && obj.kind != Kind::Client
            && !(obj.kind == Kind::Datum
                && (self.type_flags.get(obj.ty.index()).copied().unwrap_or(0)
                    & (tflags::PIXLOC | tflags::SAVEFILE | tflags::VECTOR | tflags::DM_FILTER))
                    == 0)
        {
            return None;
        }
        let (name, flags, slot0_ptr, slot0_idx) = cp.field_ics.read(ic_idx as usize, |ic| {
            (ic.sym, ic.flags, ic.syms_ptrs[0], ic.slots[0])
        });
        if (flags & FIELD_IC_PLAIN_READ) == 0 {
            return None;
        }
        if let Some(own_val) = obj.vars.get_own_sym(name) {
            return match own_val {
                Value::Num(n) => Some(*n),
                _ => None,
            };
        }
        let slot = if (flags & FIELD_IC_LOW_SYM) != 0 {
            obj.vars.defaults.low_slots().get(name.0 as usize).copied().unwrap_or(u16::MAX)
        } else {
            let syms_ptr = obj.vars.defaults.syms.as_ptr() as usize;
            if slot0_ptr == syms_ptr {
                slot0_idx
            } else if let Some(s) = cp.field_ics.update(ic_idx as usize, |ic| ic.probe(syms_ptr)) {
                s
            } else {
                let s = obj.vars.defaults.slot(name).unwrap_or(u16::MAX);
                cp.field_ics.update(ic_idx as usize, |ic| ic.insert(syms_ptr, s));
                s
            }
        };
        if slot != u16::MAX {
            if let Value::Num(n) = obj.vars.defaults.at(slot as usize) {
                return Some(*n);
            }
        }
        None
    }

    #[inline]
    fn vm_frame_field(&mut self, cp: &CProc, ic: u32, receiver: &Value) -> RtResult<Value> {
        if let Value::List(_) = receiver {
            let live = self.live(receiver.clone());
            return self.vm_get_field_ic(cp, ic, &live);
        }
        self.vm_field(cp, ic, receiver, true)
    }

    #[inline]
    fn vm_get_field_ic(&mut self, cp: &CProc, ic_idx: u32, base: &Value) -> RtResult<Value> {
        self.vm_field(cp, ic_idx, base, false)
    }

    #[inline]
    fn vm_field(&mut self, cp: &CProc, ic_idx: u32, base: &Value, frame_receiver: bool) -> RtResult<Value> {
        let (name, flags) = cp.field_ics.read(ic_idx as usize, |ic| (ic.sym, ic.flags));
        if let Value::List(list) = base {
            if name == sym::LEN {
                return Ok(Value::Num(self.list_len(list) as f32));
            }
        }
        let Value::Ref(id) = base else {
            return self.get_var_sym(base, name);
        };
        let obj = self.objs.get(id.0 as usize);
        #[cfg(test)]
        let obj = obj.or_else(|| self.test_high_objs.get(id).map(|o| o.as_ref()));
        let Some(obj) = obj else {
            return self.get_var_sym(if frame_receiver { &Value::Null } else { base }, name);
        };
        let ty = obj.ty;
        // Fast path for plain instance/default vars (the vast majority of reads).
        // Atoms can never carry Datum-only special flags (`PIXLOC|SAVEFILE|VECTOR|DM_FILTER`),
        // so we avoid indexing `self.type_flags` for all atoms.
        if (flags & FIELD_IC_PLAIN_READ) != 0
            && (obj.kind.is_atom()
                || obj.kind == Kind::Client
                || (obj.kind == Kind::Datum
                    && (self.type_flags.get(ty.index()).copied().unwrap_or(0)
                        & (tflags::PIXLOC | tflags::SAVEFILE | tflags::VECTOR | tflags::DM_FILTER))
                        == 0))
        {
            if let Some(own_val) = obj.vars.get_own_sym(name) {
                if vm_stats_enabled() { self.vm_stats.field_ic_hits += 1; }
                if matches!(own_val, Value::LazyEmptyList) {
                    return Ok(self.materialize_empty_list_var(*id, name));
                }
                let value = own_val.clone();
                return Ok(if value.is_gc() { self.live(value) } else { value });
            }
            let slot = if (flags & FIELD_IC_LOW_SYM) != 0 {
                if vm_stats_enabled() { self.vm_stats.field_ic_hits += 1; }
                obj.vars.defaults.low_slots().get(name.0 as usize).copied().unwrap_or(u16::MAX)
            } else {
                let syms_ptr = obj.vars.defaults.syms.as_ptr() as usize;
                if let Some(s) = cp.field_ics.update(ic_idx as usize, |ic| ic.probe(syms_ptr)) {
                    if vm_stats_enabled() { self.vm_stats.field_ic_hits += 1; }
                    s
                } else {
                    let s = obj.vars.defaults.slot(name).unwrap_or(u16::MAX);
                    cp.field_ics.update(ic_idx as usize, |ic| ic.insert(syms_ptr, s));
                    if vm_stats_enabled() { self.vm_stats.field_ic_misses += 1; }
                    s
                }
            };
            if slot != u16::MAX {
                let val = obj.vars.defaults.at(slot as usize);
                if matches!(val, Value::LazyEmptyList) {
                    return Ok(self.materialize_empty_list_var(*id, name));
                }
                let value = val.clone();
                return Ok(if value.is_gc() { self.live(value) } else { value });
            }
            return self.get_var_sym(base, name);
        }
        // The runtime type of a non-appearance datum/atom is immutable, and
        // atom `loc` / `x` / `y` / `z` are stored directly without VarStore lookup.
        if name == sym::TYPE && !matches!(obj.kind, Kind::Appearance) && self.ty_dm_filter != Some(ty) {
            return Ok(Value::Path(ty));
        }
        if name == sym::LOC && obj.kind.is_atom() {
            return Ok(obj.loc.map(|l| self.live(Value::Ref(l))).unwrap_or(Value::Null));
        }
        if matches!(name, sym::X | sym::Y | sym::Z) && obj.kind.is_atom() {
            let (x, y, z) = match obj.kind {
                Kind::Turf => obj.xyz,
                Kind::Area => {
                    let xyz = self.atom_var_coords(*id);
                    if xyz.2 == 0 { return Ok(Value::Null) }
                    xyz
                }
                _ => obj
                    .loc
                    .and_then(|loc| self.obj(loc))
                    .filter(|lo| lo.kind == Kind::Turf)
                    .map(|lo| lo.xyz)
                    .unwrap_or((0, 0, 0)),
            };
            return Ok(Value::Num(match name {
                sym::X => x,
                sym::Y => y,
                _ => z,
            } as f32));
        }
        if name == sym::ALPHA && obj.kind.is_atom() {
            if !matches!(obj.vars.get_sym(sym::COLOR), Some(Value::List(_))) {
                if let Some(v) = obj.vars.get_sym(sym::ALPHA) {
                    return Ok(if v.is_gc() { self.live(v.clone()) } else { v.clone() });
                }
            }
        }
        if name == sym::TRANSFORM && obj.kind.is_atom() {
            let m = match obj.vars.get_sym(sym::TRANSFORM) {
                Some(Value::Ref(mid)) => {
                    let mid = *mid;
                    if self.obj(mid).is_some_and(|mo| self.has_type_flag(mo.ty, tflags::MATRIX)) {
                        self.mat_of(mid)
                    } else {
                        crate::natives::matrix::IDENTITY
                    }
                }
                Some(v @ Value::List(_)) => {
                    let v = v.clone();
                    self.as_matrix(&v).unwrap_or(crate::natives::matrix::IDENTITY)
                }
                _ => crate::natives::matrix::IDENTITY,
            };
            return self.new_matrix(m);
        }
        self.get_var_sym(base, name)
    }

    /// Monomorphic own-slot numeric write/compound fast path for `FIELD_IC_PURE_DATA` fields.
    /// Zero GC retain/release, zero `VarLayout` lookup on L1 hit, zero `TypeDefaults` probe,
    /// zero `is_const_member_sym` lookup. Falls back (`None`) on first write (promoting default -> own)
    /// or any type/object/trace mismatch.
    #[inline(always)]
    pub(crate) fn vm_try_pure_num_field_update(
        &mut self,
        cp: &CProc,
        ic_idx: usize,
        id: ObjId,
        rhs: f32,
        op: Option<AssignOp>,
    ) -> Option<f32> {
        let (sym, flags, cached_layout, cached_slot) = cp.field_ics.read(ic_idx, |ic| {
            (ic.sym, ic.flags, ic.own_layout_word, ic.own_slot)
        });
        if (flags & FIELD_IC_PURE_DATA) == 0 || crate::interp::trace_write_active() {
            return None;
        }
        if !matches!(
            op,
            None | Some(
                AssignOp::AddAssign
                    | AssignOp::SubAssign
                    | AssignOp::MulAssign
                    | AssignOp::DivAssign
                    | AssignOp::BitAndAssign
                    | AssignOp::BitOrAssign
                    | AssignOp::BitXorAssign
            )
        ) || (matches!(op, Some(AssignOp::DivAssign)) && rhs == 0.0)
        {
            return None;
        }
        let type_flags_slice = &self.type_flags;
        let obj_opt = {
            let o = self.objs.get_mut(id.0 as usize);
            #[cfg(test)]
            let o = o.or_else(|| self.test_high_objs.get_mut(&id).map(|b| b.as_mut()));
            o
        };
        let obj = obj_opt?;
        let plain_obj = obj.kind.is_atom()
            || (obj.kind == Kind::Datum
                && (type_flags_slice.get(obj.ty.index()).copied().unwrap_or(0)
                    & PLAIN_DATUM_DISALLOWED_FLAGS)
                    == 0);
        if !plain_obj {
            return None;
        }
        if cached_layout != 0 {
            if let Some(next) = obj.vars.try_update_own_num_slot(
                sym,
                cached_layout,
                cached_slot as usize,
                |a| apply_pure_num_assign(a, rhs, op).unwrap_or(a),
            ) {
                if vm_stats_enabled() { self.vm_stats.field_ic_hits += 1; }
                return Some(next);
            }
        }
        // L2: field is already in `own` under a new/unseen `VarLayout` — cache `(layout_word, slot)`.
        let slot = obj.vars.lookup_own_slot(sym)?;
        let layout_word = obj.vars.own.layout_raw_word();
        let next = obj.vars.try_update_own_num_at(slot, |a| {
            apply_pure_num_assign(a, rhs, op).unwrap_or(a)
        })?;
        if slot < u16::MAX as usize {
            cp.field_ics.update(ic_idx, |ic| ic.set_own_cache(layout_word, slot as u16));
        }
        if vm_stats_enabled() { self.vm_stats.field_ic_hits += 1; }
        Some(next)
    }

    #[inline]
    fn vm_set_field_ic(&mut self, cp: &CProc, ic_idx: u32, base: Value, mut val: Value) -> RtResult<()> {
        let (name, flags) = cp.field_ics.read(ic_idx as usize, |ic| (ic.sym, ic.flags));
        if !crate::interp::trace_write_active() {
            if let Value::Ref(id) = base {
                if (flags & (FIELD_IC_PLAIN_WRITE | FIELD_IC_NOT_CONST))
                    == (FIELD_IC_PLAIN_WRITE | FIELD_IC_NOT_CONST)
                {
                    if (flags & FIELD_IC_CONVERTS) != 0 && !crate::interp::kept_as_written(name, &val) {
                        if let Some(obj) = self.obj(id) {
                            let (kind, ty) = (obj.kind, obj.ty);
                            let type_flags = self.type_flags.get(ty.index()).copied().unwrap_or(0);
                            val = self.stored_value(kind, type_flags, name, val);
                        }
                    }
                    let is_light = crate::interp::VarStore::is_light_sym(name);
                    let val_is_gc = val.is_gc();
                    if val_is_gc {
                        self.gc_retain(&val);
                    }
                    let type_flags_slice = &self.type_flags;
                    let obj_opt = {
                        let o = self.objs.get_mut(id.0 as usize);
                        #[cfg(test)]
                        let o = o.or_else(|| self.test_high_objs.get_mut(&id).map(|b| b.as_mut()));
                        o
                    };
                    let mut wrote_kind: Option<(Kind, Option<Value>)> = None;
                    let mut unstored_val: Option<Value> = None;
                    if let Some(obj) = obj_opt {
                        let kind = obj.kind;
                        let plain_obj = kind.is_atom()
                            || (kind == Kind::Datum
                                && (type_flags_slice.get(obj.ty.index()).copied().unwrap_or(0)
                                    & (tflags::PIXLOC | tflags::SAVEFILE | tflags::VECTOR | tflags::DM_FILTER))
                                    == 0);
                        if plain_obj {
                            match obj.vars.try_replace_own_sym(name, val, !is_light) {
                                Ok(old) => {
                                    if vm_stats_enabled() { self.vm_stats.field_ic_hits += 1; }
                                    wrote_kind = Some((kind, Some(old)));
                                }
                                Err(returned_val) => {
                                    let exists = if (flags & FIELD_IC_LOW_SYM) != 0 {
                                        if vm_stats_enabled() { self.vm_stats.field_ic_hits += 1; }
                                        obj.vars.defaults.low_slots().get(name.0 as usize).copied().unwrap_or(u16::MAX) != u16::MAX
                                    } else {
                                        let syms_ptr = obj.vars.defaults.syms.as_ptr() as usize;
                                        let slot = if let Some(s) = cp.field_ics.update(ic_idx as usize, |ic| ic.probe(syms_ptr)) {
                                            if vm_stats_enabled() { self.vm_stats.field_ic_hits += 1; }
                                            s
                                        } else {
                                            let s = obj.vars.defaults.slot(name).unwrap_or(u16::MAX);
                                            cp.field_ics.update(ic_idx as usize, |ic| ic.insert(syms_ptr, s));
                                            if vm_stats_enabled() { self.vm_stats.field_ic_misses += 1; }
                                            s
                                        };
                                        slot != u16::MAX
                                    };
                                    if exists {
                                        let old = obj.vars.insert_sym_inner(name, returned_val, !is_light);
                                        wrote_kind = Some((kind, old));
                                    } else {
                                        unstored_val = Some(returned_val);
                                    }
                                }
                            }
                        } else {
                            unstored_val = Some(val);
                        }
                    } else {
                        unstored_val = Some(val);
                    }
                    if let Some((kind, old)) = wrote_kind {
                        if is_light && kind.is_atom() {
                            if let Some(pos) = self.coords(id) {
                                self.grid.bump_chunk_light_rev(pos);
                            }
                        }
                        if crate::interp::VarStore::is_visual_sym(name) {
                            self.mark_replay_dirty(id);
                        }
                        if kind.is_movable()
                            && matches!(name, sym::PIXEL_X | sym::PIXEL_Y | sym::PIXEL_W | sym::PIXEL_Z)
                            && !self.ext.oversized_entries.is_empty()
                            && self.ext.oversized_entries.contains_key(&id)
                        {
                            self.sync_oversized_transform(id);
                        }
                        if let Some(old) = old {
                            if old.is_gc() {
                                self.gc_release(&old);
                            }
                        }
                        return Ok(());
                    }
                    val = unstored_val.unwrap();
                    if val_is_gc {
                        self.gc_release(&val);
                    }
                } else if matches!(name, sym::DIR | sym::ALPHA | sym::OPACITY)
                    && (flags & FIELD_IC_NOT_CONST) != 0
                    && !self.static_member_names.contains(&name)
                {
                    let obj_opt = {
                        let o = self.objs.get_mut(id.0 as usize);
                        #[cfg(test)]
                        let o = o.or_else(|| self.test_high_objs.get_mut(&id).map(|b| b.as_mut()));
                        o
                    };
                    if let Some(obj) = obj_opt {
                        if obj.kind.is_atom() {
                            match name {
                                sym::DIR => {
                                    let dir = val.as_num().unwrap_or_default() as u8;
                                    if dir == 0
                                        || matches!(obj.vars.get_sym(sym::DIR), Some(Value::Num(n)) if *n == f32::from(dir))
                                    {
                                        return Ok(());
                                    }
                                    obj.dir_mode.set_overridden(true);
                                    let new_v = Value::Num(f32::from(dir));
                                    let old = match obj.vars.try_replace_own_sym(sym::DIR, new_v, true) {
                                        Ok(old) => Some(old),
                                        Err(v) => obj.vars.insert_sym_inner(sym::DIR, v, true),
                                    };
                                    self.mark_replay_dirty(id);
                                    if let Some(old) = old {
                                        if old.is_gc() { self.gc_release(&old); }
                                    }
                                    return Ok(());
                                }
                                sym::ALPHA => {
                                    if !matches!(obj.vars.get_sym(sym::COLOR), Some(Value::List(_))) {
                                        let alpha = (val.as_num().unwrap_or(0.0) as i32).clamp(0, 255) as f32;
                                        let new_v = Value::Num(alpha);
                                        let old = match obj.vars.try_replace_own_sym(sym::ALPHA, new_v, true) {
                                            Ok(old) => Some(old),
                                            Err(v) => obj.vars.insert_sym_inner(sym::ALPHA, v, true),
                                        };
                                        self.mark_replay_dirty(id);
                                        if let Some(old) = old {
                                            if old.is_gc() { self.gc_release(&old); }
                                        }
                                        return Ok(());
                                    }
                                }
                                sym::OPACITY => {
                                    let new_op = f32::from(val.truthy());
                                    if matches!(obj.vars.get_sym(sym::OPACITY), Some(Value::Num(n)) if *n == new_op) {
                                        return Ok(());
                                    }
                                    let new_v = Value::Num(new_op);
                                    let old = match obj.vars.try_replace_own_sym(sym::OPACITY, new_v, true) {
                                        Ok(old) => Some(old),
                                        Err(v) => obj.vars.insert_sym_inner(sym::OPACITY, v, true),
                                    };
                                    self.invalidate_atom_opacity(id);
                                    self.mark_replay_dirty(id);
                                    if let Some(old) = old {
                                        if old.is_gc() { self.gc_release(&old); }
                                    }
                                    return Ok(());
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        self.set_var_sym(&base, name, val)
    }

    #[inline]
    fn vm_call_global_ic(
        &mut self,
        f: &mut Frame,
        cp: &CProc,
        ic_idx: usize,
        args: &[Value],
    ) -> RtResult<Value> {
        let (sym, name, cached) = cp.global_call_ics.read(ic_idx, |ic| (ic.sym, ic.name, ic.proc_id));
        if cached < GLOBAL_IC_NATIVE {
            if vm_stats_enabled() { self.vm_stats.call_ic_hits += 1; }
            return self.invoke_proc_entry_pos(cached, Value::Null, f.usr.clone(), args);
        }
        if cached == GLOBAL_IC_NATIVE {
            if vm_stats_enabled() { self.vm_stats.call_ic_hits += 1; }
            return self.call_global_native_pos(f, name, args);
        }
        if vm_stats_enabled() { self.vm_stats.call_ic_misses += 1; }
        if let Some(proc_id) = self.resolve_root_user_proc_id(sym) {
            cp.global_call_ics.update(ic_idx, |ic| ic.proc_id = proc_id);
            return self.invoke_proc_entry_pos(proc_id, Value::Null, f.usr.clone(), args);
        }
        cp.global_call_ics.update(ic_idx, |ic| ic.proc_id = GLOBAL_IC_NATIVE);
        self.call_global_native_pos(f, name, args)
    }

    #[inline]
    fn vm_call_unscoped_ic(
        &mut self,
        f: &mut Frame,
        cp: &CProc,
        ic_idx: usize,
        args: &[Value],
    ) -> RtResult<Value> {
        let (ic_sym, ic_name) = cp.unscoped_call_ics.read(ic_idx, |ic| (ic.sym, ic.name));
        let layout = match f.src {
            Value::Ref(id) => match self.obj(id) {
                Some(o) => self.method_layout(o.ty),
                None => self.tree.root().index(),
            },
            _ => self.tree.root().index(),
        };
        let hit = cp.unscoped_call_ics.read(ic_idx, |ic| {
            ic.entries.iter().find(|e| e.cached_ty == layout).copied()
        });
        let (proc_id, is_global) = if let Some(entry) = hit {
            if vm_stats_enabled() { self.vm_stats.call_ic_hits += 1; }
            (entry.proc_id, entry.is_global)
        } else {
            if vm_stats_enabled() { self.vm_stats.call_ic_misses += 1; }
            let root = self.tree.root().index();
            let resolved = if layout != root {
                self.resolve_proc_dispatch(layout, ic_sym, ic_name).map(|pid| (pid, false))
            } else {
                None
            };
            let (pid, is_g) = match resolved {
                Some(pair) => pair,
                None => match self.resolve_root_user_proc_id(ic_sym) {
                    Some(pid) => (pid, true),
                    None => (UNSCOPED_IC_NATIVE, true),
                },
            };
            cp.unscoped_call_ics.update(ic_idx, |ic| {
                let slot = (ic.next_slot & 1) as usize;
                ic.next_slot = ic.next_slot.wrapping_add(1);
                ic.entries[slot] = UnscopedCallICEntry {
                    cached_ty: layout,
                    proc_id: pid,
                    is_global: is_g,
                };
            });
            (pid, is_g)
        };
        if proc_id == UNSCOPED_IC_NATIVE {
            return self.call_global_native_pos(f, ic_name, args);
        }
        let call_src = if is_global { Value::Null } else { f.src.clone() };
        self.invoke_proc_entry_pos(proc_id, call_src, f.usr.clone(), args)
    }

    #[inline]
    fn vm_call_ic(
        &mut self,
        cp: &CProc,
        ic_idx: u32,
        recv: Value,
        args: &[Value],
        usr: Value,
    ) -> RtResult<Value> {
        let (ic_sym, ic_name) = cp.call_ics.read(ic_idx as usize, |ic| (ic.sym, ic.name));
        match recv {
            Value::Ref(id) => {
                if let Some(o) = self.obj(id) {
                    let obj_ty = o.ty;
                    if o.kind == Kind::Appearance || self.has_type_flag(obj_ty, tflags::VECTOR | tflags::SAVEFILE) {
                        return self.call_proc_pos(recv, ic_sym, ic_name, args, usr);
                    }
                    let layout = self.method_layout(obj_ty);
                    let hit = cp.call_ics.read(ic_idx as usize, |ic| ic.entries.iter().find(|e| e.cached_ty == layout).copied());
                    let proc_id = if let Some(entry) = hit {
                        if vm_stats_enabled() { self.vm_stats.call_ic_hits += 1; }
                        entry.proc_id
                    } else {
                        if vm_stats_enabled() { self.vm_stats.call_ic_misses += 1; }
                        let proc_id = self.resolve_proc_dispatch(layout, ic_sym, ic_name).unwrap_or(u32::MAX);
                        cp.call_ics.update(ic_idx as usize, |ic| {
                            let slot = (ic.next_slot & 3) as usize;
                            ic.next_slot = ic.next_slot.wrapping_add(1);
                            ic.entries[slot] = CallICEntry { cached_ty: layout, proc_id };
                        });
                        proc_id
                    };
                    if proc_id == u32::MAX { return self.native_method_pos_checked(&recv, ic_name, args, usr, false); }
                    return self.invoke_proc_entry_pos(proc_id, recv, usr, args);
                }
            }
            Value::List(ref l) if !l.is_atom_view() => {
                return self.call_list_method_pos(l, ic_sym, args).and_then(|v| self.end_proc(v));
            }
            _ => {}
        }
        self.call_proc_pos(recv, ic_sym, ic_name, args, usr)
    }

    #[inline]
    fn exec_native_op(&mut self, f: &mut Frame, op: NativeOp, a: &[Value]) -> RtResult<Value> {
        let v0 = a.first().unwrap_or(&Value::Null);
        match op {
            NativeOp::ValuesSum => Ok(Value::Num(v0.values_sum())),
            NativeOp::GetStep => Ok(self.native_get_step(a)),
            NativeOp::GetDist => {
                if a.first().is_some_and(|v| self.is_pixloc(v))
                    || a.get(1).is_some_and(|v| self.is_pixloc(v))
                {
                    return self.native_global_pos(f, "get_dist", a);
                }
                Ok(self.native_get_dist(a))
            }
            NativeOp::GetDir => {
                if a.first().is_some_and(|v| self.is_pixloc(v))
                    || a.get(1).is_some_and(|v| self.is_pixloc(v))
                {
                    return self.native_global_pos(f, "get_dir", a);
                }
                Ok(self.native_get_dir(a))
            }
            NativeOp::IsNull => Ok(Value::bool(matches!(v0, Value::Null))),
            NativeOp::IsText => Ok(Value::bool(matches!(v0, Value::Text(_)))),
            NativeOp::IsNum => Ok(Value::bool(matches!(v0, Value::Num(_)))),
            NativeOp::IsList => Ok(Value::bool(matches!(v0, Value::List(_)))),
            NativeOp::IsPath => {
                if a.len() == 1 {
                    Ok(Value::bool(matches!(v0, Value::Path(_))))
                } else {
                    let parent = a.get(1).unwrap_or(&Value::Null);
                    match v0 {
                        Value::Path(p) => Ok(Value::bool(self.ispath_parent(*p, parent))),
                        _ => Ok(Value::bool(false)),
                    }
                }
            }
            NativeOp::IsMob => Ok(Value::bool(self.kind(v0) == Some(Kind::Mob))),
            NativeOp::IsObj => Ok(Value::bool(matches!(self.kind(v0), Some(Kind::Obj | Kind::Movable)))),
            NativeOp::IsTurf => Ok(Value::bool(self.kind(v0) == Some(Kind::Turf))),
            NativeOp::IsArea => Ok(Value::bool(self.kind(v0) == Some(Kind::Area))),
            NativeOp::IsLoc => Ok(Value::bool(self.kind(v0).is_some_and(|k| k.is_atom()))),
            NativeOp::IsMovable => Ok(Value::bool(self.kind(v0).is_some_and(|k| k.is_movable()))),
            NativeOp::IsType => {
                let target = a.get(1).unwrap_or(&Value::Null);
                Ok(Value::bool(self.istype_against(v0, target)))
            }
            NativeOp::Length => match v0 {
                Value::Text(t) if self.compat.byte_string_indices => Ok(Value::Num(t.dm_byte_len() as f32)),
                Value::List(l) => Ok(Value::Num(self.list_len(l) as f32)),
                _ => self.native_global_pos(f, "length", a),
            },
            NativeOp::LowerText | NativeOp::UpperText => match v0 {
                Value::Text(_) => Ok(self.global_text(f, native_op_name(op), a)?.unwrap()),
                other => Ok(other.clone()),
            },
            NativeOp::FindText => self.native_findtext(a, !self.compat.byte_string_indices, false),
            NativeOp::FindTextEx => self.native_findtext(a, !self.compat.byte_string_indices, true),
            NativeOp::CopyText => Ok(self.native_copytext(a, !self.compat.byte_string_indices)),
            NativeOp::JoinText => self.native_jointext(a),
            NativeOp::ReplaceText | NativeOp::ReplaceTextEx => {
                if matches!(a.get(2), Some(Value::ProcRef(_))) {
                    self.native_global_pos(f, native_op_name(op), a)
                } else {
                    self.native_replacetext(f, a, false, matches!(op, NativeOp::ReplaceTextEx))
                }
            }
            NativeOp::SplitText => Ok(self.native_splittext(a, false)),
            NativeOp::Abs if !matches!(v0, Value::Ref(_)) => {
                Ok(Value::Num(v0.as_num().unwrap_or(0.0).abs()))
            }
            NativeOp::Floor if !matches!(v0, Value::Ref(_)) => {
                Ok(Value::Num(v0.as_num().unwrap_or(0.0).floor()))
            }
            NativeOp::Ceil if !matches!(v0, Value::Ref(_)) => {
                Ok(Value::Num(v0.as_num().unwrap_or(0.0).ceil()))
            }
            NativeOp::Round if a.len() == 1 && !matches!(v0, Value::Ref(_)) => {
                Ok(Value::Num(v0.as_num().unwrap_or(0.0).floor()))
            }
            NativeOp::Sqrt if !matches!(v0, Value::Ref(_)) => {
                crate::natives::math::dm_sqrt(v0.as_num().unwrap_or(0.0)).map(Value::Num)
            }
            NativeOp::Sin if !matches!(v0, Value::Ref(_)) => {
                Ok(Value::Num(crate::natives::math::deg_sin_cos(v0.as_num().unwrap_or(0.0)).0))
            }
            NativeOp::Cos if !matches!(v0, Value::Ref(_)) => {
                Ok(Value::Num(crate::natives::math::deg_sin_cos(v0.as_num().unwrap_or(0.0)).1))
            }
            NativeOp::Sign => self.native_sign(a),
            NativeOp::Lerp => self.native_lerp(a),
            NativeOp::Trunc => {
                if !matches!(v0, Value::Ref(_)) {
                    Ok(Value::Num(crate::natives::math::dm_trunc(v0.as_num().unwrap_or(0.0))))
                } else {
                    self.native_global_pos(f, "trunc", a)
                }
            }
            NativeOp::Fract => {
                if !matches!(v0, Value::Ref(_)) {
                    Ok(Value::Num(crate::natives::math::dm_fract(v0.as_num().unwrap_or(0.0))))
                } else {
                    self.native_global_pos(f, "fract", a)
                }
            }
            NativeOp::Tan => Ok(Value::Num(crate::natives::math::dm_tan(v0.as_num().unwrap_or(0.0)))),
            NativeOp::ArcTan => Ok(self.native_arctan(a)),
            NativeOp::Log => self.native_log(a),
            NativeOp::IsInf => Ok(Value::bool(v0.as_num().unwrap_or(0.0).is_infinite())),
            NativeOp::IsNan => Ok(Value::bool(v0.as_num().unwrap_or(0.0).is_nan())),
            NativeOp::Clamp => match a {
                [Value::Num(value), Value::Num(first), Value::Num(second)] => {
                    Ok(Value::Num(crate::natives::math::clamp_number(*value, *first, *second)))
                }
                _ => self.native_global_pos(f, "clamp", a),
            },
            NativeOp::Min | NativeOp::Max => match crate::natives::math::numeric_extremum(matches!(op, NativeOp::Max), a) {
                Some(best) => Ok(best),
                None => self.native_global_pos(f, native_op_name(op), a),
            },
            _ => self.native_global_pos(f, native_op_name(op), a),
        }
    }
}
