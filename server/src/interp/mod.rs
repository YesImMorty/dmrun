//! Tree-walking DM interpreter over the dmrun-lang AST.
//!
//! Deliberate prototype limits (each is a real work item, see README):
//! - `sleep()` does not suspend: a tree walker has no way to park a Rust stack.
//!   `spawn()` works by copying the frame and running the block on a later tick.
//! - one value model, no appearance/overlay/vis_contents system.

use crate::fast::{HashMap, HashSet};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use dm::ast::*;
use dm::constants::Constant;
use dm::objtree::{NodeIndex, ObjectTree, Type};
use dm::Location;

use crate::i18n::Catalog;
use crate::text::{self, Arg, AtomSnap, GenderedArg, Template, Text};
use crate::value::*;

mod vm;
mod types;
mod objects;
pub(crate) use objects::{is_protected_builtin_type_path, DatumLoop};
mod display;
mod vars;
mod stored;
pub(crate) use stored::{compile_time_dir, converts_on_write, kept_as_written};
mod eval;
mod exec;
mod call;
pub(crate) use call::{CallArgs, LiveFrameGuard};
#[cfg(feature = "jit")]
pub(crate) use call::MAX_DEPTH;
mod error;
mod profile;
pub(crate) mod resources;
pub(crate) use profile::Profile;
mod bridge;
mod proc_names;

// Compiled opcodes pass many results through each coroutine frame. Keep the
// exceptional payload off the success path, including its trace and DM value.
pub type RtResult<T> = Result<T, Box<RtError>>;

#[derive(Debug, Default)]
pub struct RtError {
    /// Internal expression unwind, consumed by the owning frame before DM catch.
    pub(crate) deleted_src_return: bool,
    /// Unrecoverable fiber abort (e.g. stack overflow): unwinds through non-catching
    /// frames and the tasks they started without resuming callers
    pub(crate) abort_fiber: bool,
    /// True once `runtime_error()` has already reported this error.
    pub(crate) reported: bool,
    /// A user-defined world/Error() took that report
    pub(crate) handled: bool,
    /// Prevents double-counting an error that already triggered rollback tracking.
    pub(crate) hot_reload_recorded: bool,
    /// True when this error represents an engine-internal defect or unsupported
    /// engine operation rather than an ordinary DM script runtime error.
    pub(crate) vm_defect: bool,
    pub msg: String,
    pub loc: Option<Location>,
    pub trace: Vec<String>,
    /// The value of a DM `throw`: what `catch(var/e)` receives.
    pub thrown: Option<Value>,
    /// Where it happened, as BYOND's report and exception desc show it:
    /// "proc name: f (/proc/f)", "  usr: ...", "  src: ...".
    pub origin: Vec<String>,
}

pub fn err<T>(msg: impl Into<String>) -> RtResult<T> {
    Err(Box::new(RtError { msg: msg.into(), ..RtError::default() }))
}

/// Construct an `RtError` classified as an engine-internal VM defect (counted
/// under `dmrun_vm_defects_total` separately from `dmrun_runtime_errors_total`).
#[allow(dead_code)]
pub fn err_vm_defect<T>(msg: impl Into<String>) -> RtResult<T> {
    Err(Box::new(RtError {
        vm_defect: true,
        msg: msg.into(),
        ..RtError::default()
    }))
}

impl RtError {
    /// Returns `true` when this error reflects an engine-internal defect or
    /// unsupported engine operation rather than an ordinary DM script error.
    #[inline]
    pub fn is_vm_defect(&self) -> bool {
        if self.vm_defect {
            return true;
        }
        if self.thrown.is_some() {
            return false;
        }
        is_engine_defect_message(&self.msg)
    }
}

fn is_engine_defect_message(msg: &str) -> bool {
    msg.starts_with("unsupported list assignment operator")
        || msg.starts_with("unsupported assignment ")
        || msg.starts_with("unsupported proc reference on ")
        || msg == "call() form not supported"
        || msg.starts_with("no builtin type ")
        || msg == "no /image type"
        || msg.starts_with("VM internal error")
        || msg.starts_with("internal VM ")
}

pub(crate) fn err_stack_overflow<T>() -> RtResult<T> {
    Err(Box::new(RtError {
        abort_fiber: true,
        msg: "Maximum recursion level reached (perhaps there is an infinite loop)\nTo avoid this safety check, set world.loop_checks=0.".to_owned(),
        ..RtError::default()
    }))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    Datum,
    Atom,
    Movable,
    Area,
    Turf,
    Obj,
    Mob,
    Client,
    World,
    /// An immutable, interned appearance (what `x.appearance` and overlay
    /// lists hold). Its type reads as /image.
    Appearance,
}

impl Kind {
    pub fn is_atom(self) -> bool {
        matches!(self, Kind::Atom | Kind::Movable | Kind::Area | Kind::Turf | Kind::Obj | Kind::Mob)
    }
    pub fn is_movable(self) -> bool {
        matches!(self, Kind::Movable | Kind::Obj | Kind::Mob)
    }
}

pub use crate::sym::{sym, Sym, SymTable};

pub mod tflags {
    pub const ATOM: u16 = 1 << 0;
    pub const MOVABLE: u16 = 1 << 1;
    pub const IMAGE: u16 = 1 << 2;
    pub const DM_FILTER: u16 = 1 << 3;
    pub const PIXLOC: u16 = 1 << 4;
    pub const VECTOR: u16 = 1 << 5;
    pub const MATRIX: u16 = 1 << 6;
    pub const SAVEFILE: u16 = 1 << 7;
    pub const PARTICLES: u16 = 1 << 8;
    pub const GENERATOR: u16 = 1 << 9;
    pub const ICON: u16 = 1 << 10;
    pub const EXCEPTION: u16 = 1 << 11;
    pub const MUTABLE_APPEARANCE: u16 = 1 << 12;
    pub const DATUM: u16 = 1 << 13;
    pub const CALLEE: u16 = 1 << 14;
}

#[derive(Clone, Default)]
pub struct TypeDefaults {
    pub syms: Rc<[Sym]>,
    layouts: Rc<VarLayouts>,
    low_slots: Rc<[u16]>,
    high_table: Rc<[u16]>,
    pub(crate) blocks: Box<[Rc<[Value]>]>,
    pub(crate) initial_name: Option<Text>,
}

impl TypeDefaults {
    const BLOCK_LEN: usize = 16;

    pub(crate) fn from_pairs(mut pairs: Vec<(Sym, Value)>, blocks: &mut HashMap<u64, Vec<Rc<[Value]>>>) -> Self {
        use std::hash::{BuildHasher, Hash, Hasher};

        pairs.sort_unstable_by_key(|(s, _)| *s);
        let syms = pairs.iter().map(|(s, _)| *s).collect();
        // A subtype often overrides just one or two inherited fields. Intern
        // immutable runs so a different default need only own its changed run.
        let blocks = pairs.chunks(Self::BLOCK_LEN).map(|chunk| {
            let mut hash = blocks.hasher().build_hasher();
            for (_, value) in chunk { value.key().hash(&mut hash); }
            let bucket = blocks.entry(hash.finish()).or_default();
            if let Some(values) = bucket.iter().find(|v| v.len() == chunk.len() &&
                v.iter().zip(chunk).all(|(a, (_, b))| a.key() == b.key())) {
                return values.clone();
            }
            let values: Rc<[Value]> = chunk.iter().map(|(_, v)| v.clone()).collect();
            bucket.push(values.clone());
            values
        }).collect();
        Self { syms, blocks, ..Self::default() }
    }

    #[inline]
    pub(crate) fn at(&self, slot: usize) -> &Value {
        &self.blocks[slot / Self::BLOCK_LEN][slot % Self::BLOCK_LEN]
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.syms.len()
    }

    pub(crate) fn low_slots(&self) -> &Rc<[u16]> {
        &self.low_slots
    }

    pub(crate) fn high_table(&self) -> &Rc<[u16]> {
        &self.high_table
    }

    #[inline]
    fn index(&self, k: Sym) -> Option<usize> {
        let table = &self.high_table;
        if k.0 < 256 {
            if let Some(&slot) = self.low_slots.get(k.0 as usize) {
                return (slot != u16::MAX).then_some(slot as usize);
            }
            if !self.low_slots.is_empty() || !table.is_empty() {
                return None;
            }
            return self.syms.binary_search(&k).ok();
        }
        if !table.is_empty() {
            let mask = table.len() - 1;
            let mut h = (k.0.wrapping_mul(0x9e37_79b1) >> 16) as usize & mask;
            loop {
                let slot = unsafe { *table.get_unchecked(h) };
                if slot == u16::MAX {
                    return None;
                }
                if unsafe { *self.syms.get_unchecked(slot as usize) } == k {
                    return Some(slot as usize);
                }
                h = (h + 1) & mask;
            }
        }
        if !self.low_slots.is_empty() && self.syms.len() < u16::MAX as usize {
            return None;
        }
        self.syms.binary_search(&k).ok()
    }

    #[inline]
    pub fn get(&self, k: Sym) -> Option<&Value> {
        self.index(k).map(|i| self.at(i))
    }

    #[inline]
    pub fn slot(&self, k: Sym) -> Option<u16> {
        self.index(k).and_then(|i| u16::try_from(i).ok()).filter(|&i| i != u16::MAX)
    }

    #[inline]
    pub fn contains_key(&self, k: Sym) -> bool {
        self.index(k).is_some()
    }
}

/// Instances built by the same DM constructors usually acquire the same names
/// in the same order. Only the values need private storage.
#[derive(Default, Clone)]
pub(crate) struct VarLayout {
    keys: Vec<Sym>,
    // Receivers with the same layout tend to read the same few fields. Each
    // hint is checked against its key, including after a sorted insertion.
    hints: [std::cell::Cell<u16>; 16],
}

impl VarLayout {
    pub(crate) fn approx_heap_bytes(&self) -> usize {
        self.keys.capacity() * std::mem::size_of::<Sym>()
    }

    #[inline]
    const fn bit(k: Sym) -> u32 {
        1u32 << (k.0 & 31)
    }

    #[inline]
    fn index(&self, k: Sym) -> Result<usize, usize> {
        if self.keys.len() >= VarStore::SORTED_AT {
            self.keys.binary_search(&k)
        } else {
            self.keys.iter().position(|s| *s == k).ok_or(self.keys.len())
        }
    }

    // A slot's low four symbol bits are implicit in its bucket. A high bit
    // distinguishes a cached absence from a position in the value array.
    const MISS: u16 = 1 << 15;

    #[inline]
    fn hint(&self, k: Sym) -> &std::cell::Cell<u16> { &self.hints[k.0 as usize & 15] }

    #[inline]
    fn cached_position(&self, k: Sym, hint: u16) -> Option<usize> {
        let i = hint as usize;
        (hint < Self::MISS && self.keys.get(i) == Some(&k)).then_some(i)
    }

    #[inline]
    fn lookup(&self, k: Sym) -> Option<usize> {
        let slot = self.hint(k);
        let hint = slot.get();
        if hint >= Self::MISS && u32::from(hint - Self::MISS) == k.0 >> 4 { return None; }
        if let Some(i) = self.cached_position(k, hint) { return Some(i); }
        let pos = self.index(k).ok();
        if let Some(i) = pos.filter(|&i| i < Self::MISS as usize) {
            slot.set(i as u16);
        } else if pos.is_none() && k.0 >> 4 < u32::from(Self::MISS) {
            slot.set(Self::MISS | (k.0 >> 4) as u16);
        }
        pos
    }

    fn extend(&self, k: Sym, pos: usize) -> Self {
        let mut keys = Vec::with_capacity(self.keys.len() + 1);
        keys.extend_from_slice(&self.keys[..pos]);
        keys.push(k);
        keys.extend_from_slice(&self.keys[pos..]);
        if keys.len() == VarStore::SORTED_AT {
            keys.sort_unstable();
        }
        Self { keys, hints: Default::default() }
    }
}

struct LayoutTransition {
    from: Rc<VarLayout>,
    key: Sym,
    to: Rc<VarLayout>,
}

/// Cache only small layouts. A fixed number of transitions bounds retention
/// even in worlds that construct a different set of vars for every object.
#[derive(Default)]
struct VarLayouts {
    empty: Rc<VarLayout>,
    transitions: RefCell<Vec<Option<LayoutTransition>>>,
    appearance_layouts: RefCell<Vec<Option<Rc<VarLayout>>>>,
    /// Cached layouts indexed by 6-bit subset mask of `[a, b, c, d, e, f]`
    /// so non-identity `/matrix` instances allocate only non-default own vars
    /// in a single allocation while matching `VarStore::insert_sym` elision.
    matrix_layouts: RefCell<Option<Box<[Option<Rc<VarLayout>>; 64]>>>,
}

impl VarLayouts {
    /// Cached subset layout for `/matrix` fields indicated by 6-bit `mask`
    /// over `[a, b, c, d, e, f]`.
    #[inline]
    fn matrix_layout_for_mask(&self, mask: u8) -> Rc<VarLayout> {
        const MAT_SYMS: [Sym; 6] = [sym::A, sym::B, sym::C, sym::D, sym::E, sym::F];
        let mut table = self.matrix_layouts.borrow_mut();
        let slots = table.get_or_insert_with(|| Box::new(std::array::from_fn(|_| None)));
        if let Some(layout) = &slots[mask as usize] {
            return layout.clone();
        }
        let mut keys = Vec::with_capacity(mask.count_ones() as usize);
        for (i, &sym) in MAT_SYMS.iter().enumerate() {
            if (mask & (1u8 << i)) != 0 {
                keys.push(sym);
            }
        }
        let layout = Rc::new(VarLayout { keys, hints: Default::default() });
        slots[mask as usize] = Some(layout.clone());
        layout
    }
    /// Immutable appearances arrive as complete rows. Reuse their final key
    /// array directly, without constructing all of the intermediate layouts.
    fn complete(&self, pairs: &[(Sym, Value)]) -> Rc<VarLayout> {
        if pairs.is_empty() { return self.empty.clone(); }
        let mut slots = self.appearance_layouts.borrow_mut();
        if slots.is_empty() { slots.resize_with(256, || None); }
        let hash = pairs.iter().fold(0usize, |h, (k, _)| h.wrapping_mul(31) ^ k.0 as usize);
        let slot = &mut slots[hash % 256];
        if let Some(layout) = slot {
            if layout.keys.iter().eq(pairs.iter().map(|(k, _)| k)) { return layout.clone(); }
        }
        let layout = Rc::new(VarLayout { keys: pairs.iter().map(|(k, _)| *k).collect(), hints: Default::default() });
        *slot = Some(layout.clone());
        layout
    }

    fn extend(&self, from: &Rc<VarLayout>, key: Sym, pos: usize) -> Rc<VarLayout> {
        const SLOTS: usize = 8192;
        let mut slots = self.transitions.borrow_mut();
        if slots.is_empty() {
            slots.resize_with(SLOTS, || None);
        }
        let hash = (Rc::as_ptr(from) as usize >> 4) ^ (key.0 as usize).wrapping_mul(0x9e3779b1);
        let slot = &mut slots[hash % SLOTS];
        if let Some(hit) = slot {
            if hit.key == key && Rc::ptr_eq(&hit.from, from) {
                return hit.to.clone();
            }
        }
        let to = Rc::new(from.extend(key, pos));
        *slot = Some(LayoutTransition { from: from.clone(), key, to: to.clone() });
        to
    }
}

#[inline]
pub(crate) const fn own_vals_cap(len: usize) -> usize {
    // Deterministic capacity derived from live `len`, aligned to jemalloc size
    // classes for 16-byte `Value` slots so `OwnVars` needs only a thin pointer.
    match len {
        0 => 0,
        1..=4 => len,
        5..=16 => (len + 1) & !1,
        17..=32 => (len + 3) & !3,
        33..=64 => (len + 7) & !7,
        _ => (len + 15) & !15,
    }
}

pub(crate) struct OwnVars {
    pub(crate) layout: Rc<VarLayout>,
    // Thin pointer to `own_vals_cap(layout.keys.len())` slots of `Value`, of
    // which `0..layout.keys.len()` are initialized. Dangling when `len == 0`.
    pub(crate) vals: *mut Value,
}

impl OwnVars {
    #[inline]
    fn empty(layout: Rc<VarLayout>) -> Self {
        debug_assert!(layout.keys.is_empty());
        Self { layout, vals: std::ptr::NonNull::dangling().as_ptr() }
    }

    fn from_values(layout: Rc<VarLayout>, values: Vec<Value>) -> Self {
        let len = layout.keys.len();
        debug_assert_eq!(len, values.len());
        let cap = own_vals_cap(len);
        if cap == 0 {
            return Self { layout, vals: std::ptr::NonNull::dangling().as_ptr() };
        }
        let al = std::alloc::Layout::array::<Value>(cap).expect("own vars overflow");
        let ptr = unsafe { std::alloc::alloc(al) };
        if ptr.is_null() {
            std::alloc::handle_alloc_error(al);
        }
        let vals = ptr.cast::<Value>();
        for (i, v) in values.into_iter().enumerate() {
            unsafe { std::ptr::write(vals.add(i), v); }
        }
        Self { layout, vals }
    }

    #[inline]
    fn from_nums(layout: Rc<VarLayout>, values: &[f32]) -> Self {
        let len = layout.keys.len();
        debug_assert_eq!(len, values.len());
        let cap = own_vals_cap(len);
        if cap == 0 {
            return Self { layout, vals: std::ptr::NonNull::dangling().as_ptr() };
        }
        let al = std::alloc::Layout::array::<Value>(cap).expect("own vars overflow");
        let ptr = unsafe { std::alloc::alloc(al) };
        if ptr.is_null() {
            std::alloc::handle_alloc_error(al);
        }
        let vals = ptr.cast::<Value>();
        for (i, &v) in values.iter().enumerate() {
            unsafe { std::ptr::write(vals.add(i), Value::Num(v)); }
        }
        Self { layout, vals }
    }

    #[inline]
    pub(crate) fn len(&self) -> usize { self.layout.keys.len() }

    #[inline]
    fn as_slice(&self) -> &[Value] {
        let len = self.len();
        if len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(self.vals, len) }
        }
    }

    pub(crate) fn layout(&self) -> &Rc<VarLayout> {
        &self.layout
    }

    #[inline(always)]
    pub(crate) fn layout_raw_word(&self) -> usize {
        // SAFETY: `Rc<VarLayout>` is a single pointer-sized thin handle (`NonNull<RcBox<VarLayout>>`).
        const _: () = assert!(std::mem::size_of::<Rc<VarLayout>>() == std::mem::size_of::<usize>());
        unsafe { std::ptr::read((&self.layout as *const Rc<VarLayout>).cast::<usize>()) }
    }

    pub(crate) fn approx_heap_bytes(&self) -> usize {
        own_vals_cap(self.len()) * std::mem::size_of::<Value>()
    }

    pub(crate) fn slack_bytes(&self) -> usize {
        let len = self.len();
        (own_vals_cap(len) - len) * std::mem::size_of::<Value>()
    }

    pub(crate) fn iter(&self) -> std::iter::Zip<std::slice::Iter<'_, Sym>, std::slice::Iter<'_, Value>> {
        self.layout.keys.iter().zip(self.as_slice().iter())
    }
}

impl Drop for OwnVars {
    fn drop(&mut self) {
        let len = self.layout.keys.len();
        let cap = own_vals_cap(len);
        if cap == 0 {
            return;
        }
        unsafe {
            std::ptr::drop_in_place(std::ptr::slice_from_raw_parts_mut(self.vals, len));
            let al = std::alloc::Layout::array::<Value>(cap).unwrap_unchecked();
            std::alloc::dealloc(self.vals.cast::<u8>(), al);
        }
    }
}

impl<'a> IntoIterator for &'a OwnVars {
    type Item = (&'a Sym, &'a Value);
    type IntoIter = std::iter::Zip<std::slice::Iter<'a, Sym>, std::slice::Iter<'a, Value>>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

pub(crate) struct IntoOwnVars {
    layout: Rc<VarLayout>,
    values: std::iter::Enumerate<std::vec::IntoIter<Value>>,
}

impl Iterator for IntoOwnVars {
    type Item = (Sym, Value);

    fn next(&mut self) -> Option<Self::Item> {
        let (i, v) = self.values.next()?;
        Some((*self.layout.keys.get(i)?, v))
    }
}

impl IntoIterator for OwnVars {
    type Item = (Sym, Value);
    type IntoIter = IntoOwnVars;

    fn into_iter(self) -> IntoOwnVars {
        let me = std::mem::ManuallyDrop::new(self);
        // SAFETY: `me` will not drop; take ownership of `layout` and move all
        // initialized values into `values` before freeing the backing array.
        let layout = unsafe { std::ptr::read(&me.layout) };
        let len = layout.keys.len();
        let cap = own_vals_cap(len);
        let mut values = Vec::with_capacity(len);
        if cap > 0 {
            unsafe {
                std::ptr::copy_nonoverlapping(me.vals, values.as_mut_ptr(), len);
                values.set_len(len);
                let al = std::alloc::Layout::array::<Value>(cap).unwrap_unchecked();
                std::alloc::dealloc(me.vals.cast::<u8>(), al);
            }
        }
        IntoOwnVars { layout, values: values.into_iter().enumerate() }
    }
}

#[inline]
fn same_immutable_default(v: &Value, default: &Value) -> bool {
    match (v, default) {
        (Value::Null, Value::Null) | (Value::LazyEmptyList, Value::LazyEmptyList) => true,
        (Value::Num(a), Value::Num(b)) => a.to_bits() == b.to_bits(),
        (Value::Path(a), Value::Path(b)) => a == b,
        (Value::Resource(a), Value::Resource(b)) => a == b,
        (Value::Text(a), Value::Text(b)) => {
            !a.is_rich() && !b.is_rich() && (a.same_node(b) || a.as_str() == b.as_str())
        }
        _ => false,
    }
}

pub struct VarStore {
    pub(crate) own: OwnVars,
    own_mask: u32,
    // Low bit selects visual-field writes for atoms and images. Other datums
    // (including filters and matrices) track every write.
    pub(crate) rev: u32,
    pub(crate) defaults: Rc<TypeDefaults>,
}

impl VarStore {
    const SORTED_AT: usize = 16;

    pub(crate) fn empty(defaults: Rc<TypeDefaults>) -> Self {
        let layout = defaults.layouts.empty.clone();
        Self {
            own: OwnVars::empty(layout),
            rev: 0,
            own_mask: 0,
            defaults,
        }
    }

    fn new(pairs: Vec<(Sym, Value)>, defaults: Rc<TypeDefaults>) -> Self {
        let layout = defaults.layouts.complete(&pairs);
        let own_mask = layout.keys.iter().fold(0, |mask, &k| mask | VarLayout::bit(k));
        let vals: Vec<Value> = pairs.into_iter().map(|(_, v)| v).collect();
        Self { own: OwnVars::from_values(layout, vals), own_mask, rev: 0, defaults }
    }

    /// Populate a fresh empty `/matrix` store with the non-default subset of
    /// `[a, b, c, d, e, f]` (indicated by 6-bit `mask`) in a single allocation.
    #[inline]
    pub(crate) fn init_matrix_subset(&mut self, mask: u8, values: &[f32]) {
        debug_assert_eq!(self.own.len(), 0);
        debug_assert_ne!(mask, 0);
        const MAT_SYMS: [Sym; 6] = [sym::A, sym::B, sym::C, sym::D, sym::E, sym::F];
        let mut own_mask = 0u32;
        for (i, &sym) in MAT_SYMS.iter().enumerate() {
            if (mask & (1u8 << i)) != 0 {
                own_mask |= VarLayout::bit(sym);
            }
        }
        let layout = self.defaults.layouts.matrix_layout_for_mask(mask);
        self.own = OwnVars::from_nums(layout, values);
        self.own_mask = own_mask;
    }

    /// High bit of an atom's `rev` records that every visual mutation since `rows::Builder`
    /// recorded `Vm::pose_base_rev[id]` touched ONLY pose fields
    /// (`STEP_X | STEP_Y | DIR | GLIDE_SIZE`) or a movable's turf-to-turf `relocate`.
    /// Cleared unconditionally by `bump_rev()` on ANY other visual mutation.
    const POSE_CHAIN_BIT: u32 = 1 << 31;
    // These bits are for atoms and images only, the JIT counts writes to other datums on its own.
    const WATCHED: u32 = 1 << 30;
    const SHARED: u32 = 1 << 29;
    const COUNT: u32 = Self::SHARED - 2;

    #[inline]
    pub fn rev(&self) -> u32 {
        if self.rev & 1 == 0 { return self.rev >> 1; }
        match self.rev & Self::COUNT {
            Self::COUNT => Self::LAST_REV,
            count => count >> 1,
        }
    }

