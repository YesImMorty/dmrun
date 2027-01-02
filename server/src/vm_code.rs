use std::cell::RefCell;

use dm::ast::{AssignOp, Expression, InputType, VarStatement};
use dm::objtree::NodeIndex;
use dm::Location;

use crate::fast::HashMap;
use crate::sym::Sym;
use crate::text::{Template, Text};
use crate::value::ResourceName;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum NativeOp {
    ValuesSum,
    GetStep,
    IsNull,
    IsText,
    IsNum,
    IsList,
    IsPath,
    IsMob,
    IsObj,
    IsTurf,
    IsArea,
    IsLoc,
    IsMovable,
    Length,
    LowerText,
    UpperText,
    TrimText,
    FindText,
    FindTextEx,
    SpanText,
    CopyText,
    Text2Num,
    Num2Text,
    IsType,
    Min,
    Max,
    Abs,
    Floor,
    Ceil,
    Round,
    Clamp,
    Sin,
    Cos,
    Sqrt,
    JoinText,
    ReplaceText,
    ReplaceTextEx,
    SplitText,
    GetDist,
    GetDir,
    Sign,
    Lerp,
    Trunc,
    Fract,
    Tan,
    ArcTan,
    Log,
    IsInf,
    IsNan,
}

#[derive(Clone, Debug)]
pub enum ConstVal {
    Text(Text),
    Resource(ResourceName),
    Path(NodeIndex),
    ProcRef(crate::value::Value),
    As(f32),
}

impl ConstVal {
    #[inline]
    pub fn value(&self) -> crate::value::Value {
        use crate::value::Value;
        match self {
            Self::Text(text) => Value::Text(text.clone()),
            Self::Resource(resource) => Value::cached_resource(resource.clone()),
            Self::Path(ty) => Value::Path(*ty),
            Self::ProcRef(proc) => proc.clone(),
            Self::As(bits) => Value::Num(*bits),
        }
    }
}

pub const FIELD_IC_PLAIN_READ: u8 = 1 << 0;
pub const FIELD_IC_PLAIN_WRITE: u8 = 1 << 1;
pub const FIELD_IC_LOW_SYM: u8 = 1 << 2;
pub const FIELD_IC_CONVERTS: u8 = 1 << 3;
/// True when no type in the ObjectTree declares `sym` as `var/const`.
pub const FIELD_IC_NOT_CONST: u8 = 1 << 4;
/// True when `sym` is plain-writable, non-const, non-converting, non-visual, and non-light.
pub const FIELD_IC_PURE_DATA: u8 = 1 << 5;

#[derive(Debug)]
pub struct FieldIC {
    /// Interned `TypeDefaults::syms.as_ptr() as usize` keys (`0` = empty slot).
    pub syms_ptrs: [usize; 4],
    pub slots: [u16; 4],
    /// Monomorphic `OwnVars::layout_raw_word()` cache (`0` = unpopulated) for in-place own-slot writes.
    pub own_layout_word: usize,
    pub sym: Sym,
    /// Slot index inside `own.vals` corresponding to `own_layout_word` (`u16::MAX` = unpopulated).
    pub own_slot: u16,
    pub flags: u8,
}

const _: () = assert!(std::mem::size_of::<FieldIC>() == 56);

impl FieldIC {
    pub fn new(sym: Sym, flags: u8) -> Self {
        Self {
            syms_ptrs: [0; 4],
            slots: [u16::MAX; 4],
            own_layout_word: 0,
            sym,
            own_slot: u16::MAX,
            flags,
        }
    }

    #[inline(always)]
    pub fn set_own_cache(&mut self, layout_word: usize, slot: u16) {
        self.own_layout_word = layout_word;
        self.own_slot = slot;
    }

    #[inline]
    pub fn probe(&mut self, syms_ptr: usize) -> Option<u16> {
        if self.syms_ptrs[0] == syms_ptr {
            return Some(self.slots[0]);
        }
        if self.syms_ptrs[1] == syms_ptr {
            self.syms_ptrs.swap(0, 1);
            self.slots.swap(0, 1);
            return Some(self.slots[0]);
        }
        if self.syms_ptrs[2] == syms_ptr {
            self.syms_ptrs.swap(1, 2);
            self.slots.swap(1, 2);
            return Some(self.slots[1]);
        }
        if self.syms_ptrs[3] == syms_ptr {
            self.syms_ptrs.swap(2, 3);
            self.slots.swap(2, 3);
            return Some(self.slots[2]);
        }
        None
    }

