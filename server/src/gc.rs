//! BYOND-style reference counting over dmrun's stable object IDs.
//!
//! Values hold IDs rather than Rust smart pointers to objects. A census counts
//! DM-owned storage, then direct-reference edits update the cached counts in
//! O(1). Expression-stack references (`roots.expression`) are tracked in a
//! segregated domain (`gc_expr_*`) so `refcount()` reads stored counts in O(1)
//! without scanning live expression lists. Collection includes edges from every
//! live object, not just reachable ones: BYOND deliberately preserves
//! self-references and cycles.

use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::fast::HashMap;
use crate::generator::Gen;
use crate::interp::{Frame, Kind, Place, PointerTarget, RtResult, Sym, Vm, sym, tflags};
use crate::value::{ListRef, ObjId, Value};

/// Per-tick GC time budget so mass-deletion storms spread cleanly across
/// ticks instead of causing >50ms frame spikes.
pub(crate) const GC_TICK_BUDGET: Duration = Duration::from_millis(8);
/// Minimum GC time floor per tick when tick slack is already exhausted so GC
/// never starves while avoiding piling 8ms onto an already-over-budget tick.
pub(crate) const GC_MIN_SLACK_BUDGET: Duration = Duration::from_millis(1);

#[derive(Copy, Clone, Eq, PartialEq)]
pub(crate) enum GcListMode {
    None,
    Stored,
    Expr,
}

#[derive(Default)]
pub(crate) struct RootStack {
    pub(crate) values: Vec<Value>,
    /// Evaluation-stack references: they keep values alive but refcount()
    /// excludes them, like the native call's own argument.
    pub(crate) expression: Vec<Value>,
    pub(crate) ids: Vec<ObjId>,
}

impl RootStack {
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.values.is_empty() && self.expression.is_empty() && self.ids.is_empty()
    }
}

/// Restores one task's temporary-root stack even if a native callback unwinds.
/// Other coroutines have independent stacks, so suspension does not violate
/// the LIFO invariant within the owning task.
pub(crate) struct TemporaryRoots {
    vm: *mut Vm,
    task: Option<u64>,
    values: usize,
    expression: usize,
    ids: usize,
}

impl TemporaryRoots {
    pub(crate) fn new(vm: &mut Vm) -> Self {
        let task = vm.gc_task();
        let (values, expression, ids) = vm.gc_root_lens(task);
        Self { vm, task, values, expression, ids }
    }
}

impl Drop for TemporaryRoots {
    fn drop(&mut self) {
        unsafe { &mut *self.vm }.gc_truncate_roots(self.task, self.values, self.expression, self.ids);
    }
}

/// Keeps the batch cache fast on success, but never leaves stale state after
/// an error or panic unwinds through a coroutine.
struct DeferredCensus {
    vm: *mut Vm,
    invalidate: bool,
}

impl DeferredCensus {
    fn new(vm: &mut Vm) -> Self {
        vm.gc_defer_census += 1;
        Self { vm, invalidate: true }
    }
}

impl Drop for DeferredCensus {
    fn drop(&mut self) {
        unsafe {
            let vm = &mut *self.vm;
            vm.gc_defer_census = vm.gc_defer_census.saturating_sub(1);
            if self.invalidate || (vm.gc_defer_census == 0 && vm.gc_deferred_invalidate) {
                vm.gc_deferred_invalidate = false;
                vm.gc_counts = None;
                vm.gc_expr_counts = None;
            }
        }
    }
}

/// Keep the large stored-list index read-only during expression evaluation.
/// The small expression pointer table also holds list aliases, distinguished
/// from aligned PointerTarget addresses by their low bit.
pub(crate) type ListCounts = usize;

#[inline]
fn list_key(list: &ListRef, expression: bool) -> usize {
    Rc::as_ptr(list) as usize | expression as usize
}

/// Live list counters for GC verification and metrics. Per-list reference
/// counts live inline on `ListCell` to avoid hash-table lookups on the hot path.
#[derive(Default)]
pub(crate) struct StoredLists {
    pub(crate) live: usize,
    pub(crate) expr_live: usize,
}

impl StoredLists {
    pub(crate) fn approx_heap_bytes(&self) -> usize {
        0
    }
}

/// Expression roots are usually a few live arguments, even in worlds with
/// millions of object IDs. Give their hot counters a directly indexed slot
/// and keep collisions in a sparse map. Both tables use the census's u32
/// saturation semantics.
pub(crate) struct ExpressionCounts {
    slots: Box<[(u32, u32)]>,
    overflow: HashMap<usize, u32>,
}

impl ExpressionCounts {
    const SLOTS: usize = 1024;

    fn from_census(counts: HashMap<usize, u32>) -> Self {
        let mut result = Self {
            slots: vec![(0, 0); Self::SLOTS].into_boxed_slice(),
            overflow: HashMap::default(),
        };
        for (id, count) in counts {
            let slot = &mut result.slots[id % Self::SLOTS];
            if slot.1 == 0 { *slot = (id as u32, count); }
            else { result.overflow.insert(id, count); }
        }
        result
    }

    #[inline]
    fn count(&self, id: ObjId) -> u32 {
        let slot = self.slots[id.0 as usize % Self::SLOTS];
        if slot.0 == id.0 {
            slot.1
        } else if self.overflow.is_empty() {
            0
        } else {
            self.overflow.get(&(id.0 as usize)).copied().unwrap_or(0)
        }
    }

    #[inline]
    fn retain(&mut self, id: ObjId) {
        let key = id.0 as usize;
        let slot = &mut self.slots[key % Self::SLOTS];
        if slot.0 == id.0 {
            slot.1 = slot.1.saturating_add(1);
        } else if slot.1 == 0 {
            let prev = if self.overflow.is_empty() {
                0
            } else {
                self.overflow.remove(&key).unwrap_or(0)
            };
            *slot = (id.0, prev.saturating_add(1));
        } else {
            let count = self.overflow.entry(key).or_default();
            *count = count.saturating_add(1);
        }
    }

    /// True when the object might have lost its last expression reference.
    #[inline]
    fn release(&mut self, id: ObjId) -> bool {
        let key = id.0 as usize;
        let slot = &mut self.slots[key % Self::SLOTS];
        if slot.0 == id.0 {
            slot.1 = slot.1.saturating_sub(1);
            return slot.1 == 0;
        }
        if self.overflow.is_empty() {
            return true;
        }
        if let std::collections::hash_map::Entry::Occupied(mut entry) = self.overflow.entry(key) {
            if *entry.get() > 1 {
                *entry.get_mut() -= 1;
                return false;
            }
            entry.remove();
        }
        true
    }

    pub(crate) fn approx_heap_bytes(&self) -> usize {
        std::mem::size_of_val(&*self.slots)
            + self.overflow.capacity() * (std::mem::size_of::<(usize, u32)>() + 1)
    }

    fn snapshot(&self) -> HashMap<usize, u32> {
        let mut map = self.overflow.clone();
        map.extend(self.slots.iter().filter(|(_, n)| *n != 0).map(|&(id, n)| (id as usize, n)));
        map
    }
}

/// Most temporary list aliases refer to a small set of arguments. Keep the
/// address and its exact count together and spill collisions to the map.
pub(crate) struct TemporaryAliases {
    slots: Box<[(usize, usize)]>,
    spill: HashMap<usize, usize>,
}

impl Default for TemporaryAliases {
    fn default() -> Self { Self { slots: vec![(0, 0); 1024].into_boxed_slice(), spill: HashMap::default() } }
}

impl TemporaryAliases {
    #[inline]
    fn index(&self, address: usize) -> usize {
        ((address >> 5) ^ (address >> 15)) & (self.slots.len() - 1)
    }

    #[inline]
    fn contains(&self, address: usize) -> bool {
        let (key, n) = self.slots[self.index(address)];
        if key == address {
            n != 0
        } else if self.spill.is_empty() {
            false
        } else {
            self.spill.contains_key(&address)
        }
    }

    #[inline]
    fn retain(&mut self, address: usize) -> bool {
        let index = self.index(address);
        let slot = &mut self.slots[index];
        if slot.0 != address && slot.1 == 0 {
            let prev = if self.spill.is_empty() {
                0
            } else {
                self.spill.remove(&address).unwrap_or(0)
            };
            *slot = (address, prev);
        }
        let count = if slot.0 == address { &mut slot.1 } else { self.spill.entry(address).or_default() };
        *count += 1;
        *count == 1
    }

    #[inline]
    fn release(&mut self, address: usize) -> bool {
        let index = self.index(address);
        let slot = &mut self.slots[index];
        if slot.0 == address {
            if slot.1 == 0 { return false; }
            slot.1 -= 1;
            return slot.1 == 0;
        }
        if self.spill.is_empty() {
            return false;
        }
        let std::collections::hash_map::Entry::Occupied(mut e) = self.spill.entry(address) else { return false };
        *e.get_mut() -= 1;
        if *e.get() != 0 { return false; }
        e.remove();
        true
    }

    fn from_census(counts: HashMap<usize, usize>) -> Self {
        Self { spill: counts, ..Self::default() }
    }

    fn snapshot(&self) -> HashMap<usize, usize> {
        let mut counts = self.spill.clone();
        counts.extend(self.slots.iter().filter(|(_, n)| *n != 0).copied());
        counts
    }

    pub(crate) fn approx_heap_bytes(&self) -> usize {
        std::mem::size_of_val(&*self.slots) + self.spill.capacity() * (2 * std::mem::size_of::<usize>() + 1)
    }
}

const STORED_PAGE_SHIFT: u32 = 12;
const STORED_PAGE_LEN: usize = 1 << STORED_PAGE_SHIFT; // 4096
const STORED_PAGE_MASK: usize = STORED_PAGE_LEN - 1;
/// Direct-indexed low pages cover IDs `0..268_435_456` (`0x1000_0000`),
/// well past `0x0800_0000`, with at most 512 KiB of directory pointers.
/// Any higher `ObjId` (up to `u32::MAX`) spills into `high_pages`.
const STORED_LOW_PAGE_LIMIT: usize = 65_536;

struct CountPage {
    live: u16,
    slots: [u32; STORED_PAGE_LEN],
}