    pub(crate) const LAST_REV: u32 = u32::MAX >> 1;

    #[inline]
    pub fn bump_rev(&mut self) {
        self.tell_owner();
        if self.rev & 1 != 0 { self.rev &= !Self::POSE_CHAIN_BIT; }
        self.bump_rev_quietly();
    }

    #[inline]
    pub(crate) fn bump_pose_rev(&mut self) {
        self.tell_owner();
        self.bump_rev_quietly();
    }

    /// For a change that has nothing to do with how the atom looks, like its place.
    #[inline]
    pub(crate) fn bump_rev_quietly(&mut self) {
        self.invalidate_huds();
        if self.rev & 1 == 0 {
            self.rev = self.rev.saturating_add(2);
        } else if self.rev & Self::COUNT != Self::COUNT {
            self.rev += 2;
        }
    }

    #[inline]
    pub(crate) fn is_visual_tracked(&self) -> bool {
        (self.rev & 1) != 0
    }

    #[inline]
    pub(crate) fn set_pose_chain(&mut self) {
        debug_assert!(self.rev & 1 != 0);
        self.rev |= Self::POSE_CHAIN_BIT;
    }

    #[inline]
    pub(crate) fn pose_chain_intact(&self) -> bool {
        self.rev & 1 != 0 && (self.rev & Self::POSE_CHAIN_BIT) != 0
    }

    #[inline]
    pub(crate) fn is_pose_sym(k: Sym) -> bool {
        matches!(k, sym::STEP_X | sym::STEP_Y | sym::DIR | sym::GLIDE_SIZE)
    }

    /// The next visual change puts `id` on the list `Changed::take` hands out. False when it cannot be told.
    pub(crate) fn watch_owner(&mut self, id: ObjId) -> bool {
        if self.rev & 1 == 0 { return false; }
        CHANGED.with_borrow_mut(|changed| changed.owners.insert(self as *const _ as usize, id));
        self.rev |= Self::WATCHED;
        true
    }

    /// For an appearance many atoms use, any change to it counts for all of them.
    pub(crate) fn watch_shared(&mut self) -> bool {
        self.rev |= if self.rev & 1 == 0 { 0 } else { Self::SHARED };
        self.rev & 1 != 0
    }

    /// Removes any pending watch entry before this store is dropped or replaced.
    #[inline]
    pub(crate) fn clear_watch(&mut self) {
        if self.rev & 1 != 0 && self.rev & Self::WATCHED != 0 {
            self.clear_watch_slow();
        }
    }

    #[cold]
    fn clear_watch_slow(&mut self) {
        CHANGED.with_borrow_mut(|changed| {
            changed.owners.remove(&(self as *const _ as usize));
        });
        self.rev &= !Self::WATCHED;
    }

    #[inline]
    pub(crate) fn tell_owner(&mut self) {
        if self.rev & 1 != 0 && self.rev & (Self::WATCHED | Self::SHARED) != 0 { self.tell_owner_slow(); }
    }

    #[cold]
    fn tell_owner_slow(&mut self) {
        CHANGED.with_borrow_mut(|changed| {
            changed.all |= self.rev & Self::SHARED != 0;
            if let Some(id) = changed.owners.remove(&(self as *const _ as usize)) { changed.ids.push(id); }
        });
        self.rev &= !(Self::WATCHED | Self::SHARED);
    }

    #[inline]
    pub fn get_own_sym(&self, k: Sym) -> Option<&Value> {
        let layout = &self.own.layout;
        if self.own_mask & VarLayout::bit(k) == 0 { return None; }
        // SAFETY: `layout.lookup` only returns indices `< layout.keys.len()`,
        // which are all initialized in `self.own.vals`.
        layout.lookup(k).map(|i| unsafe { &*self.own.vals.add(i) })
    }

    #[inline]
    pub(crate) fn lookup_own_slot(&self, k: Sym) -> Option<usize> {
        if self.own_mask & VarLayout::bit(k) == 0 {
            return None;
        }
        self.own.layout.lookup(k)
    }

    /// Monomorphic-IC fast path for pure-data (non-visual, non-light, non-converting)
    /// in-place numeric updates on an existing own `Value::Num` slot.
    ///
    /// Guards both `layout_raw_word == cached_layout` AND `keys.get(cached_slot) == Some(&k)`
    /// (preventing ABA/out-of-bounds access if a `VarLayout` was evicted and its address reused).
    #[inline(always)]
    pub(crate) fn try_update_own_num_slot(
        &mut self,
        k: Sym,
        cached_layout: usize,
        cached_slot: usize,
        op: impl FnOnce(f32) -> f32,
    ) -> Option<f32> {
        if self.own.layout_raw_word() != cached_layout {
            return None;
        }
        if self.own.layout.keys.get(cached_slot) != Some(&k) {
            return None;
        }
        // SAFETY: `cached_slot < self.own.layout.keys.len()`, and `0..keys.len()`
        // are all initialized in `self.own.vals`.
        let slot = unsafe { &mut *self.own.vals.add(cached_slot) };
        let Value::Num(n) = slot else {
            return None;
        };
        let next = op(*n);
        *n = next;
        if self.rev & 1 == 0 {
            self.bump_rev();
        }
        Some(next)
    }

    /// In-place numeric update at a verified `own` slot index (`slot < own.len()`),
    /// for pure-data (non-visual, non-light, non-converting) fields.
    #[inline(always)]
    pub(crate) fn try_update_own_num_at(
        &mut self,
        slot_idx: usize,
        op: impl FnOnce(f32) -> f32,
    ) -> Option<f32> {
        debug_assert!(slot_idx < self.own.len());
        // SAFETY: caller verified `slot_idx < self.own.len()`.
        let slot = unsafe { &mut *self.own.vals.add(slot_idx) };
        let Value::Num(n) = slot else {
            return None;
        };
        let next = op(*n);
        *n = next;
        if self.rev & 1 == 0 {
            self.bump_rev();
        }
        Some(next)
    }

    #[cfg(feature = "jit")]
    #[inline]
    pub(crate) fn defaults_raw_word(&self) -> usize {
        const _: () = assert!(std::mem::size_of::<Rc<TypeDefaults>>() == std::mem::size_of::<usize>());
        unsafe { std::ptr::read((&self.defaults as *const Rc<TypeDefaults>).cast::<usize>()) }
    }

    #[inline]
    pub fn get_sym(&self, k: Sym) -> Option<&Value> {
        self.get_own_sym(k).or_else(|| self.defaults.get(k))
    }

    #[inline]
    pub fn get(&self, syms: &SymTable, k: &str) -> Option<&Value> {
        syms.get(k).and_then(|s| self.get_sym(s))
    }

    #[inline]
    pub fn contains_sym(&self, k: Sym) -> bool {
        self.get_own_sym(k).is_some() || self.defaults.contains_key(k)
    }

    #[inline]
    pub fn contains_key(&self, syms: &SymTable, k: &str) -> bool {
        syms.get(k).is_some_and(|s| self.contains_sym(s))
    }

    #[inline]
    pub(crate) fn is_visual_sym(k: Sym) -> bool {
        k.0 <= sym::UNDERLAYS.0
            || matches!(
                k,
                sym::LOC
                    | sym::STEP_X
                    | sym::STEP_Y
                    | sym::APPEARANCE
                    | sym::VIS_CONTENTS
                    | sym::FILTERS
                    | sym::PARTICLES
                    | sym::GLIDE_SIZE
                    | sym::ANIMATE_MOVEMENT
                    | sym::STEP_SIZE_PROC
                    | sym::MOUSE_OVER_POINTER
                    | sym::MOUSE_DRAG_POINTER
                    | sym::MOUSE_DROP_POINTER
                    | sym::MOUSE_DROP_ZONE
                    | sym::OPACITY
                    | sym::DENSITY
                    | sym::LUMINOSITY
                    | sym::VERBS
                    | sym::OVERRIDE
            )
    }

    #[inline]
    pub(crate) fn is_light_sym(k: Sym) -> bool {
        (sym::LIGHT_ON.0..=sym::LIGHT_COLOR.0).contains(&k.0)
    }

    /// True if any of `pixel_x`, `pixel_w`, `pixel_y`, or `pixel_z` may be present
    /// in this object's own-var bloom filter (single-instruction fast-reject for perimeter scan).
    #[inline]
    pub(crate) fn may_have_own_pixel_shift(&self) -> bool {
        const MASK: u32 = VarLayout::bit(sym::PIXEL_X)
            | VarLayout::bit(sym::PIXEL_W)
            | VarLayout::bit(sym::PIXEL_Y)
            | VarLayout::bit(sym::PIXEL_Z);
        (self.own_mask & MASK) != 0
    }

    #[inline]
    pub fn insert_sym(&mut self, k: Sym, v: Value) -> Option<Value> {
        self.insert_sym_inner(k, v, true)
    }

    /// Single-lookup in-place replacement when `k` is already stored in `self.own`.
    /// Returns `Ok(old)` on hit or `Err(v)` (without mutating `rev` or `own`) on miss.
    #[inline]
    pub(crate) fn try_replace_own_sym(&mut self, k: Sym, v: Value, bump_global_light: bool) -> Result<Value, Value> {
        let bit = VarLayout::bit(k);
        if self.own_mask & bit == 0 {
            return Err(v);
        }
        let Some(i) = self.own.layout.lookup(k) else {
            return Err(v);
        };
        if self.rev & 1 == 0 {
            self.bump_rev();
        } else if Self::is_pose_sym(k) {
            self.bump_pose_rev();
        } else if Self::is_visual_sym(k) {
            self.bump_rev();
        }
        if bump_global_light && Self::is_light_sym(k) {
            bump_light_rev();
        }
        // SAFETY: `layout.lookup` only returns indices `< layout.keys.len()`,
        // which are all initialized in `self.own.vals`.
        Ok(std::mem::replace(unsafe { &mut *self.own.vals.add(i) }, v))
    }

    /// Single-lookup in-place numeric update for an existing `own` `Value::Num` slot.
    /// Returns `Some(new_val)` on hit, leaving the store untouched (`None`) on miss or non-`Num`.
    #[inline]
    pub(crate) fn try_update_own_num(
        &mut self,
        k: Sym,
        bump_global_light: bool,
        op: impl FnOnce(f32) -> f32,
    ) -> Option<f32> {
        let bit = VarLayout::bit(k);
        if self.own_mask & bit == 0 {
            return None;
        }
        let i = self.own.layout.lookup(k)?;
        // SAFETY: `layout.lookup` only returns indices `< layout.keys.len()`.
        let slot = unsafe { &mut *self.own.vals.add(i) };
        let Value::Num(n) = slot else {
            return None;
        };
        let next = op(*n);
        *n = next;
        if self.rev & 1 == 0 {
            self.bump_rev();
        } else if Self::is_pose_sym(k) {
            self.bump_pose_rev();
        } else if Self::is_visual_sym(k) {
            self.bump_rev();
        }
        if bump_global_light && Self::is_light_sym(k) {
            bump_light_rev();
        }
        Some(next)
    }

    #[inline]
    pub(crate) fn insert_sym_inner(&mut self, k: Sym, v: Value, bump_global_light: bool) -> Option<Value> {
        if self.rev & 1 == 0 {
            self.bump_rev();
        } else if Self::is_pose_sym(k) {
            self.bump_pose_rev();
        } else if Self::is_visual_sym(k) {
            self.bump_rev();
        }
        if bump_global_light && Self::is_light_sym(k) {
            bump_light_rev();
        }
        let len = self.own_len();
        let bit = VarLayout::bit(k);
        let pos = if len < Self::SORTED_AT && self.own_mask & bit == 0 {
            len
        } else {
            let layout = &self.own.layout;
            let hint = layout.hint(k);
            if let Some(i) = layout.cached_position(k, hint.get()) {
                return Some(std::mem::replace(unsafe { &mut *self.own.vals.add(i) }, v));
            }
            match layout.index(k) {
                Ok(i) => {
                    if i < VarLayout::MISS as usize { hint.set(i as u16); }
                    return Some(std::mem::replace(unsafe { &mut *self.own.vals.add(i) }, v));
                }
                Err(i) => i,
            }
        };
        // Elide allocating an own slot when writing an immutable scalar value
        // that already matches the shared TypeDefaults entry.
        if self.defaults.get(k).is_some_and(|default| same_immutable_default(&v, default)) {
            return None;
        }
        self.insert_split(len, pos, k, v);
        self.own_mask |= bit;
        None
    }

    fn insert_split(&mut self, len: usize, pos: usize, k: Sym, v: Value) {
        // Compute the next layout before touching `vals` so an allocation
        // failure leaves `self.own` intact.
        let new_layout = if len >= 128 {
            // Large ad-hoc layouts are outside the cache. Grow the private key
            // array in place after detaching from the last shared prefix.
            let mut next = self.own.layout.clone();
            let inner = Rc::make_mut(&mut next);
            inner.keys.insert(pos, k);
            inner.hint(k).set(0);
            next
        } else {
            self.defaults.layouts.extend(&self.own.layout, k, pos)
        };
        let old_cap = own_vals_cap(len);
        let new_cap = own_vals_cap(len + 1);
        let ptr = if new_cap != old_cap {
            let new_al = std::alloc::Layout::array::<Value>(new_cap).expect("own vars overflow");
            let raw = if old_cap == 0 {
                unsafe { std::alloc::alloc(new_al) }
            } else {
                let old_al = std::alloc::Layout::array::<Value>(old_cap).expect("own vars overflow");
                unsafe { std::alloc::realloc(self.own.vals.cast::<u8>(), old_al, new_al.size()) }
            };
            if raw.is_null() {
                std::alloc::handle_alloc_error(new_al);
            }
            raw.cast::<Value>()
        } else {
            self.own.vals
        };
        if len + 1 == Self::SORTED_AT {
            // Small layouts have insertion order. Preserve the correspondence
            // when crossing into sorted layouts for the first time.
            let mut values = std::array::from_fn::<_, { VarStore::SORTED_AT }, _>(|i| {
                if i < len {
                    (self.own.layout.keys[i], unsafe { std::ptr::read(ptr.add(i)) })
                } else {
                    (k, Value::Null)
                }
            });
            values[len].1 = v;
            values.sort_unstable_by_key(|(key, _)| *key);
            for (i, (_, value)) in values.into_iter().enumerate() {
                unsafe { std::ptr::write(ptr.add(i), value); }
            }
        } else {
            unsafe {
                std::ptr::copy(ptr.add(pos), ptr.add(pos + 1), len - pos);
                std::ptr::write(ptr.add(pos), v);
            }
        }
        self.own.vals = ptr;
        self.own.layout = new_layout;
    }

    /// Write through a borrowed name, interning if needed.
    #[inline]
    pub fn insert_name(&mut self, syms: &mut SymTable, name: &str, v: Value) -> Option<Value> {
        let k = syms.intern(name);
        self.insert_sym(k, v)
    }

    pub fn own_len(&self) -> usize {
        self.own.len()
    }

    /// Remove any own-var entries matching `remove`, rebuilding `OwnVars` layout
    /// and `own_mask` and bumping `rev`. Returns the removed `(sym, value)` pairs
    /// so the caller can `gc_release` non-weak values cleanly with zero leaks.
    pub(crate) fn remove_own_syms(&mut self, remove: &HashSet<Sym>) -> Vec<(Sym, Value)> {
        if remove.is_empty() || self.own.len() == 0 {
            return Vec::new();
        }
        let remove_mask = remove
            .iter()
            .fold(0u32, |mask, &k| mask | VarLayout::bit(k));
        if (self.own_mask & remove_mask) == 0 {
            return Vec::new();
        }
        if !self.own.layout.keys.iter().any(|k| remove.contains(k)) {
            return Vec::new();
        }
        let old_own = std::mem::replace(
            &mut self.own,
            OwnVars::empty(self.defaults.layouts.empty.clone()),
        );
        let mut kept = Vec::with_capacity(old_own.len());
        let mut removed = Vec::new();
        for (k, v) in old_own {
            if remove.contains(&k) {
                removed.push((k, v));
            } else {
                kept.push((k, v));
            }
        }
        if kept.len() >= Self::SORTED_AT {
            kept.sort_unstable_by_key(|(k, _)| *k);
        }
        if kept.is_empty() {
            self.own_mask = 0;
        } else {
            let layout = self.defaults.layouts.complete(&kept);
            self.own_mask = layout
                .keys
                .iter()
                .fold(0, |mask, &k| mask | VarLayout::bit(k));
            let vals: Vec<Value> = kept.into_iter().map(|(_, v)| v).collect();
            self.own = OwnVars::from_values(layout, vals);
        }
        self.bump_rev();
        removed
    }
}

const CONTENTS_TOMBSTONE: ObjId = ObjId(u32::MAX);
const CONTENTS_LARGE_THRESHOLD: usize = 64;
const CONTENTS_TAG_MASK: usize = 0b11;
const CONTENTS_TAG_ONE: usize = 0b01;
const CONTENTS_TAG_TWO: usize = 0b11;
/// 28-bit packed ID limit for 2-item inline storage (268M > 2x REF_OBJ_LIMIT),
/// leaving 5 bits for 2x2-bit ranks + 1-bit ranked flag in the 64-bit word.
const CONTENTS_MAX_PACKED_ID: u32 = 0x0FFF_FFFF;

#[derive(Default, Clone)]
struct LargeContents {
    /// 4-rank BYOND order: 0 = owned Turf, 1 = owned Obj/Movable, 2 = owned Mob,
    /// 3 = non-owned overlapping wide movable (or unranked append tail).
    buckets: [Vec<ObjId>; 4],
    tombstones: [u32; 4],
    positions: HashMap<ObjId, (u8, u32)>,
}

impl LargeContents {
    #[cfg(test)]
    #[inline]
    fn total_tombstones(&self) -> usize {
        self.tombstones.iter().map(|&t| t as usize).sum()
    }

    fn compact_bucket(&mut self, r: usize) {
        let bucket = &mut self.buckets[r];
        let mut write = 0usize;
        for read in 0..bucket.len() {
            let item = bucket[read];
            if item != CONTENTS_TOMBSTONE {
                bucket[write] = item;
                self.positions.insert(item, (r as u8, write as u32));
                write += 1;
            }
        }
        bucket.truncate(write);
        self.tombstones[r] = 0;
    }
}

/// Container contents preserving BYOND's 4-rank insertion order with O(1)
/// insertion into any rank, membership, and amortized removal on large
/// containers (e.g. `/area/space`, crowded mob tiles).
///
/// Tagged 64-bit word layout:
/// - `0`: empty
/// - tag `0b01`: 1 inline `ObjId` (32 bits) + 2-bit rank + 1-bit ranked flag
/// - tag `0b11`: 2 inline `ObjId`s (28 bits each) + 2x2-bit ranks + 1-bit ranked flag
/// - non-null tag `0b00`: `Box<HeapContents>`
pub struct ObjContents {
    raw: *mut HeapContents,
}

impl Default for ObjContents {
    #[inline]
    fn default() -> Self {
        Self { raw: std::ptr::null_mut() }
    }
}

impl Clone for ObjContents {
    fn clone(&self) -> Self {
        let addr = self.raw.addr();
        if addr == 0 || (addr & CONTENTS_TAG_MASK) != 0 {
            Self { raw: self.raw }
        } else {
            let heap = unsafe { (*self.raw).clone() };
            Self { raw: Box::into_raw(Box::new(heap)) }
        }
    }
}

impl Drop for ObjContents {
    fn drop(&mut self) {
        let addr = self.raw.addr();
        if addr != 0 && (addr & CONTENTS_TAG_MASK) == 0 {
            unsafe { drop(Box::from_raw(self.raw)); }
        }
    }
}

#[derive(Default, Clone)]
struct HeapContents {
    /// Used when `large.is_none()` (< 64 items); empty when `large.is_some()`.
    items: Vec<ObjId>,
    /// Live item counts per rank `0..4` while `ranked && large.is_none()`.
    counts: [u8; 4],
    /// True when items/buckets carry accurate 4-rank partitioning.
    ranked: bool,
    large: Option<Box<LargeContents>>,
}

enum ContentsView<'a> {
    Inline { items: [ObjId; 2], len: u8 },
    Heap(&'a HeapContents),
}

impl ObjContents {
    #[inline]
    fn encode_one(id: ObjId) -> *mut HeapContents {
        Self::encode_one_inner(id, 3, false)
    }

    #[inline]
    fn encode_one_ranked(id: ObjId, rank: u8) -> *mut HeapContents {
        Self::encode_one_inner(id, rank, true)
    }

    #[inline]
    fn encode_one_inner(id: ObjId, rank: u8, ranked: bool) -> *mut HeapContents {
        std::ptr::without_provenance_mut(
            (usize::from(ranked) << 36)
                | (((rank & 3) as usize) << 34)
                | ((id.0 as usize) << 2)
                | CONTENTS_TAG_ONE,
        )
    }

    #[inline]
    fn encode_two(first: ObjId, second: ObjId) -> *mut HeapContents {
        Self::encode_two_inner(first, 3, second, 3, false)
    }

    #[inline]
    fn encode_two_ranked(first: ObjId, r1: u8, second: ObjId, r2: u8) -> *mut HeapContents {
        Self::encode_two_inner(first, r1, second, r2, true)
    }

    #[inline]
    fn encode_two_inner(first: ObjId, r1: u8, second: ObjId, r2: u8, ranked: bool) -> *mut HeapContents {
        debug_assert!(first.0 <= CONTENTS_MAX_PACKED_ID && second.0 <= CONTENTS_MAX_PACKED_ID);
        std::ptr::without_provenance_mut(
            (usize::from(ranked) << 62)
                | (((r2 & 3) as usize) << 60)
                | (((r1 & 3) as usize) << 58)
                | ((second.0 as usize) << 30)
                | ((first.0 as usize) << 2)
                | CONTENTS_TAG_TWO,
        )
    }

    #[inline]
    fn decode_one(addr: usize) -> (ObjId, u8, bool) {
        let id = ObjId((addr >> 2) as u32);
        let rank = ((addr >> 34) & 3) as u8;
        let ranked = ((addr >> 36) & 1) != 0;
        (id, rank, ranked)
    }

    #[inline]
    fn decode_two(addr: usize) -> (ObjId, u8, ObjId, u8, bool) {
        let first = ObjId(((addr >> 2) & (CONTENTS_MAX_PACKED_ID as usize)) as u32);
        let second = ObjId(((addr >> 30) & (CONTENTS_MAX_PACKED_ID as usize)) as u32);
        let r1 = ((addr >> 58) & 3) as u8;
        let r2 = ((addr >> 60) & 3) as u8;
        let ranked = ((addr >> 62) & 1) != 0;
        (first, r1, second, r2, ranked)
    }

    #[inline]
    fn view(&self) -> ContentsView<'_> {
        let addr = self.raw.addr();
        if addr == 0 {
            return ContentsView::Inline { items: [ObjId(0); 2], len: 0 };
        }
        match addr & CONTENTS_TAG_MASK {
            CONTENTS_TAG_ONE => ContentsView::Inline {
                items: [ObjId((addr >> 2) as u32), ObjId(0)],
                len: 1,
            },
            CONTENTS_TAG_TWO => {
                let (first, _, second, _, _) = Self::decode_two(addr);
                ContentsView::Inline { items: [first, second], len: 2 }
            }
            _ => ContentsView::Heap(unsafe { &*self.raw }),
        }
    }

    /// True if this container tracks 4-rank metadata (empty containers are vacuously ranked).
    #[inline]
    pub fn is_ranked(&self) -> bool {
        let addr = self.raw.addr();
        if addr == 0 {
            return true;
        }
        match addr & CONTENTS_TAG_MASK {
            CONTENTS_TAG_ONE => ((addr >> 36) & 1) != 0,
            CONTENTS_TAG_TWO => ((addr >> 62) & 1) != 0,
            _ => unsafe { (*self.raw).ranked },
        }
    }