    pub fn insert(&mut self, syms_ptr: usize, slot: u16) {
        self.syms_ptrs.rotate_right(1);
        self.slots.rotate_right(1);
        self.syms_ptrs[0] = syms_ptr;
        self.slots[0] = slot;
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CallICEntry {
    pub cached_ty: NodeIndex,
    pub proc_id: u32,
}

impl CallICEntry {
    #[inline]
    pub fn empty() -> Self {
        Self {
            cached_ty: NodeIndex::end(),
            proc_id: u32::MAX,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CallIC {
    pub sym: Sym,
    pub name: &'static str,
    pub entries: [CallICEntry; 4],
    pub next_slot: u8,
}

impl CallIC {
    pub fn new(sym: Sym, name: &'static str) -> Self {
        Self { sym, name, entries: [CallICEntry::empty(); 4], next_slot: 0 }
    }

    pub fn clear(&mut self) {
        self.entries = [CallICEntry::empty(); 4];
        self.next_slot = 0;
    }
}

pub const UNSCOPED_IC_EMPTY: u32 = u32::MAX;
pub const UNSCOPED_IC_NATIVE: u32 = u32::MAX - 1;

#[derive(Clone, Copy, Debug)]
pub struct UnscopedCallICEntry {
    pub cached_ty: NodeIndex,
    pub proc_id: u32,
    pub is_global: bool,
}

impl UnscopedCallICEntry {
    #[inline]
    pub fn empty() -> Self {
        Self {
            cached_ty: NodeIndex::end(),
            proc_id: UNSCOPED_IC_EMPTY,
            is_global: false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct UnscopedCallIC {
    pub sym: Sym,
    pub name: &'static str,
    pub entries: [UnscopedCallICEntry; 2],
    pub next_slot: u8,
}

impl UnscopedCallIC {
    pub fn new(sym: Sym, name: &'static str) -> Self {
        Self { sym, name, entries: [UnscopedCallICEntry::empty(); 2], next_slot: 0 }
    }

    pub fn clear(&mut self) {
        self.entries = [UnscopedCallICEntry::empty(); 2];
        self.next_slot = 0;
    }
}

pub const GLOBAL_IC_EMPTY: u32 = u32::MAX;
pub const GLOBAL_IC_NATIVE: u32 = u32::MAX - 1;

#[derive(Clone, Copy, Debug)]
pub struct GlobalCallIC {
    pub sym: Sym,
    pub name: &'static str,
    pub proc_id: u32,
}

impl GlobalCallIC {
    pub fn new(sym: Sym, name: &'static str) -> Self {
        Self { sym, name, proc_id: GLOBAL_IC_EMPTY }
    }

    pub fn clear(&mut self) {
        self.proc_id = GLOBAL_IC_EMPTY;
    }
}

#[derive(Clone, Debug)]
pub struct StaticVarSpec {
    pub sym: Sym,
    pub var_stmt: &'static VarStatement,
    pub key: usize,
}

#[derive(Clone, Debug)]
pub struct StaticMemberSpec {
    pub owner: Option<NodeIndex>,
    pub sym: Sym,
    pub name: &'static str,
    pub from_base_expr: bool,
}

#[derive(Clone, Debug)]
pub struct MemberSafeSpec {
    pub base_sym: Sym,
    pub base_name: &'static str,
    pub field_ic_or_sym: u32,
}

#[derive(Clone, Debug)]
pub struct InputSpec {
    pub input_type: Option<InputType>,
    pub has_in_list: bool,
    pub arg_spec: u32,
}

#[derive(Clone, Debug)]
pub struct IterListSpec {
    pub has_in_list: bool,
    pub filter_ty: Option<NodeIndex>,
    pub input_type: Option<InputType>,
}

#[derive(Clone, Debug)]
pub struct IterRangeTurfsSpec {
    pub filter_ty: NodeIndex,
    pub exclude_center: bool,
    pub arg_count: u8,
}

#[derive(Clone, Debug)]
pub struct IterKvSpec {
    pub decl_ty: Option<NodeIndex>,
}

#[derive(Clone, Debug)]
pub struct TryHandlerSpec {
    pub catch_pc: u32,
}

#[derive(Clone, Debug)]
pub struct ListSpec {
    pub is_alist: bool,
    /// True entries correspond to `(key, val)` pairs pushed in order;
    /// false entries correspond to a single item `val`.
    pub is_assoc: Box<[bool]>,
}

#[derive(Clone)]
pub struct InterpSpec {
    pub template: std::rc::Rc<Template>,
    pub count: usize,
    pub pop_scope: bool,
    text_cache: RefCell<Vec<(Text, Text)>>,
}

impl InterpSpec {
    pub fn new(template: std::rc::Rc<Template>, count: usize, pop_scope: bool) -> Self {
        Self { template, count, pop_scope, text_cache: RefCell::default() }
    }

    pub fn render_text(&self, input: Text) -> Text {
        let mut cache = self.text_cache.borrow_mut();
        if let Some((_, output)) = cache.iter().find(|(key, _)| key.same_node(&input)) {
            return output.clone();
        }
        let result = Text::interp(self.template.clone(), vec![crate::text::Arg::Text(input.clone())]);
        if cache.len() == 4 { cache.remove(0); }
        cache.push((input, result.clone()));
        result
    }
}

impl std::fmt::Debug for InterpSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InterpSpec")
            .field("key", &self.template.key)
            .field("count", &self.count)
            .finish()
    }
}

#[derive(Clone, Debug)]
pub struct NewSpec {
    pub ty: Option<NodeIndex>,
    pub argc: u8,
    pub named: Option<u32>,
    pub overrides: Box<[(Sym, usize)]>,
}

#[derive(Clone, Debug)]
pub struct NamedCallSpec {
    pub sym: Sym,
    pub name: &'static str,
    pub keys: Option<Box<[Option<&'static str>]>>,
}

#[derive(Clone, Debug)]
pub struct AssignSpec {
    pub op: AssignOp,
    pub lhs: &'static Expression,
    pub rhs: &'static Expression,
}

#[derive(Clone, Debug)]
pub struct SwitchTable {
    pub nums: HashMap<u32, u32>,
    pub strs: HashMap<Box<str>, u32>,
    pub null_target: Option<u32>,
    pub default_target: u32,
}

#[derive(Clone, Debug)]
pub struct SpawnSpec {
    pub has_delay: bool,
    pub ast_block: &'static dm::ast::Block,
    pub block_idx: u16,
}

/// Pack `(index_24bit, argc_8bit)` into one 32-bit operand so every `Op` fits in 8 bytes.
#[inline]
pub fn pack_u24_u8(idx: u32, extra: u8) -> u32 {
    debug_assert!(idx < (1 << 24));
    (idx & 0x00FF_FFFF) | ((extra as u32) << 24)
}

#[inline]
pub fn unpack_u24_u8(packed: u32) -> (usize, usize) {
    ((packed & 0x00FF_FFFF) as usize, (packed >> 24) as usize)
}

#[inline]
pub fn pack_slot_op(slot: u16, op: AssignOp) -> u32 {
    (slot as u32) | ((op as u8 as u32) << 16)
}

#[inline]
pub fn unpack_assign_op(op_byte: u8) -> AssignOp {
    match op_byte {
        0 => AssignOp::Assign,
        1 => AssignOp::AddAssign,
        2 => AssignOp::SubAssign,
        3 => AssignOp::MulAssign,
        4 => AssignOp::DivAssign,
        5 => AssignOp::ModAssign,
        6 => AssignOp::FloatModAssign,
        7 => AssignOp::AssignInto,
        8 => AssignOp::BitAndAssign,
        9 => AssignOp::AndAssign,
        10 => AssignOp::BitOrAssign,
        11 => AssignOp::OrAssign,
        12 => AssignOp::BitXorAssign,
        13 => AssignOp::LShiftAssign,
        _ => AssignOp::RShiftAssign,
    }
}

#[inline]
pub fn unpack_slot_op(packed: u32) -> (usize, AssignOp) {
    let slot = (packed & 0xFFFF) as usize;
    let op_byte = ((packed >> 16) & 0xFF) as u8;
    (slot, unpack_assign_op(op_byte))
}

#[derive(Clone, Copy, Debug)]
#[repr(u8)]
pub enum Op {
    // Literals
    LoadNull,
    LoadNum(f32),
    LoadConst(u32),

    // Frame slots & specials
    LoadSlot(u16),
    StoreSlot(u16),
    StoreSlotKeep(u16),
    InitSlot(u16),
    RebindSlot(u16),
    IncrSlot(u16, i8),
    IncrSlotPop(u16, i8),
    SlotAddNum(u16),
    SlotSubNum(u16),
    SlotAddConst(u16, i16),
    SlotAddSlot(u16, u16),
    SlotCompound(u32),
    GlobalCompound(u32),
    IdentCompound(u32),
    FieldCompound(u32),
    SelfFieldCompound(u16, AssignOp),
    SelfFieldCompoundPop(u16, AssignOp),
    IndexCompound(u8),
    PlaceSlot(u16),
    PlaceIdent(u32),
    PlaceGlobal(u32),
    PlaceField(u32),
    PlaceStaticField(u32),
    PlaceIndex,
    PlaceDeref,
    PrepareVarsPlace,
    VarsPlace,
    SrcVarsPlace,
    IsSavedPlace,
    AddressPlace,
    PlaceMember(u16, u32),
    PlaceMemberSafe(u16, u32),
    ReadMember(u16, u32),
    ReadMemberSafe(u16, u32),
    ProcRef(u32),
    ApplyPlace(AssignOp),
    Swap,
    ImpliedForLhs(u32),
    ImpliedForPlace,
    RestoreImplied,
    LoadImplied(bool),
    PlaceAnd(u32),
    PlaceOr(u32),
    WritePlace,
    IncrPlace(i8),
    IncrIndex(i8),
    BindProcStatic(u32),
    LoadProcStatic(u32),
    StoreProcStatic(u32),
    StoreProcStaticKeep(u32),
    LoadSrc,
    LoadUsr,
    LoadWorld,
    LoadGlobalObj,
    LoadArgs,
    LoadDot,
    StoreDot,
    StoreDotPop,
    LoadCallee,
    LoadCaller,
    StoreSrc,
    StoreSrcPop,
    StoreUsr,
    StoreUsrPop,

    // Identifiers, globals, and type statics
    LoadIdent(u32),
    LoadInstanceVar(u32),
    StoreIdent(u32),
    StoreIdentKeep(u32),
    LoadGlobal(u32),
    StoreGlobal(u32),
    StoreGlobalKeep(u32),
    LoadTypeStatic(u32),

    // Stack ops & GC roots
    Pop,
    KeepExprRoot,
    KeepRoot,
    PushInterpScope,

    // Fields & indexing
    GetField(u32),
    LoadSlotField(u16, u32),
    AddSlotField(u16, u32),
    StoreSelfField(u32),
    SelfMethod0(u32),
    SlotMethod0(u16, u32),
    SlotJumpIfFalse(u16, u32),
    NotJumpIfFalse(u32),
    GetFieldRoot(u32),
    LoadSelfField(u32),
    LoadSlotRoot(u16),
    SetField(u32),
    SetFieldPop(u32),
    GetIndex,
    LoadSlotIndex(u16, u16),
    SetIndex,
    SetIndexPop,
    SetSlotIndexPop(u16, u16),
    GetVarsIndex,
    SetVarsIndex,
    SetVarsIndexPop,
    GetSrcVarsIndex,
    SetSrcVarsIndex,
    SetSrcVarsIndexPop,

    // Safe-navigation null check (leaves Null on stack if jumped)
    JumpIfNullKeep(u32),

    // Binary / Unary
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Mod,
    FloatMod,
    BitAnd,
    BitXor,
    BitOr,
    LShift,
    LShiftIndexPrep,
    LShiftIndexFinish,
    RShift,
    SavefileCheck(u32),
    SavefileRead,
    SavefileReadKey,
    Eq,
    NotEq,
    Less,
    Greater,
    LessEq,
    GreaterEq,
    LessOrGreater,
    Equiv,
    NotEquiv,
    InList,
    InRange,
    Neg,
    Not,
    BitNot,
    Deref,

    // Control flow
    Jump(u32),
    JumpIfFalse(u32),
    JumpIfFalseKeep(u32),
    JumpIfTrueKeep(u32),
    JumpIfEq(u32),
    JumpIfNotEq(u32),
    JumpIfNotLess(u32),
    JumpIfNotLessEq(u32),
    JumpIfNotGreater(u32),
    JumpIfNotGreaterEq(u32),

    // Statements, exceptions, loops
    Stmt(u32),
    StmtEnd,
    NextStmt(u32),
    PopStmtEnd,
    PopNextStmt(u32),
    EnterTry(u32),
    LeaveTry,
    Throw,
    CatchBindSlot(u16),
    IterStart(u32),
    IterStartRangeTurfs(u32),
    IterStartViewTurfs(u32),
    IterStartKv(u32),
    IterNext(u32),
    IterNextSlot(u16, u32),
    IterPop(u16),
    RangeInit,
    RangeNext(u32),
    RangeNextSlot(u16, u32),
    RangePop(u16),
    SwitchPush,
    SwitchMatchExact(u32),
    SwitchMatchRange(u32),
    SwitchTable(u32),
    SwitchPop,
    Spawn(u16),
    Del,
    DelSrc,
    Crash(bool),

    // Calls
    CallNative(NativeOp, u8),
    CallBuiltinSlice(u32),
    CallGlobalPos(u32),
    CallUnscopedPos(u32),
    CallProcPos(u32),
    CallSelfPos(u8),
    CallParentPos(u8),
    CallUnscopedNamed(u32),
    CallGlobalNamed(u32),
    CallProcNamed(u32),
    CallSelfNamed(u32),
    CallParentNamed(u32),
    BeginArgs,
    AppendArg(u32),
    SpreadArgs,
    SaveArgs(u32),
    DynamicCall(u32),
    ExternalLibrary,
    ExternalTarget(bool),
    ExternalCall(u32),

    // Collections, strings, new
    CopyLiteralList(u32),
    MakeListPos(u32),
    MakeListSpec(u32),
    InterpIcon,
    InterpStr(u32),
    PlainText(u32),
    NewPrefab(u32),
    NewImplicit(u32),
    NewMiniExpr(u8),
    NewMiniNamed(u32),
    LocateCoords,
    Locate(bool),
    LocateArgs(u32),
    LocateArgsIn(u32),
    PickOne,
    PickBranch(u32),
    PickWeighted(u32),
    Input(u32),

    // Complex AST delegations (preserve 100% corner-case parity)
    EvalExpr(u32),
    ImpliedType(NodeIndex),
    ExecAssign(u32),
    InitialField(u32),
    InitialIdent(u32),
    /// Pops the index and the base of `initial(base[index])`.
    InitialIndex,
    AstIssaved(u32),
    IsTypeDeclared(u32),
    SavefileRShift(u32),

    // Adaptive quickened numeric fast-path opcodes (in-place specialized, deopt to generic)
    AddNum,
    SubNum,
    MulNum,
    DivNum,
    ModNum,
    BitAndNum,
    BitOrNum,
    BitXorNum,
    SlotAddNumFast(u16),
    SlotSubNumFast(u16),
    SlotAddConstNum(u16, i16),
    SlotAddSlotNum(u16, u16),
    SlotListPush(u16),
    SlotListPushSlot(u16, u16),
    IncrSlotPopNum(u16, i8),
    LtNumJump(u32),
    LeNumJump(u32),
    GtNumJump(u32),
    GeNumJump(u32),
    EqNumJump(u32),
    NeNumJump(u32),
    GetFieldNumIC(u32),
    LoadSlotFieldNumIC(u16, u32),
    AddSlotFieldNumIC(u16, u32),
    LoadSelfFieldNumIC(u32),
    StoreSelfFieldNumIC(u32),
    SetFieldPopNumIC(u32),
    SelfFieldCompoundPopNumIC(u16, AssignOp),
    FieldCompoundNumIC(u32),

    // Exit
    ReturnDefault,
    Ret,
    RetVoid,
}

const _: () = assert!(std::mem::size_of::<Op>() == 8);

/// Intern an identifier string into a process-lifetime deduplicated table so compiled
/// `CProc` metadata never dangles after post-compile AST body pruning.
pub fn intern_static_str(s: &str) -> &'static str {
    static INTERNER: std::sync::OnceLock<std::sync::Mutex<crate::fast::HashSet<&'static str>>> =
        std::sync::OnceLock::new();
    let table = INTERNER.get_or_init(|| std::sync::Mutex::new(crate::fast::HashSet::default()));
    let mut guard = table.lock().unwrap();
    if let Some(&existing) = guard.get(s) {
        return existing;
    }
    let leaked: &'static str = Box::leak(s.to_owned().into_boxed_str());
    guard.insert(leaked);
    leaked
}

/// Interior-mutable bytecode buffer enabling sound single-threaded in-place quickening/deopt
/// without aliasing `&[Op]` across instruction rewrites.
pub struct CodeBuf(std::cell::UnsafeCell<Box<[Op]>>);

impl Default for CodeBuf {
    fn default() -> Self {
        Self(std::cell::UnsafeCell::new(Box::new([])))
    }
}

impl std::fmt::Debug for CodeBuf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // SAFETY: Vm is single-threaded and no mutable rewrite runs during Debug formatting.
        unsafe { (&*self.0.get()).fmt(f) }
    }
}

impl CodeBuf {
    pub fn from_boxed(code: Box<[Op]>) -> Self {
        Self(std::cell::UnsafeCell::new(code))
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        // SAFETY: `Box<[Op]>` length is immutable after construction.
        unsafe { (&*self.0.get()).len() }
    }

    #[inline(always)]
    pub fn as_mut_ptr(&self) -> *mut Op {
        // SAFETY: Vm is single-threaded; callers use raw pointer loads/stores without
        // holding live `&[Op]` references across writes.
        unsafe { (&mut *self.0.get()).as_mut_ptr() }
    }

    #[inline(always)]
    pub fn read_slice<R>(&self, f: impl FnOnce(&[Op]) -> R) -> R {
        // SAFETY: Vm is single-threaded and `f` never mutates `CodeBuf`.
        unsafe { f(&*self.0.get()) }
    }

    #[inline(always)]
    pub fn set(&self, idx: usize, op: Op) {
        // SAFETY: Vm is single-threaded and `idx < len`.
        unsafe {
            let ptr = (&mut *self.0.get()).as_mut_ptr();
            *ptr.add(idx) = op;
        }
    }
}

#[derive(Debug, Default)]
pub struct CBlock {
    pub code: CodeBuf,
    pub locs: Box<[Location]>,
}

pub const JIT_STATE_UNCOMPILED: u8 = 0;
#[cfg(feature = "jit")]
pub const JIT_STATE_READY: u8 = 1;
#[cfg(feature = "jit")]
pub const JIT_STATE_REJECTED: u8 = 2;

/// Static non-sleeping analysis bitflags on `CProc::may_sleep`.
/// `0` means this proc body (excluding `..()` / operators / list methods) cannot suspend the fiber.
pub const MAY_SLEEP_DIRECT: u8 = 1 << 0;
pub const MAY_SLEEP_OPERATOR: u8 = 1 << 1;
pub const MAY_SLEEP_STRINGIFY: u8 = 1 << 2;
pub const MAY_SLEEP_PARENT: u8 = 1 << 3;
pub const MAY_SLEEP_LIST_METHOD: u8 = 1 << 4;

/// Number of proc calls or backedges before in-place bytecode quickening engages.
pub const QUICKEN_HEAT_THRESHOLD: u32 = 2;

#[cfg(test)]
thread_local! {
    static QUICKEN_TEST_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    #[cfg(feature = "jit")]
    static JIT_TEST_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    #[cfg(feature = "jit")]
    static JIT_THRESHOLD_TEST_OVERRIDE: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub fn with_quicken_override<R>(enabled: bool, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<bool>);
    impl Drop for Reset {
        fn drop(&mut self) {
            QUICKEN_TEST_OVERRIDE.with(|c| c.set(self.0));
        }
    }
    let prev = QUICKEN_TEST_OVERRIDE.with(|c| c.replace(Some(enabled)));
    let _reset = Reset(prev);
    f()
}

#[cfg(all(test, feature = "jit"))]
pub fn with_jit_override<R>(enabled: bool, threshold: u32, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<bool>, Option<u32>);
    impl Drop for Reset {
        fn drop(&mut self) {
            JIT_TEST_OVERRIDE.with(|c| c.set(self.0));
            JIT_THRESHOLD_TEST_OVERRIDE.with(|c| c.set(self.1));
        }
    }
    let prev_e = JIT_TEST_OVERRIDE.with(|c| c.replace(Some(enabled)));
    let prev_t = JIT_THRESHOLD_TEST_OVERRIDE.with(|c| c.replace(Some(threshold)));
    let _reset = Reset(prev_e, prev_t);
    f()
}

#[inline]
pub fn quicken_enabled() -> bool {
    #[cfg(test)]
    if let Some(v) = QUICKEN_TEST_OVERRIDE.with(|c| c.get()) {
        return v;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !crate::settings::env_var_os("DMRUN_QUICKEN")
            .is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false"))
    })
}

#[cfg(feature = "jit")]
#[inline]
pub fn jit_enabled() -> bool {
    #[cfg(test)]
    if let Some(v) = JIT_TEST_OVERRIDE.with(|c| c.get()) {
        return v;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !crate::settings::env_var_os("DMRUN_JIT")
            .is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false"))
    })
}

#[cfg(feature = "jit")]
#[inline]
pub fn jit_threshold() -> u32 {
    #[cfg(test)]
    if let Some(v) = JIT_THRESHOLD_TEST_OVERRIDE.with(|c| c.get()) {
        return v;
    }
    static THRESH: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *THRESH.get_or_init(|| {
        crate::settings::env_var_os("DMRUN_JIT_THRESHOLD")
            .and_then(|v| v.to_str()?.parse::<u32>().ok())
            .unwrap_or(64)
            .max(1)
    })
}

#[derive(Debug)]
pub enum ParamDefault {
    Literal(crate::value::Value),
    Code(CBlock),
}

#[derive(Debug)]
pub struct IcTable<T>(std::cell::UnsafeCell<Box<[T]>>);

impl<T> IcTable<T> {
    pub fn new(v: Vec<T>) -> Self {
        Self(std::cell::UnsafeCell::new(v.into_boxed_slice()))
    }