impl CountPage {
    #[inline]
    fn new_boxed() -> Box<Self> {
        // Heap-allocate directly so creating a 16 KiB page never touches
        // the coroutine stack frame.
        let layout = std::alloc::Layout::new::<Self>();
        // SAFETY: `CountPage` contains only plain integer fields (`u16` and `[u32; 4096]`),
        // for which an all-zero bit pattern is valid.
        let ptr = unsafe { std::alloc::alloc_zeroed(layout) as *mut Self };
        if ptr.is_null() {
            std::alloc::handle_alloc_error(layout);
        }
        unsafe { Box::from_raw(ptr) }
    }
}

/// Sparse, cache-friendly paged reference counts for DM-owned storage.
///
/// Direct-indexes `low_pages` (`page = id >> 12`, `slot = id & 4095`) for all
/// realistic `ObjId`s up to 268M (`0x1000_0000`) with zero hashing during
/// `Census::new`, `gc_retain`, and `gc_release`, and spills higher IDs up to
/// `u32::MAX` into `high_pages`. Empty pages are freed as soon as their last
/// live slot drops to zero so memory scales with live pages rather than
/// monotonically growing `vm.objs.len()`.
#[derive(Default)]
pub(crate) struct StoredObjCounts {
    low_pages: Vec<Option<Box<CountPage>>>,
    high_pages: HashMap<u32, Box<CountPage>>,
    live_pages: usize,
}

impl StoredObjCounts {
    fn with_page_capacity(page_cap: usize) -> Self {
        Self {
            low_pages: Vec::with_capacity(page_cap.min(STORED_LOW_PAGE_LIMIT)),
            high_pages: HashMap::default(),
            live_pages: 0,
        }
    }

    #[inline]
    pub(crate) fn count(&self, id: ObjId) -> u32 {
        let page = (id.0 >> STORED_PAGE_SHIFT) as usize;
        let slot = (id.0 as usize) & STORED_PAGE_MASK;
        if page < STORED_LOW_PAGE_LIMIT {
            self.low_pages
                .get(page)
                .and_then(|p| p.as_deref())
                .map_or(0, |p| p.slots[slot])
        } else {
            self.high_pages
                .get(&(page as u32))
                .map_or(0, |p| p.slots[slot])
        }
    }

    #[inline]
    pub(crate) fn retain(&mut self, id: ObjId) {
        let page = (id.0 >> STORED_PAGE_SHIFT) as usize;
        let slot = (id.0 as usize) & STORED_PAGE_MASK;
        let p: &mut CountPage = if page < STORED_LOW_PAGE_LIMIT {
            if page >= self.low_pages.len() {
                self.low_pages.resize_with(page + 1, || None);
            }
            let entry = &mut self.low_pages[page];
            if entry.is_none() {
                *entry = Some(CountPage::new_boxed());
                self.live_pages += 1;
            }
            entry.as_deref_mut().unwrap()
        } else {
            self.high_pages.entry(page as u32).or_insert_with(|| {
                self.live_pages += 1;
                CountPage::new_boxed()
            })
        };
        let c = &mut p.slots[slot];
        if *c == 0 {
            p.live += 1;
        }
        *c = c.saturating_add(1);
    }

    /// Returns true when the object's stored reference count dropped to zero
    /// (or was already zero), so the caller should queue it as a GC candidate.
    #[inline]
    pub(crate) fn release(&mut self, id: ObjId) -> bool {
        let page = (id.0 >> STORED_PAGE_SHIFT) as usize;
        let slot = (id.0 as usize) & STORED_PAGE_MASK;
        if page < STORED_LOW_PAGE_LIMIT {
            let Some(entry) = self.low_pages.get_mut(page) else {
                return true;
            };
            let Some(p) = entry.as_deref_mut() else {
                return true;
            };
            let c = &mut p.slots[slot];
            if *c > 1 {
                *c -= 1;
                return false;
            }
            if *c == 1 {
                *c = 0;
                p.live -= 1;
                if p.live == 0 {
                    *entry = None;
                    self.live_pages -= 1;
                    if page + 1 == self.low_pages.len() {
                        while self.low_pages.last().is_some_and(Option::is_none) {
                            self.low_pages.pop();
                        }
                    }
                }
            }
            true
        } else {
            use std::collections::hash_map::Entry;
            if let Entry::Occupied(mut entry) = self.high_pages.entry(page as u32) {
                let p = entry.get_mut();
                let c = &mut p.slots[slot];
                if *c > 1 {
                    *c -= 1;
                    return false;
                }
                if *c == 1 {
                    *c = 0;
                    p.live -= 1;
                    if p.live == 0 {
                        entry.remove();
                        self.live_pages -= 1;
                    }
                }
            }
            true
        }
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.live_pages == 0
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub(crate) fn clear(&mut self) {
        self.low_pages.clear();
        self.high_pages.clear();
        self.live_pages = 0;
    }

    fn for_each_nonzero(&self, mut f: impl FnMut(ObjId, u32) -> bool) {
        for (page, slot_opt) in self.low_pages.iter().enumerate() {
            let Some(p) = slot_opt.as_deref() else { continue };
            let base = (page as u32) << STORED_PAGE_SHIFT;
            for (slot, &count) in p.slots.iter().enumerate() {
                if count != 0 && !f(ObjId(base | slot as u32), count) {
                    return;
                }
            }
        }
        for (&page, p) in &self.high_pages {
            let base = page << STORED_PAGE_SHIFT;
            for (slot, &count) in p.slots.iter().enumerate() {
                if count != 0 && !f(ObjId(base | slot as u32), count) {
                    return;
                }
            }
        }
    }

    pub(crate) fn approx_heap_bytes(&self) -> usize {
        self.low_pages.capacity() * std::mem::size_of::<Option<Box<CountPage>>>()
            + self.high_pages.capacity() * (std::mem::size_of::<(u32, Box<CountPage>)>() + 1)
            + self.live_pages * std::mem::size_of::<CountPage>()
    }
}

struct Census {
    counts: StoredObjCounts,
    expr_counts: HashMap<usize, u32>,
    list_refs: HashMap<usize, ListCounts>,
    list_cells: HashMap<usize, ListRef>,
    pointer_refs: HashMap<usize, usize>,
    expr_pointer_refs: HashMap<usize, usize>,
}

// Only an assignment into an existing list can close a cycle of lists.
// Test surviving, externally unreachable candidates during a full census.
// Ordinary reference updates do not walk the graph.
fn contains_list_cycle_through(start: &ListRef) -> bool {
    let mut seen = crate::fast::HashSet::default();
    let mut pending = vec![start.clone()];
    while let Some(list) = pending.pop() {
        if !seen.insert(list_key(&list, false)) { continue; }
        let Ok(items) = list.try_borrow() else { continue };
        if items.args_of().is_some() || items.contents_of().is_some()
            || items.vis_contents_of().is_some() || items.vis_locs_of().is_some() { continue; }
        for value in items.items.iter().chain(items.assoc.stored_pairs().map(|(_, v)| v)) {
            if let Value::List(child) = value {
                if Rc::ptr_eq(child, start) { return true; }
                pending.push(child.clone());
            }
        }
    }
    false
}

impl Census {
    #[inline]
    fn add(&mut self, id: ObjId) {
        self.counts.retain(id);
    }

    #[inline]
    fn add_expr(&mut self, id: ObjId) {
        let count = self.expr_counts.entry(id.0 as usize).or_default();
        *count = count.saturating_add(1);
    }

    #[inline]
    fn value(&mut self, vm: &Vm, value: &Value) {
        match value {
            Value::Ref(id) | Value::Icon(id) => self.add(*id),
            Value::List(list) => self.list_value(vm, list),
            Value::Pointer(pointer) => self.pointer_value(vm, pointer),
            _ => {}
        }
    }

    #[inline]
    fn expr_value(&mut self, value: &Value) {
        match value {
            Value::Ref(id) | Value::Icon(id) => self.add_expr(*id),
            Value::List(list) => self.expr_list_value(list),
            Value::Pointer(pointer) => self.expr_pointer_value(pointer),
            _ => {}
        }
    }

    fn pointer_value(&mut self, vm: &Vm, pointer: &Rc<PointerTarget>) {
        let ptr = Rc::as_ptr(pointer) as usize;
        let refs = self.pointer_refs.entry(ptr).or_default();
        *refs += 1;
        if *refs == 1 {
            self.place(vm, &pointer.place);
        }
    }

    fn expr_pointer_value(&mut self, pointer: &Rc<PointerTarget>) {
        let ptr = Rc::as_ptr(pointer) as usize;
        let refs = self.expr_pointer_refs.entry(ptr).or_default();
        *refs += 1;
        if *refs == 1 && !self.pointer_refs.contains_key(&ptr) {
            self.expr_place(&pointer.place);
        }
    }

    fn list_value(&mut self, vm: &Vm, list: &ListRef) {
        let ptr = list_key(list, false);
        if let Ok(borrowed) = list.try_borrow() {
            // A proc's `args` view borrows the frame's argument storage;
            // its items are not list-owned references (refcount(args)
            // stays 0, and storing the list must not keep arguments alive).
            if borrowed.args_of().is_some() {
                return;
            }
            if let Some(owner) = borrowed.contents_of().or_else(|| borrowed.vis_contents_of()).or_else(|| borrowed.vis_locs_of()) {
                self.add(owner);
                return;
            }
            let refs = self.list_refs.entry(ptr).or_default();
            *refs += 1;
            if *refs != 1 {
                return;
            }
            self.list_cells.entry(ptr).or_insert_with(|| list.clone());
            for item in &borrowed.items {
                self.value(vm, item);
            }
            // Association keys duplicate items; only their values are
            // additional references.
            for value in borrowed.assoc.values() {
                self.value(vm, value);
            }
        } else {
            self.list_cells.entry(ptr).or_insert_with(|| list.clone());
            *self.list_refs.entry(ptr).or_default() += 1;
        }
    }