    /// Rebuild an unranked container (e.g. restored from a snapshot) with exact per-item ranks.
    pub fn rebuild_ranked(&mut self, items: &[ObjId], ranks: &[u8]) {
        debug_assert_eq!(items.len(), ranks.len());
        if items.len() < CONTENTS_LARGE_THRESHOLD {
            *self = ObjContents::default();
            for (&id, &rank) in items.iter().zip(ranks.iter()) {
                self.push_ranked(id, rank);
            }
            return;
        }
        let mut counts = [0usize; 4];
        for &rank in ranks {
            debug_assert!(rank < 4);
            counts[rank as usize] += 1;
        }
        let mut buckets = [
            Vec::with_capacity(counts[0]),
            Vec::with_capacity(counts[1]),
            Vec::with_capacity(counts[2]),
            Vec::with_capacity(counts[3]),
        ];
        let mut positions = HashMap::with_capacity_and_hasher(items.len(), Default::default());
        for (&id, &rank) in items.iter().zip(ranks.iter()) {
            debug_assert_ne!(id, CONTENTS_TOMBSTONE);
            let r = rank as usize;
            positions.entry(id).or_insert_with(|| {
                let idx = buckets[r].len() as u32;
                buckets[r].push(id);
                (rank, idx)
            });
        }
        let mut heap = HeapContents {
            items: Vec::new(),
            counts: [0; 4],
            ranked: true,
            large: Some(Box::new(LargeContents {
                buckets,
                tombstones: [0; 4],
                positions,
            })),
        };
        if heap.large.as_ref().is_some_and(|l| l.positions.len() < CONTENTS_LARGE_THRESHOLD / 2) {
            heap.demote_from_large();
        }
        *self = ObjContents {
            raw: Box::into_raw(Box::new(heap)),
        };
    }

    #[inline]
    pub fn len(&self) -> usize {
        match self.view() {
            ContentsView::Inline { len, .. } => len as usize,
            ContentsView::Heap(h) => match &h.large {
                None => h.items.len(),
                Some(l) => l.positions.len(),
            },
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool { self.len() == 0 }

    pub(crate) fn approx_bytes(&self) -> usize {
        match self.view() {
            ContentsView::Inline { .. } => 0,
            ContentsView::Heap(h) => std::mem::size_of::<HeapContents>()
                + h.items.capacity() * std::mem::size_of::<ObjId>()
                + h.large.as_ref().map_or(0, |l| {
                    std::mem::size_of::<LargeContents>()
                        + l.buckets.iter().map(|b| b.capacity() * std::mem::size_of::<ObjId>()).sum::<usize>()
                        + l.positions.capacity() * 12
                }),
        }
    }

    #[inline]
    pub fn iter(&self) -> ObjContentsIter<'_> {
        match self.view() {
            ContentsView::Inline { items, len } => ObjContentsIter {
                inner: ObjContentsIterInner::Inline { items, idx: 0, len },
            },
            ContentsView::Heap(h) => match &h.large {
                None => ObjContentsIter {
                    inner: ObjContentsIterInner::Slice(h.items.iter()),
                },
                Some(l) => ObjContentsIter {
                    inner: ObjContentsIterInner::Buckets {
                        buckets: &l.buckets,
                        tombstones: l.tombstones,
                        bucket_idx: 0,
                        iter: l.buckets[0].iter(),
                        remaining: l.positions.len(),
                    },
                },
            },
        }
    }

    #[inline]
    pub fn contains(&self, id: ObjId) -> bool {
        match self.view() {
            ContentsView::Inline { items, len } => items[..len as usize].contains(&id),
            ContentsView::Heap(h) => match &h.large {
                None => h.items.contains(&id),
                Some(l) => l.positions.contains_key(&id),
            },
        }
    }

    pub fn push(&mut self, id: ObjId) {
        debug_assert_ne!(id, CONTENTS_TOMBSTONE);
        let addr = self.raw.addr();
        if addr == 0 {
            self.raw = Self::encode_one(id);
            return;
        }
        match addr & CONTENTS_TAG_MASK {
            CONTENTS_TAG_ONE => {
                let (first, _, _) = Self::decode_one(addr);
                if first.0 <= CONTENTS_MAX_PACKED_ID && id.0 <= CONTENTS_MAX_PACKED_ID {
                    self.raw = Self::encode_two(first, id);
                } else {
                    let mut items = Vec::with_capacity(4);
                    items.push(first);
                    items.push(id);
                    self.raw = Box::into_raw(Box::new(HeapContents {
                        items,
                        counts: [0; 4],
                        ranked: false,
                        large: None,
                    }));
                }
            }
            CONTENTS_TAG_TWO => {
                let (first, _, second, _, _) = Self::decode_two(addr);
                let mut items = Vec::with_capacity(4);
                items.push(first);
                items.push(second);
                items.push(id);
                self.raw = Box::into_raw(Box::new(HeapContents {
                    items,
                    counts: [0; 4],
                    ranked: false,
                    large: None,
                }));
            }
            _ => unsafe { (*self.raw).push(id) },
        }
    }

    /// Inserts `id` at the tail of its BYOND rank bucket (`0 = owned Turf`,
    /// `1 = owned Obj/Movable`, `2 = owned Mob`, `3 = overlapping wide movable`).
    /// Strictly O(1) on `LargeContents` (>= 64 items) and zero-scan on small `HeapContents`.
    pub fn push_ranked(&mut self, id: ObjId, rank: u8) {
        debug_assert_ne!(id, CONTENTS_TOMBSTONE);
        debug_assert!(rank < 4);
        let rank = rank.min(3);
        let addr = self.raw.addr();
        if addr == 0 {
            self.raw = Self::encode_one_ranked(id, rank);
            return;
        }
        match addr & CONTENTS_TAG_MASK {
            CONTENTS_TAG_ONE => {
                let (first, r1, ranked) = Self::decode_one(addr);
                if first == id {
                    return;
                }
                let r1 = if ranked { r1 } else { 3 };
                let (a, ra, b, rb) = if rank < r1 { (id, rank, first, r1) } else { (first, r1, id, rank) };
                if a.0 <= CONTENTS_MAX_PACKED_ID && b.0 <= CONTENTS_MAX_PACKED_ID {
                    self.raw = Self::encode_two_ranked(a, ra, b, rb);
                } else {
                    let mut items = Vec::with_capacity(4);
                    items.push(a);
                    items.push(b);
                    let mut counts = [0u8; 4];
                    counts[ra as usize] += 1;
                    counts[rb as usize] += 1;
                    self.raw = Box::into_raw(Box::new(HeapContents {
                        items,
                        counts,
                        ranked: true,
                        large: None,
                    }));
                }
            }
            CONTENTS_TAG_TWO => {
                let (first, r1, second, r2, ranked) = Self::decode_two(addr);
                if first == id || second == id {
                    return;
                }
                let (r1, r2) = if ranked { (r1, r2) } else { (3, 3) };
                let mut counts = [0u8; 4];
                counts[r1 as usize] += 1;
                counts[r2 as usize] += 1;
                let mut items = Vec::with_capacity(4);
                items.push(first);
                items.push(second);
                let ins: usize = counts[..=rank as usize].iter().map(|&c| c as usize).sum();
                items.insert(ins, id);
                counts[rank as usize] += 1;
                self.raw = Box::into_raw(Box::new(HeapContents {
                    items,
                    counts,
                    ranked: true,
                    large: None,
                }));
            }
            _ => unsafe { (*self.raw).push_ranked(id, rank) },
        }
    }

    /// Adds `id` in front of the last `n` live items in place.
    #[allow(dead_code)]
    pub fn push_before(&mut self, id: ObjId, n: usize) {
        debug_assert_ne!(id, CONTENTS_TOMBSTONE);
        if n == 0 {
            return self.push(id);
        }
        let addr = self.raw.addr();
        if addr == 0 {
            self.raw = Self::encode_one(id);
            return;
        }
        match addr & CONTENTS_TAG_MASK {
            CONTENTS_TAG_ONE => {
                let (first, _, _) = Self::decode_one(addr);
                if first == id {
                    return;
                }
                if id.0 <= CONTENTS_MAX_PACKED_ID && first.0 <= CONTENTS_MAX_PACKED_ID {
                    self.raw = Self::encode_two(id, first);
                } else {
                    let mut items = Vec::with_capacity(4);
                    items.push(id);
                    items.push(first);
                    self.raw = Box::into_raw(Box::new(HeapContents {
                        items,
                        counts: [0; 4],
                        ranked: false,
                        large: None,
                    }));
                }
            }
            CONTENTS_TAG_TWO => {
                let (first, _, second, _, _) = Self::decode_two(addr);
                if first == id || second == id {
                    return;
                }
                let mut items = Vec::with_capacity(4);
                if n == 1 {
                    items.push(first);
                    items.push(id);
                    items.push(second);
                } else {
                    items.push(id);
                    items.push(first);
                    items.push(second);
                }
                self.raw = Box::into_raw(Box::new(HeapContents {
                    items,
                    counts: [0; 4],
                    ranked: false,
                    large: None,
                }));
            }
            _ => unsafe { (*self.raw).push_before(id, n) },
        }
    }

    /// How many items at the end match.
    #[allow(dead_code)]
    pub fn count_last(&self, matches: impl Fn(ObjId) -> bool) -> usize {
        match self.view() {
            ContentsView::Inline { items, len } => items[..len as usize].iter().rev().take_while(|&&id| matches(id)).count(),
            ContentsView::Heap(h) => match &h.large {
                None => h.items.iter().rev().take_while(|&&id| matches(id)).count(),
                Some(l) => {
                    let mut count = 0usize;
                    for r in (0..4).rev() {
                        for &id in l.buckets[r].iter().rev() {
                            if id == CONTENTS_TOMBSTONE {
                                continue;
                            }
                            if matches(id) {
                                count += 1;
                            } else {
                                return count;
                            }
                        }
                    }
                    count
                }
            },
        }
    }

    pub fn remove(&mut self, id: ObjId) -> bool {
        let addr = self.raw.addr();
        if addr == 0 {
            return false;
        }
        match addr & CONTENTS_TAG_MASK {
            CONTENTS_TAG_ONE => {
                if ObjId((addr >> 2) as u32) == id {
                    self.raw = std::ptr::null_mut();
                    true
                } else {
                    false
                }
            }
            CONTENTS_TAG_TWO => {
                let (first, r1, second, r2, ranked) = Self::decode_two(addr);
                if first == id {
                    self.raw = Self::encode_one_inner(second, r2, ranked);
                    true
                } else if second == id {
                    self.raw = Self::encode_one_inner(first, r1, ranked);
                    true
                } else {
                    false
                }
            }
            _ => {
                let removed = unsafe { (*self.raw).remove(id) };
                if removed {
                    let empty = unsafe { (*self.raw).items.is_empty() && (*self.raw).large.is_none() };
                    if empty {
                        unsafe { drop(Box::from_raw(self.raw)); }
                        self.raw = std::ptr::null_mut();
                    }
                }
                removed
            }
        }
    }

    #[inline]
    pub fn extend_into(&self, out: &mut Vec<ObjId>) {
        match self.view() {
            ContentsView::Inline { items, len } => out.extend_from_slice(&items[..len as usize]),
            ContentsView::Heap(h) => match &h.large {
                None => out.extend_from_slice(&h.items),
                Some(l) => {
                    out.reserve(l.positions.len());
                    for r in 0..4 {
                        if l.tombstones[r] == 0 {
                            out.extend_from_slice(&l.buckets[r]);
                        } else {
                            out.extend(l.buckets[r].iter().copied().filter(|&c| c != CONTENTS_TOMBSTONE));
                        }
                    }
                }
            },
        }
    }

    pub fn to_vec(&self) -> Vec<ObjId> {
        let mut out = Vec::with_capacity(self.len());
        self.extend_into(&mut out);
        out
    }

    #[inline]
    pub fn nth(&self, mut idx: usize) -> Option<ObjId> {
        match self.view() {
            ContentsView::Inline { items, len } => items[..len as usize].get(idx).copied(),
            ContentsView::Heap(h) => match &h.large {
                None => h.items.get(idx).copied(),
                Some(l) => {
                    for r in 0..4 {
                        let live = l.buckets[r].len() - l.tombstones[r] as usize;
                        if idx < live {
                            return if l.tombstones[r] == 0 {
                                l.buckets[r].get(idx).copied()
                            } else {
                                l.buckets[r].iter().copied().filter(|&id| id != CONTENTS_TOMBSTONE).nth(idx)
                            };
                        }
                        idx -= live;
                    }
                    None
                }
            },
        }
    }
}

impl HeapContents {
    fn promote_to_large(&mut self) {
        let mut positions = HashMap::with_capacity_and_hasher(self.items.len(), Default::default());
        let mut buckets: [Vec<ObjId>; 4] = Default::default();
        if self.ranked {
            let mut offset = 0usize;
            for rk in 0..4 {
                let n = self.counts[rk] as usize;
                if n > 0 {
                    let slice = &self.items[offset..offset + n];
                    buckets[rk].extend_from_slice(slice);
                    for (pos, &item) in slice.iter().enumerate() {
                        positions.insert(item, (rk as u8, pos as u32));
                    }
                    offset += n;
                }
            }
            self.items = Vec::new();
            self.counts = [0; 4];
        } else {
            let items = std::mem::take(&mut self.items);
            for (pos, &item) in items.iter().enumerate() {
                positions.insert(item, (3, pos as u32));
            }
            buckets[3] = items;
        }
        self.large = Some(Box::new(LargeContents {
            buckets,
            tombstones: [0; 4],
            positions,
        }));
    }

    pub fn push(&mut self, id: ObjId) {
        debug_assert_ne!(id, CONTENTS_TOMBSTONE);
        if let Some(l) = &mut self.large {
            if l.positions.contains_key(&id) {
                return;
            }
            let idx = l.buckets[3].len() as u32;
            l.buckets[3].push(id);
            l.positions.insert(id, (3, idx));
            return;
        }
        self.items.push(id);
        if self.ranked {
            self.counts[3] += 1;
        }
        if self.items.len() >= CONTENTS_LARGE_THRESHOLD {
            self.promote_to_large();
        }
    }

    pub fn push_ranked(&mut self, id: ObjId, rank: u8) {
        debug_assert_ne!(id, CONTENTS_TOMBSTONE);
        let r = rank as usize;
        if let Some(l) = &mut self.large {
            if l.positions.contains_key(&id) {
                return;
            }
            let idx = l.buckets[r].len() as u32;
            l.buckets[r].push(id);
            l.positions.insert(id, (rank, idx));
            return;
        }
        if self.items.contains(&id) {
            return;
        }
        let ins: usize = self.counts[..=r].iter().map(|&c| c as usize).sum();
        self.items.insert(ins, id);
        self.counts[r] += 1;
        if self.items.len() >= CONTENTS_LARGE_THRESHOLD {
            self.promote_to_large();
        }
    }

    #[allow(dead_code)]
    pub fn push_before(&mut self, id: ObjId, n: usize) {
        debug_assert_ne!(id, CONTENTS_TOMBSTONE);
        self.ranked = false;
        self.counts = [0; 4];
        if let Some(l) = &mut self.large {
            if l.positions.contains_key(&id) {
                return;
            }
            let mut rem = n;
            let mut target_r = 3usize;
            let mut ins = l.buckets[3].len();
            'find: for r in (0..4).rev() {
                let bucket = &l.buckets[r];
                target_r = r;
                ins = bucket.len();
                while rem > 0 && ins > 0 {
                    ins -= 1;
                    if bucket[ins] != CONTENTS_TOMBSTONE {
                        rem -= 1;
                    }
                }
                if rem == 0 {
                    break 'find;
                }
            }
            l.buckets[target_r].insert(ins, id);
            for (offset, &item) in l.buckets[target_r][ins..].iter().enumerate() {
                if item != CONTENTS_TOMBSTONE {
                    l.positions.insert(item, (target_r as u8, (ins + offset) as u32));
                }
            }
            return;
        }
        if self.items.contains(&id) {
            return;
        }
        let ins = self.items.len().saturating_sub(n);
        self.items.insert(ins, id);
        if self.items.len() >= CONTENTS_LARGE_THRESHOLD {
            self.promote_to_large();
        }
    }

    pub fn remove(&mut self, id: ObjId) -> bool {
        let Some(l) = &mut self.large else {
            if let Some(pos) = self.items.iter().position(|&c| c == id) {
                self.items.remove(pos);
                if self.ranked {
                    let mut acc = 0usize;
                    for c in &mut self.counts {
                        acc += *c as usize;
                        if pos < acc {
                            *c -= 1;
                            break;
                        }
                    }
                }
                return true;
            }
            return false;
        };
        let Some((rk, pos)) = l.positions.remove(&id) else {
            return false;
        };
        let r = rk as usize;
        l.buckets[r][pos as usize] = CONTENTS_TOMBSTONE;
        l.tombstones[r] += 1;
        if l.positions.len() < CONTENTS_LARGE_THRESHOLD / 2 {
            self.demote_from_large();
        } else if (l.tombstones[r] as usize) * 2 > l.buckets[r].len() && l.buckets[r].len() >= 16 {
            l.compact_bucket(r);
        }
        true
    }

    fn demote_from_large(&mut self) {
        let Some(l) = self.large.take() else { return };
        let live = l.positions.len();
        let mut items = Vec::with_capacity(live);
        let mut counts = [0u8; 4];
        for rk in 0..4 {
            let before = items.len();
            if l.tombstones[rk] == 0 {
                items.extend_from_slice(&l.buckets[rk]);
            } else {
                items.extend(l.buckets[rk].iter().copied().filter(|&c| c != CONTENTS_TOMBSTONE));
            }
            if self.ranked {
                counts[rk] = (items.len() - before) as u8;
            }
        }
        self.items = items;
        self.counts = counts;
    }
}

enum ObjContentsIterInner<'a> {
    Inline { items: [ObjId; 2], idx: u8, len: u8 },
    Slice(std::slice::Iter<'a, ObjId>),
    Buckets {
        buckets: &'a [Vec<ObjId>; 4],
        tombstones: [u32; 4],
        bucket_idx: u8,
        iter: std::slice::Iter<'a, ObjId>,
        remaining: usize,
    },
}

pub struct ObjContentsIter<'a> {
    inner: ObjContentsIterInner<'a>,
}

impl Iterator for ObjContentsIter<'_> {
    type Item = ObjId;

    #[inline]
    fn next(&mut self) -> Option<ObjId> {
        match &mut self.inner {
            ObjContentsIterInner::Inline { items, idx, len } => {
                if *idx < *len {
                    let item = items[*idx as usize];
                    *idx += 1;
                    Some(item)
                } else {
                    None
                }
            }
            ObjContentsIterInner::Slice(inner) => inner.next().copied(),
            ObjContentsIterInner::Buckets { buckets, tombstones, bucket_idx, iter, remaining } => {
                if *remaining == 0 {
                    return None;
                }
                loop {
                    if tombstones[*bucket_idx as usize] == 0 {
                        if let Some(&id) = iter.next() {
                            *remaining -= 1;
                            return Some(id);
                        }
                    } else {
                        for &id in iter.by_ref() {
                            if id != CONTENTS_TOMBSTONE {
                                *remaining -= 1;
                                return Some(id);
                            }
                        }
                    }
                    *bucket_idx += 1;
                    if *bucket_idx >= 4 {
                        *remaining = 0;
                        return None;
                    }
                    *iter = buckets[*bucket_idx as usize].iter();
                }
            }
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        match &self.inner {
            ObjContentsIterInner::Inline { idx, len, .. } => {
                let rem = (*len - *idx) as usize;
                (rem, Some(rem))
            }
            ObjContentsIterInner::Slice(inner) => {
                let len = inner.len();
                (len, Some(len))
            }
            ObjContentsIterInner::Buckets { remaining, .. } => (*remaining, Some(*remaining)),
        }
    }
}

pub struct Obj {
    /// The allocation identity follows a replacement turf into its predecessor's slot.
    pub(crate) birth: ObjId,
    pub ty: NodeIndex,
    pub kind: Kind,
    pub(crate) dir_mode: crate::appearance::AppearanceDir,
    pub vars: VarStore,
    pub loc: Option<ObjId>,
    /// Opt-in signed player offsets with gameplay occupancy limited to loc.
    pub(crate) cell_step: bool,
    /// True once this object has an entry in `Vm::vis_locs_lists` (allows O(1) skip of HashMap probes).
    pub(crate) has_vis_locs: bool,
    pub contents: ObjContents,
    /// Turf coordinates (turfs only).
    pub xyz: (i32, i32, i32),
    pub initial_name: Text,
}

const _: () = assert!(std::mem::size_of::<usize>() == 8);
const _: () = assert!(std::mem::align_of::<HeapContents>() >= 4);
const _: () = assert!(std::mem::size_of::<ObjContents>() == 8);
const _: () = assert!(std::mem::size_of::<VarStore>() == 32);
const _: () = assert!(std::mem::size_of::<Obj>() == 80);