    #[inline(always)]
    pub fn read<R>(&self, idx: usize, f: impl FnOnce(&T) -> R) -> R {
        // SAFETY: Vm is single-threaded and no reference escapes `f`.
        unsafe { f(&(&*self.0.get())[idx]) }
    }

    #[inline]
    pub fn update<R>(&self, idx: usize, f: impl FnOnce(&mut T) -> R) -> R {
        // SAFETY: Vm is single-threaded and IC updates never re-enter `IcTable`.
        unsafe { f(&mut (&mut *self.0.get())[idx]) }
    }

    #[inline]
    pub fn len(&self) -> usize {
        // SAFETY: Vm is single-threaded and slice length is immutable after construction.
        unsafe { (&*self.0.get()).len() }
    }

    pub fn approx_bytes(&self) -> usize {
        // SAFETY: Vm is single-threaded and read-only during stats collection.
        unsafe { (&*self.0.get()).len() * std::mem::size_of::<T>() }
    }
}

#[derive(Debug, Default)]
pub struct ParentEntryCell(std::cell::UnsafeCell<Option<Option<u32>>>);

impl ParentEntryCell {
    #[inline]
    pub fn get_or_init(&self, f: impl FnOnce() -> Option<u32>) -> &Option<u32> {
        // SAFETY: Vm is single-threaded; `f()` runs without holding a `&mut`
        // borrow on `self.0`, and `clear()` only runs during structural reload apply.
        unsafe {
            if (*self.0.get()).is_none() {
                let val = f();
                *self.0.get() = Some(val);
            }
            (*self.0.get()).as_ref().unwrap_unchecked()
        }
    }