    fn expr_list_value(&mut self, list: &ListRef) {
        let ptr = list_key(list, true);
        let base_ptr = list_key(list, false);
        if let Ok(borrowed) = list.try_borrow() {
            if borrowed.args_of().is_some() {
                return;
            }
            if let Some(owner) = borrowed.contents_of().or_else(|| borrowed.vis_contents_of()).or_else(|| borrowed.vis_locs_of()) {
                self.add_expr(owner);
                return;
            }
            let refs = self.expr_pointer_refs.entry(ptr).or_default();
            *refs += 1;
            self.list_cells.entry(base_ptr).or_insert_with(|| list.clone());
            if *refs != 1 || self.list_refs.contains_key(&base_ptr) {
                return;
            }
            for item in &borrowed.items {
                self.expr_value(item);
            }
            for value in borrowed.assoc.values() {
                self.expr_value(value);
            }
        } else {
            self.list_cells.entry(base_ptr).or_insert_with(|| list.clone());
            *self.expr_pointer_refs.entry(ptr).or_default() += 1;
        }
    }

    fn place(&mut self, vm: &Vm, place: &Place) {
        match place {
            Place::Var(target, _) => self.value(vm, target),
            Place::ListIdx(list, index) => {
                self.list_value(vm, list);
                self.value(vm, index);
            }
            Place::ListLen(list) => self.list_value(vm, list),
            Place::Deref(pointer) => self.pointer_value(vm, pointer),
            Place::OverloadIdx(target, index) => {
                self.value(vm, target);
                self.value(vm, index);
            }
            _ => {}
        }
    }

    fn expr_place(&mut self, place: &Place) {
        match place {
            Place::Var(target, _) => self.expr_value(target),
            Place::ListIdx(list, index) => {
                self.expr_list_value(list);
                self.expr_value(index);
            }
            Place::ListLen(list) => self.expr_list_value(list),
            Place::Deref(pointer) => self.expr_pointer_value(pointer),
            Place::OverloadIdx(target, index) => {
                self.expr_value(target);
                self.expr_value(index);
            }
            _ => {}
        }
    }

    fn frame(&mut self, vm: &Vm, frame: &Frame) {
        self.value(vm, &frame.src);
        self.value(vm, &frame.usr);
        if let Some(cold) = frame.cold() {
            for value in cold.locals.values() {
                self.value(vm, value);
            }
        }
        for value in &frame.slot_locals {
            self.value(vm, value);
        }
        for value in frame.args.iter().skip(frame.arg_params) {
            self.value(vm, value);
        }
        self.value(vm, &frame.dot);
        if let Some(cold) = frame.cold() {
            self.value(vm, &cold.last_animation);
        }
    }

    fn stored_roots(&mut self, vm: &Vm, roots: &RootStack) {
        for value in &roots.values {
            self.value(vm, value);
        }
        for id in &roots.ids {
            self.add(*id);
        }
    }

    fn expr_roots(&mut self, roots: &RootStack) {
        for value in &roots.expression {
            self.expr_value(value);
        }
    }

    fn generator(&mut self, vm: &Vm, generator: &Gen) {
        match generator {
            Gen::Base { a, b, .. } => {
                self.value(vm, a);
                self.value(vm, b);
            }
            Gen::Turn(inner, _) => self.generator(vm, inner),
            Gen::Op(inner, _, operand) => {
                self.generator(vm, inner);
                self.value(vm, operand);
            }
        }
    }

    fn scan_obj(&mut self, vm: &Vm, id: ObjId, object: &crate::interp::Obj) {
        for (name, value) in &object.vars.own {
            if !vm.gc_weak_var(object.ty, *name, value) {
                self.value(vm, value);
            }
        }
        if let Some(loc) = object.loc {
            self.add(loc);
        }
        if id != vm.world {
            for contents in object.contents.iter() {
                self.add(contents);
            }
        }
        if object.vars.get_sym(crate::interp::sym::TAG).is_some_and(|tag| matches!(tag, Value::Text(text) if !text.is_empty())) {
            self.add(id);
        }
        if object.kind == Kind::Mob && object.vars.get_sym(crate::interp::sym::KEY).is_some_and(|key| matches!(key, Value::Text(text) if !text.is_empty())) {
            self.add(id);
        }
    }

    fn new(vm: &Vm) -> Self {
        let census_start = crate::flight_recorder::enabled().then(Instant::now);
        let page_cap = (vm.objs.len().saturating_add(STORED_PAGE_MASK)) >> STORED_PAGE_SHIFT;
        let mut census = Self {
            counts: StoredObjCounts::with_page_capacity(page_cap),
            expr_counts: HashMap::default(),
            list_refs: HashMap::default(),
            list_cells: HashMap::default(),
            pointer_refs: HashMap::default(),
            expr_pointer_refs: HashMap::default(),
        };
        for value in vm.globals.values().chain(vm.proc_statics.values()).chain(vm.statics.values()) {
            census.value(vm, value);
        }
        census.stored_roots(vm, &vm.gc_roots);
        census.stored_roots(vm, &vm.active_roots);
        for roots in vm.gc_task_roots.values() {
            census.stored_roots(vm, roots);
        }
        for (_, value) in &vm.prefab_overrides {
            census.value(vm, value);
        }
        if let Some(id) = vm.last_obstacle {
            census.add(id);
        }
        for spawned in vm.spawns.iter().chain(&vm.same_tick_spawns) {
            census.frame(vm, &spawned.frame);
        }
        for live in &vm.frame_stack {
            // Registered frames remain at stable addresses until unregistered.
            census.frame(vm, unsafe { &*live.ptr });
        }
        for (a, b, c) in vm.mouse_down.values() {
            census.value(vm, a);
            census.value(vm, b);
            census.value(vm, c);
        }
        for value in vm.clients.values().filter_map(|c| c.native.as_ref()).flat_map(|n| n.answers.values()) {
            census.value(vm, value);
        }
        if let Some(dot) = &vm.suspend_dot {
            census.value(vm, dot);
        }
        vm.ext.byond_api.visit_roots(|v| census.value(vm, v));
        for walk in &vm.ext.walks {
            census.add(walk.mover);
            census.value(vm, &walk.target);
        }
        for generator in vm.ext.generators.values() {
            census.generator(vm, generator);
        }
        for value in vm.ext.sf.read_values() {
            census.value(vm, value);
        }
        for id in vm.ext.sf.written_ids() {
            census.add(*id);
        }

        // Include edges from every live object, including unreferenced ones.
        // Otherwise collecting a cycle would incorrectly use reachability
        // semantics rather than BYOND's reference-counting semantics.
        for (index, object) in vm.objs.iter_live() {
            census.scan_obj(vm, ObjId(index as u32), object);
        }
        #[cfg(test)]
        for (&id, object) in &vm.test_high_objs {
            census.scan_obj(vm, id, object);
        }

        // Unreachable list cycles keep their outgoing edges in BYOND, just
        // like cycles of datums. A weak entry is evidence of a possible cycle,
        // never a DM root. Subtract the traversal seed after counting its edges.
        for (&id, link) in &vm.gc_list_links {
            if census.list_refs.contains_key(&id) { continue; }
            if let Some(list) = link.upgrade().filter(contains_list_cycle_through) {
                census.list_value(vm, &list);
                *census.list_refs.get_mut(&id).unwrap() -= 1;
            }
        }

        // Scan evaluation-stack roots after stored roots so lists and pointers
        // already retained in DM storage do not duplicate child references into `expr_*`.
        for (&holder, vc) in &vm.vis_contents_lists {
            if vm.obj(holder).is_some() {
                for item in &vc.borrow().items {
                    if let Some(child) = item.as_ref() {
                        census.add(child);
                    }
                }
            }
        }
        census.expr_roots(&vm.gc_roots);
        census.expr_roots(&vm.active_roots);
        for roots in vm.gc_task_roots.values() {
            census.expr_roots(roots);
        }
        if let Some(start) = census_start {
            crate::flight_recorder::record_slow_span("gc.census_rebuild", start.elapsed());
        }
        census
    }
}

impl Vm {
    pub(crate) fn gc_eligible(&self, id: ObjId) -> bool {
        self.obj(id).is_some_and(|object| {
            !matches!(object.kind, Kind::Client | Kind::World | Kind::Area | Kind::Turf | Kind::Appearance)
        })
    }

    fn gc_collectable(&self, id: ObjId) -> bool {
        self.gc_eligible(id) && (self.gc_survivors.is_empty() || !self.gc_survivors.contains(&id))
    }

    #[inline]
    pub(crate) fn gc_task(&self) -> Option<u64> {
        self.yielders.last().map(|context| context.identity())
    }

    fn gc_task_key(&self) -> u64 {
        self.gc_task().unwrap_or(0)
    }

    #[inline]
    pub(crate) fn has_gc_pending(&self) -> bool {
        !self.gc_pending.is_empty() || !self.gc_heap.is_empty()
    }

    #[inline]
    pub(crate) fn gc_queue_candidate(&mut self, id: ObjId) {
        if !self.gc_collectable(id) {
            return;
        }
        if let (Some(counts), Some(expr)) = (&self.gc_counts, &self.gc_expr_counts) {
            if counts.count(id) != 0 || expr.count(id) != 0 {
                return;
            }
        }
        if self.tick_count != 0 && self.gc_exhausted_tick == self.tick_count {
            self.gc_heap.push(id);
        } else {
            self.gc_pending.push(id);
        }
    }

    #[inline]
    fn verify_gc_config(&self) -> (usize, bool, bool) {
        static VERIFY_GC: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        match self.gc_verify_override {
            Some((stride, fatal)) => (stride, fatal, true),
            None => {
                let stride = *VERIFY_GC.get_or_init(|| {
                    if crate::settings::env_var_os("DMRUN_VERIFY_GC").is_none() {
                        0
                    } else {
                        crate::settings::env_var("DMRUN_VERIFY_GC_STRIDE")
                            .ok()
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(1)
                            .max(1)
                    }
                });
                let fatal = stride > 0 && crate::settings::env_var_os("DMRUN_VERIFY_GC_FATAL").is_some();
                (stride, fatal, false)
            }
        }
    }

    #[inline(always)]
    pub(crate) fn gc_list_mode(&self, list: &ListRef) -> GcListMode {
        if list.gc_gen() != self.gc_list_gen {
            return GcListMode::None;
        }
        if list.gc_stored.get() != 0 {
            GcListMode::Stored
        } else if list.gc_expr.get() != 0 {
            GcListMode::Expr
        } else {
            GcListMode::None
        }
    }