thread_local! {
    static CHANGED: std::cell::RefCell<Changed> = Default::default();
    static LISTENING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What changed since the native views last looked, see `VarStore::watch_owner`.
#[derive(Default)]
pub(crate) struct Changed {
    owners: crate::fast::HashMap<usize, ObjId>,
    /// Atoms and images that may look different.
    pub ids: Vec<ObjId>,
    /// Turfs that got or lost something standing on them.
    pub tiles: Vec<ObjId>,
    pub all: bool,
    pub listener: u64,
}

impl Changed {
    /// Everything since the last call. Another listener's news are of no use to this one.
    pub fn take(listener: u64) -> Self {
        LISTENING.set(true);
        CHANGED.with_borrow_mut(|changed| {
            let owners = std::mem::take(&mut changed.owners);
            let next = Self { owners: if changed.listener == listener { owners } else { Default::default() }, listener, ..Self::default() };
            std::mem::replace(changed, next)
        })
    }

    pub fn clear_owners(listener: u64) {
        let _ = CHANGED.try_with(|cell| {
            let mut changed = cell.borrow_mut();
            if changed.listener == listener {
                changed.owners = Default::default();
                changed.ids.clear();
                changed.tiles.clear();
                changed.all = false;
            }
        });
    }

    pub fn stop() {
        LISTENING.set(false);
        CHANGED.with_borrow_mut(|changed| *changed = Self::default());
    }

    #[cfg(test)]
    pub(crate) fn owners_len() -> usize {
        CHANGED.with_borrow(|changed| changed.owners.len())
    }
}

pub(crate) fn note_changed(id: ObjId) {
    if LISTENING.get() { CHANGED.with_borrow_mut(|changed| changed.ids.push(id)); }
}

pub(crate) fn note_tile(turf: Option<ObjId>) {
    if let Some(turf) = turf.filter(|_| LISTENING.get()) { CHANGED.with_borrow_mut(|changed| changed.tiles.push(turf)); }
}

// Obj is boxed. Use its stable variable-store address only as an opaque
// invalidation key. Weak flags never own clients or HUD objects. Reusing an
// address can only cause an extra validation.
thread_local! {
    static HUD_WATCHERS: std::cell::RefCell<crate::fast::HashMap<usize, Vec<std::rc::Weak<std::cell::Cell<bool>>>>> =
        Default::default();
    static HUD_WATCHERS_NONEMPTY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[inline(always)]
pub(crate) fn hud_watchers_empty() -> bool {
    !HUD_WATCHERS_NONEMPTY.get()
}

impl VarStore {
    pub(crate) fn watch_hud(&self, valid: &Rc<std::cell::Cell<bool>>) {
        HUD_WATCHERS.with_borrow_mut(|all| {
            let watchers = all.entry(self as *const _ as usize).or_default();
            watchers.retain(|w| w.strong_count() != 0);
            watchers.push(Rc::downgrade(valid));
        });
        HUD_WATCHERS_NONEMPTY.set(true);
    }

    #[inline]
    pub(crate) fn invalidate_huds(&self) {
        if hud_watchers_empty() {
            return;
        }
        self.invalidate_huds_slow();
    }

    #[cold]
    #[inline(never)]
    fn invalidate_huds_slow(&self) {
        HUD_WATCHERS.with_borrow_mut(|all| {
            if let Some(watchers) = all.remove(&(self as *const _ as usize)) {
                for flag in watchers.into_iter().filter_map(|w| w.upgrade()) {
                    flag.set(false);
                }
            }
            if all.is_empty() {
                HUD_WATCHERS_NONEMPTY.set(false);
            }
        });
    }
}

pub(crate) fn reset_huds() {
    HUD_WATCHERS.with_borrow_mut(|all| all.clear());
    HUD_WATCHERS_NONEMPTY.set(false);
}

static LIGHT_REV: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[inline]
pub(crate) fn current_light_rev() -> u64 {
    LIGHT_REV.load(std::sync::atomic::Ordering::Relaxed)
}

#[inline]
pub(crate) fn bump_light_rev() {
    LIGHT_REV.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}
/// Last validated hover target reported by a WebSocket / DMRun client via `mouse_entered`.
///
/// Retained so a subsequent `mouse_exited` still dispatches `MouseExited` even after the
/// previously hovered object leaves `client.screen` or view (e.g. closing storage, dropping
/// an item, dying/ghosting, or switching mobs), while still blocking spoofed `mouse_exited`
/// packets targeting arbitrary never-hovered objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WsHover {
    pub(crate) raw_id: ObjId,
    pub(crate) object: ObjId,
    pub(crate) location: Option<ObjId>,
}

pub struct ClientConn {
    pub(crate) extent_cache:std::cell::RefCell<Option<(String,(i32,i32))>>,
    pub(crate) last_input_seq:Option<u32>,
    /// `world.time` of the last action `client.inactivity` counts from.
    pub(crate) last_action: f32,
    pub(crate) force_full:bool,
    pub cache_scope: String,
    pub out: crate::net::WsOut,
    /// The last legacy stat panels sent (sent again only when they change),
    /// and the objects listed there (the only ones a panel click may name).
    pub last_stat: String,
    pub(crate) sent_verbs: crate::world::verbs::SentVerbs,
    pub stat_ids: crate::fast::HashSet<ObjId>,
    /// The panels of the last Stat() in order, "" is the one bare stat() lines go to.
    pub(crate) stat_tabs: Vec<String>,
    pub locale: String,
    pub last_view: String,
    /// Last BYOND `world.map_format` sent to a browser/WebSocket client (0 = TOPDOWN_MAP, 2 = SIDE_MAP).
    pub last_map_format: i32,
    /// Visible IDs for native sessions. Browser sessions use their row indexes.
    pub delta_enabled: bool,
    pub(crate) binary_seq: u32,
    pub last_snapshot: Option<crate::world::view::ViewSnapshot>,
    pub spare_snapshot: Option<crate::world::view::ViewSnapshot>,
    pub(crate) early_observer_view_tick: Option<u64>,
    pub(crate) early_observer_sent_tick: Option<u64>,
    pub(crate) early_observer_view_order: Option<u64>,
    pub(crate) input_observer_view_cost: Option<std::time::Duration>,
    pub(crate) move_trace_seq: u32,
    pub(crate) move_trace: Option<Box<crate::world::move_trace::MoveTrace>>,
    /// True while `/client/New()` is still running (e.g. suspended on `sleep`)
    /// so `send_views()` defers the initial view frame until `client.view` /
    /// `screen` / `eye` are configured, bounded by `client_new_deadline`.
    pub(crate) client_new_pending: bool,
    pub(crate) client_new_deadline: f32,
    /// Last validated hover target for WebSocket/DMRun clients (`mouse_entered` / `mouse_exited`).
    pub(crate) ws_hover: Option<WsHover>,
    /// Present only for a native DreamSeeker session (`WsOut::is_native`).
    /// The browser JSON path never touches it.
    pub native: Option<crate::world::native_view::NativeView>,
}

impl ClientConn {
    /// Defer only the very first view frame while `/client/New()` is still
    /// running (up to `client_new_deadline`), preventing a premature default
    /// `world.view` flash when `New()` sleeps to load preferences.
    #[inline]
    pub(crate) fn deferring_first_view(&self, now: f32) -> bool {
        self.client_new_pending
            && now < self.client_new_deadline
            && self.last_snapshot.is_none()
            && self.last_view.is_empty()
            && self.native.as_ref().is_none_or(|n| !n.has_view())
    }
}

/// Infrequently accessed `Frame` fields, boxed lazily so compiled VM proc calls
/// never initialize 3 `HashMap` random states or drop 3 `HashMap`s.
#[derive(Clone)]
pub struct FrameCold {
    pub locals: HashMap<Sym, Value>,
    pub local_types: HashMap<Sym, NodeIndex>,
    /// Proc-level `var/static` names bound in this frame -> storage key.
    pub statics: HashMap<Sym, usize>,
    pub(crate) extra_declared: Vec<u64>,
    /// Per-frame contents for an inherited immediate-spawn args identity.
    pub(crate) args_backing: Option<ListRef>,
    pub(crate) dead_catch: Option<(u64, u64)>,
    /// Target of the most recent animation sequence in this frame.
    pub last_animation: Value,
    pub(crate) proc_version: Option<&'static dm::objtree::ProcValue>,
    /// Global holding an initializer marker during a direct new expression.
    pub(crate) init_global: Option<Sym>,
    /// Type whose `var/static` initializer is running (src is null there).
    pub(crate) ctx_ty: Option<NodeIndex>,
    /// Current executing statement location (populated only while interactive debugger is attached).
    pub(crate) current_loc: Option<dm::Location>,
}

impl FrameCold {
    #[inline]
    fn new() -> Self {
        Self {
            locals: HashMap::default(),
            local_types: HashMap::default(),
            statics: HashMap::default(),
            extra_declared: Vec::new(),
            args_backing: None,
            dead_catch: None,
            last_animation: Value::Null,
            proc_version: None,
            init_global: None,
            ctx_ty: None,
            current_loc: None,
        }
    }
}

#[derive(Clone)]
pub struct Frame {
    pub src: Value,
    pub usr: Value,
    pub dot: Value,
    pub args: Vec<Value>,
    /// Prefix of args mirrored by declared parameter locals. Extra positional
    /// arguments after this prefix are independent references.
    pub(crate) arg_params: usize,
    /// The proc's `args` list. Created on first read via `&Frame` interior
    /// mutability; zero heap cost when `None`.
    pub(crate) args_list: std::cell::RefCell<Option<ListRef>>,
    /// Cheap gate so ordinary parameter writes never borrow `args_list`.
    pub(crate) args_used: std::cell::Cell<bool>,
    /// A `try` of this proc is open, a spawned copy of the frame keeps it
    pub(crate) in_try: bool,
    pub slot_locals: Vec<Value>,
    pub(crate) cproc: Option<Rc<crate::vm_code::CProc>>,
    pub(crate) declared_mask: u128,
    pub proc: Option<(NodeIndex, usize, &'static str)>,
    pub(crate) implied: Option<NodeIndex>,
    /// Identifies this call for pointers to its locals (`&x`).
    pub id: u64,
    /// Lazily allocated cold fields (AST locals, proc statics, dead_catch, animation, etc.).
    pub(crate) cold: Option<Box<FrameCold>>,
}

/// Set while a proc runs on although too deep a recursion ended its callers
#[derive(Copy, Clone, Default)]
pub(crate) struct EndedCallers {
    /// A proc that returns to a depth below this one ends its caller too, 0 when unset
    pub(crate) below: usize,
    pub(crate) handled: bool,
}

/// A frame's address remains valid while its coroutine is alive. The task
/// identity also lets the scheduler remove frames if that coroutine unwinds.
#[derive(Clone)]
pub(crate) struct LiveFrame {
    pub(crate) id: u64,
    pub(crate) ptr: *mut Frame,
    pub(crate) task: Option<u64>,
    pub(crate) args_backing: Option<ListRef>,
}

thread_local! {
    // Disjoint high-bit ID space for standalone `Frame::new` calls without `&mut Vm`,
    // preventing any collision with `Vm::frame_seq` (which uses bit 63 = 0).
    static NEXT_FRAME: std::cell::Cell<u64> = const { std::cell::Cell::new((1u64 << 63) + 1) };
}

impl Frame {
    pub(crate) fn next_id() -> u64 {
        NEXT_FRAME.with(|n| {
            let id = n.get();
            n.set(id + 1);
            id
        })
    }

    #[inline(always)]
    pub(crate) fn new_with_id(src: Value, usr: Value, id: u64) -> Frame {
        Frame {
            src,
            usr,
            dot: Value::Null,
            args: Vec::new(),
            arg_params: 0,
            args_list: std::cell::RefCell::new(None),
            args_used: std::cell::Cell::new(false),
            in_try: false,
            slot_locals: Vec::new(),
            cproc: None,
            declared_mask: 0,
            proc: None,
            implied: None,
            id,
            cold: None,
        }
    }

    #[inline]
    pub fn new(src: Value, usr: Value) -> Frame {
        Self::new_with_id(src, usr, Self::next_id())
    }

    #[inline(always)]
    pub(crate) fn cold(&self) -> Option<&FrameCold> {
        self.cold.as_deref()
    }

    #[inline]
    pub(crate) fn cold_mut(&mut self) -> &mut FrameCold {
        self.cold.get_or_insert_with(|| Box::new(FrameCold::new()))
    }

    #[inline(always)]
    pub(crate) fn dead_catch(&self) -> Option<(u64, u64)> {
        self.cold.as_deref().and_then(|c| c.dead_catch)
    }

    #[inline]
    pub(crate) fn set_dead_catch(&mut self, v: Option<(u64, u64)>) {
        if v.is_some() || self.cold.is_some() {
            self.cold_mut().dead_catch = v;
        }
    }

    #[inline(always)]
    pub(crate) fn has_locals(&self) -> bool {
        self.cold.as_deref().is_some_and(|c| !c.locals.is_empty())
    }

    #[inline(always)]
    pub(crate) fn has_statics(&self) -> bool {
        self.cold.as_deref().is_some_and(|c| !c.statics.is_empty())
    }

    #[inline(always)]
    pub(crate) fn get_local(&self, sym: Sym) -> Option<&Value> {
        self.cold.as_deref().and_then(|c| c.locals.get(&sym))
    }

    #[inline]
    pub(crate) fn insert_local(&mut self, sym: Sym, val: Value) -> Option<Value> {
        self.cold_mut().locals.insert(sym, val)
    }

    #[inline]
    pub(crate) fn remove_local(&mut self, sym: Sym) -> Option<Value> {
        self.cold.as_deref_mut().and_then(|c| c.locals.remove(&sym))
    }

    #[inline(always)]
    pub(crate) fn get_static(&self, sym: Sym) -> Option<usize> {
        self.cold.as_deref().and_then(|c| c.statics.get(&sym).copied())
    }

    #[inline(always)]
    pub(crate) fn has_static(&self, sym: Sym) -> bool {
        self.cold.as_deref().is_some_and(|c| c.statics.contains_key(&sym))
    }

    #[inline]
    pub(crate) fn insert_static(&mut self, sym: Sym, key: usize) {
        self.cold_mut().statics.insert(sym, key);
    }

    #[inline]
    pub(crate) fn remove_static(&mut self, sym: Sym) {
        if let Some(c) = self.cold.as_deref_mut() {
            c.statics.remove(&sym);
        }
    }

    #[inline]
    pub(crate) fn insert_local_type(&mut self, sym: Sym, ty: NodeIndex) {
        self.cold_mut().local_types.insert(sym, ty);
    }

    #[inline]
    pub(crate) fn remove_local_type(&mut self, sym: Sym) {
        if let Some(c) = self.cold.as_deref_mut() {
            c.local_types.remove(&sym);
        }
    }

    #[inline(always)]
    pub(crate) fn args_backing(&self) -> Option<&ListRef> {
        self.cold.as_deref().and_then(|c| c.args_backing.as_ref())
    }

    #[inline(always)]
    pub(crate) fn last_animation(&self) -> Option<&Value> {
        self.cold.as_deref().map(|c| &c.last_animation)
    }

    #[inline(always)]
    pub(crate) fn proc_version(&self) -> Option<&'static dm::objtree::ProcValue> {
        self.cold.as_deref().and_then(|c| c.proc_version)
    }

    #[inline]
    pub(crate) fn set_proc_version(&mut self, pv: Option<&'static dm::objtree::ProcValue>) {
        if pv.is_some() || self.cold.is_some() {
            self.cold_mut().proc_version = pv;
        }
    }

    #[inline(always)]
    pub(crate) fn ctx_ty(&self) -> Option<NodeIndex> {
        self.cold.as_deref().and_then(|c| c.ctx_ty)
    }

    #[inline]
    pub(crate) fn set_ctx_ty(&mut self, ty: Option<NodeIndex>) {
        if ty.is_some() || self.cold.is_some() {
            self.cold_mut().ctx_ty = ty;
        }
    }

    #[inline]
    pub(crate) fn take_init_global(&mut self) -> Option<Sym> {
        self.cold.as_deref_mut().and_then(|c| c.init_global.take())
    }

    #[inline]
    pub(crate) fn set_init_global(&mut self, sym: Option<Sym>) {
        if sym.is_some() || self.cold.is_some() {
            self.cold_mut().init_global = sym;
        }
    }

    /// Spawn copies the values but has its own local-variable lifetime.
    pub(crate) fn fork(&self, immediate: bool) -> Frame {
        let mut frame = self.clone();
        frame.id = Self::next_id();
        if immediate {
            let source = self.args_backing().cloned().or_else(|| self.args_list.borrow().clone());
            if let Some(source) = source {
                let mut backing = DmList::default();
                backing.items = source.borrow().items.clone();
                backing.set_args_of(frame.id);
                frame.cold_mut().args_backing = Some(ListCell::new_rc(backing));
                frame.args_used = std::cell::Cell::new(true);
            } else {
                if let Some(c) = frame.cold.as_deref_mut() {
                    c.args_backing = None;
                }
                frame.args_used = std::cell::Cell::new(false);
            }
        } else {
            frame.args_list = std::cell::RefCell::new(None);
            if let Some(c) = frame.cold.as_deref_mut() {
                c.args_backing = None;
            }
            frame.args_used = std::cell::Cell::new(false);
        }
        frame
    }

    #[inline]
    pub(crate) fn is_slot_declared(&self, idx: usize) -> bool {
        if idx < 128 {
            ((self.declared_mask >> idx) & 1) != 0
        } else {
            let bit_idx = idx - 128;
            let word = bit_idx >> 6;
            self.cold
                .as_deref()
                .and_then(|c| c.extra_declared.get(word))
                .is_some_and(|w| ((w >> (bit_idx & 63)) & 1) != 0)
        }
    }

    #[inline]
    pub(crate) fn set_slot_declared(&mut self, idx: usize) {
        if idx < 128 {
            self.declared_mask |= 1u128 << idx;
        } else {
            let bit_idx = idx - 128;
            let word = bit_idx >> 6;
            let extra = &mut self.cold_mut().extra_declared;
            if word >= extra.len() {
                extra.resize(word + 1, 0);
            }
            extra[word] |= 1u64 << (bit_idx & 63);
        }
    }

    #[inline]
    pub(crate) fn clear_slot_declared(&mut self, idx: usize) {
        if idx < 128 {
            self.declared_mask &= !(1u128 << idx);
        } else {
            let bit_idx = idx - 128;
            let word = bit_idx >> 6;
            if let Some(w) = self.cold.as_deref_mut().and_then(|c| c.extra_declared.get_mut(word)) {
                *w &= !(1u64 << (bit_idx & 63));
            }
        }
    }

    #[inline]
    pub(crate) fn raw_slot_of(&self, sym: Sym) -> Option<u16> {
        let cp = self.cproc.as_ref()?;
        cp.slot_syms.iter().position(|s| *s == sym).map(|i| i as u16)
    }

    #[inline]
    pub(crate) fn slot_of(&self, sym: Sym) -> Option<u16> {
        let cp = self.cproc.as_ref()?;
        cp.slot_syms.iter().enumerate().find(|(i, s)| **s == sym && self.is_slot_declared(*i)).map(|(i, _)| i as u16)
    }

    #[inline]
    pub(crate) fn has_local(&self, sym: Sym) -> bool {
        self.get_local(sym).is_some() || self.slot_of(sym).is_some()
    }

    #[inline]
    pub(crate) fn local_decl_type(&self, sym: Sym) -> Option<NodeIndex> {
        if let Some(t) = self.cold.as_deref().and_then(|c| c.local_types.get(&sym)) {
            return Some(*t);
        }
        let cp = self.cproc.as_ref()?;
        let slot = self.slot_of(sym)? as usize;
        cp.slot_types.get(slot).copied().flatten()
    }
}

pub enum Flow {
    Normal,
    Return,
    Break(Option<String>),
    Continue(Option<String>),
    /// `goto label`: unwinds to the block that holds the label (BYOND only
    /// allows labels in the current or an enclosing block).
    Goto(&'static str),
}

pub struct Spawned {
    pub due: crate::tasks::TimerDeadline,
    pub seq: u64,
    pub block: &'static Block,
    pub compiled: Option<(Rc<crate::vm_code::CProc>, u16)>,
    pub frame: Frame,
    pub(crate) rebases: Option<crate::tasks::FrameRebase>,
}

#[derive(Clone, Copy)]
pub(crate) enum Special {
    Src,
    Usr,
    World,
    Args,
    Global,
    /// `callee` / `caller`: the running proc and the one that called it.
    Callee,
    Caller,
}

#[derive(Clone)]
pub(crate) enum Place {
    /// Assignment through `?.` on null: reads null, writes are dropped.
    Void,
    ProcStatic(usize),
    /// A `var/static` / `var/global` member reached through a typed reference.
    Static(NodeIndex, Sym),
    Local(Sym),
    LocalSlot(u16, Sym),
    /// src, usr, world, args, global.
    Special(Special),
    Dot,
    Var(Value, Sym),
    Global(Sym),
    ListIdx(ListRef, Value),
    ListLen(ListRef),
    /// `*p` as a target.
    Deref(Rc<PointerTarget>),
    /// `datum[i]` with operator[] / operator[]= overloads, or `savefile[i]`.
    OverloadIdx(Value, Value),
}

/// What `&x` points at; `frame` identifies the proc call that owns a local.
pub struct PointerTarget {
    pub(crate) place: Place,
    pub(crate) frame: u64,
}

impl std::fmt::Debug for PointerTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "pointer(frame {})", self.frame)
    }
}

pub struct VarInit {
    pub name: Sym,
    pub value: &'static dm::objtree::VarValue,
    pub decl_ty: Option<NodeIndex>,
    pub(crate) lazy_empty_list: bool,
}

/// Target type identifier for structural hot-reload patches (supports both
/// immutable boot `NodeIndex`es and dynamically added/re-added type paths).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum HotTypeTarget {
    Boot(NodeIndex),
    Path(String),
}

impl HotTypeTarget {
    pub(crate) fn resolve(&self, vm: &Vm) -> Option<NodeIndex> {
        match self {
            Self::Boot(idx) => {
                (!vm.is_type_removed(*idx) && idx.index() < vm.total_type_count()).then_some(*idx)
            }
            Self::Path(path) => vm.find_type(path),
        }
    }

    pub(crate) fn display_path<'a>(&'a self, vm: &'a Vm) -> &'a str {
        match self {
            Self::Boot(idx) => vm.type_path(*idx),
            Self::Path(path) => {
                if path.is_empty() {
                    "/"
                } else {
                    path.as_str()
                }
            }
        }
    }
}

/// Structural hot-reload patch adding a brand-new or re-added DM type.
pub(crate) struct HotTypeAdd {
    pub path: String,
    pub parent_path: String,
    pub parent_type_path: Option<String>,
    pub ty: dm::objtree::Type,
}

/// Structural hot-reload patch tombstoning a removed DM type.
pub(crate) struct HotTypeRemove {
    pub path: String,
}

/// Structural hot-reload patch changing `parent_type` on a live DM type.
pub(crate) struct HotTypeReparent {
    pub path: String,
    pub new_parent_path: Option<String>,
}

/// Atomic batch of dynamic type-tree topology mutations.
#[derive(Default)]
pub(crate) struct HotTypeBatch {
    pub adds: Vec<HotTypeAdd>,
    pub removes: Vec<HotTypeRemove>,
    pub reparents: Vec<HotTypeReparent>,
}

impl HotTypeBatch {
    pub(crate) fn is_empty(&self) -> bool {
        self.adds.is_empty() && self.removes.is_empty() && self.reparents.is_empty()
    }
}