    #[inline]
    pub fn clear(&self) {
        // SAFETY: Vm is single-threaded and only called during structural reload apply.
        unsafe {
            *self.0.get() = None;
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum MutatorRhs {
    Param(u8),
    Const(f32),
}

#[derive(Clone, Copy, Debug)]
pub enum MutatorOp {
    Assign,
    Add,
    Sub,
    Mul,
}

/// Compile-time descriptor for a frameless pure-data scalar mutator proc
/// (e.g., `/datum/thing/proc/bump(x) { n += x }` or `set_x(v) { x = v }`).
#[derive(Clone, Copy, Debug)]
pub struct SimpleLeafMutator {
    pub field_ic: u16,
    pub op: MutatorOp,
    pub rhs: MutatorRhs,
    pub return_new: bool,
}

#[derive(Debug)]
pub struct CProc {
    pub version: &'static dm::objtree::ProcValue,
    pub ty: NodeIndex,
    pub idx: usize,
    pub pname: &'static str,
    pub fixed_params: usize,
    pub num_slots: u16,
    pub slot_syms: Box<[Sym]>,
    pub slot_types: Box<[Option<NodeIndex>]>,
    pub param_has_code: bool,
    /// Precomputed `operator_defaults_dot_to_src(pname)` to avoid per-call string matching.
    pub is_operator_dot_src: bool,
    pub pure_leaf: bool,
    /// True if `pure_leaf` ops can execute on an unboxed `[f32; 8]` stack when inputs are numeric.
    pub pure_numeric_leaf: bool,
    pub field_getter: Option<Sym>,
    pub numeric_leaf: bool,
    pub leaf_mutator: Option<SimpleLeafMutator>,
    /// Bitmask of `MAY_SLEEP_*` flags computed statically from bytecode.
    pub may_sleep: u8,
    pub param_defaults: Box<[Option<ParamDefault>]>,
    pub main: CBlock,
    pub spawns: Box<[CBlock]>,
    pub consts: Box<[ConstVal]>,
    pub syms: Box<[(Sym, &'static str)]>,
    pub parent_entry: ParentEntryCell,
    pub field_ics: IcTable<FieldIC>,
    pub call_ics: IcTable<CallIC>,
    pub unscoped_call_ics: IcTable<UnscopedCallIC>,
    pub global_call_ics: IcTable<GlobalCallIC>,
    pub static_vars: Box<[StaticVarSpec]>,
    pub static_members: Box<[StaticMemberSpec]>,
    pub member_safes: Box<[MemberSafeSpec]>,
    pub inputs: Box<[InputSpec]>,
    pub iter_lists: Box<[IterListSpec]>,
    pub iter_range_turfs: Box<[IterRangeTurfsSpec]>,
    pub iter_kvs: Box<[IterKvSpec]>,
    pub try_handlers: Box<[TryHandlerSpec]>,
    pub list_specs: Box<[ListSpec]>,
    pub literal_lists: Box<[crate::value::DmList]>,
    pub interps: Box<[InterpSpec]>,
    pub news: Box<[NewSpec]>,
    pub named_calls: Box<[NamedCallSpec]>,
    pub assigns: Box<[AssignSpec]>,
    pub switch_tables: Box<[SwitchTable]>,
    pub spawn_specs: Box<[SpawnSpec]>,
    pub exprs: Box<[&'static Expression]>,
    /// Execution heat counter (proc entries + loop backedges) driving adaptive quickening & JIT.
    pub heat: std::cell::Cell<u32>,
    /// Total VM invocations of this compiled proc.
    pub call_count: std::cell::Cell<u32>,
    /// Per-site bitmask of deopted bytecode PCs (`pc < 64`) that should stay generic.
    pub deopt_mask: std::cell::Cell<u64>,
    /// Count of deopts at `pc >= 64` (caps further quickening to prevent polymorphic thrashing).
    pub deopt_count: std::cell::Cell<u16>,
    /// Cranelift JIT tier state (`JIT_STATE_*`).
    pub jit_state: std::cell::Cell<u8>,
    /// Consecutive JIT bailouts on this proc (caps thrashing by flipping to `JIT_STATE_REJECTED`).
    pub jit_bailouts: std::cell::Cell<u8>,
    /// Cached native JIT entrypoint address when `jit_state == JIT_STATE_READY`.
    pub jit_code_ptr: std::cell::Cell<usize>,
    /// Cached per-proc Loop OSR table pointer (`0` = empty).
    pub jit_osr_ptr: std::cell::Cell<usize>,
    /// Bitmask of loop header PCs (`pc < 64`) already rejected by Loop OSR to skip repeated calls.
    pub osr_rejected_mask: std::cell::Cell<u64>,
}

impl CProc {
    #[inline(always)]
    pub fn can_quicken_site(&self, pc: usize) -> bool {
        if pc < 64 {
            (self.deopt_mask.get() & (1u64 << pc)) == 0
        } else {
            self.deopt_count.get() < 16
        }
    }

    #[inline]
    pub fn mark_deopt_site(&self, pc: usize) {
        if pc < 64 {
            self.deopt_mask.set(self.deopt_mask.get() | (1u64 << pc));
        } else {
            self.deopt_count.set(self.deopt_count.get().saturating_add(1));
        }
    }

    #[inline]
    pub fn invalidate_jit(&self) {
        self.jit_state.set(JIT_STATE_UNCOMPILED);
        self.jit_code_ptr.set(0);
        self.jit_bailouts.set(0);
        self.jit_osr_ptr.set(0);
        self.osr_rejected_mask.set(0);
    }

    pub fn has_global_call_ic_for(&self, names: &crate::fast::HashSet<&'static str>) -> bool {
        for i in 0..self.global_call_ics.len() {
            if self.global_call_ics.read(i, |ic| names.contains(ic.name)) {
                return true;
            }
        }
        false
    }

    pub fn clear_call_ics_for(&self, names: &crate::fast::HashSet<&'static str>) {
        for i in 0..self.call_ics.len() {
            self.call_ics.update(i, |ic| {
                if names.contains(ic.name) {
                    ic.clear();
                }
            });
        }
        for i in 0..self.unscoped_call_ics.len() {
            self.unscoped_call_ics.update(i, |ic| {
                if names.contains(ic.name) {
                    ic.clear();
                }
            });
        }
        for i in 0..self.global_call_ics.len() {
            self.global_call_ics.update(i, |ic| {
                if names.contains(ic.name) {
                    ic.clear();
                }
            });
        }
    }

    pub fn clear_all_call_ics(&self) {
        for i in 0..self.call_ics.len() {
            self.call_ics.update(i, CallIC::clear);
        }
        for i in 0..self.unscoped_call_ics.len() {
            self.unscoped_call_ics.update(i, UnscopedCallIC::clear);
        }
        for i in 0..self.global_call_ics.len() {
            self.global_call_ics.update(i, GlobalCallIC::clear);
        }
        self.parent_entry.clear();
    }

    /// Reset cached `TypeDefaults`/`OwnVars` slots and recompute `FIELD_IC_*`
    /// flags in-place for every `FieldIC` referencing any symbol in `syms`.
    /// Protects even suspended fibers still holding an `Rc<CProc>`.
    pub fn invalidate_field_ics_for(
        &self,
        syms: &crate::fast::HashSet<Sym>,
        vm: &crate::interp::Vm,
    ) {
        if syms.is_empty() {
            return;
        }
        for i in 0..self.field_ics.len() {
            self.field_ics.update(i, |ic| {
                if !syms.contains(&ic.sym) {
                    return;
                }
                ic.syms_ptrs = [0; 4];
                ic.slots = [u16::MAX; 4];
                ic.own_layout_word = 0;
                ic.own_slot = u16::MAX;
                let sym = ic.sym;
                let mut flags = 0u8;
                if sym.0 < 256 {
                    flags |= FIELD_IC_LOW_SYM;
                }
                let not_const = !vm.is_const_member_sym_uncached(sym);
                if not_const {
                    flags |= FIELD_IC_NOT_CONST;
                }
                if !vm.static_member_names.contains(&sym) {
                    if !crate::vm_exec::is_special_read_field_sym(sym) {
                        flags |= FIELD_IC_PLAIN_READ;
                    }
                    if crate::vm_exec::is_plain_writable_field_sym(sym)
                        && sym != vm.sym_anchored
                    {
                        flags |= FIELD_IC_PLAIN_WRITE;
                        if crate::interp::converts_on_write(sym) {
                            flags |= FIELD_IC_CONVERTS;
                        } else if not_const
                            && !crate::interp::VarStore::is_visual_sym(sym)
                            && !crate::interp::VarStore::is_light_sym(sym)
                        {
                            flags |= FIELD_IC_PURE_DATA;
                        }
                    }
                }
                ic.flags = flags;
            });
        }
    }

    pub fn default_blocks(&self) -> impl Iterator<Item = &CBlock> {
        self.param_defaults.iter().filter_map(|default| match default {
            Some(ParamDefault::Code(block)) => Some(block),
            _ => None,
        })
    }

    pub fn approx_bytes(&self) -> usize {
        let blk_bytes = |b: &CBlock| {
            b.code.len() * std::mem::size_of::<Op>() + b.locs.len() * std::mem::size_of::<Location>()
        };
        std::mem::size_of::<Self>()
            + self.slot_syms.len() * std::mem::size_of::<Sym>()
            + self.slot_types.len() * std::mem::size_of::<Option<NodeIndex>>()
            + self.param_defaults.len() * std::mem::size_of::<Option<ParamDefault>>()
            + self.default_blocks().map(blk_bytes).sum::<usize>()
            + blk_bytes(&self.main)
            + self.spawns.iter().map(blk_bytes).sum::<usize>()
            + self.spawns.len() * std::mem::size_of::<CBlock>()
            + self.consts.len() * std::mem::size_of::<ConstVal>()
            + self.syms.len() * std::mem::size_of::<(Sym, &'static str)>()
            + self.field_ics.approx_bytes()
            + self.call_ics.approx_bytes()
            + self.unscoped_call_ics.approx_bytes()
            + self.global_call_ics.approx_bytes()
            + self.static_vars.len() * std::mem::size_of::<StaticVarSpec>()
            + self.static_members.len() * std::mem::size_of::<StaticMemberSpec>()
            + self.member_safes.len() * std::mem::size_of::<MemberSafeSpec>()
            + self.inputs.len() * std::mem::size_of::<InputSpec>()
            + self.iter_lists.len() * std::mem::size_of::<IterListSpec>()
            + self.iter_range_turfs.len() * std::mem::size_of::<IterRangeTurfsSpec>()
            + self.iter_kvs.len() * std::mem::size_of::<IterKvSpec>()
            + self.try_handlers.len() * std::mem::size_of::<TryHandlerSpec>()
            + self.list_specs.len() * std::mem::size_of::<ListSpec>()
            + self.literal_lists.len() * std::mem::size_of::<crate::value::DmList>()
            + self.interps.len() * std::mem::size_of::<InterpSpec>()
            + self.news.len() * std::mem::size_of::<NewSpec>()
            + self.named_calls.len() * std::mem::size_of::<NamedCallSpec>()
            + self.assigns.len() * std::mem::size_of::<AssignSpec>()
            + self.switch_tables.len() * std::mem::size_of::<SwitchTable>()
            + self.spawn_specs.len() * std::mem::size_of::<SpawnSpec>()
            + self.exprs.len() * std::mem::size_of::<&'static Expression>()
    }
}

#[derive(Debug, Default)]
pub struct VmStats {
    pub reasons: std::collections::BTreeMap<(&'static str, &'static str), u64>,
    pub compiled_ops: u64,
    pub ast_sites: u64,
    pub compiled_ok: u64,
    pub compiled_fallback: u64,
    pub vm_calls: u64,
    pub field_ic_hits: u64,
    pub field_ic_misses: u64,
    pub call_ic_hits: u64,
    pub call_ic_misses: u64,
    pub quickened_sites: u64,
    pub deopt_sites: u64,
    pub jit_compiled: u64,
    pub jit_calls: u64,
    pub jit_bailouts: u64,
    pub jit_inlined_calls: u64,
    pub osr_compiled: u64,
    pub osr_entries: u64,
    pub osr_side_exits: u64,
}

pub fn vm_stats_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::settings::env_var_os("DMRUN_VM_STATS").is_some())
}

impl VmStats {
    #[inline]
    pub fn count(&mut self, category: &'static str, reason: &'static str) {
        if vm_stats_enabled() {
            *self.reasons.entry((category, reason)).or_default() += 1;
        }
    }
}

impl Drop for VmStats {
    fn drop(&mut self) {
        if vm_stats_enabled() {
            let (pruned_procs, pruned_stmts) = crate::compiled_cache::pruning_stats();
            eprintln!(
                "[vm-stats] bytecode_ops={} ast_sites={} quickened={} deopts={} jit_compiled={} jit_calls={} jit_bailouts={} jit_inlined={} osr_compiled={} osr_entries={} osr_side_exits={} pruned_procs={} pruned_stmts={}",
                self.compiled_ops,
                self.ast_sites,
                self.quickened_sites,
                self.deopt_sites,
                self.jit_compiled,
                self.jit_calls,
                self.jit_bailouts,
                self.jit_inlined_calls,
                self.osr_compiled,
                self.osr_entries,
                self.osr_side_exits,
                pruned_procs,
                pruned_stmts,
            );
        }
        for ((group, reason), count) in &self.reasons {
            eprintln!("[vm-stats] {group} {reason} {count}");
        }
    }
}

pub fn expr_reason(expr: &Expression) -> &'static str {
    match expr {
        Expression::Base { term, follow } => match follow.last().map(|f| &f.elem) {
            Some(dm::ast::Follow::Unary(op)) => match op {
                dm::ast::UnaryOp::Reference => "address of",
                dm::ast::UnaryOp::Not => "negated expression",
                dm::ast::UnaryOp::Dereference => "dereference",
                _ => "unary lvalue",
            },
            Some(dm::ast::Follow::Field(..)) => "field",
            Some(dm::ast::Follow::Index(..)) => "index",
            _ => crate::interp::term_name(&term.elem),
        },
        Expression::AssignOp { .. } => "assignment",
        Expression::BinaryOp { .. } => "binary",
        Expression::TernaryOp { .. } => "ternary",
    }
}