    #[inline]
    pub(crate) fn gc_retain_in_mode(&mut self, parent: &ListRef, mode: GcListMode, value: &Value) {
        self.remember_list_link(parent, value);
        match mode {
            GcListMode::Stored => self.gc_retain(value),
            GcListMode::Expr => self.gc_retain_expr(value),
            GcListMode::None => {}
        }
    }

    #[inline]
    pub(crate) fn gc_release_in_mode(&mut self, mode: GcListMode, value: &Value) {
        match mode {
            GcListMode::Stored => self.gc_release(value),
            GcListMode::Expr => self.gc_release_expr(value),
            GcListMode::None => {}
        }
    }

    #[inline]
    fn gc_ensure_active(&mut self, task: u64) -> &mut RootStack {
        if self.active_root_task != Some(task) {
            if let Some(prev) = self.active_root_task.take() {
                let prev_roots = std::mem::take(&mut self.active_roots);
                if !prev_roots.is_empty() {
                    self.gc_task_roots.insert(prev, prev_roots);
                }
            }
            if let Some(next_roots) = self.gc_task_roots.remove(&task) {
                self.active_roots = next_roots;
            }
            self.active_root_task = Some(task);
        }
        &mut self.active_roots
    }

    #[inline]
    fn gc_root_stack(&mut self, task: Option<u64>) -> &mut RootStack {
        match task {
            Some(task) => self.gc_ensure_active(task),
            None => &mut self.gc_roots,
        }
    }

    #[inline]
    pub(crate) fn gc_current_root_lens(&self) -> (Option<u64>, (usize, usize, usize)) {
        let task = self.gc_task();
        (task, self.gc_root_lens(task))
    }

    #[inline]
    pub(crate) fn gc_root_lens(&self, task: Option<u64>) -> (usize, usize, usize) {
        match task {
            Some(task) if self.active_root_task == Some(task) => (
                self.active_roots.values.len(),
                self.active_roots.expression.len(),
                self.active_roots.ids.len(),
            ),
            Some(task) => self.gc_task_roots.get(&task).map_or((0, 0, 0), |roots| {
                (roots.values.len(), roots.expression.len(), roots.ids.len())
            }),
            None => (self.gc_roots.values.len(), self.gc_roots.expression.len(), self.gc_roots.ids.len()),
        }
    }

    pub(crate) fn gc_push_root(&mut self, value: Value) {
        self.gc_retain(&value);
        let task = self.gc_task();
        self.gc_root_stack(task).values.push(value);
    }

    pub(crate) fn gc_push_expression_root(&mut self, value: Value) {
        if !value.is_gc() { return; }
        self.gc_retain_expr(&value);
        let task = self.gc_task();
        self.gc_root_stack(task).expression.push(value);
    }

    pub(crate) fn gc_push_id_root(&mut self, id: ObjId) {
        self.gc_retain_id(id);
        let task = self.gc_task();
        self.gc_root_stack(task).ids.push(id);
    }

    #[inline]
    pub(crate) fn gc_truncate_roots(&mut self, task: Option<u64>, values: usize, expression: usize, ids: usize) {
        let (has_vals, has_expr, has_ids) = match task {
            Some(t) if self.active_root_task == Some(t) => (
                self.active_roots.values.len() > values,
                self.active_roots.expression.len() > expression,
                self.active_roots.ids.len() > ids,
            ),
            Some(t) => match self.gc_task_roots.get(&t) {
                Some(r) => (r.values.len() > values, r.expression.len() > expression, r.ids.len() > ids),
                None => return,
            },
            None => (
                self.gc_roots.values.len() > values,
                self.gc_roots.expression.len() > expression,
                self.gc_roots.ids.len() > ids,
            ),
        };
        if !has_vals && !has_expr && !has_ids {
            return;
        }
        if has_vals {
            loop {
                let value = {
                    let roots = self.gc_root_stack(task);
                    if roots.values.len() <= values { break }
                    roots.values.pop()
                };
                if let Some(value) = value {
                    self.gc_release(&value);
                }
            }
        }
        if has_expr {
            loop {
                let value = {
                    let roots = self.gc_root_stack(task);
                    if roots.expression.len() <= expression { break }
                    roots.expression.pop()
                };
                if let Some(value) = value {
                    self.gc_release_expr(&value);
                }
            }
        }
        if has_ids {
            loop {
                let id = {
                    let roots = self.gc_root_stack(task);
                    if roots.ids.len() <= ids { break }
                    roots.ids.pop()
                };
                if let Some(id) = id {
                    self.gc_release_id(id);
                }
            }
        }
    }

    pub(crate) fn gc_finish_task(&mut self, task: u64) {
        self.gc_truncate_roots(Some(task), 0, 0, 0);
        if self.active_root_task == Some(task) {
            self.active_root_task = None;
            self.active_roots.values.clear();
            self.active_roots.expression.clear();
            self.active_roots.ids.clear();
        }
        self.gc_task_roots.remove(&task);
        self.gc_collecting.remove(&task);
    }

    pub(crate) fn gc_invalidate(&mut self) {
        if self.gc_defer_census == 0 {
            self.gc_counts = None;
            self.gc_expr_counts = None;
        } else {
            self.gc_deferred_invalidate = true;
        }
    }

    #[inline]
    pub(crate) fn gc_retain_id(&mut self, id: ObjId) {
        if let Some(counts) = &mut self.gc_counts {
            counts.retain(id);
        }
    }

    #[inline]
    pub(crate) fn gc_release_id(&mut self, id: ObjId) {
        if self.gc_counts.as_mut().is_some_and(|counts| !counts.release(id)) {
            return;
        }
        self.gc_queue_candidate(id);
    }

    #[inline]
    fn gc_retain_id_expr(&mut self, id: ObjId) {
        if let Some(counts) = &mut self.gc_expr_counts { counts.retain(id); }
    }

    #[inline]
    fn gc_release_id_expr(&mut self, id: ObjId) {
        if self.gc_expr_counts.as_mut().is_some_and(|counts| !counts.release(id)) { return; }
        self.gc_queue_candidate(id);
    }

    /// Synchronize the implicit root held by keyed mobs while they still
    /// carry a non-empty `key`.
    pub(crate) fn gc_sync_mob_key(&mut self, id: ObjId, old_keyed: bool, new_keyed: bool) {
        if old_keyed != new_keyed && self.obj(id).is_some_and(|o| o.kind == Kind::Mob) {
            if new_keyed { self.gc_retain_id(id); } else { self.gc_release_id(id); }
        }
    }

    /// Insert `value` into `id.vars.own` while keeping the GC census in sync.
    pub(crate) fn gc_assign_own(&mut self, id: ObjId, name: &str, value: Value) {
        let sym = self.intern(name);
        self.gc_assign_own_sym(id, sym, value);
    }

    /// An image can follow an atom without keeping it alive.
    #[inline]
    pub(crate) fn gc_weak_var(&self, ty: dm::objtree::NodeIndex, name: Sym, value: &Value) -> bool {
        name == sym::LOC && matches!(value, Value::Ref(_)) && self.has_type_flag(ty, tflags::IMAGE)
    }

    pub(crate) fn gc_assign_own_sym(&mut self, id: ObjId, sym: Sym, value: Value) {
        let weak_location = sym == sym::LOC && self.obj(id).is_some_and(|o| self.has_type_flag(o.ty, tflags::IMAGE));
        if !(weak_location && matches!(value, Value::Ref(_))) {
            self.gc_retain(&value);
        }
        let is_light = crate::interp::VarStore::is_light_sym(sym);
        let (old, is_atom) = match self.obj_mut(id) {
            Some(o) => {
                let atom = o.kind.is_atom();
                (o.vars.insert_sym_inner(sym, value, !is_light), atom)
            }
            None => (None, false),
        };
        if is_light && is_atom {
            if let Some(pos) = self.coords(id) {
                self.grid.bump_chunk_light_rev(pos);
            }
        }
        if crate::interp::VarStore::is_visual_sym(sym) {
            self.mark_replay_dirty(id);
        }
        if let Some(old) = old.filter(|v| !(weak_location && matches!(v, Value::Ref(_)))) {
            self.gc_release(&old);
        }
    }

    pub(crate) fn gc_retain_generator(&mut self, generator: &Gen) {
        match generator {
            Gen::Base { a, b, .. } => {
                self.gc_retain(a);
                self.gc_retain(b);
            }
            Gen::Turn(inner, _) => self.gc_retain_generator(inner),
            Gen::Op(inner, _, operand) => {
                self.gc_retain_generator(inner);
                self.gc_retain(operand);
            }
        }
    }

    pub(crate) fn gc_release_generator(&mut self, generator: &Gen) {
        match generator {
            Gen::Base { a, b, .. } => {
                self.gc_release(a);
                self.gc_release(b);
            }
            Gen::Turn(inner, _) => self.gc_release_generator(inner),
            Gen::Op(inner, _, operand) => {
                self.gc_release_generator(inner);
                self.gc_release(operand);
            }
        }
    }

    /// Notify the reference-count cache that a value entered DM-owned storage.
    #[inline]
    pub(crate) fn gc_retain(&mut self, value: &Value) {
        match value {
            Value::Ref(id) | Value::Icon(id) => self.gc_retain_id(*id),
            Value::List(list) => self.gc_list_retain(list),
            Value::Pointer(pointer) => self.gc_pointer_retain(pointer),
            _ => {}
        }
    }

    /// Queue a value whose DM storage may have just released its references.
    #[inline]
    pub(crate) fn gc_release(&mut self, value: &Value) {
        match value {
            Value::Ref(id) | Value::Icon(id) => self.gc_release_id(*id),
            Value::List(list) => self.gc_list_release(list),
            Value::Pointer(pointer) => self.gc_pointer_release(pointer),
            _ => {}
        }
    }

    #[inline]
    fn gc_retain_expr(&mut self, value: &Value) {
        match value {
            Value::Ref(id) | Value::Icon(id) => self.gc_retain_id_expr(*id),
            Value::List(list) => self.gc_list_retain_expr(list),
            Value::Pointer(pointer) => self.gc_pointer_retain_expr(pointer),
            _ => {}
        }
    }