/// Summary of applied dynamic type-tree operations for reporting and hooks.
#[derive(Default, Debug)]
pub(crate) struct HotTypeApplyReport {
    pub added: Vec<(NodeIndex, &'static str)>,
    pub removed: Vec<(NodeIndex, &'static str)>,
    pub reparented: Vec<(NodeIndex, &'static str)>,
}

/// Operation performed by a structural variable hot-reload patch.
pub(crate) enum HotVarOp {
    /// Add or update a var declaration or subtype override with an arbitrary `VarValue`.
    Set {
        value: dm::objtree::VarValue,
        /// `Some(flags)` when this type itself declares `var/.../name`; `None` for pure value override.
        decl_flags: Option<dm::ast::VarTypeFlags>,
        /// Effective static status (`ty == root`, own `var/static`, or inherited `var/static`).
        is_static: bool,
        decl_type_path: Option<Vec<String>>,
    },
    /// Remove a var declaration or subtype override from `ty`.
    Remove,
}

/// Structural hot-reload patch adding, updating, or removing a variable declaration/override on a live type.
pub(crate) struct HotVarPatch {
    pub target: HotTypeTarget,
    pub name: String,
    pub is_new: bool,
    pub op: HotVarOp,
}

/// Authoritative proc/verb declaration metadata for a hot-reloaded proc chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HotProcDecl {
    pub kind: dm::ast::ProcDeclKind,
    pub flags: dm::objtree::ProcFlags,
    pub is_builtin: bool,
}

impl From<&dm::objtree::ProcDeclaration> for HotProcDecl {
    #[inline]
    fn from(d: &dm::objtree::ProcDeclaration) -> Self {
        Self {
            kind: d.kind,
            flags: d.flags,
            is_builtin: d.location.is_builtins(),
        }
    }
}

/// Structural hot-reload patch installing, shrinking, removing, or re-declaring a proc chain on a live type.
pub(crate) struct HotProcChainPatch {
    pub target: HotTypeTarget,
    pub name: String,
    /// Empty `Vec::new()` = removed proc/verb on `ty` (tombstone; falls through to parent).
    pub values: Vec<dm::objtree::ProcValue>,
    /// Authoritative declaration on `ty`: `None` for pure override or removed proc.
    pub declaration: Option<HotProcDecl>,
}

/// Installed hot-reloaded proc chain and authoritative declaration on `(ty, sym)`.
#[derive(Clone)]
pub(crate) struct HotProcEntry {
    pub name: &'static str,
    pub chain: Vec<&'static dm::objtree::ProcValue>,
    pub declaration: Option<HotProcDecl>,
}

/// Pre-reload proc state snapshot allowing atomic rollback if a runtime circuit breaker trips.
pub(crate) struct ProcRollbackSnapshot {
    pub(crate) ty: NodeIndex,
    pub(crate) name: &'static str,
    pub(crate) boot_hot_procs: Vec<(usize, Option<&'static dm::objtree::ProcValue>)>,
    pub(crate) prev_chain: Option<HotProcEntry>,
    pub(crate) prev_root_user_proc: Option<(usize, &'static str, u32)>,
    pub(crate) had_user_proc_name: bool,
    pub(crate) had_member_proc_name: bool,
    pub(crate) prev_was_verb: bool,
}

/// Runtime error attributed to a watched hot-reloaded proc during a rollback window.
#[derive(Clone, Debug)]
pub(crate) struct HotReloadErrorHit {
    pub(crate) ty: NodeIndex,
    pub(crate) name: &'static str,
    pub(crate) at: std::time::Instant,
    pub(crate) msg: String,
}

#[derive(Clone)]
pub(crate) enum HotVarEntry {
    Defined {
        value: &'static dm::objtree::VarValue,
        decl_flags: Option<dm::ast::VarTypeFlags>,
        is_static: bool,
        decl_type_path: Option<Vec<String>>,
    },
    Removed,
}

pub(crate) struct PromptState {
    pub client: ObjId,
    pub choices: Vec<String>,
    pub cancelable: bool,
    pub is_color: bool,
    pub upload_token: Option<String>,
    /// None while waiting, Some(Null) after an explicit cancellation.
    pub answer: Option<Value>,
}

/// The first compiler context belongs to the process. A live generation
/// owns its registry and releases it with the last local VM at round end.
#[derive(Clone)]
pub enum VmContext {
    Boot(&'static dm::Context),
    Generation(Rc<dm::Context>),
}
impl std::ops::Deref for VmContext {
    type Target=dm::Context;
    fn deref(&self)->&dm::Context{match self{Self::Boot(c)=>c,Self::Generation(c)=>c}}
}

pub(crate) const OBJ_PAGE_SHIFT: usize = 12;
pub(crate) const OBJ_PAGE_SIZE: usize = 1 << OBJ_PAGE_SHIFT;
pub(crate) const OBJ_PAGE_MASK: usize = OBJ_PAGE_SIZE - 1;

const _: () = assert!(std::mem::size_of::<Option<Box<Obj>>>() == std::mem::size_of::<usize>());

pub(crate) struct ObjPage {
    pub(crate) slots: [Option<Box<Obj>>; OBJ_PAGE_SIZE],
    /// One bit per slot with an iterable datum, so a loop over datums skips atoms.
    datums: [u64; OBJ_PAGE_SIZE / 64],
    live: u16,
    datum_live: u16,
}

const _: () = assert!(std::mem::offset_of!(ObjPage, slots) == 0);
const _: () = assert!(std::mem::size_of::<Option<Box<ObjPage>>>() == std::mem::size_of::<usize>());

impl ObjPage {
    fn new_boxed() -> Box<Self> {
        let layout = std::alloc::Layout::new::<Self>();
        // SAFETY: `Option<Box<Obj>>` uses null-pointer niche optimization so
        // all-zero bytes are valid `None` slots, and `live`/`datum_live` are 0.
        let ptr = unsafe { std::alloc::alloc_zeroed(layout) as *mut Self };
        if ptr.is_null() {
            std::alloc::handle_alloc_error(layout);
        }
        unsafe { Box::from_raw(ptr) }
    }

    #[inline]
    fn is_datum_marked(&self, slot: usize) -> bool {
        (self.datums[slot >> 6] & (1u64 << (slot & 63))) != 0
    }

    #[inline]
    fn mark_datum(&mut self, slot: usize, datum: bool) {
        let bit = 1u64 << (slot & 63);
        if datum {
            self.datums[slot >> 6] |= bit;
        } else {
            self.datums[slot >> 6] &= !bit;
        }
    }
}

/// Paged object table preserving O(1) monotonic `ObjId` indexing while freeing
/// 4096-slot pages back to `None` the instant every object in a page is deleted.
#[derive(Default)]
pub struct ObjTable {
    pages: Vec<Option<Box<ObjPage>>>,
    len: usize,
    live_pages: usize,
    live_count: usize,
    datum_count: usize,
}

impl ObjTable {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    #[cfg(feature = "jit")]
    #[inline]
    pub(crate) fn pages_as_ptr(&self) -> *const *const ObjPage {
        self.pages.as_ptr().cast::<*const ObjPage>()
    }

    #[cfg(feature = "jit")]
    #[inline]
    pub(crate) fn pages_len(&self) -> usize {
        self.pages.len()
    }

    #[inline]
    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn live_count(&self) -> usize {
        self.live_count
    }

    #[cfg(test)]
    #[inline]
    pub fn datum_count(&self) -> usize {
        self.datum_count
    }

    #[inline]
    #[allow(dead_code)]
    pub fn live_pages(&self) -> usize {
        self.live_pages
    }

    #[inline]
    pub fn get(&self, index: usize) -> Option<&Obj> {
        let page = self.pages.get(index >> OBJ_PAGE_SHIFT)?.as_deref()?;
        page.slots[index & OBJ_PAGE_MASK].as_deref()
    }

    #[inline]
    pub fn get_mut(&mut self, index: usize) -> Option<&mut Obj> {
        let page = self.pages.get_mut(index >> OBJ_PAGE_SHIFT)?.as_deref_mut()?;
        page.slots[index & OBJ_PAGE_MASK].as_deref_mut()
    }

    /// The first marked datum at `from` or later.
    pub fn next_datum(&self, mut from: usize) -> Option<(usize, &Obj)> {
        if self.datum_count == 0 {
            return None;
        }
        while let Some(page) = self.pages.get(from >> OBJ_PAGE_SHIFT) {
            let slot = from & OBJ_PAGE_MASK;
            let Some(page) = page.as_deref() else {
                from += OBJ_PAGE_SIZE - slot;
                continue;
            };
            if page.datum_live == 0 {
                from += OBJ_PAGE_SIZE - slot;
                continue;
            }
            let bits = page.datums[slot >> 6] >> (slot & 63);
            if bits == 0 {
                from += 64 - (slot & 63);
                continue;
            }
            from += bits.trailing_zeros() as usize;
            if let Some(obj) = page.slots[from & OBJ_PAGE_MASK].as_deref().filter(|obj| obj.kind == Kind::Datum) {
                return Some((from, obj));
            }
            from += 1;
        }
        None
    }

    #[inline]
    pub fn push(&mut self, obj: Option<Box<Obj>>) {
        let iterable_datum = obj.as_deref().is_some_and(|o| o.kind == Kind::Datum);
        self.push_with_datum(obj, iterable_datum);
    }

    #[inline]
    pub(crate) fn push_with_datum(&mut self, obj: Option<Box<Obj>>, iterable_datum: bool) {
        let index = self.len;
        self.len = index + 1;
        let Some(obj) = obj else { return };
        let page_idx = index >> OBJ_PAGE_SHIFT;
        if page_idx >= self.pages.len() {
            self.pages.resize_with(page_idx + 1, || None);
        }
        let page = self.pages[page_idx].get_or_insert_with(|| {
            self.live_pages += 1;
            ObjPage::new_boxed()
        });
        let slot = index & OBJ_PAGE_MASK;
        if iterable_datum {
            page.mark_datum(slot, true);
            page.datum_live += 1;
            self.datum_count += 1;
        }
        page.slots[slot] = Some(obj);
        page.live += 1;
        self.live_count += 1;
    }

    pub fn set(&mut self, index: usize, obj: Box<Obj>) -> Option<Box<Obj>> {
        let iterable_datum = obj.kind == Kind::Datum;
        self.set_with_datum(index, obj, iterable_datum)
    }

    pub(crate) fn set_with_datum(&mut self, index: usize, obj: Box<Obj>, iterable_datum: bool) -> Option<Box<Obj>> {
        assert!(
            index < self.len,
            "ObjTable::set index {index} out of bounds (len={})",
            self.len
        );
        let page_idx = index >> OBJ_PAGE_SHIFT;
        if page_idx >= self.pages.len() {
            self.pages.resize_with(page_idx + 1, || None);
        }
        let page = self.pages[page_idx].get_or_insert_with(|| {
            self.live_pages += 1;
            ObjPage::new_boxed()
        });
        let slot = index & OBJ_PAGE_MASK;
        let was_marked = page.datum_live > 0 && page.is_datum_marked(slot);
        if iterable_datum && !was_marked {
            page.mark_datum(slot, true);
            page.datum_live += 1;
            self.datum_count += 1;
        } else if !iterable_datum && was_marked {
            page.mark_datum(slot, false);
            page.datum_live -= 1;
            self.datum_count -= 1;
        }
        let prev = page.slots[slot].replace(obj);
        if prev.is_none() {
            page.live += 1;
            self.live_count += 1;
        }
        prev
    }

    /// Exclude a live `Kind::Datum` backing object (e.g. a primitive `Value::Icon`)
    /// from `for(var/datum/...)` iteration.
    pub(crate) fn unmark_datum(&mut self, id: ObjId) {
        let index = id.0 as usize;
        let Some(page) = self.pages.get_mut(index >> OBJ_PAGE_SHIFT).and_then(|p| p.as_deref_mut()) else {
            return;
        };
        let slot = index & OBJ_PAGE_MASK;
        if page.datum_live > 0 && page.is_datum_marked(slot) {
            page.mark_datum(slot, false);
            page.datum_live -= 1;
            self.datum_count -= 1;
        }
    }

    #[inline]
    pub fn take(&mut self, index: usize) -> Option<Box<Obj>> {
        let page_idx = index >> OBJ_PAGE_SHIFT;
        let slot_opt = self.pages.get_mut(page_idx)?;
        let page = slot_opt.as_deref_mut()?;
        let slot = index & OBJ_PAGE_MASK;
        let removed = page.slots[slot].take()?;
        if removed.kind == Kind::Datum && page.is_datum_marked(slot) {
            page.mark_datum(slot, false);
            page.datum_live -= 1;
            self.datum_count -= 1;
        }
        page.live -= 1;
        self.live_count -= 1;
        if page.live == 0 {
            debug_assert_eq!(page.datum_live, 0);
            *slot_opt = None;
            self.live_pages -= 1;
        }
        Some(removed)
    }

    pub fn clear(&mut self) {
        self.pages.clear();
        self.len = 0;
        self.live_pages = 0;
        self.live_count = 0;
        self.datum_count = 0;
    }

    pub fn resize_none(&mut self, new_len: usize) {
        self.clear();
        self.len = new_len;
        self.pages.reserve(new_len.div_ceil(OBJ_PAGE_SIZE));
    }

    pub fn truncate(&mut self, new_len: usize) {
        if new_len >= self.len {
            return;
        }
        let keep_pages = new_len.div_ceil(OBJ_PAGE_SIZE);
        for page_opt in self.pages.drain(keep_pages.min(self.pages.len())..) {
            if let Some(page) = page_opt {
                self.live_pages -= 1;
                self.live_count -= usize::from(page.live);
                self.datum_count -= usize::from(page.datum_live);
            }
        }
        let rem = new_len & OBJ_PAGE_MASK;
        if rem != 0 {
            if let Some(slot_opt) = self.pages.get_mut(keep_pages - 1) {
                if let Some(page) = slot_opt.as_deref_mut() {
                    for slot in rem..OBJ_PAGE_SIZE {
                        if let Some(removed) = page.slots[slot].take() {
                            if removed.kind == Kind::Datum && page.is_datum_marked(slot) {
                                page.mark_datum(slot, false);
                                page.datum_live -= 1;
                                self.datum_count -= 1;
                            }
                            page.live -= 1;
                            self.live_count -= 1;
                        }
                    }
                    if page.live == 0 {
                        debug_assert_eq!(page.datum_live, 0);
                        *slot_opt = None;
                        self.live_pages -= 1;
                    }
                }
            }
        }
        self.len = new_len;
    }

    pub fn iter_live(&self) -> impl Iterator<Item = (usize, &Obj)> {
        self.pages.iter().enumerate().flat_map(|(page_idx, page_opt)| {
            let base = page_idx << OBJ_PAGE_SHIFT;
            page_opt.as_deref().into_iter().flat_map(move |page| {
                page.slots
                    .iter()
                    .enumerate()
                    .filter_map(move |(slot, obj)| obj.as_deref().map(|o| (base | slot, o)))
            })
        })
    }

    pub fn iter_live_mut(&mut self) -> impl Iterator<Item = (usize, &mut Obj)> {
        self.pages.iter_mut().enumerate().flat_map(|(page_idx, page_opt)| {
            let base = page_idx << OBJ_PAGE_SHIFT;
            page_opt.as_deref_mut().into_iter().flat_map(move |page| {
                page.slots
                    .iter_mut()
                    .enumerate()
                    .filter_map(move |(slot, obj)| obj.as_deref_mut().map(|o| (base | slot, o)))
            })
        })
    }

    pub fn iter_range_live(&self, start: usize) -> impl Iterator<Item = (usize, &Obj)> {
        let start_page = start >> OBJ_PAGE_SHIFT;
        let start_slot = start & OBJ_PAGE_MASK;
        self.pages.iter().enumerate().skip(start_page).flat_map(move |(page_idx, page_opt)| {
            let base = page_idx << OBJ_PAGE_SHIFT;
            let skip_slots = if page_idx == start_page { start_slot } else { 0 };
            page_opt.as_deref().into_iter().flat_map(move |page| {
                page.slots
                    .iter()
                    .enumerate()
                    .skip(skip_slots)
                    .filter_map(move |(slot, obj)| obj.as_deref().map(|o| (base | slot, o)))
            })
        })
    }

    pub fn approx_slot_bytes(&self) -> usize {
        self.pages.capacity() * std::mem::size_of::<Option<Box<ObjPage>>>()
            + self.live_pages * std::mem::size_of::<ObjPage>()
    }
}

pub(crate) const PROC_DISPATCH_L1_SIZE: usize = 8192;

/// Where an error that no `try` catches is reported
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ErrorReach {
    Log,
    /// Inside `outside_try`: only world/Error()
    Handler,
    /// Inside `operator""`: only world/Error(), with null for everything that was not thrown
    BareHandler,
}

pub struct Vm {
    pub(crate) headless: bool,
    pub ctx: VmContext,
    pub tree: &'static ObjectTree,
    /// Append-only dynamically hot-added types indexed by `idx.index() - self.tree.type_count()`.
    pub(crate) hot_types: Vec<&'static dm::objtree::Type>,
    /// Tombstoned types hidden from path lookups & `typesof()`, while staying readable for live instances.
    pub(crate) removed_types: HashSet<NodeIndex>,
    /// Monotonically bumped on every type-tree add, remove, or reparent.
    pub(crate) type_tree_epoch: u32,
    /// Interned variable, proc, and global symbol table.
    pub(crate) syms: SymTable,
    pub(crate) sym_anchored: Sym,
    /// Precomputed bitflags (`tflags`) indexed by `NodeIndex::index()`.
    pub(crate) type_flags: Vec<u16>,
    pub(crate) ty_image: Option<NodeIndex>,
    pub(crate) ty_turf: Option<NodeIndex>,
    pub(crate) ty_dm_filter: Option<NodeIndex>,
    pub(crate) ty_mutable_appearance: Option<NodeIndex>,
    pub(crate) ty_icon: Option<NodeIndex>,
    pub(crate) ty_particles: Option<NodeIndex>,
    pub(crate) ty_pixloc: Option<NodeIndex>,
    pub(crate) ty_vector: Option<NodeIndex>,
    pub(crate) ty_matrix: Option<NodeIndex>,
    pub(crate) ty_savefile: Option<NodeIndex>,
    pub(crate) ty_generator: Option<NodeIndex>,
    pub(crate) ty_database: Option<NodeIndex>,
    pub(crate) ty_regex: Option<NodeIndex>,
    #[allow(dead_code)]
    pub(crate) ty_sound: Option<NodeIndex>,
    /// True if any user type defines `operator""` (computed once at boot and updated on hot-reload).
    pub(crate) any_op_stringify: bool,
    /// True if any user type defines any `operator*` overload (computed once at boot and updated on hot-reload).
    pub(crate) any_op_overload: bool,
    /// Objects whose built-in Del() is running, a second one does nothing.
    pub(crate) del_in_progress: HashSet<ObjId>,
    /// Reverse membership from datum `ObjId` keys to live `/alist`s for `del()` key pruning.
    pub(crate) alist_ref_keys: HashMap<ObjId, Vec<std::rc::Weak<ListCell>>>,
    /// Stable IDs index this paged table; deleting the last live object on a
    /// 4096-slot page immediately frees that page while keeping never-reused IDs.
    pub objs: ObjTable,
    /// Sparse high-ID test objects so unit tests can exercise extended refs
    /// (`>= REF_OBJ_LIMIT`) and GC without allocating multi-gigabyte tables.
    #[cfg(test)]
    pub(crate) test_high_objs: HashMap<ObjId, Box<Obj>>,
    pub(crate) flight_counts: Option<crate::flight_recorder::TypeCounts>,
    /// Shared initial name for objects that have no atom name.
    empty_name: Text,
    /// Deleted slots are never reused; only their count is needed for diagnostics.
    pub(crate) deleted_count: usize,
    /// Monotonically incremented whenever any `ObjId` becomes dead/removed from `objs`,
    /// allowing `/alist` dead-ref pruning to short-circuit in O(1).
    pub(crate) obj_del_epoch: u64,
    /// Monotonically incremented only when an atom or `/image` is removed from `objs`,
    /// so unrelated `/datum` deletions never bust native `ImagesCache` / `VisualCache`.
    pub(crate) atom_del_epoch: u64,
    /// Bounded recent `(atom_del_epoch, ObjId)` log for O(deleted) cache validation.
    pub(crate) atom_del_log: std::collections::VecDeque<(u64, ObjId)>,
    pub(crate) interned_appearance_changes: u64,
    /// Number of live atom instances (`Kind::is_atom()`), kept in O(1) for `world.contents.len`.
    pub(crate) world_atom_count: usize,
    /// Live atom IDs in allocation order within each kind, for world iteration.
    pub(crate) world_by_kind: [ObjContents; Kind::Mob as usize + 1],
    /// Canonical lazy `.contents` live-view proxy lists per owner (`ObjId` of atom/world).
    pub(crate) contents_lists: HashMap<ObjId, ListRef>,
    /// Canonical `.vis_contents` proxy lists per holder (strong refs to children, counted in GC).
    pub(crate) vis_contents_lists: HashMap<ObjId, ListRef>,
    /// Monotonically incremented whenever any `vis_contents` proxy list is created, mutated, or removed.
    pub(crate) vis_contents_rev: u64,
    /// Canonical `.vis_locs` weak proxy lists per child (turf/movable).
    pub(crate) vis_locs_lists: HashMap<ObjId, ListRef>,
    /// Reverse holders (`H.vis_contents`) for non-atom items (`/image`) that lack `vis_locs`.
    pub(crate) vis_image_holders: HashMap<ObjId, Vec<ObjId>>,
    /// Objects whose stored references may have been released this statement.
    pub(crate) gc_pending: Vec<ObjId>,
    pub(crate) gc_heap: std::collections::BinaryHeap<ObjId>,
    /// Objects that outlived the `Del()` of a collection, excluded from auto-GC.
    pub(crate) gc_survivors: HashSet<ObjId>,
    /// Tick index and cumulative time spent in budgeted tick GC so a single
    /// tick never exceeds `GC_TICK_BUDGET` across repeated task/statement calls.
    pub(crate) gc_budget_tick: u64,
    pub(crate) gc_budget_spent: std::time::Duration,
    /// Set to `tick_count` once tick GC budget is exhausted on this tick so
    /// subsequent statement-end checks skip `gc_tick_budget()` (`Instant::now`).
    pub(crate) gc_exhausted_tick: u64,
    /// Tasks currently running their own Del()/collection chain.
    pub(crate) gc_collecting: HashSet<u64>,
    /// Temporary roots that belong to code running outside a coroutine.
    pub(crate) gc_roots: crate::gc::RootStack,
    /// Suspended coroutines' temporary root stacks; the currently running task uses `active_roots`.
    pub(crate) gc_task_roots: HashMap<u64, crate::gc::RootStack>,
    /// Active coroutine's temporary root stack cached inline to avoid hashing per statement.
    pub(crate) active_root_task: Option<u64>,
    pub(crate) active_roots: crate::gc::RootStack,
    /// Cached DM storage counts; direct edits update it, structural edits clear it.
    pub(crate) gc_counts: Option<crate::gc::StoredObjCounts>,
    /// Cached expression-stack counts (`roots.expression`), disjoint from `gc_counts`.
    pub(crate) gc_expr_counts: Option<crate::gc::ExpressionCounts>,
    /// Number of active soft-deletion batches that defer full census rebuilds.
    pub(crate) gc_defer_census: usize,
    /// Set if `gc_invalidate()` was invoked during a deferred batch (e.g. reentrant list borrow).
    pub(crate) gc_deferred_invalidate: bool,
    /// One machine-word count per list retained in DM storage.
    pub(crate) gc_list_gen: u32,
    pub(crate) gc_lists: crate::gc::StoredLists,
    pub(crate) gc_list_links: HashMap<usize, std::rc::Weak<ListCell>>,
    /// Number of scanned DM storage references to each pointer identity.
    pub(crate) gc_pointers: HashMap<usize, usize>,
    /// Sparse expression aliases: aligned pointer identities and low-bit-tagged list identities.
    pub(crate) gc_expr_pointers: crate::gc::TemporaryAliases,
    pub(crate) globals: HashMap<Sym, Value>,
    pub(crate) proc_statics: HashMap<usize, Value>,
    pub(crate) statics: HashMap<(NodeIndex, Sym), Value>,
    /// Root declarations are immutable; hash lookup avoids repeated tree searches.
    pub(crate) global_decl_names: HashSet<Sym>,
    /// Names that can resolve to a type-static field anywhere in the tree.
    pub(crate) static_member_names: HashSet<Sym>,
    pub world: ObjId,
    /// Tracks explicit writes to `world.hub_password` even when `VarStore`
    /// elides a `null` assignment that matches `/world`'s default.
    pub(crate) hub_password_written: bool,
    pub grid: crate::world::grid::TurfGrid,
    /// Monotonically bumped whenever any tile or movable opacity/placement changes.
    pub(crate) opacity_rev: u64,
    pub maxx: i32,
    /// Var overrides of `new /type{var = value}` for the object being created.
    pub(crate) prefab_overrides: Vec<(Sym, Value)>,
    /// What the last default turf Enter() refused (Move() bumps it).
    pub(crate) last_obstacle: Option<ObjId>,
    /// Built-in procs some type overrides (see `overridden`).
    pub builtin_overridden: HashMap<&'static str, bool>,
    pub maxy: i32,
    pub maxz: i32,
    /// True while `cut_tiles` is actively shrinking the map (blocks re-entrant world resize).
    pub(crate) resizing_world: bool,
    pub icon_size: (u16, u16),
    pub areas: HashMap<NodeIndex, ObjId>,
    /// Initial values on map turfs and areas are constructed before statics;
    /// BYOND does not call New on datums constructed by those values.
    pub(crate) map_preinit: bool,
    /// Separate from map_preinit, which controls DM construction semantics.
    pub(crate) startup_maps: crate::world::StartupMaps,
    pub time: f32,
    pub(crate) clock_tick: u64,
    pub(crate) clock_tick_lag: f32,
    pub spawns: Vec<Spawned>,
    #[expect(dead_code, reason = "retained by the scheduler constructor")]
    spawn_seq: u64,
    pub(crate) tpl_cache: HashMap<usize, Rc<Template>>,
    pub(crate) str_cache: HashMap<usize, Text>,
    res_cache: HashMap<&'static str, ResourceName>,
    pub(crate) compiled_resources: Option<std::sync::Arc<resources::CompiledResources>>,
    pub(crate) standby_mode:bool,
    pub(crate) shadow_boot_errors: Option<std::sync::Arc<std::sync::Mutex<Vec<String>>>>,
    pub(crate) finishing_world: bool,
    file_refs: std::cell::RefCell<RefInterner<ResourceName>>,
    pub(crate) resource_refs: std::cell::RefCell<RefInterner<ResourceName>>,
    pub(crate) proc_refs: std::cell::RefCell<RefInterner<Rc<ProcRef>>>,
    list_template_refs: std::cell::RefCell<RefInterner<Rc<ListTemplate>>>,
    pub(crate) list_refs: std::cell::RefCell<ListRefs>,
    pub(crate) list_refs_gc_at: std::cell::Cell<usize>,
    pub(crate) var_inits: HashMap<NodeIndex, Rc<Vec<VarInit>>>,
    pub(crate) type_defaults: HashMap<NodeIndex, Rc<TypeDefaults>>,
    pub clients: HashMap<ObjId, ClientConn>,
    /// Clients whose Del() is running
    pub(crate) deleting_clients: Vec<ObjId>,
    /// Source object, location, and control captured when each client presses a mouse button.
    pub(crate) mouse_down: HashMap<ObjId, (Value, Value, Value)>,
    pub catalogs: HashMap<String, Catalog>,
    pub rsc_root: PathBuf,
    /// Wall-clock time captured when this `Vm` was created / booted, used to
    /// distinguish pre-existing static audio assets from post-boot runtime files.
    pub(crate) boot_time: std::time::SystemTime,
    warned: HashSet<String>,
    pub(crate) depth: usize,
    /// DM call stack (type, proc) for diagnostics.
    pub(crate) call_stack: Vec<(NodeIndex, &'static str)>,
    /// Live proc call frames in progress, outermost first.
    pub(crate) frame_stack: Vec<LiveFrame>,
    /// Monotonic frame sequence counter (bit 63 = 0) replacing TLS `NEXT_FRAME` on hot VM calls.
    pub(crate) frame_seq: u64,
    /// Cached lowest (z, y, x) turf coords per area for O(1) `area.x/y/z` reads.
    pub(crate) area_var_coords_cache: RefCell<HashMap<ObjId, (i32, i32, i32)>>,
    /// Placed movables with non-default bounds, avoiding full-world scans on `world.maxz++`.
    pub(crate) non_default_bounds: HashSet<ObjId>,
    pub(crate) world_tick_cache: Option<bool>,
    /// While a client's Stat() runs: the panel stat() writes to and the panels so far.
    pub(crate) stat_collect: Option<(String, Vec<(String, Vec<serde_json::Value>)>)>,
    /// Does the game define Stat() anywhere (legacy stat panels)?
    pub(crate) stat_defined: Option<bool>,
    pub(crate) stat_for: Option<ObjId>,
    /// /callee objects -> their position in frame_stack (for `.caller`).
    pub(crate) callee_depth: HashMap<ObjId, usize>,
    /// Ticks run so far (world.time advances by tick_lag per tick).
    pub tick_count: u64,
    pub tick_start: std::time::Instant,
    pub(crate) tick_usage_samples: crate::world::tick::TickUsageSamples,
    /// Duration of the previous world tick (excluding idle sleep), in milliseconds.
    pub last_tick_ms: f32,
    /// Exponential moving average of server tick duration, in milliseconds.
    pub avg_tick_ms: f32,
    /// Exponential moving average of end-of-tick view fanout (`maps`) duration, in milliseconds.
    pub avg_map_ms: f32,
    /// Active `try` blocks in the running task; errors only propagate to them.
    pub(crate) try_depth: usize,
    pub(crate) error_reach: ErrorReach,
    pub(crate) out_of_memory_logged: std::cell::Cell<bool>,
    /// Open alert()/input() prompts, indexed by the reply id.
    pub(crate) prompts: HashMap<u64, PromptState>,
    /// winget() calls waiting for their client: id -> (client, answer).
    pub wingets: HashMap<u64, (ObjId, Option<serde_json::Map<String, serde_json::Value>>)>,
    pub prompt_seq: u64,
    pub(crate) export_dot_next: bool,
    pub(crate) suspend_dot: Option<Value>,
    /// Suspended tasks: wake time and their DM call stack (diagnostics).
    pub(crate) parked: HashMap<u64, (f32, Vec<(NodeIndex, &'static str)>)>,
    in_error_handler: bool,
    /// A `try` of whoever resumed this task is active
    pub(crate) outer_try: bool,
    pub(crate) ended_callers: EndedCallers,
    /// Lowest native stack address a DM call may start at, 0 when unknown
    pub(crate) stack_floor: usize,
    slow_mark: (std::time::Instant, u64),
    pub(crate) yielders: Vec<crate::tasks::YieldCtx>,
    /// Dedicated same-tick immediate FIFO queues for DM `spawn(0)` and `sleep(0)`.
    pub(crate) same_tick_spawns: std::collections::VecDeque<Spawned>,
    pub(crate) same_tick_tasks: std::collections::VecDeque<crate::tasks::Task>,
    /// True while inside a tick's scheduler or `/world/Tick()` pass.
    pub(crate) same_tick_active: bool,
    /// Set by `negative_sleep_delay()` on over-budget yields so `sleep_dm_task`
    /// queues them for the next tick instead of entering `same_tick_tasks`.
    pub(crate) defer_same_tick_sleep: std::cell::Cell<bool>,
    /// Monotonic suspension counter incremented by `sleep_task_for()` for `dead_catch`.
    pub(crate) sleep_seq: u64,
    /// Last `tick_count` on which `/world/Tick()` was invoked (guards heartbeat splits).
    pub(crate) world_tick_ran_tick: u64,
    pub tasks: Vec<crate::tasks::Task>,
    pub(crate) spare_stacks: Vec<corosensei::stack::DefaultStack>,
    pub(crate) task_seq: u64,
    pub task_count: u64,
    no_wait_cache: HashMap<(NodeIndex, usize, &'static str), bool>,
    /// Cached result of `del_may_sleep(ty)` per type (invalidated on proc hot-reload).
    pub(crate) del_may_sleep_cache: HashMap<NodeIndex, bool>,
    pub budget: u64,
    /// Unimplemented natives warn and return null instead of erroring.
    pub lenient: bool,
    pub compat: crate::compat::Compat,
    pub overrides: crate::compat::Overrides,
    pub ext: crate::natives::ExtState,
    pub root_kinds: [(NodeIndex, Kind); 8],
    /// Lookup caches: the object tree never changes after load.
    pub(crate) caches: Caches,
    pub(crate) native_stats: HashMap<String, (u64, std::time::Duration)>,
    /// DMRUN_PROC_STATS: (type, proc) -> (calls, self ns).
    pub(crate) proc_stats: HashMap<(NodeIndex, &'static str), (u64, u64)>,
    pub(crate) profile: Profile,
    pub(crate) child_ns: u64,
    /// Bytecode VM state and compiled proc cache (`DMRUN_VM=off` disables compilation).
    pub(crate) vm_enabled: bool,
    pub(crate) user_proc_names: HashSet<Sym>,
    /// Proc names defined on at least one non-root type (user or hot-reloaded).
    pub(crate) member_proc_names: HashSet<Sym>,
    pub(crate) builtin_method_names: HashSet<Sym>,
    /// Root global user procs: `(proc_idx, &'static str, proc_entry_id_or_max)`.
    pub(crate) root_user_procs: HashMap<Sym, (usize, &'static str, u32)>,
    pub(crate) hot_statics: HashMap<usize,usize>,
    pub(crate) hot_procs: HashMap<usize, &'static dm::objtree::ProcValue>,
    pub(crate) hot_proc_chains: HashMap<(NodeIndex, Sym), HotProcEntry>,
    pub(crate) hot_proc_types: HashSet<NodeIndex>,
    pub(crate) hot_var_decls: HashMap<(NodeIndex, Sym), HotVarEntry>,
    pub(crate) hot_var_types: HashSet<NodeIndex>,
    hot_static_names: HashMap<String, &'static str>,
    /// Active post-reload hook error capture (Some while invoking `post_reload_proc`).
    pub(crate) post_reload_hook_error: Option<Option<String>>,
    /// Watched `(type, proc_sym) -> &'static str` targets while a rollback guard is active.
    /// Empty when no rollback guard is armed (zero overhead on normal runtime errors).
    pub(crate) rollback_watched_procs: HashMap<(NodeIndex, Sym), &'static str>,
    /// Runtime error hits matching `rollback_watched_procs` queued since the last hot-reload tick.
    pub(crate) rollback_error_hits: Vec<HotReloadErrorHit>,
    pub(crate) compiled_procs: HashMap<(NodeIndex, usize, &'static str), Option<Rc<crate::vm_code::CProc>>>,
    pub(crate) proc_ids: HashMap<(NodeIndex, usize, Sym), u32>,
    pub(crate) proc_dispatch: HashMap<(NodeIndex, Sym), Option<u32>>,
    /// Direct-mapped L1 cache for `resolve_proc_dispatch`: `(layout_idx, sym, encoded_proc_id)`.
    /// Empty sentinel: `layout_idx == u32::MAX`. `encoded_proc_id == u32::MAX` encodes `None`.
    pub(crate) proc_dispatch_l1: Box<[(u32, u32, u32); PROC_DISPATCH_L1_SIZE]>,
    pub(crate) proc_entries: Vec<CompiledProcEntry>,
    pub(crate) value_vec_pool: Vec<Vec<Value>>,
    pub(crate) vm_stats: crate::vm_code::VmStats,
    /// Interned appearances by content.
    pub appearance_cache: HashMap<crate::appearance::AppearanceKey, ObjId>,
    /// Next `appearance_cache.len()` threshold at which dead appearances are swept.
    pub(crate) appearance_cache_sweep_at: usize,
    pub(crate) snapshot_stack: Vec<ObjId>,
    pub(crate) float_fields_cache: Option<Vec<Value>>,
    pub(crate) appearance_key_buf: Vec<crate::appearance::AKey>,
    /// Cached serialized JSON for immutable Kind::Appearance objects (non-inherited).
    pub(crate) appearance_json_cache: HashMap<(ObjId, u8), Option<Rc<str>>>,
    /// Cached serialized JSON for Kind::Appearance objects that inherit parent icon.
    pub(crate) appearance_json_inherited_cache: HashMap<(ObjId, u8), Vec<(Option<Box<str>>, Option<Rc<str>>)>>,
    /// Cached top-level appearance JSON for simple atoms keyed by VarStore + overlay signature.
    pub(crate) atom_app_cache: HashMap<ObjId, (u64, Option<Rc<str>>)>,
    pub(crate) pose_base_rev: HashMap<ObjId, u32>,
    /// Objects by `tag`, for locate("tag").
    pub tags: HashMap<String, ObjId>,
    /// Optional in-memory sink for `[world.log]` lines (in-process headless runner).
    pub(crate) log_sink: Option<std::cell::RefCell<Vec<String>>>,
    /// Optional per-VM GC verification `(stride, fatal)` override.
    /// Monotonic per-VM identifier used to isolate thread-local caches across VM lifetimes.
    pub(crate) vm_id: u64,
    pub(crate) jit_epoch: std::cell::Cell<u32>,
    pub(crate) gc_verify_override: Option<(usize, bool)>,
    pub(crate) gc_verify_seq: usize,
    pub(crate) gc_last_clean: Option<String>,
    /// Optional interactive DAP debugger controller (`None` unless `DMRUN_DAP_ADDR` is set).
    pub(crate) debugger: Option<Box<crate::debugger::VmDebugger>>,
}

#[derive(Clone)]
pub(crate) struct CompiledProcEntry {
    pub(crate) ty: NodeIndex,
    pub(crate) idx: usize,
    #[cfg_attr(
        not(feature = "jit"),
        expect(dead_code, reason = "part of the compiled procedure identity")
    )]
    pub(crate) sym: Sym,
    pub(crate) pname: &'static str,
    pub(crate) stale: bool,
    pub(crate) has_code: bool,
    pub(crate) is_user_empty: bool,
    pub(crate) is_mob_new: bool,
    pub(crate) no_wait: bool,
    pub(crate) has_override: bool,
    pub(crate) compiled: Option<Rc<crate::vm_code::CProc>>,
}

#[inline]
pub(crate) fn emit_world_log_sink(sink: &Option<std::cell::RefCell<Vec<String>>>, line: &str) {
    crate::ops_guards::emit_world_log(sink, line);
}

impl Vm {
    /// Emit a one-time warning for an unsupported engine stub and record it
    /// under `dmrun_vm_defects_total` (once per unique key per VM).
    #[allow(dead_code)]
    pub(crate) fn warn_once_vm_defect(&mut self, key: &str, msg: &str) {
        if self.warned.insert(key.to_string()) {
            eprintln!("[dmrun] {msg}");
            crate::metrics::global().inc_vm_defects();
        }
    }
    #[inline(always)]
    pub(crate) fn next_frame_id(&mut self) -> u64 {
        let id = self.frame_seq;
        self.frame_seq = id + 1;
        id
    }

    #[inline(always)]
    pub(crate) fn new_frame(&mut self, src: Value, usr: Value) -> Frame {
        let id = self.next_frame_id();
        Frame::new_with_id(src, usr, id)
    }

    #[inline]
    pub(crate) fn emit_world_log(&self, line: &str) {
        emit_world_log_sink(&self.log_sink, line);
    }

    #[cold]
    pub(crate) fn debug_before_stmt(&mut self, f: &mut Frame, loc: dm::Location) -> RtResult<()> {
        let Some(mut dbg) = self.debugger.take() else {
            return Ok(());
        };
        let res = dbg.on_before_stmt(self, f, loc);
        self.debugger = Some(dbg);
        res
    }

    #[cold]
    pub(crate) fn debug_on_proc_enter(&mut self, ty: NodeIndex, pname: &str) {
        let Some(mut dbg) = self.debugger.take() else {
            return;
        };
        dbg.on_proc_enter(self, ty, pname);
        self.debugger = Some(dbg);
    }
}

impl Drop for Vm {
    fn drop(&mut self) {
        // Coroutine forced unwinding runs TemporaryRoots destructors. Keep the
        // object and root fields alive until every suspended task is gone.
        let tasks = std::mem::take(&mut self.tasks);
        let same_tick_tasks = std::mem::take(&mut self.same_tick_tasks);
        drop(tasks);
        drop(same_tick_tasks);
        self.clear_vm_vars_caches();
        self.caches.native_mirror.clear();
        self.ext.sf.io_flush_all_on_drop();
        release_text_refs_on_vm_drop();
    }
}

pub fn proc_stats_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::settings::env_var_os("DMRUN_PROC_STATS").is_some())
}

pub fn native_stats_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::settings::env_var_os("DMRUN_NATIVE_STATS").is_some())
}

#[derive(Default)]
pub(crate) struct Caches {
    pub(crate) scheduler: crate::tasks::SchedulerScratch,
    pub(crate) sleeping_tasks: crate::tasks::SleepingPrefix,
    pub(crate) sleeping_spawns: crate::tasks::SleepingPrefix,
    pub(crate) timer_sample: crate::tasks::TimerSample,
    pub(crate) view_pass: Option<Box<crate::world::view::ViewPass>>,
    pub(crate) early_observer_budget: crate::world::view::EarlyObserverBudget,
    pub(crate) input_observer_steps: crate::world::view::InputObserverSteps,
    pub(crate) early_input_views: crate::world::view::EarlyInputViews,
    pub(crate) native_mirror: Box<crate::world::native_view::Mirror>,
    pub(crate) native_pace: crate::world::view::NativePace,
    pub(crate) view_time: Option<f32>,
    /// Set while an atom is written without its animations, visual children and area.
    pub(crate) own_look: bool,
    var_layouts: Rc<VarLayouts>,
    empty_inits: Rc<Vec<VarInit>>,
    synthesized_name_types: HashSet<NodeIndex>,
    default_keys: HashMap<Rc<[Sym]>, (Rc<[u16]>, Rc<[u16]>)>,
    default_blocks: HashMap<u64, Vec<Rc<[Value]>>>,
    default_maps: HashMap<u64, Vec<Rc<TypeDefaults>>>,
    inherited_literals: HashMap<usize, Value>,
    // Only flat, immutable scalar literals qualify; the list identity is always fresh.
    literal_lists: HashMap<usize, Option<DmList>>,
    list_templates: HashMap<usize, Option<Rc<ListTemplate>>>,
    /// "/obj/item" -> type.
    type_by_path: HashMap<&'static str, NodeIndex>,
    /// Dense active `parent_type` per `NodeIndex` (`NodeIndex::end()` = no parent).
    pub(crate) parent_types: Vec<NodeIndex>,
    method_layout: Vec<NodeIndex>,
    declaration_layout: Vec<NodeIndex>,
    /// Type paths written in the code (keyed by the AST node's address).
    ast_paths: std::cell::RefCell<HashMap<usize, Option<NodeIndex>>>,
    /// (type, proc name) -> the type and index of its most derived definition.
    procs: std::cell::RefCell<HashMap<(NodeIndex, Sym), Option<(NodeIndex, usize)>>>,
    /// Direct subtypes of each type (by index).
    pub(crate) children: Vec<Vec<NodeIndex>>,
    /// Inheritance forms a forest. Each subtree occupies one preorder interval.
    pub(crate) subtree_ranges: Vec<std::ops::Range<u32>>,
    kinds: Vec<Kind>,
    /// Only immutable literal defaults and missing fields may be reused.
    initial_literals: HashMap<(NodeIndex, Sym), Option<Value>>,
    /// typesof(type): the type and all its subtypes, in type order.
    subtypes: std::cell::RefCell<HashMap<NodeIndex, Rc<Vec<NodeIndex>>>>,
    /// (type, var name) -> the type declaring it `static`, if it is static.
    statics: std::cell::RefCell<HashMap<(NodeIndex, Sym), Option<NodeIndex>>>,
    /// (type, var name) -> declared type path of the variable, if any.
    decl_types: std::cell::RefCell<HashMap<(NodeIndex, Sym), Option<NodeIndex>>>,
    /// Verb `set` metadata per declaring type and static proc name.
    pub(crate) verb_settings: std::cell::RefCell<HashMap<NodeIndex, HashMap<&'static str, Rc<crate::world::verbs::VerbSettings>>>>,
    /// Inherited declared verbs per type, computed once from the immutable tree.
    pub(crate) type_verbs: std::cell::RefCell<HashMap<NodeIndex, Rc<Vec<crate::world::verbs::CachedVerb>>>>,
    /// Cached `(callee_type, proc_name) -> (defining_owner, verb_settings)` for dynamic `.verbs` lists.
    pub(crate) resolved_verbs: std::cell::RefCell<HashMap<NodeIndex, HashMap<&'static str, (NodeIndex, Rc<crate::world::verbs::VerbSettings>)>>>,
    pub(crate) proc_names: std::cell::RefCell<Option<Rc<proc_names::ProcNames>>>,
}

impl Caches {
    /// Count layout storage retained by the cache, sharing the instance census's deduplication.
    pub(crate) fn var_layout_heap_bytes(
        &self,
        mut layout_bytes: impl FnMut(&Rc<VarLayout>) -> usize,
    ) -> usize {
        use std::mem::size_of;

        let layouts = &self.var_layouts;
        let transitions = layouts.transitions.borrow();
        let appearances = layouts.appearance_layouts.borrow();
        let mut bytes = size_of::<[usize; 2]>()
            + size_of::<VarLayouts>()
            + transitions.capacity() * size_of::<Option<LayoutTransition>>()
            + appearances.capacity() * size_of::<Option<Rc<VarLayout>>>();
        bytes += layout_bytes(&layouts.empty);
        for transition in transitions.iter().flatten() {
            bytes += layout_bytes(&transition.from) + layout_bytes(&transition.to);
        }
        bytes + appearances.iter().flatten().map(layout_bytes).sum::<usize>()
    }

    /// Estimate non-layout cache storage retained by `Caches` for diagnostics.
    pub(crate) fn approx_extra_heap_bytes(&self) -> usize {
        use std::mem::size_of;
        fn map_b<K, V>(m: &HashMap<K, V>) -> usize { m.capacity() * (size_of::<(K, V)>() + 1) }
        fn set_b<T>(s: &HashSet<T>) -> usize { s.capacity() * (size_of::<T>() + 1) }

        let children_inner: usize = self.children.iter().map(|v| v.capacity() * size_of::<NodeIndex>()).sum();
        let default_blocks_inner: usize = self.default_blocks.values().map(|v| v.capacity() * size_of::<Rc<[Value]>>()).sum();
        let default_maps_inner: usize = self.default_maps.values().map(|v| v.capacity() * size_of::<Rc<TypeDefaults>>()).sum();
        let subtypes_inner: usize = self.subtypes.borrow().values().map(|v| size_of::<[usize; 2]>() + size_of::<Vec<NodeIndex>>() + v.capacity() * size_of::<NodeIndex>()).sum();
        map_b(&self.default_keys)
            + map_b(&self.default_blocks) + default_blocks_inner
            + map_b(&self.default_maps) + default_maps_inner
            + map_b(&self.inherited_literals)
            + map_b(&self.literal_lists)
            + map_b(&self.list_templates)
            + map_b(&self.type_by_path)
            + self.parent_types.capacity() * size_of::<NodeIndex>()
            + self.method_layout.capacity() * size_of::<NodeIndex>()
            + self.declaration_layout.capacity() * size_of::<NodeIndex>()
            + map_b(&self.ast_paths.borrow())
            + map_b(&self.procs.borrow())
            + self.children.capacity() * size_of::<Vec<NodeIndex>>() + children_inner
            + self.subtree_ranges.capacity() * size_of::<std::ops::Range<u32>>()
            + self.kinds.capacity() * size_of::<Kind>()
            + map_b(&self.initial_literals)
            + map_b(&self.subtypes.borrow()) + subtypes_inner
            + map_b(&self.statics.borrow())
            + map_b(&self.decl_types.borrow())
            + set_b(&self.synthesized_name_types)
            + self.proc_names.borrow().as_ref().map_or(0, |p| p.approx_heap_bytes())
    }
}

pub(crate) fn trace_write_names() -> Option<&'static Vec<String>> {
    static N: std::sync::OnceLock<Option<Vec<String>>> = std::sync::OnceLock::new();
    N.get_or_init(|| crate::settings::env_var("DMRUN_TRACE_WRITE").ok().map(|v| v.split(',').map(String::from).collect())).as_ref()
}

#[inline(always)]
pub(crate) fn trace_write_active() -> bool {
    trace_write_names().is_some()
}

fn trace_read_pattern() -> Option<&'static String> {
    static PAT: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    PAT.get_or_init(|| crate::settings::env_var("DMRUN_TRACE_READ").ok()).as_ref()
}

static TRACE_ACTIVE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

thread_local! {
    /// DMRUN_TRACE patterns; DMRUN_TRACE_FILE replaces them while running.
    static TRACE: std::cell::RefCell<(Option<Vec<String>>, String)> = std::cell::RefCell::new((
        crate::settings::env_var("DMRUN_TRACE").ok().map(|v| v.split(',').filter(|s| !s.is_empty()).map(String::from).collect()),
        String::new(),
    ));
}

#[cold]
fn init_trace_active() -> bool {
    let active = TRACE.with(|t| t.borrow().0.is_some());
    TRACE_ACTIVE.store(if active { 2 } else { 1 }, std::sync::atomic::Ordering::Relaxed);
    active
}

/// Re-read DMRUN_TRACE_FILE (comma or newline separated patterns; empty = off).
pub fn reload_trace_file() {
    static TRACE_FILE: std::sync::OnceLock<Option<std::ffi::OsString>> = std::sync::OnceLock::new();
    let Some(path) = TRACE_FILE.get_or_init(|| crate::settings::env_var_os("DMRUN_TRACE_FILE")).as_ref() else { return };
    let text = std::fs::read_to_string(path).unwrap_or_default();
    TRACE.with(|t| {
        let mut t = t.borrow_mut();
        if t.1 != text {
            let pats: Vec<String> = text.split([',', '\n']).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect();
            eprintln!("[trace] patterns now {pats:?}");
            t.0 = (!pats.is_empty()).then_some(pats);
            t.1 = text;
            TRACE_ACTIVE.store(if t.0.is_some() { 2 } else { 1 }, std::sync::atomic::Ordering::Relaxed);
        }
    });
}

#[inline(always)]
pub(crate) fn trace_active() -> bool {
    match TRACE_ACTIVE.load(std::sync::atomic::Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => init_trace_active(),
    }
}

fn traced(full: impl FnOnce() -> String) -> Option<String> {
    TRACE.with(|t| {
        let t = t.borrow();
        let pats = t.0.as_ref()?;
        let full = full();
        pats.iter().any(|p| full.contains(p.as_str())).then_some(full)
    })
}
/// One line of BYOND's runtime-error call stack.
pub(crate) fn stack_frame(type_path: &str, name: &str) -> String {
    match type_path {
        "/" | "" => format!("{name}()"),
        "/world" => format!("world: {name}()"),
        t => format!("{t}: {name}()"),
    }
}

/// `\ref[x]` / `REF(x)` form of an object id.
/// `"text"[i]`: the character starting at byte i (1-based), U+FFFD inside a
/// multi-byte character, an error out of range (BYOND).
pub fn text_index(s: &str, i: &Value) -> RtResult<String> {
    let n = i.as_num().unwrap_or(0.0) as usize;
    if n < 1 || n > s.len() {
        return err("list index out of bounds");
    }
    if !s.is_char_boundary(n - 1) {
        return Ok("\u{FFFD}".into());
    }
    Ok(s[n - 1..].chars().next().map(String::from).unwrap_or_default())
}

pub const REF_NULL: &str = "[0x0]";
const REF_OBJ_LIMIT: u32 = 0x0800_0000;
const REF_RESOURCE_BASE: u32 = 0x0c00_0000;
const REF_RESOURCE_END: u32 = 0x1000_0000;
const REF_PATH_BASE: u32 = 0x2000_0000;
const REF_PATH_END: u32 = 0x2400_0000;
const REF_PROC_BASE: u32 = 0x2600_0000;
const REF_PROC_END: u32 = 0x2700_0000;
const REF_FILE_BASE: u32 = 0x2700_0000;
const REF_ICON_BASE: u32 = 0x2800_0000;
const REF_ICON_END: u32 = 0x3000_0000;
/// Games tell a filter from other datums by these two digits.
const REF_FILTER_PREFIX: &str = "53";
const REF_TEXT_BASE: u32 = 0x6000_0000;
const REF_TEXT_END: u32 = 0x6800_0000;

thread_local! {
    static LIVE_VM_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static TEXT_REFS: std::cell::RefCell<TextRefTable> = Default::default();
}

#[derive(Default)]
struct TextRefTable {
    to_id: HashMap<Rc<str>, u32>,
    by_id: Vec<Rc<str>>,
}

impl TextRefTable {
    fn intern(&mut self, s: &str) -> u32 {
        if let Some(&id) = self.to_id.get(s) {
            return id;
        }
        let id = self.by_id.len() as u32;
        let rc: Rc<str> = Rc::from(s);
        self.to_id.insert(rc.clone(), id);
        self.by_id.push(rc);
        id
    }

    fn get(&self, id: u32) -> Option<&Rc<str>> {
        self.by_id.get(id as usize)
    }
}

pub(crate) fn register_vm_for_text_refs() {
    LIVE_VM_COUNT.with(|n| n.set(n.get() + 1));
}

fn release_text_refs_on_vm_drop() {
    let rem = LIVE_VM_COUNT.with(|n| {
        let v = n.get().saturating_sub(1);
        n.set(v);
        v
    });
    if rem == 0 {
        TEXT_REFS.with_borrow_mut(|t| *t = TextRefTable::default());
    }
}

/// Games recognise a plain list by `[0xf` and exactly six more digits.
#[derive(Default)]
pub(crate) struct ListRefs {
    numbers: HashMap<usize, u32>,
    lists: HashMap<u32, std::rc::Weak<ListCell>>,
    last: u32,
}

impl ListRefs {
    const SIX_DIGITS: u32 = 0x00ff_ffff;

    fn lookup(&self, list: &ListRef) -> Option<u32> {
        let address = Rc::as_ptr(list) as usize;
        self.numbers.get(&address).copied()
    }

    fn number(&mut self, list: &ListRef) -> u32 {
        // A weak entry keeps the allocation, so an address is never reused under it.
        let address = Rc::as_ptr(list) as usize;
        if let Some(&number) = self.numbers.get(&address) {
            return number;
        }
        let limit = if self.lists.len() < Self::SIX_DIGITS as usize { Self::SIX_DIGITS } else { u32::MAX };
        loop {
            self.last = if self.last >= limit { 1 } else { self.last + 1 };
            if !self.lists.contains_key(&self.last) {
                break;
            }
        }
        self.numbers.insert(address, self.last);
        self.lists.insert(self.last, Rc::downgrade(list));
        self.last
    }

    fn get(&self, number: u32) -> Option<ListRef> {
        self.lists.get(&number)?.upgrade()
    }

    fn forget_dead(&mut self) {
        self.lists.retain(|_, list| list.strong_count() > 0);
        let lists = &self.lists;
        self.numbers.retain(|_, number| lists.contains_key(number));
    }

    pub(crate) fn len(&self) -> usize {
        self.lists.len()
    }

    pub(crate) fn lists(&self) -> &HashMap<u32, std::rc::Weak<ListCell>> {
        &self.lists
    }

    pub(crate) fn numbers(&self) -> &HashMap<usize, u32> {
        &self.numbers
    }
}

/// Interns unique DM values (resources, proc refs) to compact hex ref suffixes
/// matching BYOND's disjoint `ref()` / `\ref[]` type ranges.
pub struct RefInterner<T: Eq + std::hash::Hash + Clone> {
    to_id: HashMap<T, u32>,
    by_id: Vec<T>,
}

impl<T: Eq + std::hash::Hash + Clone> Default for RefInterner<T> {
    fn default() -> Self {
        Self { to_id: HashMap::default(), by_id: Vec::new() }
    }
}

impl<T: Eq + std::hash::Hash + Clone> RefInterner<T> {
    pub fn intern(&mut self, val: &T) -> u32 {
        if let Some(&id) = self.to_id.get(val) {
            return id;
        }
        let id = self.by_id.len() as u32;
        self.to_id.insert(val.clone(), id);
        self.by_id.push(val.clone());
        id
    }

    pub fn get(&self, id: u32) -> Option<&T> {
        self.by_id.get(id as usize)
    }

    pub fn values_by_id(&self) -> impl ExactSizeIterator<Item = &T> {
        self.by_id.iter()
    }
}

pub fn ref_string(id: ObjId) -> String {
    if id.0 < REF_OBJ_LIMIT {
        format!("[0x{:08x}]", id.0)
    } else {
        format!("[0xd{:08x}]", id.0)
    }
}

pub fn path_ref_string(ty: NodeIndex) -> String {
    format!("[0x{:x}]", REF_PATH_BASE + ty.index() as u32)
}

pub fn icon_ref_string(id: ObjId) -> String {
    if id.0 < REF_OBJ_LIMIT {
        format!("[0x{:x}]", REF_ICON_BASE + id.0)
    } else {
        format!("[0x28{:08x}]", id.0)
    }
}

/// `ref(num)`: non-locateable 0x6a-prefixed float bit tag (never overlaps text).
pub fn num_ref_string(n: f32) -> String {
    let n = if n == 0.0 { 0.0 } else { n };
    format!("[0x6a{:08x}]", n.to_bits())
}

/// `ref("text")` / `"\ref[str]"`: BYOND gives every distinct string its own
/// locateable reference (`0x60..0x67` range so it never overlaps `0x6a` number refs).
pub fn text_ref_string(s: &str) -> String {
    let id = TEXT_REFS.with_borrow_mut(|t| t.intern(s));
    format!("[0x{:x}]", REF_TEXT_BASE + id)
}

/// Parses the 8-digit hex payload of an extended (`>= REF_OBJ_LIMIT`) object or
/// icon reference, rejecting `u32::MAX` (`CONTENTS_TOMBSTONE`) and non-hex signs.
fn parse_extended_obj_id(hex: &str) -> Option<ObjId> {
    if hex.len() == 8 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        let raw = u32::from_str_radix(hex, 16).ok()?;
        return (raw >= REF_OBJ_LIMIT && raw != u32::MAX).then_some(ObjId(raw));
    }
    None
}

pub fn parse_ref(s: &str) -> Option<ObjId> {
    let inner = s.strip_prefix("[0x")?.strip_suffix(']')?;
    if let Some(hex) = inner.strip_prefix(['d', 'D']) {
        if let Some(id) = parse_extended_obj_id(hex) {
            return Some(id);
        }
    }
    if !inner.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let raw = u32::from_str_radix(inner, 16).ok()?;
    (raw > 0 && raw < REF_OBJ_LIMIT).then_some(ObjId(raw))
}

impl Vm {
    pub fn resource_ref_string(&self, r: &ResourceName) -> String {
        let id = self.resource_refs.borrow_mut().intern(r);
        format!("[0x{:x}]", REF_RESOURCE_BASE + id)
    }

    fn file_ref_string(&self, file: &ResourceFile) -> String {
        match file {
            ResourceFile::Cached(path) => self.resource_ref_string(path),
            ResourceFile::Filesystem(path) => {
                let id = self.file_refs.borrow_mut().intern(path);
                format!("[0x{:x}]", REF_FILE_BASE + id)
            }
        }
    }

    pub fn proc_ref_string(&self, pr: &Rc<ProcRef>) -> String {
        let id = self.proc_refs.borrow_mut().intern(pr);
        format!("[0x{:x}]", REF_PROC_BASE + id)
    }

    /// `ref(list)`: unique among live lists (BYOND gives each list its own
    /// reference; tg keys element instances on it). Keeps a weak entry for `locate()`.
    pub fn list_ref_string(&self, l: &ListRef) -> String {
        let mut refs = self.list_refs.borrow_mut();
        if let Some(number) = refs.lookup(l) {
            return format!("[0xf{number:06x}]");
        }
        if refs.len() >= self.list_refs_gc_at.get() {
            refs.forget_dead();
            self.list_refs_gc_at.set(refs.len().saturating_mul(2).max(4096));
        }
        format!("[0xf{:06x}]", refs.number(l))
    }

    pub fn obj_ref_string(&self, id: ObjId) -> String {
        if self.is_filter(id) {
            format!("[0x{REF_FILTER_PREFIX}{:06x}]", id.0)
        } else {
            ref_string(id)
        }
    }

    fn is_filter(&self, id: ObjId) -> bool {
        self.obj(id).is_some_and(|o| self.ty_dm_filter == Some(o.ty))
    }

    pub fn value_ref_string(&self, v: &Value) -> String {
        match v {
            Value::LazyEmptyList => unreachable!("unmaterialized instance field"),
            Value::EmptyListInitializer(init) => format!("[0x3e00000{}]", *init as u8),
            // Reserve 0 and 1 for empty lists and separate the other initializer kinds.
            Value::GlobalInitializer(id) => format!("[0x3e{:06x}]", id.wrapping_add(2) & 0x007f_ffff),
            Value::ListTemplate(t) => {
                let id = self.list_template_refs.borrow_mut().intern(t);
                format!("[0x3e{:06x}]", 0x0080_0000 | (id & 0x007f_ffff))
            }
            Value::Null | Value::Pointer(_) | Value::External(_) | Value::WorldLog | Value::Global => REF_NULL.to_string(),
            Value::Num(n) => num_ref_string(*n),
            Value::Text(t) => text_ref_string(&t.flat()),
            Value::Ref(id) => self.obj_ref_string(*id),
            Value::DeletedSrc(id) => ref_string(*id),
            Value::List(l) => self.list_ref_string(l),
            Value::Path(p) => path_ref_string(*p),
            Value::Resource(r) => self.file_ref_string(r),
            Value::Icon(id) => icon_ref_string(*id),
            Value::ProcRef(pr) => self.proc_ref_string(pr),
        }
    }

    pub fn locate_ref(&self, s: &str) -> Option<Value> {
        let inner = s.strip_prefix("[0x")?.strip_suffix(']')?;
        if let Some(hex) = inner.strip_prefix('f') {
            if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            let number = u32::from_str_radix(hex, 16).ok()?;
            return self.list_refs.borrow().get(number).map(Value::List);
        }
        if let Some(hex) = inner.strip_prefix(REF_FILTER_PREFIX).filter(|hex| hex.len() >= 6) {
            if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            let id = ObjId(u32::from_str_radix(hex, 16).ok()?);
            return self.is_filter(id).then_some(Value::Ref(id));
        }
        if let Some(hex) = inner.strip_prefix(['d', 'D']) {
            if let Some(id) = parse_extended_obj_id(hex) {
                return self.obj(id).map(|_| Value::Ref(id));
            }
        }
        if let Some(hex) = inner.strip_prefix("28") {
            if let Some(id) = parse_extended_obj_id(hex) {
                return self.obj(id).map(|_| Value::Icon(id));
            }
        }
        if !inner.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let raw = u32::from_str_radix(inner, 16).ok()?;
        if raw > 0 && raw < REF_OBJ_LIMIT {
            return self.obj(ObjId(raw)).map(|_| Value::Ref(ObjId(raw)));
        }
        if (REF_RESOURCE_BASE..REF_RESOURCE_END).contains(&raw) {
            return self.resource_refs.borrow().get(raw - REF_RESOURCE_BASE).cloned().map(Value::cached_resource);
        }
        if (REF_FILE_BASE..REF_ICON_BASE).contains(&raw) {
            let path = self.file_refs.borrow().get(raw - REF_FILE_BASE).cloned()?;
            return Some(Value::Resource(path.into()));
        }
        if (REF_PATH_BASE..REF_PATH_END).contains(&raw) {
            let idx = (raw - REF_PATH_BASE) as usize;
            return (idx < self.total_type_count()).then(|| Value::Path(NodeIndex::new(idx)));
        }
        if (REF_PROC_BASE..REF_PROC_END).contains(&raw) {
            return self.proc_refs.borrow().get(raw - REF_PROC_BASE).cloned().map(Value::ProcRef);
        }
        if (REF_ICON_BASE..REF_ICON_END).contains(&raw) {
            let id = ObjId(raw - REF_ICON_BASE);
            return self.obj(id).map(|_| Value::Icon(id));
        }
        if (REF_TEXT_BASE..REF_TEXT_END).contains(&raw) {
            return TEXT_REFS.with_borrow(|t| t.get(raw - REF_TEXT_BASE).map(|s| Value::str(s)));
        }
        None
    }
}

/// Built-in vars that BYOND keeps as special lists.
pub fn term_name(t: &Term) -> &'static str {
    match t {
        Term::Null => "null",
        Term::Int(_) => "int",
        Term::Float(_) => "float",
        Term::Ident(_) => "ident",
        Term::String(_) => "string",
        Term::Resource(_) => "resource",
        Term::As(_) => "as()",
        Term::__PROC__ => "__PROC__",
        Term::__TYPE__ => "__TYPE__",
        Term::__IMPLIED_TYPE__ => "__IMPLIED_TYPE__",
        Term::Expr(_) => "paren",
        Term::Prefab(_) => "prefab",
        Term::InterpString(..) => "interp string",
        Term::Call(..) => "call",
        Term::SelfCall(_) => ".()",
        Term::ParentCall(_) => "..()",
        Term::NewImplicit { .. } => "new()",
        Term::NewPrefab { .. } => "new /type()",
        Term::NewMiniExpr { .. } => "new x.y()",
        Term::List(_) => "list()",
        Term::Input { .. } => "input()",
        Term::Locate { .. } => "locate()",
        Term::Pick(_) => "pick()",
        Term::DynamicCall(..) => "call()()",
        Term::ExternalCall { .. } => "call_ext()",
        Term::GlobalIdent(_) => "::global",
        Term::GlobalCall(..) => "::global()",
    }
}

#[cfg(test)]
mod var_store_tests {
    use super::*;

    #[test]
    fn shared_prefixes_sorted_insertion_and_borrowed_pairs_stay_in_sync() {
        let defaults = Rc::new(TypeDefaults::from_pairs(vec![(Sym(90), Value::Num(9.0))], &mut HashMap::default()));
        let mut a = VarStore::empty(defaults.clone());
        let mut b = VarStore::empty(defaults.clone());
        for i in (0..16).rev() {
            a.insert_sym(Sym(i), Value::Num(i as f32));
            b.insert_sym(Sym(i), Value::Null);
        }
        assert!(Rc::ptr_eq(&a.own.layout, &b.own.layout));
        assert_eq!(a.get_sym(Sym(90)).unwrap().as_num(), Some(9.0));
        // Writing a scalar equal to TypeDefaults elides allocating an own slot.
        assert!(b.insert_sym(Sym(90), Value::Num(9.0)).is_none());
        assert_eq!(b.own_len(), 16);
        assert!(b.get_own_sym(Sym(90)).is_none());
        // Writing a different scalar materializes it.
        assert!(b.insert_sym(Sym(90), Value::Num(10.0)).is_none());
        assert_eq!(b.own_len(), 17);
        assert_eq!(b.get_sym(Sym(90)).unwrap().as_num(), Some(10.0));
        assert_eq!(*a.own.iter().nth(7).unwrap().0, Sym(7));
        assert_eq!(a.insert_sym(Sym(7), Value::Num(42.0)).unwrap().as_num(), Some(7.0));
        assert_eq!(a.own.iter().nth(7).unwrap().1.as_num(), Some(42.0));
        for i in (16..180).rev() {
            a.insert_sym(Sym(i), Value::Num(i as f32));
        }
        for (i, (k, v)) in a.own.into_iter().enumerate() {
            assert_eq!(k, Sym(i as u32));
            assert_eq!(v.as_num(), Some(if i == 7 { 42.0 } else { i as f32 }));
        }
    }

    #[test]
    fn packed_obj_contents_preserves_order_clone_and_large_transitions() {
        let mut c = ObjContents::default();
        assert!(c.is_empty());
        assert_eq!(c.approx_bytes(), 0);
        c.push(ObjId(10));
        assert_eq!(c.len(), 1);
        assert_eq!(c.nth(0), Some(ObjId(10)));
        assert_eq!(c.approx_bytes(), 0);
        c.push(ObjId(20));
        assert_eq!(c.len(), 2);
        assert_eq!(c.to_vec(), vec![ObjId(10), ObjId(20)]);
        assert_eq!(c.approx_bytes(), 0);
        assert!(c.contains(ObjId(20)));
        let cloned = c.clone();
        assert_eq!(cloned.to_vec(), vec![ObjId(10), ObjId(20)]);
        assert!(c.remove(ObjId(10)));
        assert_eq!(c.to_vec(), vec![ObjId(20)]);
        assert_eq!(c.approx_bytes(), 0);
        c.push(ObjId(30));
        c.push(ObjId(40));
        assert_eq!(c.to_vec(), vec![ObjId(20), ObjId(30), ObjId(40)]);
        assert!(c.approx_bytes() > 0);
        for i in 100..200 {
            c.push(ObjId(i));
        }
        assert_eq!(c.len(), 103);
        let cloned_large = c.clone();
        assert_eq!(cloned_large.len(), 103);
        assert!(c.remove(ObjId(150)));
        assert!(!c.contains(ObjId(150)));
        assert!(cloned_large.contains(ObjId(150)));
        for id in c.to_vec() {
            assert!(c.remove(id));
        }
        assert!(c.is_empty());
        assert_eq!(c.approx_bytes(), 0);
    }

    #[test]
    fn contents_list_objects_before_mobs() {
        let dir = tempfile::tempdir().unwrap();
        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            dir.path().into(),
            Default::default(),
        );
        let [obj, mob] = ["/obj", "/mob"].map(|path| vm.find_type(path).unwrap());
        let holder = vm.instantiate(obj).unwrap();
        // Past 64 items the list switches to its indexed form.
        for count in [2, 3, 9, 100] {
            let items: Vec<ObjId> = (0..count).map(|i| vm.instantiate(if i % 3 == 0 { mob } else { obj }).unwrap()).collect();
            for &item in &items {
                vm.relocate(item, Some(holder));
            }
            let sorted = |items: &[ObjId]| -> Vec<ObjId> {
                let (mobs, objs): (Vec<ObjId>, Vec<ObjId>) = items.iter().partition(|&&id| vm.obj(id).unwrap().kind == Kind::Mob);
                [objs, mobs].concat()
            };
            assert_eq!(vm.atom_contents(holder), sorted(&items));
            let (gone, kept) = items.split_at(count * 2 / 3);
            let mut expected = sorted(kept);
            for &item in gone {
                vm.relocate(item, None);
            }
            let late = vm.instantiate(obj).unwrap();
            vm.relocate(late, Some(holder));
            let mobs = kept.iter().filter(|&&id| vm.obj(id).unwrap().kind == Kind::Mob).count();
            expected.insert(kept.len() - mobs, late);
            assert_eq!(vm.atom_contents(holder), expected);
            for item in expected {
                assert!(vm.obj(holder).unwrap().contents.contains(item));
                vm.relocate(item, None);
            }
            assert!(vm.obj(holder).unwrap().contents.is_empty());
        }
    }

    #[test]
    fn obj_contents_push_before_in_place_across_representations() {
        // Inline ONE -> inline TWO with zero heap allocation.
        let mut c = ObjContents::default();
        c.push(ObjId(10));
        c.push_before(ObjId(20), 1);
        assert_eq!(c.to_vec(), [ObjId(20), ObjId(10)]);
        assert_eq!(c.approx_bytes(), 0);
        // Duplicate insert on TWO is a no-op.
        c.push_before(ObjId(20), 1);
        assert_eq!(c.to_vec(), [ObjId(20), ObjId(10)]);

        // Inline ONE with high ID falls back to 2-item HeapContents.
        let mut high = ObjContents::default();
        let big = ObjId(CONTENTS_MAX_PACKED_ID + 5);
        high.push(ObjId(1));
        high.push_before(big, 1);
        assert_eq!(high.to_vec(), [big, ObjId(1)]);
        assert!(high.approx_bytes() > 0);

        // Inline TWO with n = 1 and n = 2.
        let mut two1 = ObjContents::default();
        two1.push(ObjId(1));
        two1.push(ObjId(2));
        two1.push_before(ObjId(3), 1);
        assert_eq!(two1.to_vec(), [ObjId(1), ObjId(3), ObjId(2)]);

        let mut two2 = ObjContents::default();
        two2.push(ObjId(1));
        two2.push(ObjId(2));
        two2.push_before(ObjId(3), 2);
        assert_eq!(two2.to_vec(), [ObjId(3), ObjId(1), ObjId(2)]);

        // Small HeapContents upgrading to LargeContents at threshold via push_before.
        let mut h = ObjContents::default();
        for i in 1..=(CONTENTS_LARGE_THRESHOLD as u32 - 1) {
            h.push(ObjId(i));
        }
        assert!(matches!(h.view(), ContentsView::Heap(heap) if heap.large.is_none()));
        h.push_before(ObjId(999), 3);
        match h.view() {
            ContentsView::Heap(heap) => {
                let large = heap.large.as_ref().expect("upgraded to LargeContents");
                assert_eq!(large.total_tombstones(), 0);
                assert_eq!(large.positions.len(), CONTENTS_LARGE_THRESHOLD);
                for (r, bucket) in large.buckets.iter().enumerate() {
                    for (idx, &item) in bucket.iter().enumerate() {
                        assert_eq!(large.positions.get(&item), Some(&(r as u8, idx as u32)));
                    }
                }
            }
            _ => panic!("expected HeapContents"),
        }

        // LargeContents with tombstones: repeated push_before adds zero tombstones and keeps exact positions.
        let mut expected = h.to_vec();
        for victim in [ObjId(2), ObjId(20), ObjId(50), ObjId(62)] {
            assert!(h.remove(victim));
            expected.retain(|&x| x != victim);
        }
        let tombstones_before = match h.view() {
            ContentsView::Heap(heap) => heap.large.as_ref().unwrap().total_tombstones(),
            _ => unreachable!(),
        };
        assert_eq!(tombstones_before, 4);

        for k in 0..20u32 {
            let id = ObjId(1000 + k);
            let n = (k as usize % 6) + 1;
            h.push_before(id, n);
            expected.insert(expected.len() - n, id);
            // Duplicate insert on LargeContents is a no-op.
            h.push_before(id, n);
        }
        assert_eq!(h.to_vec(), expected);
        assert_eq!(h.len(), expected.len());
        match h.view() {
            ContentsView::Heap(heap) => {
                let large = heap.large.as_ref().unwrap();
                assert_eq!(large.total_tombstones(), tombstones_before, "push_before must not leak tombstones");
                assert_eq!(large.positions.len(), expected.len());
                for (r, bucket) in large.buckets.iter().enumerate() {
                    for (idx, &item) in bucket.iter().enumerate() {
                        if item != CONTENTS_TOMBSTONE {
                            assert_eq!(large.positions.get(&item), Some(&(r as u8, idx as u32)));
                        }
                    }
                }
            }
            _ => unreachable!(),
        }
        for id in expected {
            assert!(h.contains(id));
            assert!(h.remove(id));
        }
        assert!(h.is_empty());
    }

    #[test]
    fn obj_contents_four_rank_segmented_order_compaction_and_demotion() {
        // Inline 0 -> 1 -> 2 -> Small Heap -> Large 4-bucket -> tombstone compact -> demote -> empty.
        let mut c = ObjContents::default();
        assert!(c.is_ranked());
        // Insert out of rank order across inline states.
        c.push_ranked(ObjId(30), 3);
        assert_eq!(c.approx_bytes(), 0);
        assert!(c.is_ranked());
        c.push_ranked(ObjId(10), 1);
        assert_eq!(c.approx_bytes(), 0);
        assert_eq!(c.to_vec(), [ObjId(10), ObjId(30)]);
        // Dedup on inline TWO.
        c.push_ranked(ObjId(10), 1);
        assert_eq!(c.to_vec(), [ObjId(10), ObjId(30)]);
        // Remove preserves rank on demotion TWO -> ONE.
        assert!(c.remove(ObjId(10)));
        assert_eq!(c.approx_bytes(), 0);
        assert!(c.is_ranked());
        c.push_ranked(ObjId(20), 2);
        assert_eq!(c.to_vec(), [ObjId(20), ObjId(30)]);
        // Transition to small HeapContents with all 4 ranks interleaved.
        c.push_ranked(ObjId(1), 0);
        c.push_ranked(ObjId(11), 1);
        c.push_ranked(ObjId(2), 0);
        c.push_ranked(ObjId(21), 2);
        c.push_ranked(ObjId(31), 3);
        c.push_ranked(ObjId(12), 1);
        assert_eq!(
            c.to_vec(),
            [ObjId(1), ObjId(2), ObjId(11), ObjId(12), ObjId(20), ObjId(21), ObjId(30), ObjId(31)]
        );
        assert!(c.is_ranked());

        // Grow past 64 items with 200 rank-2 mobs, then push rank-1 objs in O(1).
        let mut model: [Vec<ObjId>; 4] = [
            vec![ObjId(1), ObjId(2)],
            vec![ObjId(11), ObjId(12)],
            vec![ObjId(20), ObjId(21)],
            vec![ObjId(30), ObjId(31)],
        ];
        for i in 0..200u32 {
            let id = ObjId(1000 + i);
            c.push_ranked(id, 2);
            model[2].push(id);
        }
        assert!(matches!(c.view(), ContentsView::Heap(h) if h.large.is_some()));
        for i in 0..40u32 {
            let id = ObjId(2000 + i);
            c.push_ranked(id, 1);
            model[1].push(id);
            let wide = ObjId(3000 + i);
            c.push_ranked(wide, 3);
            model[3].push(wide);
            let turf = ObjId(4000 + i);
            c.push_ranked(turf, 0);
            model[0].push(turf);
        }
        let expected: Vec<ObjId> = model.iter().flat_map(|b| b.iter().copied()).collect();
        assert_eq!(c.len(), expected.len());
        assert_eq!(c.to_vec(), expected);
        assert_eq!(c.iter().size_hint(), (expected.len(), Some(expected.len())));
        for idx in [0, 1, 41, 42, 83, 84, 285, expected.len() - 1] {
            assert_eq!(c.nth(idx), Some(expected[idx]), "nth({idx})");
        }
        assert_eq!(c.nth(expected.len()), None);

        // Trigger per-bucket compaction on bucket 1 while staying LargeContents.
        for i in 0..35u32 {
            let id = ObjId(2000 + i);
            assert!(c.remove(id));
            model[1].retain(|&x| x != id);
        }
        let expected_after: Vec<ObjId> = model.iter().flat_map(|b| b.iter().copied()).collect();
        assert_eq!(c.len(), expected_after.len());
        assert_eq!(c.to_vec(), expected_after);
        assert_eq!(c.iter().collect::<Vec<_>>(), expected_after);
        match c.view() {
            ContentsView::Heap(h) => {
                let l = h.large.as_ref().unwrap();
                assert!(
                    l.buckets[1].len() < 16 && l.tombstones[1] as usize * 2 <= l.buckets[1].len(),
                    "bucket 1 should have compacted in place (len={}, tombstones={})",
                    l.buckets[1].len(),
                    l.tombstones[1],
                );
                for (r, bucket) in l.buckets.iter().enumerate() {
                    for (pos, &item) in bucket.iter().enumerate() {
                        if item != CONTENTS_TOMBSTONE {
                            assert_eq!(l.positions.get(&item), Some(&(r as u8, pos as u32)));
                        }
                    }
                }
            }
            _ => panic!("expected LargeContents"),
        }

        // Remove down below demotion threshold (<32), verify rank counts stay accurate.
        for &id in &expected_after[..expected_after.len() - 10] {
            assert!(c.remove(id));
        }
        assert!(matches!(c.view(), ContentsView::Heap(h) if h.large.is_none() && h.ranked));
        let tail = expected_after[expected_after.len() - 10..].to_vec();
        assert_eq!(c.to_vec(), tail);
        // Push a rank-0 item after demotion: must land before remaining rank-3 items!
        c.push_ranked(ObjId(9999), 0);
        let mut expected_tail = vec![ObjId(9999)];
        expected_tail.extend_from_slice(&tail);
        assert_eq!(c.to_vec(), expected_tail);

        // Unranked snapshot-style container upgraded via rebuild_ranked.
        let mut unranked = ObjContents::default();
        for i in 1..=70u32 {
            unranked.push(ObjId(i));
        }
        assert!(!unranked.is_ranked());
        let snap_items = unranked.to_vec();
        let snap_ranks: Vec<u8> = snap_items.iter().map(|id| (id.0 % 4) as u8).collect();
        unranked.rebuild_ranked(&snap_items, &snap_ranks);
        assert!(unranked.is_ranked());
        unranked.push_ranked(ObjId(500), 1);
        let pos_500 = unranked.to_vec().iter().position(|&x| x == ObjId(500)).unwrap();
        let first_rank2 = unranked.to_vec().iter().position(|&x| x.0 <= 70 && x.0 % 4 == 2).unwrap();
        assert!(pos_500 < first_rank2, "rank-1 insert must precede rank-2 items after rebuild_ranked");

        // Large single-pass rebuild_ranked deduplicates, sets ranked=true with 0 tombstones,
        // and preserves exact per-rank insertion order.
        let mut with_dups = Vec::new();
        let mut with_ranks = Vec::new();
        for i in 1..=96u32 {
            with_dups.push(ObjId(i));
            with_ranks.push((i % 4) as u8);
            if i % 10 == 0 {
                with_dups.push(ObjId(i));
                with_ranks.push(3);
            }
        }
        let mut direct = ObjContents::default();
        direct.rebuild_ranked(&with_dups, &with_ranks);
        assert!(direct.is_ranked());
        assert_eq!(direct.len(), 96);
        match direct.view() {
            ContentsView::Heap(h) => {
                let large = h.large.as_ref().expect("expected LargeContents for >= 64 items");
                assert_eq!(large.total_tombstones(), 0);
                assert_eq!(large.positions.len(), 96);
            }
            _ => panic!("expected HeapContents"),
        }
        let ordered = direct.to_vec();
        let expected_ordered: Vec<ObjId> = (0u32..4)
            .flat_map(|r| (1..=96u32).filter(move |i| i % 4 == r).map(ObjId))
            .collect();
        assert_eq!(ordered, expected_ordered);
    }

    #[test]
    fn try_replace_own_sym_hits_existing_and_preserves_missing() {
        let defaults = Rc::new(TypeDefaults::from_pairs(vec![(Sym(10), Value::Num(1.0))], &mut HashMap::default()));
        let mut store = VarStore::empty(defaults);
        // Miss when field is only in TypeDefaults (not own): must return Err(val) without bumping rev.
        let rev0 = store.rev();
        let err_v = store.try_replace_own_sym(Sym(10), Value::Num(2.0), false).unwrap_err();
        assert_eq!(err_v.as_num(), Some(2.0));
        assert_eq!(store.rev(), rev0);
        // Materialize in own, then replace in a single lookup.
        store.insert_sym(Sym(10), Value::Num(5.0));
        let rev1 = store.rev();
        let prev = store.try_replace_own_sym(Sym(10), Value::Num(9.0), false).unwrap();
        assert_eq!(prev.as_num(), Some(5.0));
        assert_eq!(store.get_sym(Sym(10)).unwrap().as_num(), Some(9.0));
        assert!(store.rev() > rev1);
    }
}

#[cfg(test)]
mod ref_encoding_tests {
    use super::*;