    #[inline]
    fn gc_release_expr(&mut self, value: &Value) {
        match value {
            Value::Ref(id) | Value::Icon(id) => self.gc_release_id_expr(*id),
            Value::List(list) => self.gc_list_release_expr(list),
            Value::Pointer(pointer) => self.gc_pointer_release_expr(pointer),
            _ => {}
        }
    }

    #[inline]
    fn gc_list_retain(&mut self, list: &ListRef) { self.gc_list_add_ref::<false>(list); }

    #[inline]
    fn gc_list_retain_expr(&mut self, list: &ListRef) { self.gc_list_add_ref::<true>(list); }

    #[inline]
    fn gc_list_release(&mut self, list: &ListRef) { self.gc_list_drop_ref::<false>(list); }

    #[inline]
    fn gc_list_release_expr(&mut self, list: &ListRef) { self.gc_list_drop_ref::<true>(list); }

    #[inline(always)]
    fn gc_list_increment<const EXPR: bool>(&mut self, list: &ListRef) -> bool {
        if list.gc_gen() != self.gc_list_gen {
            list.set_gc_gen(self.gc_list_gen);
            list.gc_stored.set(0);
            list.gc_expr.set(0);
        }
        if !EXPR {
            let prev = list.gc_stored.get();
            list.gc_stored.set(prev + 1);
            if prev == 0 {
                self.gc_lists.live += 1;
            }
            prev == 0
        } else {
            let prev = list.gc_expr.get();
            list.gc_expr.set(prev + 1);
            if prev == 0 {
                self.gc_lists.expr_live += 1;
            }
            prev == 0
        }
    }

    #[inline(always)]
    fn gc_list_decrement<const EXPR: bool>(&mut self, list: &ListRef) -> bool {
        if list.gc_gen() != self.gc_list_gen {
            return false;
        }
        if !EXPR {
            let prev = list.gc_stored.get();
            if prev == 0 {
                return false;
            }
            list.gc_stored.set(prev - 1);
            if prev == 1 {
                self.gc_lists.live -= 1;
            }
            prev == 1
        } else {
            let prev = list.gc_expr.get();
            if prev == 0 {
                return false;
            }
            list.gc_expr.set(prev - 1);
            if prev == 1 {
                self.gc_lists.expr_live -= 1;
            }
            prev == 1
        }
    }

    #[inline(always)]
    fn gc_list_other_domain<const EXPR: bool>(&self, list: &ListRef) -> bool {
        if list.gc_gen() != self.gc_list_gen {
            return false;
        }
        if EXPR {
            list.gc_stored.get() != 0
        } else {
            list.gc_expr.get() != 0
        }
    }

    // Compact membership values are numbers. Their object keys are already in items.
    fn gc_list_add_ref<const EXPR: bool>(&mut self, list: &ListRef) {
        let Ok(borrowed) = list.try_borrow() else {
            self.gc_list_increment::<EXPR>(list);
            self.gc_invalidate();
            return;
        };
        if borrowed.has_index_hooks() {
            if borrowed.args_of().is_some() { return; }
            if let Some(owner) = borrowed.contents_of().or_else(|| borrowed.vis_contents_of()).or_else(|| borrowed.vis_locs_of()) {
                if EXPR { self.gc_retain_id_expr(owner); } else { self.gc_retain_id(owner); }
                return;
            }
        }
        if !self.gc_list_increment::<EXPR>(list) || (borrowed.items.is_empty() && borrowed.assoc.is_empty()) { return; }
        let other_domain = self.gc_list_other_domain::<EXPR>(list);
        if !EXPR && other_domain {
            self.gc_move_list_children::<true>(&borrowed);
        } else if !EXPR || !other_domain {
            for v in borrowed.items.iter().chain(borrowed.assoc.stored_pairs().map(|(_, v)| v)) {
                if EXPR { self.gc_retain_expr(v); } else { self.gc_retain(v); }
            }
        }
    }

    fn gc_list_drop_ref<const EXPR: bool>(&mut self, list: &ListRef) {
        let borrowed = list.try_borrow();
        if let Ok(b) = &borrowed {
            if b.has_index_hooks() {
                if b.args_of().is_some() { return; }
                if let Some(owner) = b.contents_of().or_else(|| b.vis_contents_of()).or_else(|| b.vis_locs_of()) {
                    if EXPR { self.gc_release_id_expr(owner); } else { self.gc_release_id(owner); }
                    return;
                }
            }
        }
        if !self.gc_list_decrement::<EXPR>(list) {
            return;
        }
        let other_domain = self.gc_list_other_domain::<EXPR>(list);
        if EXPR && other_domain { return; }
        let Ok(borrowed) = borrowed else {
            self.gc_invalidate();
            return;
        };
        if !EXPR && other_domain {
            self.gc_move_list_children::<false>(&borrowed);
        } else {
            for v in borrowed.items.iter().chain(borrowed.assoc.stored_pairs().map(|(_, v)| v)) {
                if EXPR { self.gc_release_expr(v); } else { self.gc_release(v); }
            }
        }
    }

    /// Transfer direct object edges in one pass. Only compound edges need
    /// deferred releases: another alias in the list can reach the same cycle.
    fn gc_move_list_children<const TO_STORED: bool>(&mut self, list: &crate::value::DmList) {
        let children = || list.items.iter().chain(list.assoc.stored_pairs().map(|(_, v)| v));
        let mut nested = false;
        for v in children() {
            match v {
                Value::Ref(id) | Value::Icon(id) => {
                    if TO_STORED {
                        self.gc_retain_id(*id);
                        self.gc_release_id_expr(*id);
                    } else {
                        self.gc_retain_id_expr(*id);
                        self.gc_release_id(*id);
                    }
                }
                Value::List(_) | Value::Pointer(_) => {
                    nested = true;
                    if TO_STORED { self.gc_retain(v); } else { self.gc_retain_expr(v); }
                }
                _ => {}
            }
        }
        if nested {
            for v in children().filter(|v| matches!(v, Value::List(_) | Value::Pointer(_))) {
                if TO_STORED { self.gc_release_expr(v); } else { self.gc_release(v); }
            }
        }
    }

    fn gc_place_walk(&mut self, place: &Place, retain: bool, expr: bool) {
        let step = |vm: &mut Vm, value: &Value| match (retain, expr) {
            (true, false) => vm.gc_retain(value),
            (false, false) => vm.gc_release(value),
            (true, true) => vm.gc_retain_expr(value),
            (false, true) => vm.gc_release_expr(value),
        };
        let step_list = |vm: &mut Vm, list: &ListRef| match (retain, expr) {
            (true, false) => vm.gc_list_retain(list),
            (false, false) => vm.gc_list_release(list),
            (true, true) => vm.gc_list_retain_expr(list),
            (false, true) => vm.gc_list_release_expr(list),
        };
        let step_ptr = |vm: &mut Vm, pointer: &Rc<PointerTarget>| match (retain, expr) {
            (true, false) => vm.gc_pointer_retain(pointer),
            (false, false) => vm.gc_pointer_release(pointer),
            (true, true) => vm.gc_pointer_retain_expr(pointer),
            (false, true) => vm.gc_pointer_release_expr(pointer),
        };
        match place {
            Place::Var(target, _) => step(self, target),
            Place::ListIdx(list, index) => {
                step_list(self, list);
                step(self, index);
            }
            Place::ListLen(list) => step_list(self, list),
            Place::Deref(pointer) => step_ptr(self, pointer),
            Place::OverloadIdx(target, index) => {
                step(self, target);
                step(self, index);
            }
            _ => {}
        }
    }

    fn gc_pointer_retain(&mut self, pointer: &Rc<PointerTarget>) {
        let key = Rc::as_ptr(pointer) as usize;
        let count = self.gc_pointers.entry(key).or_default();
        *count += 1;
        if *count != 1 {
            return;
        }
        let promote_from_expr = self.gc_expr_pointers.contains(key);
        self.gc_place_walk(&pointer.place, true, false);
        if promote_from_expr {
            self.gc_place_walk(&pointer.place, false, true);
        }
    }

    fn gc_pointer_release(&mut self, pointer: &Rc<PointerTarget>) {
        let key = Rc::as_ptr(pointer) as usize;
        let Some(count) = self.gc_pointers.get_mut(&key) else {
            return;
        };
        if *count > 1 {
            *count -= 1;
            return;
        }
        self.gc_pointers.remove(&key);
        if self.gc_expr_pointers.contains(key) {
            self.gc_place_walk(&pointer.place, true, true);
        }
        self.gc_place_walk(&pointer.place, false, false);
    }

    fn gc_pointer_retain_expr(&mut self, pointer: &Rc<PointerTarget>) {
        let key = Rc::as_ptr(pointer) as usize;
        if !self.gc_expr_pointers.retain(key) || self.gc_pointers.contains_key(&key) {
            return;
        }
        self.gc_place_walk(&pointer.place, true, true);
    }

    fn gc_pointer_release_expr(&mut self, pointer: &Rc<PointerTarget>) {
        let key = Rc::as_ptr(pointer) as usize;
        if !self.gc_expr_pointers.release(key) { return; }
        if self.gc_pointers.contains_key(&key) {
            return;
        }
        self.gc_place_walk(&pointer.place, false, true);
    }

    #[inline]
    fn remember_list_link(&mut self, parent: &ListRef, value: &Value) {
        if !matches!(value, Value::List(_)) { return; }
        if self.gc_list_links.len() == self.gc_list_links.capacity() && !self.gc_list_links.contains_key(&list_key(parent, false)) {
            self.gc_list_links.retain(|_, weak| weak.strong_count() != 0);
        }
        self.gc_list_links.entry(list_key(parent, false)).or_insert_with(|| Rc::downgrade(parent));
    }

    pub(crate) fn gc_list_retain_item(&mut self, list: &ListRef, value: &Value) {
        if value.is_gc() {
            self.gc_retain_in_mode(list, self.gc_list_mode(list), value);
        }
    }

    pub(crate) fn gc_list_release_item(&mut self, list: &ListRef, value: &Value) {
        if value.is_gc() { self.gc_release_in_mode(self.gc_list_mode(list), value); }
    }