    fn test_vm() -> Vm {
        let ctx = Box::leak(Box::new(dm::Context::default()));
        let tree = Box::leak(Box::new(ObjectTree::with_builtins()));
        Vm::new(ctx, tree, PathBuf::from("."), Default::default())
    }

    #[test]
    fn obj_ref_round_trip_across_and_above_ref_obj_limit() {
        let cases = [
            (ObjId(1), "[0x00000001]"),
            (ObjId(0x07ff_ffff), "[0x07ffffff]"),
            (ObjId(0x0800_0000), "[0xd08000000]"),
            (ObjId(0x0993_cc2e), "[0xd0993cc2e]"),
            (ObjId(0x0c00_0001), "[0xd0c000001]"),
            (ObjId(0x2800_0001), "[0xd28000001]"),
            (ObjId(0x7fff_fffe), "[0xd7ffffffe]"),
            (ObjId(u32::MAX - 1), "[0xdfffffffe]"),
        ];

        let mut vm = test_vm();
        let datum_ty = vm.find_type("/datum").unwrap();

        // Populate resource slots 0 and 1 (`[0xc000000]`, `[0xc000001]`) and a
        // live icon at `ObjId(1)` (`[0x28000001]`) to verify zero collisions.
        let r0 = vm.resource_ref_string(&ResourceName::from("slot0.dmi"));
        let r1 = vm.resource_ref_string(&ResourceName::from("slot1.dmi"));
        assert_eq!(r0, "[0xc000000]");
        assert_eq!(r1, "[0xc000001]");
        assert_eq!(parse_ref(&r1), None);

        for (id, expected) in cases {
            if vm.obj(id).is_none() {
                let fresh = vm.instantiate(datum_ty).unwrap();
                if fresh != id {
                    vm.test_relocate_obj(fresh, id);
                }
            }
            let encoded = ref_string(id);
            assert_eq!(encoded, expected, "ref_string({id:?})");
            assert_eq!(vm.value_ref_string(&Value::Ref(id)), expected);
            assert_eq!(parse_ref(&encoded), Some(id), "parse_ref({encoded})");
            assert!(
                matches!(vm.locate_ref(&encoded), Some(Value::Ref(found)) if found == id),
                "locate_ref({encoded}) should resolve to Ref({id:?})"
            );
            assert!(
                matches!(vm.vm_locate(&Value::str(&encoded), None), Value::Ref(found) if found == id),
                "vm_locate({encoded}) should resolve to Ref({id:?})"
            );
        }

        // Uppercase extended hex prefix and digits are also accepted.
        assert_eq!(parse_ref("[0xD0993CC2E]"), Some(ObjId(0x0993_cc2e)));
        assert!(matches!(
            vm.locate_ref("[0xD0993CC2E]"),
            Some(Value::Ref(ObjId(0x0993_cc2e)))
        ));

        // Confirm `[0xc000001]` still resolves to the resource while
        // `ObjId(0x0c00_0001)` resolves to the object via `[0xd0c000001]`.
        assert!(matches!(
            vm.locate_ref(&r1),
            Some(Value::Resource(res)) if res.as_ref() == "slot1.dmi"
        ));
        assert!(matches!(
            vm.locate_ref("[0xd0c000001]"),
            Some(Value::Ref(ObjId(0x0c00_0001)))
        ));

        // Confirm `[0x28000001]` resolves to `Icon(ObjId(1))` while
        // `ObjId(0x2800_0001)` resolves to `Ref(ObjId(0x2800_0001))`.
        assert!(matches!(
            vm.locate_ref("[0x28000001]"),
            Some(Value::Icon(ObjId(1)))
        ));
        assert!(matches!(
            vm.locate_ref("[0xd28000001]"),
            Some(Value::Ref(ObjId(0x2800_0001)))
        ));

        // Reject invalid, null, tombstone, below-limit extended, legacy-overflow,
        // and non-object refs (including TGStation's `[0xe000001]`).
        for bad in [
            REF_NULL,
            "[0x00000000]",
            "[0x08000000]",
            "[0x0993cc2e]",
            "[0xd00000001]",
            "[0xd07ffffff]",
            "[0xdffffffff]",
            "[0xDFFFFFFFF]",
            "[0xd8000000]",
            "[0xd+8000000]",
            "[0x+1]",
            "[0xe000001]",
            "[0x28000001]",
            "[0x2808000000]",
            "[0x3e000000]",
        ] {
            assert_eq!(parse_ref(bad), None, "parse_ref must reject {bad}");
        }
        assert!(vm.locate_ref("[0xe000001]").is_none());
        assert!(vm.locate_ref("[0x08000000]").is_none());
        assert!(vm.locate_ref("[0x0993cc2e]").is_none());
        assert!(vm.locate_ref("[0xd00000001]").is_none());
        assert!(vm.locate_ref("[0xdffffffff]").is_none());
    }