    /// Append `value` to `target`, retaining all newly stored items/assoc
    /// values before releasing any overwritten assoc entries.
    pub(crate) fn gc_list_add_all(&mut self, target: &ListRef, value: &Value) {
        let is_alist = target.borrow().alist;
        if !matches!(value, Value::List(_)) {
            self.gc_list_retain_item(target, value);
            target.borrow_mut().add_all(value);
            if is_alist && matches!(value, Value::Ref(_)) {
                self.register_alist_ref_key(target, value);
            }
            return;
        }
        let mode = self.gc_list_mode(target);
        let self_add = matches!(value, Value::List(src) if Rc::ptr_eq(target, src));
        let src_has_contents = matches!(value, Value::List(src) if src.borrow().contents_of().is_some());
        let snapshot = if self_add || src_has_contents {
            let copied = match value {
                Value::List(src) => self.copy_list_value(src),
                _ => unreachable!(),
            };
            Some(Value::List(crate::value::ListCell::new_rc(copied)))
        } else {
            None
        };
        let src = snapshot.as_ref().unwrap_or(value);
        let mut retained = Vec::new();
        let mut replaced = Vec::new();
        target.borrow_mut().add_all_gc(src, &mut retained, &mut replaced);
        for v in &retained {
            self.gc_retain_in_mode(target, mode, v);
            if is_alist && matches!(v, Value::Ref(_)) {
                self.register_alist_ref_key(target, v);
            }
        }
        for old in &replaced {
            self.gc_release_in_mode(mode, old);
        }
    }

    pub(crate) fn gc_retain_frame(&mut self, frame: &Frame) {
        self.gc_retain(&frame.src);
        self.gc_retain(&frame.usr);
        if let Some(cold) = frame.cold() {
            if !cold.locals.is_empty() {
                for value in cold.locals.values() {
                    self.gc_retain(value);
                }
            }
            self.gc_retain(&cold.last_animation);
        }
        for value in &frame.slot_locals {
            self.gc_retain(value);
        }
        if frame.arg_params < frame.args.len() {
            for value in &frame.args[frame.arg_params..] {
                self.gc_retain(value);
            }
        }
        self.gc_retain(&frame.dot);
    }

    fn gc_release_frame_values(&mut self, frame: &Frame) {
        self.gc_release(&frame.src);
        self.gc_release(&frame.usr);
        if let Some(cold) = frame.cold() {
            if !cold.locals.is_empty() {
                for value in cold.locals.values() {
                    self.gc_release(value);
                }
            }
            self.gc_release(&cold.last_animation);
        }
        for value in &frame.slot_locals {
            self.gc_release(value);
        }
        if frame.arg_params < frame.args.len() {
            for value in &frame.args[frame.arg_params..] {
                self.gc_release(value);
            }
        }
        self.gc_release(&frame.dot);
    }

    #[inline]
    pub(crate) fn gc_release_live_frame(&mut self, frame: *mut Frame) {
        // An args list outlives its proc only as an empty, unusable view
        // (BYOND keeps the identity; indexing it reports out of bounds).
        // The caller unregisters before dropping the frame. Queueing does
        // not run Del(), so the raw frame remains valid throughout.
        let frame_ref: &Frame = unsafe { &*frame };
        if frame_ref.args_used.get() {
            let list = frame_ref
                .args_backing()
                .cloned()
                .or_else(|| frame_ref.args_list.try_borrow().ok().and_then(|g| g.clone()));
            if let Some(list) = list {
                if let Ok(mut list) = list.try_borrow_mut() {
                    list.items.clear();
                    list.assoc.clear();
                }
            }
        }
        self.gc_release_frame_values(frame_ref);
    }

    pub(crate) fn gc_release_spawn(&mut self, frame: &Frame) {
        self.gc_release_frame_values(frame);
    }

    fn install_gc_census(&mut self, census: Census) {
        let next_gen = self.gc_list_gen.wrapping_add(1) & crate::value::ListCell::MAX_GC_GEN;
        self.gc_list_gen = if next_gen == 0 { 1 } else { next_gen };
        let mut live_stored = 0usize;
        let mut live_expr = 0usize;
        for (ptr, cell) in &census.list_cells {
            let stored = census.list_refs.get(ptr).copied().unwrap_or(0) as u32;
            let expr = census.expr_pointer_refs.get(&(ptr | 1)).copied().unwrap_or(0) as u32;
            cell.set_gc_gen(self.gc_list_gen);
            cell.gc_stored.set(stored);
            cell.gc_expr.set(expr);
            if stored != 0 {
                live_stored += 1;
            }
            if expr != 0 {
                live_expr += 1;
            }
        }
        self.gc_lists = StoredLists { live: live_stored, expr_live: live_expr };
        let ptr_only: HashMap<usize, usize> = census
            .expr_pointer_refs
            .into_iter()
            .filter(|(k, _)| (k & 1) == 0)
            .collect();
        self.gc_expr_pointers = TemporaryAliases::from_census(ptr_only);
        self.gc_pointers = census.pointer_refs;
        self.gc_counts = Some(census.counts);
        self.gc_expr_counts = Some(ExpressionCounts::from_census(census.expr_counts));
    }

    fn ensure_gc_census(&mut self) {
        if self.gc_counts.is_none() {
            let census = Census::new(self);
            self.install_gc_census(census);
        }
    }

    #[inline]
    fn gc_count(&mut self, id: ObjId) -> usize {
        self.ensure_gc_census();
        self.gc_counts.as_ref().unwrap().count(id) as usize
    }

    #[inline]
    fn gc_expr_count(&mut self, id: ObjId) -> usize {
        self.ensure_gc_census();
        self.gc_expr_counts.as_ref().unwrap().count(id) as usize
    }

    /// Exact stored-reference count in O(1); expression-stack temporaries live
    /// separately in `gc_expr_*`, matching refcount()'s documented exclusion.
    pub fn reference_count(&mut self, id: ObjId) -> usize {
        if !self.gc_eligible(id) {
            return 0;
        }
        self.gc_count(id)
    }