    #[test]
    fn icon_ref_round_trip_and_non_collision_across_all_ref_namespaces() {
        let mut vm = test_vm();
        let datum_ty = vm.find_type("/datum").unwrap();

        let icon_cases = [
            (ObjId(1), "[0x28000001]"),
            (ObjId(0x07ff_ffff), "[0x2fffffff]"),
            (ObjId(0x0800_0000), "[0x2808000000]"),
            (ObjId(0x0993_cc2e), "[0x280993cc2e]"),
            (ObjId(0x0c00_0001), "[0x280c000001]"),
            (ObjId(0x2800_0001), "[0x2828000001]"),
            (ObjId(0x7fff_fffe), "[0x287ffffffe]"),
            (ObjId(u32::MAX - 1), "[0x28fffffffe]"),
        ];

        for (id, expected) in icon_cases {
            if vm.obj(id).is_none() {
                let fresh = vm.instantiate(datum_ty).unwrap();
                if fresh != id {
                    vm.test_relocate_obj(fresh, id);
                }
            }
            let encoded = icon_ref_string(id);
            assert_eq!(encoded, expected, "icon_ref_string({id:?})");
            assert_eq!(vm.value_ref_string(&Value::Icon(id)), expected);
            assert_eq!(parse_ref(&encoded), None, "icon ref must not parse as obj ref: {encoded}");
            assert!(
                matches!(vm.locate_ref(&encoded), Some(Value::Icon(found)) if found == id),
                "locate_ref({encoded}) should resolve to Icon({id:?})"
            );
        }

        // Uppercase extended icon hex resolves cleanly.
        assert!(matches!(
            vm.locate_ref("[0x280993CC2E]"),
            Some(Value::Icon(ObjId(0x0993_cc2e)))
        ));

        // Reject below-limit and tombstone extended icon refs.
        assert!(vm.locate_ref("[0x2800000001]").is_none());
        assert!(vm.locate_ref("[0x2807ffffff]").is_none());
        assert!(vm.locate_ref("[0x28ffffffff]").is_none());
        assert!(vm.locate_ref("[0x28+8000000]").is_none());

        // Verify zero collisions with num_ref_string, text_ref_string,
        // list_ref_string, and EmptyListInitializer.
        let num_ref = num_ref_string(1.5);
        assert!(num_ref.starts_with("[0x6a"));
        assert_eq!(parse_ref(&num_ref), None);
        assert!(vm.locate_ref(&num_ref).is_none());

        let txt_ref = text_ref_string("hello world");
        assert!(txt_ref.starts_with("[0x6"));
        assert_eq!(parse_ref(&txt_ref), None);
        assert!(matches!(
            vm.locate_ref(&txt_ref),
            Some(Value::Text(t)) if t.as_str() == "hello world"
        ));
        assert_eq!(vm.value_ref_string(&Value::str("hello world")), txt_ref);
        let empty_ref = vm.value_ref_string(&Value::str(""));
        assert!(matches!(
            vm.locate_ref(&empty_ref),
            Some(Value::Text(t)) if t.as_str().is_empty()
        ));

        let list = Value::list(vec![Value::Num(42.0)]);
        let Value::List(list_rc) = &list else { unreachable!() };
        let list_ref = vm.list_ref_string(list_rc);
        assert_eq!((&list_ref[..4], list_ref.len()), ("[0xf", 11));
        assert_eq!(vm.list_ref_string(list_rc), list_ref);
        let gone = vm.value_ref_string(&Value::list(vec![]));
        assert_ne!(gone, list_ref);
        assert!(vm.locate_ref(&gone).is_none());
        assert!(matches!(
            vm.locate_ref(&list_ref),
            Some(Value::List(found)) if Rc::ptr_eq(&found, list_rc)
        ));

        let init_ref = vm.value_ref_string(&Value::EmptyListInitializer(
            crate::value::EmptyListInitializer::Literal,
        ));
        assert!(init_ref.starts_with("[0x3e00000"));
        assert_eq!(parse_ref(&init_ref), None);
        assert!(vm.locate_ref(&init_ref).is_none());
    }