    fn verify_gc_snapshot(&mut self) {
        static LAST_CLEAN: std::sync::Mutex<(Option<String>, usize)> = std::sync::Mutex::new((None, 0));
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let (stride, fatal, per_vm) = self.verify_gc_config();
        if stride == 0 {
            return;
        }
        let seq = if per_vm {
            let s = self.gc_verify_seq;
            self.gc_verify_seq = s.wrapping_add(1);
            s
        } else {
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        };
        if seq % stride != 0 {
            return;
        }
        let Some(cached) = &self.gc_counts else {
            if self.has_gc_pending() && !per_vm {
                let stack: Vec<String> = self.call_stack.iter().rev().take(8).map(|(t, n)| format!("{}/{n}", self.type_path(*t).trim_end_matches('/'))).collect();
                let mut g = LAST_CLEAN.lock().unwrap();
                g.0 = Some(format!("(INIT) {} | pending={:?}", stack.join(" <- "), self.gc_pending.iter().map(|x| x.0).collect::<Vec<_>>()));
                g.1 = 0;
            }
            return;
        };
        let actual = Census::new(self);
        let mut diffs = 0usize;
        let mut stack_cache: Option<String> = None;
        fn format_stack<'a>(vm: &Vm, slot: &'a mut Option<String>) -> &'a str {
            slot.get_or_insert_with(|| {
                vm.call_stack
                    .iter()
                    .rev()
                    .take(8)
                    .map(|(t, n)| format!("{}/{n}", vm.type_path(*t).trim_end_matches('/')))
                    .collect::<Vec<_>>()
                    .join(" <- ")
            })
        }
        let check_counts = |vm: &Vm, label: &str, c: &StoredObjCounts, a: &StoredObjCounts, diffs: &mut usize, stack_cache: &mut Option<String>| {
            c.for_each_nonzero(|id, cv| {
                let av = a.count(id);
                if cv != av {
                    let stack_s = format_stack(vm, stack_cache);
                    let ty = vm.obj(id).map(|o| vm.type_path(o.ty).to_string()).unwrap_or_else(|| "<deleted>".into());
                    eprintln!("[gc-verify] {label} COUNT DRIFT id={} ({ty}): cached={cv} actual={av} | stack={stack_s}", id.0);
                    *diffs += 1;
                    if *diffs >= 5 { return false; }
                }
                true
            });
            if *diffs >= 5 {
                return;
            }
            a.for_each_nonzero(|id, av| {
                if c.count(id) == 0 {
                    let stack_s = format_stack(vm, stack_cache);
                    let ty = vm.obj(id).map(|o| vm.type_path(o.ty).to_string()).unwrap_or_else(|| "<deleted>".into());
                    eprintln!("[gc-verify] {label} COUNT DRIFT id={} ({ty}): cached=0 actual={av} | stack={stack_s}", id.0);
                    *diffs += 1;
                    if *diffs >= 5 { return false; }
                }
                true
            });
        };
        fn check_map<T: Copy + Default + PartialEq + std::fmt::Debug>(
            vm: &Vm,
            stack_cache: &mut Option<String>,
            label: &str,
            cached_map: &HashMap<usize, T>,
            actual_map: &HashMap<usize, T>,
            diffs: &mut usize,
        ) {
            for (ptr, &c) in cached_map {
                let a = actual_map.get(ptr).copied().unwrap_or_default();
                if c != a {
                    let stack_s = format_stack(vm, stack_cache);
                    eprintln!("[gc-verify] {label} DRIFT ptr=0x{ptr:x}: cached={c:?} actual={a:?} | stack={stack_s}");
                    *diffs += 1;
                    if *diffs >= 10 { break; }
                }
            }
            for (ptr, &a) in actual_map {
                if !cached_map.contains_key(ptr) {
                    let stack_s = format_stack(vm, stack_cache);
                    eprintln!("[gc-verify] MISSING {label} ptr=0x{ptr:x}: actual={a:?} | stack={stack_s}");
                    *diffs += 1;
                    if *diffs >= 10 { break; }
                }
            }
        }
        check_counts(self, "STORED", cached, &actual.counts, &mut diffs, &mut stack_cache);
        match &self.gc_expr_counts {
            Some(expr_cached) => check_map(self, &mut stack_cache, "EXPR", &expr_cached.snapshot(), &actual.expr_counts, &mut diffs),
            None => {
                let stack_s = format_stack(self, &mut stack_cache);
                eprintln!("[gc-verify] EXPR MISSING | stack={stack_s}");
                diffs += 1;
            }
        }
        check_map(self, &mut stack_cache, "PTR", &self.gc_pointers, &actual.pointer_refs, &mut diffs);
        let actual_expr_ptrs: HashMap<usize, usize> = actual
            .expr_pointer_refs
            .iter()
            .filter(|&(&k, _)| (k & 1) == 0)
            .map(|(&k, &v)| (k, v))
            .collect();
        check_map(self, &mut stack_cache, "EXPR_PTR", &self.gc_expr_pointers.snapshot(), &actual_expr_ptrs, &mut diffs);
        let mut actual_stored_live = 0usize;
        let mut actual_expr_live = 0usize;
        for (&ptr, cell) in &actual.list_cells {
            let (cs, ce) = if cell.gc_gen() == self.gc_list_gen {
                (cell.gc_stored.get() as usize, cell.gc_expr.get() as usize)
            } else {
                (0, 0)
            };
            let as_ = actual.list_refs.get(&ptr).copied().unwrap_or(0);
            let ae = actual.expr_pointer_refs.get(&(ptr | 1)).copied().unwrap_or(0);
            if as_ != 0 { actual_stored_live += 1; }
            if ae != 0 { actual_expr_live += 1; }
            if cs != as_ || ce != ae {
                let stack_s = format_stack(self, &mut stack_cache);
                eprintln!("[gc-verify] INLINE_LIST DRIFT ptr=0x{ptr:x}: cached=({cs},{ce}) actual=({as_},{ae}) | stack={stack_s}");
                diffs += 1;
                if diffs >= 10 { break; }
            }
        }
        if diffs == 0 && (self.gc_lists.live != actual_stored_live || self.gc_lists.expr_live != actual_expr_live) {
            let stack_s = format_stack(self, &mut stack_cache);
            eprintln!("[gc-verify] LIST_LIVE DRIFT: cached=({},{}) actual=({actual_stored_live},{actual_expr_live}) | stack={stack_s}",
                self.gc_lists.live, self.gc_lists.expr_live);
            diffs += 1;
        }
        if diffs > 0 {
            if fatal {
                let stack_s = format_stack(self, &mut stack_cache).to_owned();
                if !per_vm {
                    let prev = LAST_CLEAN.lock().unwrap().clone();
                    eprintln!("[gc-verify] prev_clean={:?} pending={:?}", prev, self.gc_pending.iter().map(|x| x.0).collect::<Vec<_>>());
                } else {
                    eprintln!("[gc-verify] prev_clean={:?} pending={:?}", self.gc_last_clean, self.gc_pending.iter().map(|x| x.0).collect::<Vec<_>>());
                }
                crate::exit_world(2, Some(format!("GC verification drift ({diffs} diffs) at {stack_s}")));
            }
            self.install_gc_census(actual);
        } else if !per_vm {
            let stack_s = format_stack(self, &mut stack_cache).to_owned();
            let mut g = LAST_CLEAN.lock().unwrap();
            g.0 = Some(stack_s);
            g.1 += 1;
        }
    }

    /// Collect candidates whose last reference was released. Del() can sleep:
    /// remaining candidates stay on `Vm::gc_heap` so other tasks continue normally.
    pub fn collect_garbage(&mut self) -> RtResult<()> {
        self.collect_garbage_inner(None)
    }

    /// Collect pending refcount-zero candidates up to `budget`, always making
    /// forward progress on at least one candidate before yielding remaining
    /// items on `Vm::gc_heap` to subsequent ticks.
    pub(crate) fn collect_garbage_budgeted(&mut self, budget: Duration) -> RtResult<()> {
        self.collect_garbage_inner(Some(budget))
    }

    /// Remaining tick-slack GC cap: at most [`GC_TICK_BUDGET`] (8ms) and capped
    /// to the time remaining before `map_reserve`, with a [`GC_MIN_SLACK_BUDGET`]
    /// (1ms) floor so GC never starves on heavily loaded ticks.
    #[inline]
    pub(crate) fn gc_tick_budget(&self) -> Duration {
        let tick_budget_secs = self.tick_lag() * 0.1 * self.fast_init_tick_budget_scale();
        let target_secs = (tick_budget_secs - self.map_reserve_secs()).max(0.0);
        let target = Duration::from_secs_f32(target_secs);
        let slack = target.saturating_sub(self.tick_start.elapsed());
        slack.clamp(GC_MIN_SLACK_BUDGET, GC_TICK_BUDGET)
    }

    /// True when GC candidates are queued and this tick still has GC budget left.
    #[inline(always)]
    pub(crate) fn has_runnable_gc(&self) -> bool {
        self.has_gc_pending()
            && (self.tick_count == 0 || self.gc_exhausted_tick != self.tick_count)
    }

    /// Tick-loop GC entry point: caps cumulative GC work within a single live
    /// tick (`tick_count > 0`) to remaining tick slack (bounded by
    /// `[GC_MIN_SLACK_BUDGET, GC_TICK_BUDGET]`) while keeping boot
    /// (`tick_count == 0`) and explicit `collect_garbage()` calls unbounded.
    #[inline(always)]
    pub(crate) fn collect_garbage_for_tick(&mut self) -> RtResult<()> {
        if !self.has_runnable_gc() {
            return Ok(());
        }
        self.collect_garbage_for_tick_slow()
    }

    #[cold]
    fn collect_garbage_for_tick_slow(&mut self) -> RtResult<()> {
        if self.tick_count == 0 {
            return self.collect_garbage();
        }
        let tick = self.tick_count;
        if self.gc_budget_tick != tick {
            self.gc_budget_tick = tick;
            self.gc_budget_spent = Duration::ZERO;
        }
        let cap = self.gc_tick_budget();
        let Some(remaining) = cap.checked_sub(self.gc_budget_spent).filter(|d| !d.is_zero()) else {
            self.gc_exhausted_tick = tick;
            if !self.gc_pending.is_empty() {
                self.gc_heap.extend(self.gc_pending.drain(..));
            }
            return Ok(());
        };
        let start = Instant::now();
        let res = self.collect_garbage_budgeted(remaining);
        // Del() may sleep across ticks; only charge elapsed time when still on
        // the same tick so sleeping time is never billed against a later tick.
        if self.tick_count == tick {
            self.gc_budget_spent = self.gc_budget_spent.saturating_add(start.elapsed());
            if self.gc_budget_spent >= cap {
                self.gc_exhausted_tick = tick;
                if !self.gc_pending.is_empty() {
                    self.gc_heap.extend(self.gc_pending.drain(..));
                }
            }
        }
        res
    }

    fn collect_garbage_inner(&mut self, budget: Option<Duration>) -> RtResult<()> {
        self.verify_gc_snapshot();
        let task = self.gc_task_key();
        // A Del() started by a collection leaves the rest to it, a long chain must not recurse
        if !self.has_gc_pending() || self.gc_collection_running() || !self.gc_collecting.insert(task) {
            return Ok(());
        }
        struct GcCollectingGuard(*mut Vm, u64);
        impl Drop for GcCollectingGuard {
            fn drop(&mut self) {
                // SAFETY: Vm outlives the guard (created on stack inside collect_garbage_inner).
                unsafe { (*self.0).gc_collecting.remove(&self.1); }
            }
        }
        let _collecting = GcCollectingGuard(self, task);
        let _gc_prof = (!self.standby_mode).then(crate::profiler::enter_gc);
        let mut deferred = DeferredCensus::new(self);
        let start = budget.map(|_| Instant::now());
        let result = (|| {
            if self.gc_heap.is_empty() && self.gc_pending.len() == 1 {
                let id = self.gc_pending.pop().unwrap();
                if self.gc_collectable(id) && self.gc_count(id) == 0 && self.gc_expr_count(id) == 0 {
                    if let Err(error) = self.delete(id) {
                        self.gc_pending.push(id);
                        return Err(error);
                    }
                    self.gc_keep_survivor(id);
                    if self.has_gc_pending()
                        && matches!((budget, start), (Some(limit), Some(t0)) if t0.elapsed() >= limit)
                    {
                        self.gc_heap.extend(self.gc_pending.drain(..));
                        return Ok(());
                    }
                }
            }
            let mut processed = 0usize;
            'drain: while self.has_gc_pending() {
                if !self.gc_pending.is_empty() {
                    self.gc_heap.extend(self.gc_pending.drain(..));
                }
                while let Some(id) = self.gc_heap.pop() {
                    while self.gc_heap.peek() == Some(&id) {
                        self.gc_heap.pop();
                    }
                    let mut deleted = false;
                    if self.gc_collectable(id) && self.gc_count(id) == 0 && self.gc_expr_count(id) == 0 {
                        if let Err(error) = self.delete(id) {
                            self.gc_heap.push(id);
                            return Err(error);
                        }
                        self.gc_keep_survivor(id);
                        deleted = true;
                        if !self.gc_pending.is_empty() {
                            self.gc_heap.extend(self.gc_pending.drain(..));
                        }
                    }
                    processed += 1;
                    if let (Some(limit), Some(t0)) = (budget, start) {
                        if (deleted || processed % 64 == 0) && t0.elapsed() >= limit {
                            break 'drain;
                        }
                    }
                }
            }
            Ok(())
        })();
        // Normal return (including a DM runtime error inside Del()) unwinds
        // frames and TemporaryRoots cleanly, leaving gc_counts balanced.
        // Only a Rust panic / forced coroutine drop leaves `invalidate = true`,
        // or a deferred `gc_invalidate()` during Del() triggers invalidation.
        deferred.invalidate = false;
        drop(deferred);
        drop(_collecting);
        result
    }

    fn gc_collection_running(&self) -> bool {
        !self.gc_collecting.is_empty()
            && (self.gc_collecting.contains(&0) || self.yielders.iter().any(|ctx| self.gc_collecting.contains(&ctx.id)))
    }

    /// The collector runs Del() only once, an object that outlives it stays for good
    pub(crate) fn gc_keep_survivor(&mut self, id: ObjId) {
        if self.gc_eligible(id) {
            self.gc_survivors.insert(id);
        }
    }

    pub(crate) fn gc_unreferenced(&mut self, id: ObjId) -> bool {
        self.gc_eligible(id) && self.gc_count(id) == 0
    }
}