    #[test]
    fn filter_ref_round_trip_and_validation() {
        let mut vm = test_vm();
        let datum_ty = vm.find_type("/datum").unwrap();
        let filter_ty = vm.find_type("/dm_filter").unwrap();

        let datum_id = vm.instantiate(datum_ty).unwrap();
        let filter_id = vm.instantiate(filter_ty).unwrap();

        let filter_ref = vm.value_ref_string(&Value::Ref(filter_id));
        assert_eq!(filter_ref, format!("[0x53{:06x}]", filter_id.0));
        assert_eq!(vm.obj_ref_string(filter_id), filter_ref);
        assert_eq!(parse_ref(&filter_ref), None);
        assert!(matches!(
            vm.locate_ref(&filter_ref),
            Some(Value::Ref(found)) if found == filter_id
        ));

        // Non-filter ObjId must be rejected by `[0x53...]`.
        let fake_filter_ref = format!("[0x53{:06x}]", datum_id.0);
        assert!(vm.locate_ref(&fake_filter_ref).is_none());

        // Signed hex payload must be rejected even when a real filter lives at that ObjId.
        let signed_filter_ref = format!("[0x53+{:05x}]", filter_id.0);
        assert!(vm.locate_ref(&signed_filter_ref).is_none());
        assert!(vm.locate_ref("[0x53+00001]").is_none());

        // Verify `ref(filter)`, `"\ref[filter]"`, `locate(ref(filter))`, and
        // `locate("[0x53+00001]") == null` end-to-end in DM.
        let src = r#"
/world/New()
    var/F = filter(type="blur", size=1)
    var/r = ref(F)
    var/interp = "\ref[F]"
    var/signed = "\[0x53+[copytext(r, 7)]"
    world.log << "[r == interp] [locate(r) == F] [isnull(locate("\[0x53+00001]"))] [isnull(locate(signed))] [copytext(r, 1, 6)]"
"#;
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("filter_ref.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut dm_vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            dm_vm.vm_enabled = vm_enabled;
            dm_vm.log_sink = Some(Default::default());
            dm_vm.boot(&[]).unwrap();
            let log = dm_vm.log_sink.take().unwrap().into_inner();
            assert_eq!(log, ["1 1 1 1 [0x53"], "vm={vm_enabled}");
        }
    }

    #[test]
    fn list_ref_skips_gc_sweep_for_already_interned_list() {
        let vm = test_vm();
        let live = Value::list(vec![Value::Num(1.0)]);
        let Value::List(live_rc) = &live else { unreachable!() };
        let live_ref = vm.list_ref_string(live_rc);
        let dead_ref = vm.value_ref_string(&Value::list(vec![Value::Num(2.0)]));
        assert_eq!(vm.list_refs.borrow().len(), 2);

        // Repeated ref() on an already-interned list returns immediately without sweeping.
        vm.list_refs_gc_at.set(1);
        assert_eq!(vm.list_ref_string(live_rc), live_ref);
        assert_eq!(vm.list_refs.borrow().len(), 2);

        // Interning a brand-new list triggers the sweep and reclaims the dead entry.
        let fresh = Value::list(vec![Value::Num(3.0)]);
        let Value::List(fresh_rc) = &fresh else { unreachable!() };
        let fresh_ref = vm.list_ref_string(fresh_rc);
        assert_eq!(vm.list_refs.borrow().len(), 2);
        assert_eq!(vm.list_refs.borrow().numbers().len(), 2);
        assert!(vm.locate_ref(&dead_ref).is_none());
        assert!(matches!(
            vm.locate_ref(&live_ref),
            Some(Value::List(found)) if Rc::ptr_eq(&found, live_rc)
        ));
        assert!(matches!(
            vm.locate_ref(&fresh_ref),
            Some(Value::List(found)) if Rc::ptr_eq(&found, fresh_rc)
        ));
    }

    #[test]
    fn paged_obj_table_reclaims_empty_pages_and_preserves_monotonic_ids() {
        let mut vm = test_vm();
        let datum_ty = vm.find_type("/datum").unwrap();
        let start_len = vm.objs.len();
        let start_live = vm.objs.live_count();

        // Allocate across 3 full pages (> 8192 objects) to exercise page creation & reclamation.
        let mut ids = Vec::with_capacity(OBJ_PAGE_SIZE * 2 + 64);
        for _ in 0..(OBJ_PAGE_SIZE * 2 + 64) {
            ids.push(vm.instantiate(datum_ty).unwrap());
        }
        assert_eq!(vm.objs.len(), start_len + ids.len());
        assert_eq!(vm.objs.live_count(), start_live + ids.len());
        assert!(vm.objs.live_pages() >= 3);
        let peak_bytes = vm.objs.approx_slot_bytes();

        // Delete every object on the middle page (page 1) and verify that page is immediately freed.
        let page1_start = OBJ_PAGE_SIZE;
        let page1_end = OBJ_PAGE_SIZE * 2;
        for &id in &ids {
            if (page1_start..page1_end).contains(&(id.0 as usize)) {
                vm.delete(id).unwrap();
            }
        }
        assert!(
            vm.objs.approx_slot_bytes() <= peak_bytes - std::mem::size_of::<ObjPage>(),
            "emptied ObjPage should be immediately reclaimed"
        );
        // Deleting all allocated objects frees every newly created page while preserving monotonic len.
        for &id in &ids {
            if vm.obj(id).is_some() {
                vm.delete(id).unwrap();
            }
        }
        assert_eq!(vm.objs.live_count(), start_live);
        assert_eq!(vm.objs.len(), start_len + ids.len());
        assert_eq!(vm.objs.live_pages(), usize::from(start_live > 0));
        // Next allocation still uses a strictly monotonic ID.
        let next = vm.instantiate(datum_ty).unwrap();
        assert_eq!(next.0 as usize, start_len + ids.len());
        // Truncate removes tail allocations cleanly.
        let saved_len = vm.objs.len() - 1;
        assert_eq!(vm.objs.iter_range_live(saved_len).count(), 1);
        vm.objs.truncate(saved_len);
        assert_eq!(vm.objs.len(), saved_len);
        assert_eq!(vm.objs.live_count(), start_live);
        assert!(vm.objs.get(saved_len).is_none());
    }

    #[test]
    fn obj_table_datum_bitmap_tracks_iterable_datums_unmark_and_truncate() {
        assert_eq!(std::mem::size_of::<Obj>(), 80);
        assert_eq!(std::mem::size_of::<Value>(), 16);
        assert_eq!(std::mem::offset_of!(ObjPage, slots), 0);

        let mut vm = test_vm();
        let datum_ty = vm.find_type("/datum").unwrap();
        let obj_ty = vm.find_type("/obj").unwrap();
        let image_ty = vm.find_type("/image").unwrap();
        let filter_ty = vm.find_type("/dm_filter").unwrap();
        let callee_ty = vm.find_type("/callee").unwrap();

        let base_datums = vm.objs.datum_count();
        // Atoms and non-iterable datum types must not mark the datum bitmap.
        let atom = vm.instantiate(obj_ty).unwrap();
        let img = vm.instantiate(image_ty).unwrap();
        let flt = vm.instantiate(filter_ty).unwrap();
        let cal = vm.instantiate(callee_ty).unwrap();
        assert_eq!(vm.objs.datum_count(), base_datums);

        let d1 = vm.instantiate(datum_ty).unwrap();
        let d2 = vm.instantiate(datum_ty).unwrap();
        assert_eq!(vm.objs.datum_count(), base_datums + 2);
        assert_eq!(vm.objs.next_datum(d1.0 as usize).map(|(i, _)| i), Some(d1.0 as usize));

        // unmark_datum excludes a live datum cleanly and is idempotent.
        vm.objs.unmark_datum(d1);
        vm.objs.unmark_datum(d1);
        assert_eq!(vm.objs.datum_count(), base_datums + 1);
        assert_eq!(vm.objs.next_datum(d1.0 as usize).map(|(i, _)| i), Some(d2.0 as usize));

        // Deleting an unmarked datum and non-iterable types must not underflow datum_count.
        vm.delete(d1).unwrap();
        vm.delete(atom).unwrap();
        vm.delete(img).unwrap();
        vm.delete(flt).unwrap();
        vm.delete(cal).unwrap();
        assert_eq!(vm.objs.datum_count(), base_datums + 1);

        // Truncating across both partial and full pages clears bitmap marks and datum_count.
        let mark_len = vm.objs.len();
        for _ in 0..(OBJ_PAGE_SIZE + 16) {
            vm.instantiate(datum_ty).unwrap();
        }
        assert_eq!(vm.objs.datum_count(), base_datums + 1 + OBJ_PAGE_SIZE + 16);
        vm.objs.truncate(mark_len);
        assert_eq!(vm.objs.datum_count(), base_datums + 1);
        assert!(vm.objs.next_datum(mark_len).is_none());
        vm.delete(d2).unwrap();
        assert_eq!(vm.objs.datum_count(), base_datums);
    }

    #[test]
    fn new_list_multidim_oom_budget_and_byond_parity() {
        let mut vm = test_vm();
        vm.log_sink = Some(Default::default());
        let list_ty = vm.find_type("/list").unwrap();

        // Normal 2D list works.
        let ok = vm.new_value(list_ty, CallArgs::Pos(&[Value::Num(2.0), Value::Num(3.0)]), Value::Null, None).unwrap();
        let Value::List(outer) = ok else { panic!("expected list") };
        assert_eq!(outer.borrow().items.len(), 2);
        assert!(vm.log_sink.as_ref().unwrap().borrow().is_empty());

        // Zero outer dim skips inner OOM completely.
        let zero = vm.new_value(list_ty, CallArgs::Pos(&[Value::Num(0.0), Value::Num(f32::INFINITY)]), Value::Null, None).unwrap();
        let Value::List(zl) = zero else { panic!("expected empty list") };
        assert!(zl.borrow().items.is_empty());
        assert!(vm.log_sink.as_ref().unwrap().borrow().is_empty());

        // Multi-dim explosion (1000 x 1,000,000 = 1e9 elements) hits OOM cleanly and returns Null.
        let oom = vm.new_value(list_ty, CallArgs::Pos(&[Value::Num(1000.0), Value::Num(1_000_000.0)]), Value::Null, None).unwrap();
        assert!(matches!(oom, Value::Null));
        assert_eq!(vm.log_sink.as_ref().unwrap().borrow().as_slice(), &["BUG: Out of memory."]);

        // Single-dimension OOM inside outer list matches BYOND's list(null, null).
        let partial = vm.new_value(list_ty, CallArgs::Pos(&[Value::Num(2.0), Value::Num(f32::INFINITY)]), Value::Null, None).unwrap();
        let Value::List(pl) = partial else { panic!("expected list(null, null)") };
        assert_eq!(pl.borrow().items.len(), 2);
        assert!(pl.borrow().items.iter().all(|v| matches!(v, Value::Null)));
        // OOM message is still logged only once.
        assert_eq!(vm.log_sink.as_ref().unwrap().borrow().len(), 1);
    }
}