#[cfg(test)]
mod count_tests {
    use super::*;

    #[test]
    fn colliding_expression_roots_survive_slot_reuse() {
        use std::mem::size_of;

        let mut counts = ExpressionCounts::from_census(HashMap::default());
        let slot_bytes = ExpressionCounts::SLOTS * size_of::<(u32, u32)>();
        assert_eq!(counts.approx_heap_bytes(), slot_bytes);
        let a = ObjId(7);
        let b = ObjId(a.0 + ExpressionCounts::SLOTS as u32);
        let c = ObjId(b.0 + ExpressionCounts::SLOTS as u32);
        for id in [a, b, b, c] { counts.retain(id); }
        assert_eq!(
            counts.approx_heap_bytes(),
            slot_bytes + counts.overflow.capacity() * (size_of::<(usize, u32)>() + 1)
        );
        assert!(counts.release(a));
        counts.retain(b);
        assert_eq!(counts.count(b), 3);
        assert!(!counts.release(b));
        assert!(!counts.release(b));
        assert!(counts.release(b));
        assert_eq!(counts.count(c), 1);
        assert!(counts.release(c));
        assert!(counts.snapshot().is_empty());
    }

    #[test]
    fn budgeted_gc_stops_after_budget_and_resumes_cleanly_on_next_tick() {
        let ctx = Box::leak(Box::new(dm::Context::default()));
        let tree = Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins()));
        let mut vm = Vm::new(ctx, tree, std::path::PathBuf::from("."), Default::default());
        let datum_ty = vm.find_type("/datum").unwrap();

        let mut ids = Vec::new();
        for _ in 0..32 {
            let id = vm.instantiate(datum_ty).unwrap();
            ids.push(id);
        }
        // Build census once, then queue all 32 unreferenced datums as GC candidates.
        let _ = vm.reference_count(ids[0]);
        assert!(vm.gc_counts.is_some());
        for &id in &ids {
            vm.gc_queue_candidate(id);
        }
        assert!(vm.has_gc_pending());

        // Zero budget makes forward progress (>= 1 deleted) and leaves remaining items on gc_heap.
        let deleted_before = vm.deleted_count;
        vm.collect_garbage_budgeted(Duration::ZERO).unwrap();
        assert!(
            vm.deleted_count > deleted_before,
            "budgeted GC must always make forward progress"
        );
        assert!(
            vm.has_gc_pending() && !vm.gc_heap.is_empty(),
            "budgeted GC should pause with remaining candidates queued on gc_heap"
        );
        assert!(
            vm.gc_counts.is_some(),
            "pausing on budget must preserve cached GC census"
        );

        // Once a tick's budget is exhausted, collect_garbage_for_tick defers until next tick.
        vm.tick_count = 1;
        vm.gc_budget_tick = 1;
        vm.gc_budget_spent = GC_TICK_BUDGET;
        let deleted_mid = vm.deleted_count;
        vm.collect_garbage_for_tick().unwrap();
        assert_eq!(
            vm.deleted_count, deleted_mid,
            "exhausted tick budget must defer remaining gc_heap until next tick"
        );
        assert!(vm.has_gc_pending());

        // Advancing to the next tick resets the tick budget and drains the rest cleanly.
        vm.tick_count = 2;
        vm.collect_garbage_for_tick().unwrap();
        assert!(!vm.has_gc_pending());
        for id in ids {
            assert!(vm.obj(id).is_none(), "object {id:?} should be collected");
        }
    }

    #[test]
    fn sparse_stored_obj_counts_handles_high_obj_ids_without_dense_allocation() {
        let mut counts = StoredObjCounts::default();
        let a = ObjId(0x0993_cc2e);
        let b = ObjId(0x7fff_fffe);

        assert_eq!(counts.count(a), 0);
        counts.retain(a);
        counts.retain(a);
        counts.retain(b);
        assert_eq!(counts.count(a), 2);
        assert_eq!(counts.count(b), 1);
        assert!(
            counts.approx_heap_bytes() < 512 * 1024,
            "paged stored counts must stay far below dense Vec<u32>, got {} bytes",
            counts.approx_heap_bytes()
        );

        assert!(!counts.release(a));
        assert_eq!(counts.count(a), 1);
        assert!(counts.release(a));
        assert_eq!(counts.count(a), 0);
        assert!(counts.release(a));
        assert!(counts.release(b));
        assert!(counts.is_empty());

        // End-to-end census + retain/release + GC verification with high ObjIds.
        let ctx = Box::leak(Box::new(dm::Context::default()));
        let tree = Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins()));
        let mut vm = Vm::new(ctx, tree, std::path::PathBuf::from("."), Default::default());
        vm.gc_verify_override = Some((1, true));
        let datum_ty = vm.find_type("/datum").unwrap();
        let raw = vm.instantiate(datum_ty).unwrap();
        vm.test_relocate_obj(raw, a);

        let key = vm.intern("high_ref");
        vm.globals.insert(key, Value::Ref(a));
        assert_eq!(vm.reference_count(a), 1);
        assert!(vm.gc_counts.as_ref().unwrap().approx_heap_bytes() < 512 * 1024);

        let removed = vm.globals.remove(&key).unwrap();
        vm.gc_release(&removed);
        vm.collect_garbage().unwrap();
        assert!(vm.obj(a).is_none(), "high-ID datum must collect cleanly once unreferenced");
    }

    #[test]
    fn paged_stored_obj_counts_reclaims_empty_pages_and_handles_u32_max() {
        let mut counts = StoredObjCounts::default();
        let low_p0 = ObjId(42);
        let low_p1 = ObjId(STORED_PAGE_LEN as u32 + 7);
        let above_134m = ObjId(0x0800_0005);
        let high_edge = ObjId((STORED_LOW_PAGE_LIMIT as u32) << STORED_PAGE_SHIFT);
        let max_id = ObjId(u32::MAX);

        for id in [low_p0, low_p1, above_134m, high_edge, max_id] {
            counts.retain(id);
            counts.retain(id);
            assert_eq!(counts.count(id), 2);
        }
        assert_eq!(counts.live_pages, 5);

        let mut seen = Vec::new();
        counts.for_each_nonzero(|id, c| {
            seen.push((id, c));
            true
        });
        assert_eq!(seen.len(), 5);
        for id in [low_p0, low_p1, above_134m, high_edge, max_id] {
            assert!(seen.contains(&(id, 2)), "missing {id:?} from for_each_nonzero");
        }

        // Releasing all refs in a page frees that page immediately.
        for id in [low_p0, low_p1, above_134m, high_edge, max_id] {
            assert!(!counts.release(id));
            assert_eq!(counts.count(id), 1);
            assert!(counts.release(id));
            assert_eq!(counts.count(id), 0);
        }
        assert!(counts.is_empty());
        assert_eq!(counts.live_pages, 0);
        assert!(counts.high_pages.is_empty());
        assert!(counts.low_pages.is_empty());
    }

    #[test]
    fn del_runtime_error_preserves_gc_census_without_drift() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("bad_del.dme");
        std::fs::write(
            &dme,
            r#"
/datum/child
/datum/bad_del
	var/list/items
/datum/bad_del/New()
	items = list(new /datum/child())
/datum/bad_del/Del()
	var/datum/child/tmp = new /datum/child()
	var/list/local_list = list(tmp)
	local_list += items
	var/x = null
	x:boom()
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.boot(&[]).unwrap();
        vm.gc_verify_override = Some((1, true));

        let ty = vm.find_type("/datum/bad_del").unwrap();
        let id = vm.create(ty, Vec::new(), Value::Null).unwrap();
        // Establish census before triggering GC on `id`.
        assert_eq!(vm.reference_count(id), 0);
        assert!(vm.gc_counts.is_some());

        vm.gc_queue_candidate(id);
        // Inside a DM `try` the error unwinds Del() without reaching the `catch`
        vm.try_depth = 1;
        let res = vm.collect_garbage();
        vm.try_depth = 0;
        assert!(res.is_ok(), "a runtime error ends only Del()");
        assert!(vm.obj(id).is_some(), "a Del() that failed before ..() keeps the object");
        assert!(!vm.has_gc_pending(), "the collector runs Del() once");
        assert!(
            vm.gc_counts.is_some(),
            "DM runtime error inside Del() must NOT invalidate the GC census"
        );
        assert!(
            vm.gc_expr_counts.is_some(),
            "DM runtime error inside Del() must NOT invalidate expression counts"
        );
        // Strict fatal GC snapshot check must confirm zero drift after Del() error unwind.
        vm.verify_gc_snapshot();
    }

    #[test]
    fn gc_collecting_guard_clears_on_world_reboot_unwind() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("reboot_del.dme");
        std::fs::write(
            &dme,
            r#"
/datum/rebooter/Del()
    ..()
/datum/normal/Del()
    world.log << "normal collected"
    ..()
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.log_sink = Some(Default::default());
        vm.boot(&[]).unwrap();

        let rebooter_ty = vm.find_type("/datum/rebooter").unwrap();
        vm.overrides.insert((rebooter_ty, crate::sym::sym::DEL_PROC), |_vm, _args| {
            std::panic::resume_unwind(Box::new(crate::standby::WorldReboot))
        });

        let r_id = vm.create(rebooter_ty, Vec::new(), Value::Null).unwrap();
        vm.gc_queue_candidate(r_id);
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| vm.collect_garbage()));
        assert!(
            matches!(unwound, Err(p) if p.is::<crate::standby::WorldReboot>()),
            "expected WorldReboot unwind"
        );
        assert!(vm.gc_collecting.is_empty(), "GcCollectingGuard must remove task key on unwind");
        assert!(!vm.gc_collection_running());

        vm.destroy_without_del(r_id);
        vm.overrides.clear();
        let normal_ty = vm.find_type("/datum/normal").unwrap();
        let n_id = vm.create(normal_ty, Vec::new(), Value::Null).unwrap();
        vm.gc_queue_candidate(n_id);
        vm.collect_garbage().unwrap();
        assert!(vm.obj(n_id).is_none(), "GC must remain functional after reboot unwind");
        assert_eq!(vm.log_sink.take().unwrap().into_inner(), ["normal collected"]);
    }
}
