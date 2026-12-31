use super::*;

pub(crate) const MAX_DEPTH: usize = 399;
/// Extra levels for world/Error() on top of a full stack
const ERROR_HANDLER_DEPTH: usize = 49;
/// Nested `waitfor = 0` calls have a native stack each, so `loop_checks = 0` needs a limit too
const UNCHECKED_DEPTH: usize = 1000;

pub(crate) enum CallArgs<'a> {
    Pos(&'a [Value]),
    Named(Vec<(Option<String>, Value)>),
}

impl CallArgs<'_> {
    pub(super) fn first_value(&self) -> Option<&Value> {
        match self {
            Self::Pos(values) => values.first(),
            Self::Named(values) => values.first().map(|(_, value)| value),
        }
    }

    pub(super) fn into_values(self) -> Vec<Value> {
        match self {
            Self::Pos(values) => values.to_vec(),
            Self::Named(values) => values.into_iter().map(|(_, value)| value).collect(),
        }
    }

    pub(super) fn into_named(self) -> Vec<(Option<String>, Value)> {
        match self {
            CallArgs::Pos(s) => s.iter().cloned().map(|v| (None, v)).collect(),
            CallArgs::Named(v) => v,
        }
    }
}

const VALUE_VEC_POOL_CAP: usize = 64;
const VALUE_VEC_MAX_RETAIN: usize = 256;

/// RAII guard guaranteeing a registered stack `Frame` is removed from
/// `Vm::frame_stack` before its memory is dropped or its coroutine stack is
/// unmapped (including on `WorldReboot`, panics, and forced coroutine drops).
pub(crate) struct LiveFrameGuard {
    vm: *mut Vm,
    id: u64,
}

impl LiveFrameGuard {
    #[inline]
    pub(crate) fn register(vm: &mut Vm, frame: &mut Frame) -> Self {
        let id = frame.id;
        vm.register_live_frame(frame);
        Self { vm, id }
    }

    #[inline]
    pub(crate) fn unregister(mut self) {
        let id = std::mem::replace(&mut self.id, 0);
        if id != 0 {
            // SAFETY: caller still owns `&mut Vm` and `frame` is still intact.
            unsafe { &mut *self.vm }.unregister_live_frame(id);
        }
    }
}

impl Drop for LiveFrameGuard {
    fn drop(&mut self) {
        if self.id != 0 {
            // Unwinding path: drop the frame entry without reading `live.ptr`
            // and invalidate GC census counts so the next census rebuilds cleanly.
            unsafe { &mut *self.vm }.discard_live_frame_on_unwind(self.id);
        }
    }
}

/// Operators whose implicit return variable `.` defaults to `src` in BYOND.
#[inline]
fn operator_defaults_dot_to_src(name: &str) -> bool {
    matches!(
        name,
        "operator+=" | "operator-=" | "operator*=" | "operator/=" | "operator%=" | "operator%%="
            | "operator|=" | "operator&=" | "operator^=" | "operator<<=" | "operator>>="
            | "operator:=" | "operator++" | "operator--"
    )
}

impl Vm {
    #[inline]
    pub(crate) fn take_value_vec(&mut self, min_cap: usize) -> Vec<Value> {
        if let Some(mut v) = self.value_vec_pool.pop() {
            debug_assert!(v.is_empty());
            if v.capacity() < min_cap {
                v.reserve(min_cap);
            }
            v
        } else {
            Vec::with_capacity(min_cap)
        }
    }

    #[inline]
    pub(crate) fn recycle_value_vec(&mut self, mut v: Vec<Value>) {
        v.clear();
        if v.capacity() > 0
            && v.capacity() <= VALUE_VEC_MAX_RETAIN
            && self.value_vec_pool.len() < VALUE_VEC_POOL_CAP
        {
            self.value_vec_pool.push(v);
        }
    }
    #[inline]
    pub(crate) fn live_frame(&self, id: u64) -> Option<&LiveFrame> {
        self.frame_stack.iter().rev().find(|f| f.id == id)
    }

    #[inline]
    pub(crate) fn has_live_frame(&self, id: u64) -> bool {
        self.live_frame(id).is_some()
    }

    #[inline]
    pub(crate) fn register_live_frame(&mut self, frame: &mut Frame) {
        self.gc_retain_frame(frame);
        let task = self.yielders.last().map(|context| context.identity());
        let args_backing = frame.args_backing().cloned();
        self.frame_stack.push(LiveFrame {
            id: frame.id,
            ptr: frame,
            task,
            args_backing,
        });
    }

    #[inline]
    pub(crate) fn unregister_live_frame(&mut self, id: u64) {
        let removed = if self.frame_stack.last().is_some_and(|f| f.id == id) {
            self.frame_stack.pop()
        } else {
            self.frame_stack
                .iter()
                .rposition(|f| f.id == id)
                .map(|i| self.frame_stack.remove(i))
        };
        if let Some(live) = removed {
            self.gc_release_live_frame(live.ptr);
        }
    }

    /// Remove an unwound frame entry without dereferencing `live.ptr`, invalidating
    /// the incremental GC census so the next collection rebuilds from live roots.
    pub(crate) fn discard_live_frame_on_unwind(&mut self, id: u64) {
        let removed = if self.frame_stack.last().is_some_and(|f| f.id == id) {
            self.frame_stack.pop()
        } else {
            self.frame_stack
                .iter()
                .rposition(|f| f.id == id)
                .map(|i| self.frame_stack.remove(i))
        };
        if removed.is_some() {
            self.gc_invalidate();
        }
    }

    /// The coroutine has unwound, so its frame addresses must not be read.
    pub(crate) fn discard_task_frames(&mut self, task: u64) {
        self.gc_invalidate();
        self.frame_stack.retain(|frame| frame.task != Some(task));
        self.gc_finish_task(task);
    }

    /// A /callee for the proc call at `depth` in the frame stack.
    pub(crate) fn make_callee(&mut self, depth: usize) -> RtResult<Value> {
        let Some(fp) = self.frame_stack.get(depth).map(|live| live.ptr) else { return Ok(Value::Null) };
        // SAFETY: a frame in frame_stack is alive (see pointer_read).
        let fr: &Frame = unsafe { &*fp };
        let (src, usr, args, proc) = (fr.src.clone(), fr.usr.clone(), self.current_arguments(fr), fr.proc);
        let Some(ty) = self.find_type("/callee") else { return Ok(Value::Null) };
        let id = self.instantiate(ty)?;
        let proc_ref = match proc {
            Some((t, idx, n)) if t == self.tree.root().index() => Value::proc_ref_at(None, n, true, Some(idx)),
            Some((t, idx, n)) => Value::proc_ref_at(Some(t), n, false, Some(idx)),
            None => Value::Null,
        };
        let name = proc.map(|(t, _, n)| self.proc_shown_name(t, n)).unwrap_or_default();
        self.gc_retain(&src);
        self.gc_retain(&usr);
        let args = Value::list(args);
        self.gc_retain(&args);
        let o = self.obj_mut(id).unwrap();
        o.vars.insert_sym(sym::PROC, proc_ref);
        o.vars.insert_sym(sym::NAME, Value::str(&name));
        o.vars.insert_sym(sym::SRC, src);
        o.vars.insert_sym(sym::USR, usr);
        o.vars.insert_sym(sym::ARGS, args);
        self.callee_depth.insert(id, depth);
        self.gc_queue_candidate(id);
        Ok(Value::Ref(id))
    }

    /// call(object, "name")(args).
    pub(crate) fn call_text(&mut self, id: ObjId, obj: &Value, name: &str, args: Vec<(Option<String>, Value)>, usr: Value) -> RtResult<Value> {
        let Some(ty) = self.obj(id).map(|o| o.ty) else {
            return err(format!("Cannot call {name}() on deleted object"));
        };
        let direct = self
            .sym_opt(name)
            .filter(|_| !self.proc_text_contested(id, name))
            .and_then(|sym| self.resolve_proc_dispatch(ty, sym, name));
        match direct.or_else(|| self.proc_by_text(id, ty, name)) {
            Some(entry) => self.invoke_proc_entry_args(entry, obj.clone(), usr, CallArgs::Named(args)),
            None if name.contains('_') => err(format!("undefined proc or verb {}/{name}().\n", self.type_path(ty))),
            None => self.native_method_named_checked(obj, name, args, usr, false),
        }
    }

    /// Call `src.name(args)`, falling back to the native implementation.
    pub fn call_proc(&mut self, src: Value, name: &str, args: Vec<(Option<String>, Value)>, usr: Value) -> RtResult<Value> {
        let sym = self.intern(name);
        self.call_proc_args(src, sym, name, CallArgs::Named(args), usr)
    }

    pub(crate) fn call_proc_pos(&mut self, src: Value, sym: Sym, name: &str, args: &[Value], usr: Value) -> RtResult<Value> {
        self.call_proc_args(src, sym, name, CallArgs::Pos(args), usr)
    }

    pub(crate) fn call_proc_args(&mut self, src: Value, sym: Sym, name: &str, args: CallArgs<'_>, usr: Value) -> RtResult<Value> {
        let ty = match &src {
            Value::Ref(id) => match self.obj(*id) {
                Some(o) => o.ty,
                None => return err(format!("Cannot call {name}() on deleted object")),
            },
            Value::Null => return err(format!("Cannot execute null.{name}().")),
            other => {
                let a = match args {
                    CallArgs::Pos(s) => s.to_vec(),
                    CallArgs::Named(v) => v.into_iter().map(|a| a.1).collect(),
                };
                return self.call_value_method(other.clone(), name, a);
            }
        };
        match self.resolve_proc_dispatch(ty, sym, name) {
            Some(proc_id) => self.invoke_proc_entry_args(proc_id, src, usr, args),
            None => match args {
                CallArgs::Pos(s) => self.native_method_pos_checked(&src, name, s, usr, false),
                CallArgs::Named(v) => {
                    let pos: Vec<Value> = v.into_iter().map(|a| a.1).collect();
                    self.native_method_pos_checked(&src, name, &pos, usr, false)
                }
            },
        }
    }

    #[inline]
    pub(crate) fn resolve_proc_dispatch(&mut self, ty: NodeIndex, sym: Sym, name: &str) -> Option<u32> {
        let ty = self.method_layout(ty);
        let ty_idx = ty.index() as u32;
        let slot = ((ty_idx.wrapping_mul(0x9e37_79b1) ^ sym.0.wrapping_mul(0x85eb_ca6b)) as usize)
            & (PROC_DISPATCH_L1_SIZE - 1);
        let (cached_ty, cached_sym, encoded) = self.proc_dispatch_l1[slot];
        if cached_ty == ty_idx && cached_sym == sym.0 {
            return (encoded != u32::MAX).then_some(encoded);
        }
        self.resolve_proc_dispatch_slow(ty, sym, name, slot)
    }

    #[cold]
    fn resolve_proc_dispatch_slow(
        &mut self,
        ty: NodeIndex,
        sym: Sym,
        name: &str,
        slot: usize,
    ) -> Option<u32> {
        let res = if let Some(&cached) = self.proc_dispatch.get(&(ty, sym)) {
            cached
        } else {
            let computed = if let Some((pt, idx)) = self.find_proc_sym(ty, sym) {
                let pname = self.proc_static_name(pt, name).unwrap();
                Some(self.resolve_proc_entry(pt, idx, sym, pname))
            } else {
                None
            };
            self.proc_dispatch.insert((ty, sym), computed);
            computed
        };
        self.proc_dispatch_l1[slot] = (ty.index() as u32, sym.0, res.unwrap_or(u32::MAX));
        res
    }

    pub fn invoke(
        &mut self,
        ty: NodeIndex,
        idx: usize,
        name: &str,
        src: Value,
        usr: Value,
        args: Vec<(Option<String>, Value)>,
    ) -> RtResult<Value> {
        self.invoke_args(ty, idx, name, src, usr, CallArgs::Named(args))
    }

    pub(crate) fn invoke_pos(
        &mut self,
        ty: NodeIndex,
        idx: usize,
        name: &str,
        src: Value,
        usr: Value,
        args: &[Value],
    ) -> RtResult<Value> {
        self.invoke_args(ty, idx, name, src, usr, CallArgs::Pos(args))
    }

    fn intern_static_name(&mut self, name: &str) -> &'static str {
        if let Some(&s) = self.hot_static_names.get(name) {
            return s;
        }
        let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
        self.hot_static_names.insert(name.to_owned(), leaked);
        leaked
    }

    pub(crate) fn active_proc(&self, original: &'static dm::objtree::ProcValue) -> &'static dm::objtree::ProcValue {
        if self.hot_procs.is_empty() { return original; }
        self.hot_procs.get(&(original as *const _ as usize)).copied().unwrap_or(original)
    }

    #[inline]
    pub(crate) fn active_proc_at(
        &self,
        ty: NodeIndex,
        idx: usize,
        name: &str,
    ) -> Option<&'static dm::objtree::ProcValue> {
        if !self.hot_proc_chains.is_empty() {
            if let Some(sym) = self.sym_opt(name) {
                if let Some(entry) = self.hot_proc_chains.get(&(ty, sym)) {
                    return entry.chain.get(idx).copied();
                }
            }
        }
        self.ty(ty)
            .procs
            .get(name)
            .and_then(|p| p.value.get(idx))
            .map(|pv| self.active_proc(pv))
    }

    pub(crate) fn proc_static_name(&self, ty: NodeIndex, name: &str) -> Option<&'static str> {
        if !self.hot_proc_chains.is_empty() {
            if let Some(sym) = self.sym_opt(name) {
                if let Some(entry) = self.hot_proc_chains.get(&(ty, sym)) {
                    return Some(entry.name);
                }
            }
        }
        self.ty(ty).procs.get_key_value(name).map(|(k, _)| k.as_str())
    }

    pub(crate) fn active_proc_chain_len(&self, ty: NodeIndex, name: &str) -> usize {
        if !self.hot_proc_chains.is_empty() {
            if let Some(sym) = self.sym_opt(name) {
                if let Some(entry) = self.hot_proc_chains.get(&(ty, sym)) {
                    return entry.chain.len();
                }
            }
        }
        self.ty(ty).procs.get(name).map_or(0, |p| p.value.len())
    }

    /// Whether `ty` itself currently has at least one active (non-tombstoned) proc chain.
    pub(crate) fn type_has_active_procs(&self, ty: NodeIndex) -> bool {
        if !self.hot_proc_types.contains(&ty) {
            return !self.ty(ty).procs.is_empty();
        }
        for name in self.ty(ty).procs.keys() {
            if self.active_proc_chain_len(ty, name.as_str()) > 0 {
                return true;
            }
        }
        self.hot_proc_chains
            .iter()
            .any(|(&(t, _), entry)| t == ty && !entry.chain.is_empty())
    }

    /// Whether `ty` itself has any active user-defined (or code-bearing) proc slot for `name`,
    /// respecting `hot_proc_chains` tombstones.
    pub(crate) fn type_has_user_proc(&self, ty: NodeIndex, sym: Sym, name: &str) -> bool {
        if !self.hot_proc_chains.is_empty() {
            if let Some(entry) = self.hot_proc_chains.get(&(ty, sym)) {
                return entry
                    .chain
                    .iter()
                    .any(|v| v.code.is_some() || !v.location.is_builtins());
            }
        }
        self.ty(ty).procs.get(name).is_some_and(|p| {
            p.value.iter().any(|v| {
                let active = self.active_proc(v);
                active.code.is_some() || !active.location.is_builtins()
            })
        })
    }

    /// Whether `ty` itself has any active proc slot for `name` with executable code,
    /// respecting `hot_proc_chains` tombstones.
    pub(crate) fn type_has_code_proc(&self, ty: NodeIndex, name: &str) -> bool {
        if let Some(chain) = self.hot_proc_chain(ty, name) {
            return chain.iter().any(|v| v.code.is_some());
        }
        self.ty(ty)
            .procs
            .get(name)
            .is_some_and(|p| p.value.iter().any(|v| self.active_proc(v).code.is_some()))
    }

    /// Recompute `user_proc_names` and `member_proc_names` membership for `(sym, name)`.
    pub(crate) fn refresh_proc_name_sets(&mut self, sym: Sym, name: &str) {
        let root = self.tree.root().index();
        let any_user = self
            .all_type_indices()
            .any(|t| self.type_has_user_proc(t, sym, name));
        if any_user {
            self.user_proc_names.insert(sym);
        } else {
            self.user_proc_names.remove(&sym);
        }
        let any_member = self
            .all_type_indices()
            .any(|t| t != root && self.active_proc_chain_len(t, name) > 0);
        if any_member {
            self.member_proc_names.insert(sym);
        } else {
            self.member_proc_names.remove(&sym);
        }
    }

    /// Synchronize materialized `.verbs` lists on live instances of `ty` (including subtypes
    /// and tombstoned subtypes) when `ty`'s own verb declaration status changes.
    fn sync_materialized_verbs(&mut self, ty: NodeIndex, pname: &'static str, added: bool) {
        if ty == self.tree.root().index() {
            return;
        }
        let lists: Vec<ListRef> = self
            .objs
            .iter_live()
            .filter_map(|(_, o)| {
                if !self.is_subtype(o.ty, ty) {
                    return None;
                }
                match o.vars.get_own_sym(sym::VERBS) {
                    Some(Value::List(l)) => Some(l.clone()),
                    _ => None,
                }
            })
            .collect();
        if lists.is_empty() {
            return;
        }
        if added {
            let verb_ref = self.declared_proc_ref(Some(ty), pname);
            for l in lists {
                let _ = self.verb_list_add_unique(&l, &verb_ref);
            }
        } else {
            for l in lists {
                let mode = self.gc_list_mode(&l);
                let tracked = mode != crate::gc::GcListMode::None;
                let current = l.borrow().items.to_vec();
                let mut kept = Vec::with_capacity(current.len());
                let mut released = Vec::new();
                let mut removed_any = false;
                for item in current {
                    let matches = matches!(
                        &item,
                        Value::ProcRef(pr)
                            if !pr.is_group()
                                && pr.name.as_ref() == pname
                                && pr.ty.is_some_and(|pr_ty| {
                                    pr_ty == ty
                                        || (self.is_subtype(pr_ty, ty)
                                            && !self.is_verb(pr_ty, pname))
                                })
                    );
                    if matches {
                        removed_any = true;
                        if tracked && item.is_gc() {
                            released.push(item);
                        }
                    } else {
                        kept.push(item);
                    }
                }
                if removed_any {
                    l.borrow_mut().items = kept.into();
                    for old in released {
                        self.gc_release_in_mode(mode, &old);
                    }
                }
            }
        }
    }

    pub(crate) fn snapshot_proc_for_rollback(
        &mut self,
        ty: NodeIndex,
        name: &str,
    ) -> ProcRollbackSnapshot {
        let pname = self
            .proc_static_name(ty, name)
            .unwrap_or_else(|| self.intern_static_name(name));
        let sym = self.sym_opt(pname);
        let boot_hot_procs: Vec<(usize, Option<&'static dm::objtree::ProcValue>)> = self.ty(ty)
            .procs
            .get(pname)
            .map(|p| {
                p.value
                    .iter()
                    .map(|orig| {
                        let addr = orig as *const _ as usize;
                        (addr, self.hot_procs.get(&addr).copied())
                    })
                    .collect()
            })
            .unwrap_or_default();
        let prev_chain = sym.and_then(|s| self.hot_proc_chains.get(&(ty, s)).cloned());
        let root = self.tree.root().index();
        let prev_root_user_proc = (ty == root)
            .then(|| sym.and_then(|s| self.root_user_procs.get(&s).copied()))
            .flatten();
        let had_user_proc_name = sym.is_some_and(|s| self.user_proc_names.contains(&s));
        let had_member_proc_name = sym.is_some_and(|s| self.member_proc_names.contains(&s));
        let prev_was_verb = ty != root
            && self
                .proc_decl(ty, pname)
                .is_some_and(|d| d.kind == dm::ast::ProcDeclKind::Verb);
        ProcRollbackSnapshot {
            ty,
            name: pname,
            boot_hot_procs,
            prev_chain,
            prev_root_user_proc,
            had_user_proc_name,
            had_member_proc_name,
            prev_was_verb,
        }
    }

    pub(crate) fn rollback_procs(&mut self, snapshots: Vec<ProcRollbackSnapshot>) -> usize {
        if snapshots.is_empty() {
            return 0;
        }
        let root = self.tree.root().index();
        let mut affected_types = HashSet::default();
        let mut affected_names = HashSet::default();
        let mut restored = 0usize;
        for snap in snapshots {
            let sym = self.intern(snap.name);
            let current_was_verb = snap.ty != root
                && self
                    .proc_decl(snap.ty, snap.name)
                    .is_some_and(|d| d.kind == dm::ast::ProcDeclKind::Verb);
            for (orig_addr, prev_val) in snap.boot_hot_procs {
                match prev_val {
                    Some(pv) => {
                        self.hot_procs.insert(orig_addr, pv);
                    }
                    None => {
                        self.hot_procs.remove(&orig_addr);
                    }
                }
            }
            match snap.prev_chain {
                Some(prev) => {
                    self.hot_proc_chains.insert((snap.ty, sym), prev);
                }
                None => {
                    self.hot_proc_chains.remove(&(snap.ty, sym));
                }
            }
            if self.hot_proc_chains.keys().any(|&(t, _)| t == snap.ty) {
                self.hot_proc_types.insert(snap.ty);
            } else {
                self.hot_proc_types.remove(&snap.ty);
            }
            if snap.ty == root {
                match snap.prev_root_user_proc {
                    Some((idx, pname, _)) => {
                        self.root_user_procs.insert(sym, (idx, pname, u32::MAX));
                    }
                    None => {
                        self.root_user_procs.remove(&sym);
                    }
                }
            }
            if snap.had_user_proc_name {
                self.user_proc_names.insert(sym);
            } else if !self
                .all_type_indices()
                .any(|t| self.type_has_user_proc(t, sym, snap.name))
            {
                self.user_proc_names.remove(&sym);
            }
            if snap.had_member_proc_name {
                self.member_proc_names.insert(sym);
            } else if snap.ty != root
                && !self
                    .all_type_indices()
                    .any(|t| t != root && self.active_proc_chain_len(t, snap.name) > 0)
            {
                self.member_proc_names.remove(&sym);
            }
            if snap.ty != root && snap.prev_was_verb != current_was_verb {
                self.sync_materialized_verbs(snap.ty, snap.name, snap.prev_was_verb);
            }
            self.compiled_procs
                .retain(|&(t, _, n), _| !(t == snap.ty && n == snap.name));
            affected_types.insert(snap.ty);
            affected_names.insert(snap.name);
            restored += 1;
        }
        self.invalidate_structural_procs(&affected_types, &affected_names);
        restored
    }

    pub(crate) fn set_rollback_watch(
        &mut self,
        watched: impl IntoIterator<Item = (NodeIndex, &'static str)>,
    ) {
        self.rollback_watched_procs.clear();
        self.rollback_error_hits.clear();
        for (ty, name) in watched {
            let sym = self.intern(name);
            self.rollback_watched_procs.insert((ty, sym), name);
        }
    }

    pub(crate) fn clear_rollback_watch(&mut self) {
        self.rollback_watched_procs.clear();
        self.rollback_error_hits.clear();
    }

    pub(crate) fn take_rollback_error_hits(&mut self) -> Vec<HotReloadErrorHit> {
        std::mem::take(&mut self.rollback_error_hits)
    }

    /// Map matching `var/static` sites in a newly leaked proc body back to
    /// their canonical storage keys from `previous` (preserving live state
    /// across arbitrary reload generations). Unmatched sites (brand-new or
    /// re-typed statics) keep their own AST pointer as a fresh dynamic slot
    /// key and initialize lazily in static context on first execution.
    fn bind_reloaded_statics(
        &mut self,
        previous: Option<&'static dm::objtree::ProcValue>,
        leaked: &'static dm::objtree::ProcValue,
    ) {
        let Some(prev) = previous else {
            return;
        };
        let prev_sites: Vec<(&dm::ast::VarStatement, usize)> = super::vars::static_sites(prev)
            .into_iter()
            .map(|site| {
                let addr = site as *const _ as usize;
                let canonical = self.hot_statics.get(&addr).copied().unwrap_or(addr);
                (site, canonical)
            })
            .collect();
        if prev_sites.is_empty() {
            return;
        }
        let mut used = vec![false; prev_sites.len()];
        for next_site in super::vars::static_sites(leaked) {
            if let Some(pos) = prev_sites.iter().enumerate().position(|(i, (prev_site, _))| {
                !used[i]
                    && prev_site.name == next_site.name
                    && prev_site.var_type == next_site.var_type
            }) {
                used[pos] = true;
                self.hot_statics
                    .insert(next_site as *const _ as usize, prev_sites[pos].1);
            }
        }
    }

    pub(crate) fn can_install_proc(
        &self,
        ty: NodeIndex,
        idx: usize,
        name: &'static str,
        _value: &dm::objtree::ProcValue,
    ) -> bool {
        self.active_proc_at(ty, idx, name).is_some()
    }

    pub(crate) fn can_install_proc_chain(
        &self,
        ty: NodeIndex,
        _name: &str,
        _values: &[dm::objtree::ProcValue],
    ) -> bool {
        ty.index() < self.total_type_count()
    }

    pub(crate) fn install_proc(&mut self, ty: NodeIndex, idx: usize, name: &'static str, value: dm::objtree::ProcValue) -> bool {
        if name == "operator\"\"" && value.code.is_some() {
            self.any_op_stringify = true;
        }
        if name.starts_with("operator") && value.code.is_some() {
            self.any_op_overload = true;
        }
        self.del_may_sleep_cache.clear();
        let sym = self.intern(name);
        if let Some(original) = self.ty(ty).procs.get(name).and_then(|p| p.value.get(idx)) {
            let prev = self.active_proc(original);
            // AST addresses are also cache keys and may be held by queued spawns.
            // Keep accepted generations for this round, as for the boot tree.
            let leaked: &'static dm::objtree::ProcValue = Box::leak(Box::new(value));
            self.bind_reloaded_statics(Some(prev), leaked);
            self.hot_procs.insert(original as *const _ as usize, leaked);
            if let Some(entry) = self.hot_proc_chains.get_mut(&(ty, sym)) {
                if idx < entry.chain.len() {
                    entry.chain[idx] = leaked;
                }
            }
            self.compiled_procs.remove(&(ty, idx, name));
            self.invalidate_all_jit();
            return true;
        }
        let prev = self
            .hot_proc_chains
            .get(&(ty, sym))
            .and_then(|entry| entry.chain.get(idx).copied());
        if let Some(prev) = prev {
            let leaked: &'static dm::objtree::ProcValue = Box::leak(Box::new(value));
            self.bind_reloaded_statics(Some(prev), leaked);
            if let Some(entry) = self.hot_proc_chains.get_mut(&(ty, sym)) {
                if idx < entry.chain.len() {
                    entry.chain[idx] = leaked;
                }
            }
            self.compiled_procs.remove(&(ty, idx, name));
            self.invalidate_all_jit();
            return true;
        }
        false
    }

    pub(crate) fn install_proc_chain(&mut self, patch: HotProcChainPatch) -> Option<&'static str> {
        let ty = patch.target.resolve(self)?;
        if !self.can_install_proc_chain(ty, &patch.name, &patch.values) {
            return None;
        }
        let sym = self.intern(&patch.name);
        let pname = self
            .proc_static_name(ty, &patch.name)
            .unwrap_or_else(|| self.intern_static_name(&patch.name));
        let root = self.tree.root().index();
        let prev_was_verb = ty != root
            && self
                .proc_decl(ty, pname)
                .is_some_and(|d| d.kind == dm::ast::ProcDeclKind::Verb);
        let new_is_verb = ty != root
            && patch
                .declaration
                .is_some_and(|d| d.kind == dm::ast::ProcDeclKind::Verb);
        let boot_vals: &'static [dm::objtree::ProcValue] = self
            .ty(ty)
            .procs
            .get(&patch.name)
            .map(|p| p.value.as_slice())
            .unwrap_or(&[]);
        let prev_chain: Option<Vec<&'static dm::objtree::ProcValue>> = self
            .hot_proc_chains
            .get(&(ty, sym))
            .map(|entry| entry.chain.clone());
        let mut chain = Vec::with_capacity(patch.values.len());
        for (idx, value) in patch.values.into_iter().enumerate() {
            let prev = prev_chain
                .as_ref()
                .and_then(|c| c.get(idx).copied())
                .or_else(|| boot_vals.get(idx).map(|orig| self.active_proc(orig)));
            let leaked: &'static dm::objtree::ProcValue = Box::leak(Box::new(value));
            self.bind_reloaded_statics(prev, leaked);
            if let Some(original) = boot_vals.get(idx) {
                self.hot_procs.insert(original as *const _ as usize, leaked);
            }
            chain.push(leaked);
        }
        for original in boot_vals.iter().skip(chain.len()) {
            self.hot_procs.remove(&(original as *const _ as usize));
        }

        if ty == root {
            let decl_idx = chain
                .iter()
                .position(|v| v.is_declaration && !v.location.is_builtins())
                .or_else(|| {
                    chain
                        .iter()
                        .position(|v| v.code.is_some() || !v.location.is_builtins())
                });
            if let Some(decl_idx) = decl_idx {
                self.root_user_procs.insert(sym, (decl_idx, pname, u32::MAX));
            } else {
                self.root_user_procs.remove(&sym);
            }
        } else if chain
            .iter()
            .any(|v| v.code.is_some() || !v.location.is_builtins())
        {
            if pname == "operator\"\"" {
                self.any_op_stringify = true;
            }
            if pname.starts_with("operator") {
                self.any_op_overload = true;
            }
        }
        self.del_may_sleep_cache.clear();
        self.hot_proc_chains.insert(
            (ty, sym),
            HotProcEntry {
                name: pname,
                chain,
                declaration: patch.declaration,
            },
        );
        self.hot_proc_types.insert(ty);
        self.refresh_proc_name_sets(sym, pname);
        if ty != root && prev_was_verb != new_is_verb {
            self.sync_materialized_verbs(ty, pname, new_is_verb);
        }
        self.compiled_procs
            .retain(|&(t, _, n), _| !(t == ty && n == pname));
        self.invalidate_all_jit();
        Some(pname)
    }

    pub(crate) fn recompute_method_layout(&mut self) {
        let n_types = self.total_type_count();
        if self.caches.method_layout.len() != n_types {
            self.caches
                .method_layout
                .resize(n_types, self.tree.root().index());
        }
        let (mut stack, dfs_children) = self.build_dfs_children();
        while let Some(ty) = stack.pop() {
            let i = ty.index();
            let parent = self.parent_type_of(ty);
            let has_own = self.type_has_active_procs(ty);
            self.caches.method_layout[i] = parent
                .filter(|_| !has_own)
                .map_or(ty, |p| self.caches.method_layout[p.index()]);
            stack.extend(dfs_children[i].iter().copied());
        }
    }

    /// Invalidate all compiled Cranelift JIT tiers across cached procs, entries, queued spawns,
    /// and active/suspended coroutine frames.
    /// Ensures speculative JIT inlining or direct-call edges never execute stale native code after
    /// hot-reload or proc override installation.
    pub(crate) fn invalidate_all_jit(&self) {
        self.jit_epoch.set(self.jit_epoch.get().wrapping_add(1));
        for cp in self.compiled_procs.values().flatten() {
            cp.invalidate_jit();
        }
        for entry in &self.proc_entries {
            if let Some(cp) = &entry.compiled {
                cp.invalidate_jit();
            }
        }
        for s in &self.spawns {
            if let Some((cp, _)) = &s.compiled {
                cp.invalidate_jit();
            }
        }
        for s in &self.same_tick_spawns {
            if let Some((cp, _)) = &s.compiled {
                cp.invalidate_jit();
            }
        }
        for live in &self.frame_stack {
            // SAFETY: `frame_stack` only retains live/suspended frames and Vm is single-threaded.
            let frame = unsafe { &*live.ptr };
            if let Some(cp) = &frame.cproc {
                cp.invalidate_jit();
            }
        }
    }

    #[allow(dead_code)]
    pub(crate) fn set_proc_override(&mut self, ty: NodeIndex, sym: Sym, func: crate::compat::NativeFn) {
        self.overrides.insert((ty, sym), func);
        for entry in &mut self.proc_entries {
            if entry.ty == ty && entry.sym == sym {
                entry.has_override = true;
            }
        }
        self.invalidate_all_jit();
    }

    pub(crate) fn invalidate_structural_procs(
        &mut self,
        affected_types: &crate::fast::HashSet<NodeIndex>,
        names: &crate::fast::HashSet<&'static str>,
    ) {
        if !affected_types.is_empty() {
            self.recompute_method_layout();
        }
        if names.is_empty() {
            return;
        }
        self.invalidate_all_jit();
        let root = self.tree.root().index();
        let has_non_root_affected = affected_types.iter().any(|&t| t != root);
        let name_syms: HashSet<Sym> = names.iter().filter_map(|n| self.sym_opt(n)).collect();
        self.caches.procs.borrow_mut().retain(|(_, s), _| !name_syms.contains(s));
        self.proc_dispatch.retain(|(_, s), _| !name_syms.contains(s));
        self.proc_dispatch_l1.fill((u32::MAX, 0, 0));
        for cp in self.compiled_procs.values().flatten() {
            cp.clear_call_ics_for(names);
            if names.contains(cp.pname) {
                cp.parent_entry.clear();
            }
        }
        for entry in &self.proc_entries {
            if let Some(cp) = &entry.compiled {
                cp.clear_call_ics_for(names);
                if names.contains(cp.pname) {
                    cp.parent_entry.clear();
                }
            }
        }
        for s in &self.spawns {
            if let Some((cp, _)) = &s.compiled {
                cp.clear_call_ics_for(names);
                if names.contains(cp.pname) {
                    cp.parent_entry.clear();
                }
            }
        }
        for live in &self.frame_stack {
            // SAFETY: `frame_stack` only retains live/suspended frames, and
            // `invalidate_structural_procs` runs between ticks on the world thread.
            let frame = unsafe { &*live.ptr };
            if let Some(cp) = &frame.cproc {
                cp.clear_call_ics_for(names);
                if names.contains(cp.pname) {
                    cp.parent_entry.clear();
                }
            }
        }
        self.clear_same_tick_spawn_ics(names);
        let can_recompile_callers = has_non_root_affected && !crate::compiled_cache::ast_pruning_enabled();
        let stale_compiled: Vec<(NodeIndex, usize, &'static str)> = self
            .compiled_procs
            .iter()
            .filter_map(|(&(t, i, n), opt_cp)| {
                if can_recompile_callers
                    && opt_cp.as_ref().is_some_and(|cp| cp.has_global_call_ic_for(names))
                {
                    return Some((t, i, n));
                }
                if !names.contains(n) {
                    return None;
                }
                let changed = affected_types.contains(&t)
                    || match (opt_cp, self.active_proc_at(t, i, n)) {
                        (Some(cp), Some(active)) => !std::ptr::eq(cp.version, active),
                        _ => true,
                    };
                changed.then_some((t, i, n))
            })
            .collect();
        for key in stale_compiled {
            self.compiled_procs.remove(&key);
        }
        if can_recompile_callers {
            for entry in &mut self.proc_entries {
                if entry
                    .compiled
                    .as_ref()
                    .is_some_and(|cp| cp.has_global_call_ic_for(names))
                {
                    entry.stale = true;
                }
            }
        }
        self.invalidate_proc_settings(names);
    }

    pub(crate) fn invalidate_proc_settings(&mut self, names: &HashSet<&'static str>) {
        self.invalidate_all_jit();
        self.no_wait_cache.clear();
        self.del_may_sleep_cache.clear();
        // Inline caches, including ones in sleeping callers, retain stable
        // entry IDs. Descendants may inherit a patched waitfor setting.
        for entry in &mut self.proc_entries {
            if names.contains(entry.pname) { entry.stale = true; }
        }
        self.caches.verb_settings.get_mut().clear();
        self.caches.type_verbs.get_mut().clear();
        self.caches.resolved_verbs.get_mut().clear();
        self.caches.native_mirror.clear();
        self.patch_proc_names(names);
        self.builtin_overridden.retain(|name,_| !names.contains(name));
        self.world_tick_cache = None;
        self.stat_defined = None;
    }

    #[inline]
    pub(crate) fn refresh_entry(&mut self, id: u32) {
        if !self.proc_entries[id as usize].stale { return; }
        self.refresh_entry_slow(id);
    }

    #[cold]
    fn refresh_entry_slow(&mut self, id: u32) {
        let entry = &self.proc_entries[id as usize];
        let (ty, idx, name) = (entry.ty, entry.idx, entry.pname);
        let Some(pv) = self.active_proc_at(ty, idx, name) else {
            let entry = &mut self.proc_entries[id as usize];
            entry.stale = false;
            entry.has_code = false;
            entry.is_user_empty = true;
            entry.is_mob_new = false;
            entry.no_wait = false;
            entry.compiled = None;
            return;
        };
        let has_code = pv.code.is_some();
        let is_user_empty = !has_code && !pv.location.is_builtins();
        let is_mob_new = !has_code && !is_user_empty && name == "New" && self.type_path(ty) == "/mob";
        let no_wait = has_code && self.no_wait(ty, idx, name);
        let compiled = if has_code && self.vm_enabled { self.get_or_compile_proc(ty, idx, name) } else { None };
        let entry = &mut self.proc_entries[id as usize];
        entry.stale = false;
        entry.has_code = has_code;
        entry.is_user_empty = is_user_empty;
        entry.is_mob_new = is_mob_new;
        entry.no_wait = no_wait;
        entry.compiled = compiled;
    }

    pub(crate) fn resolve_proc_entry(
        &mut self,
        ty: NodeIndex,
        idx: usize,
        sym: Sym,
        pname: &'static str,
    ) -> u32 {
        if let Some(&id) = self.proc_ids.get(&(ty, idx, sym)) {
            return id;
        }
        let pv = self.active_proc_at(ty, idx, pname).unwrap();
        let has_code = pv.code.is_some();
        let is_user_empty = !has_code && !pv.location.is_builtins();
        let is_mob_new = !has_code && !is_user_empty && pname == "New" && self.type_path(ty) == "/mob";
        let has_override = !self.overrides.is_empty() && self.overrides.contains_key(&(ty, sym));
        let no_wait = if has_code { self.no_wait(ty, idx, pname) } else { false };
        let compiled = if has_code && self.vm_enabled {
            self.get_or_compile_proc(ty, idx, pname)
        } else {
            None
        };
        let id = self.proc_entries.len() as u32;
        self.proc_entries.push(CompiledProcEntry {
            ty,
            idx,
            sym,
            pname,
            stale: false,
            has_code,
            is_user_empty,
            is_mob_new,
            no_wait,
            has_override,
            compiled,
        });
        self.proc_ids.insert((ty, idx, sym), id);
        id
    }

    #[inline]
    pub(crate) fn invoke_resolved_pos(
        &mut self,
        ty: NodeIndex,
        idx: usize,
        sym: Sym,
        pname: &'static str,
        src: Value,
        usr: Value,
        args: &[Value],
    ) -> RtResult<Value> {
        let id = self.resolve_proc_entry(ty, idx, sym, pname);
        self.invoke_proc_entry_pos(id, src, usr, args)
    }

    #[inline]
    pub(crate) fn invoke_proc_entry_pos(
        &mut self,
        proc_id: u32,
        src: Value,
        usr: Value,
        pos: &[Value],
    ) -> RtResult<Value> {
        self.refresh_entry(proc_id);
        let (ty, idx, pname, has_code, is_user_empty, is_mob_new, no_wait, has_override, cp_ptr) = {
            let e = &self.proc_entries[proc_id as usize];
            (
                e.ty,
                e.idx,
                e.pname,
                e.has_code,
                e.is_user_empty,
                e.is_mob_new,
                e.no_wait,
                e.has_override,
                e.compiled.as_deref().map_or(std::ptr::null(), |p| p as *const crate::vm_code::CProc),
            )
        };
        if !has_code {
            if has_override || trace_active() {
                return self.invoke_args(ty, idx, pname, src, usr, CallArgs::Pos(pos));
            }
            if is_user_empty {
                if self.recursion_too_deep() {
                    return self.fail_recursion(ty, pname, src, usr);
                }
                return self.end_proc(Value::Null);
            }
            if is_mob_new {
                return self.invoke_pos(ty, idx, pname, src, usr, pos);
            }
            return self.native_method_pos_checked(&src, pname, pos, usr, true);
        }
        if has_override || trace_active() || proc_stats_enabled() {
            return self.invoke_args(ty, idx, pname, src, usr, CallArgs::Pos(pos));
        }
        if no_wait && self.in_task() {
            if !cp_ptr.is_null() && self.vm_enabled {
                let cp = self.proc_entries[proc_id as usize].compiled.clone().unwrap();
                let owned = pos.to_vec();
                let res = self.run_task(move |vm| {
                    vm.enter_waitfor();
                    vm.export_dot_next = true;
                    vm.invoke_compiled_pos(proc_id, ty, idx, pname, cp, src, usr, &owned)
                });
                return self.finish_no_wait_task(res);
            }
            return self.invoke_args(ty, idx, pname, src, usr, CallArgs::Pos(pos));
        }
        if !cp_ptr.is_null() && self.vm_enabled {
            // SAFETY: `self.proc_entries[proc_id].compiled` is immutable during the frameless
            // fast paths (none of them re-enter DM code, allocate procs, or mutate `proc_entries`).
            let cp_ref = unsafe { &*cp_ptr };
            if let Some(res) = self.try_invoke_compiled_pos_frameless(ty, pname, cp_ref, &src, &usr, pos)? {
                return Ok(res);
            }
            let cp = self.proc_entries[proc_id as usize].compiled.clone().unwrap();
            return self.invoke_compiled_pos_framed(proc_id, ty, idx, pname, cp, src, usr, pos);
        }
        self.invoke_body_args(ty, idx, pname, src, usr, CallArgs::Pos(pos))
    }

    pub(crate) fn invoke_proc_entry_args(
        &mut self,
        proc_id: u32,
        src: Value,
        usr: Value,
        args: CallArgs<'_>,
    ) -> RtResult<Value> {
        self.refresh_entry(proc_id);
        let (ty, idx, pname, has_code, is_user_empty, is_mob_new, no_wait, has_override, compiled) = {
            let e = &self.proc_entries[proc_id as usize];
            (e.ty, e.idx, e.pname, e.has_code, e.is_user_empty, e.is_mob_new, e.no_wait, e.has_override, e.compiled.clone())
        };
        if !has_code {
            if has_override || trace_active() {
                return self.invoke_args(ty, idx, pname, src, usr, args);
            }
            if is_user_empty {
                if self.recursion_too_deep() {
                    return self.fail_recursion(ty, pname, src, usr);
                }
                return self.end_proc(Value::Null);
            }
            if is_mob_new {
                return self.invoke_args(ty, idx, pname, src, usr, args);
            }
            return match args {
                CallArgs::Pos(s) => self.native_method_pos_checked(&src, pname, s, usr, true),
                CallArgs::Named(v) => self.native_method_named_checked(&src, pname, v, usr, true),
            };
        }
        if has_override || trace_active() || proc_stats_enabled() {
            return self.invoke_args(ty, idx, pname, src, usr, args);
        }
        if no_wait && self.in_task() {
            if let Some(cp) = compiled {
                if self.vm_enabled {
                    let named = args.into_named();
                    let res = self.run_task(move |vm| {
                        vm.enter_waitfor();
                        vm.export_dot_next = true;
                        vm.invoke_compiled_args(proc_id, ty, idx, pname, cp, src, usr, CallArgs::Named(named))
                    });
                    return self.finish_no_wait_task(res);
                }
            }
            return self.invoke_args(ty, idx, pname, src, usr, args);
        }
        if let Some(cp) = compiled {
            if self.vm_enabled {
                return self.invoke_compiled_args(proc_id, ty, idx, pname, cp, src, usr, args);
            }
        }
        self.invoke_body_args(ty, idx, pname, src, usr, args)
    }

    fn invoke_args(
        &mut self,
        ty: NodeIndex,
        idx: usize,
        name: &str,
        src: Value,
        usr: Value,
        args: CallArgs<'_>,
    ) -> RtResult<Value> {
        // DMRUN_TRACE=orbit,ui_interact: log calls of procs whose name or type matches,
        // and what they return.
        if let Some(full) = traced(|| format!("{}/{}", self.type_path(ty).trim_end_matches('/'), name)) {
            let a: Vec<String> = match &args {
                CallArgs::Pos(s) => s.iter().map(|v| format!("{v:?}").chars().take(80).collect()).collect(),
                CallArgs::Named(v) => v.iter().map(|(_, v)| format!("{v:?}").chars().take(80).collect()).collect(),
            };
            eprintln!("[trace] {full} src={} usr={} args=[{}] depth={}", self.flat(&src), self.flat(&usr), a.join(", "), self.depth);
            let depth = self.depth;
            let r = self.invoke_untraced_args(ty, idx, name, src, usr, args);
            match &r {
                Ok(v) => eprintln!("[trace] <- {full} = {} depth={depth}", format!("{v:?}").chars().take(80).collect::<String>()),
                Err(e) => eprintln!("[trace] <- {full} error: {} depth={depth}", e.msg),
            }
            return r;
        }
        self.invoke_untraced_args(ty, idx, name, src, usr, args)
    }

    fn invoke_untraced_args(
        &mut self,
        ty: NodeIndex,
        idx: usize,
        name: &str,
        src: Value,
        usr: Value,
        args: CallArgs<'_>,
    ) -> RtResult<Value> {
        let Some(pname) = self.proc_static_name(ty, name) else {
            return self.end_proc(Value::Null);
        };
        if !self.overrides.is_empty() {
            let sym = self.intern(pname);
            if let Some(native) = self.overrides.get(&(ty, sym)).copied() {
                let named = args.into_named();
                if let Some(v) = native(self, &named)? {
                    return Ok(v);
                }
                return self.invoke_untraced_after_override(ty, idx, pname, src, usr, CallArgs::Named(named));
            }
        }
        self.invoke_untraced_after_override(ty, idx, pname, src, usr, args)
    }

    fn invoke_untraced_after_override(
        &mut self,
        ty: NodeIndex,
        idx: usize,
        pname: &'static str,
        src: Value,
        usr: Value,
        args: CallArgs<'_>,
    ) -> RtResult<Value> {
        let Some(pv) = self.active_proc_at(ty, idx, pname) else {
            return self.end_proc(Value::Null);
        };
        if pv.code.is_none() {
            if !pv.location.is_builtins() {
                if self.recursion_too_deep() {
                    return self.fail_recursion(ty, pname, src, usr);
                }
                return self.end_proc(Value::Null);
            }
            // BYOND's built-in /mob/New continues to /atom/New. Without this,
            // a user-defined /mob/New calling ..() stops at the native stub.
            if pname == "New" && self.type_path(ty) == "/mob" {
                if let Some((parent, index)) = self.parent_proc(ty, idx, pname) {
                    return self.invoke_args(parent, index, pname, src, usr, args);
                }
            }
            return match args {
                CallArgs::Pos(s) => self.native_method_pos_checked(&src, pname, s, usr, true),
                CallArgs::Named(v) => self.native_method_named_checked(&src, pname, v, usr, true),
            };
        }
        if self.in_task() && self.no_wait(ty, idx, pname) {
            let named = args.into_named();
            // `set waitfor = FALSE`: if the callee sleeps, the caller resumes now.
            // If it sleeps, the caller gets its `.` as of that moment.
            let res = self.run_task(move |vm| {
                vm.enter_waitfor();
                vm.invoke_body_exporting_dot(ty, idx, pname, src, usr, named)
            });
            return self.finish_no_wait_task(res);
        }
        self.invoke_body_args(ty, idx, pname, src, usr, args)
    }

    #[inline]
    fn finish_no_wait_task(&mut self, result: Option<RtResult<Value>>) -> RtResult<Value> {
        let res = match result {
            Some(r) => r?,
            None => {
                let dot = self.suspend_dot.take().unwrap_or(Value::Null);
                self.gc_release(&dot);
                dot
            }
        };
        if self.caches.early_input_views.has_pending_task_moves()
            && self.yielders.len() == 1
            && !self.continuing_pass()
            && self.tick_start.elapsed() < self.scheduler_slice_budget()
        {
            self.flush_task_early_views();
        }
        Ok(res)
    }

    /// The closest explicit waitfor setting applies through proc overrides.
    pub(crate) fn no_wait(&mut self, ty: NodeIndex, idx: usize, name: &'static str) -> bool {
        if let Some(b) = self.no_wait_cache.get(&(ty, idx, name)) {
            return *b;
        }
        let mut body = Some((ty, idx));
        let mut found = false;
        while let Some((owner, index)) = body {
            if let Some(value) = self.active_proc_at(owner, index, name).and_then(|pv| pv.code.as_ref())
                .and_then(|code| code.iter().find_map(|st| match &st.elem {
                    Statement::Setting { name, value, .. } if name.as_str() == "waitfor" => {
                        Some(matches!(value.as_term(), Some(Term::Int(0)) | Some(Term::Null)))
                    }
                    _ => None,
                }))
            {
                found = value;
                break;
            }
            body = self.parent_proc(owner, index, name);
        }
        self.no_wait_cache.insert((ty, idx, name), found);
        found
    }

    pub(super) fn invoke_body_exporting_dot(
        &mut self,
        ty: NodeIndex,
        idx: usize,
        pname: &'static str,
        src: Value,
        usr: Value,
        args: Vec<(Option<String>, Value)>,
    ) -> RtResult<Value> {
        self.export_dot_next = true;
        self.invoke_body_args(ty, idx, pname, src, usr, CallArgs::Named(args))
    }

    #[inline]
    fn try_invoke_compiled_pos_frameless(
        &mut self,
        ty: NodeIndex,
        pname: &'static str,
        cp: &crate::vm_code::CProc,
        src: &Value,
        usr: &Value,
        pos: &[Value],
    ) -> RtResult<Option<Value>> {
        if self.recursion_too_deep() {
            return self.fail_recursion(ty, pname, src.clone(), usr.clone()).map(Some);
        }
        #[cfg(feature = "jit")]
        let mut tried_jit = false;
        #[cfg(feature = "jit")]
        if cp.jit_state.get() == crate::vm_code::JIT_STATE_READY
            && !self.export_dot_next
            && !cp.is_operator_dot_src
            && !self.profile.enabled
            && !proc_stats_enabled()
            && !self.has_gc_pending()
        {
            tried_jit = true;
            if let Some(value) = self.try_exec_jit_frameless(cp, src, usr, pos) {
                let _ = self.next_frame_id();
                return self.end_proc(value).map(Some);
            }
        }
        if (cp.field_getter.is_some() || cp.numeric_leaf) && pos.is_empty() && !self.export_dot_next
            && !cp.is_operator_dot_src
            && !self.profile.enabled && !proc_stats_enabled() && !native_stats_enabled()
            && !self.has_runnable_gc() && self.budget < 1_999_999_936 && self.budget % 65_536 < 65_472
        {
            let direct = src.as_ref().and_then(|id| self.obj(id)).filter(|o| matches!(src, Value::Ref(_))
                && o.kind != Kind::World && !self.has_type_flag(o.ty, tflags::PIXLOC | tflags::SAVEFILE | tflags::VECTOR));
            if let Some(obj) = direct {
                let result = if let Some(name) = cp.field_getter {
                    obj.vars.get_sym(name).filter(|v| !matches!(v, Value::LazyEmptyList)).map(|v| (self.live(v.clone()), 1))
                } else {
                    self.numeric_leaf_result(cp, obj)
                };
                if let Some((value, statements)) = result {
                    let _ = self.next_frame_id();
                    cp.call_count.set(cp.call_count.get().saturating_add(1));
                    self.budget += statements;
                    self.vm_stats.vm_calls += 1;
                    let rooted = |v: &Value| match v {
                        Value::Ref(id) | Value::Icon(id) => self.gc_counts.as_ref()
                            .is_some_and(|counts| counts.count(*id) != 0),
                        _ => !v.is_gc(),
                    };
                    let (keep_src, keep_usr) = (!rooted(src), !rooted(usr));
                    if keep_src { self.gc_retain(src); }
                    if keep_usr { self.gc_retain(usr); }
                    self.gc_retain(&value);
                    if keep_src { self.gc_release(src); }
                    if keep_usr { self.gc_release(usr); }
                    self.gc_release(&value);
                    return self.end_proc(value).map(Some);
                }
            }
        }
        if let Some(mutator) = cp.leaf_mutator {
            if pos.len() <= cp.fixed_params
                && !self.export_dot_next
                && !self.profile.enabled
                && !proc_stats_enabled()
                && !native_stats_enabled()
                && !self.has_runnable_gc()
                && self.budget < 1_999_999_936
                && self.budget % 65_536 < 65_472
            {
                #[cfg(feature = "jit")]
                if !tried_jit
                    && crate::vm_code::jit_enabled()
                    && cp.jit_state.get() == crate::vm_code::JIT_STATE_UNCOMPILED
                    && cp.call_count.get().saturating_add(1) >= crate::vm_code::jit_threshold()
                    && !self.has_gc_pending()
                {
                    tried_jit = true;
                    if let Some(value) = self.try_exec_jit_frameless(cp, src, usr, pos) {
                        let _ = self.next_frame_id();
                        return self.end_proc(value).map(Some);
                    }
                }
                let rhs = match mutator.rhs {
                    crate::vm_code::MutatorRhs::Param(i) => match pos.get(i as usize) {
                        Some(Value::Num(n)) => Some(*n),
                        _ => None,
                    },
                    crate::vm_code::MutatorRhs::Const(k) => Some(k),
                };
                if let (Value::Ref(id), Some(rhs)) = (src, rhs) {
                    let id = *id;
                    let aop = match mutator.op {
                        crate::vm_code::MutatorOp::Assign => None,
                        crate::vm_code::MutatorOp::Add => Some(AssignOp::AddAssign),
                        crate::vm_code::MutatorOp::Sub => Some(AssignOp::SubAssign),
                        crate::vm_code::MutatorOp::Mul => Some(AssignOp::MulAssign),
                    };
                    if let Some(new_val) = self.vm_try_pure_num_field_update(cp, mutator.field_ic as usize, id, rhs, aop) {
                        let _ = self.next_frame_id();
                        cp.call_count.set(cp.call_count.get().saturating_add(1));
                        cp.heat.set(cp.heat.get().saturating_add(1));
                        self.budget += 1;
                        self.vm_stats.vm_calls += 1;
                        let rooted = |v: &Value| match v {
                            Value::Ref(oid) | Value::Icon(oid) => self.gc_counts.as_ref()
                                .is_some_and(|counts| counts.count(*oid) != 0),
                            _ => !v.is_gc(),
                        };
                        let (keep_src, keep_usr) = (!rooted(src), !rooted(usr));
                        if keep_src { self.gc_retain(src); }
                        if keep_usr { self.gc_retain(usr); }
                        if keep_src { self.gc_release(src); }
                        if keep_usr { self.gc_release(usr); }
                        let ret = if mutator.return_new { Value::Num(new_val) } else { Value::Null };
                        return self.end_proc(ret).map(Some);
                    }
                }
            }
        }
        if cp.pure_leaf
            && pos.len() <= cp.fixed_params
            && !cp.is_operator_dot_src
            && !self.profile.enabled
            && !proc_stats_enabled()
            && !self.export_dot_next
            && !self.has_runnable_gc()
            && self.budget < 1_999_999_936
            && self.budget % 65_536 < 65_472
        {
            // Larger read-only leaves (> 12 ops, e.g. geometry helpers) promote to Cranelift JIT
            // once hot while running framelessly in `pure_leaf_result` when cold or rejected.
            #[cfg(feature = "jit")]
            if !tried_jit
                && cp.main.code.len() > 12
                && crate::vm_code::jit_enabled()
                && cp.jit_state.get() != crate::vm_code::JIT_STATE_REJECTED
                && !self.has_gc_pending()
            {
                tried_jit = true;
                if let Some(value) = self.try_exec_jit_frameless(cp, src, usr, pos) {
                    let _ = self.next_frame_id();
                    return self.end_proc(value).map(Some);
                }
            }
            if let Some((value, statements)) = self.pure_leaf_result(cp, src, usr, pos) {
                let _ = self.next_frame_id();
                cp.call_count.set(cp.call_count.get().saturating_add(1));
                cp.heat.set(cp.heat.get().saturating_add(1));
                self.budget += statements;
                self.vm_stats.vm_calls += 1;
                if value.is_gc() {
                    self.gc_retain(&value);
                    self.gc_release(&value);
                }
                return self.end_proc(value).map(Some);
            }
        }
        #[cfg(feature = "jit")]
        if !tried_jit
            && !self.export_dot_next
            && !cp.is_operator_dot_src
            && !self.profile.enabled
            && !proc_stats_enabled()
            && !self.has_gc_pending()
        {
            if let Some(value) = self.try_exec_jit_frameless(cp, src, usr, pos) {
                let _ = self.next_frame_id();
                return self.end_proc(value).map(Some);
            }
        }
        Ok(None)
    }

    fn invoke_compiled_pos(
        &mut self,
        proc_id: u32,
        ty: NodeIndex,
        idx: usize,
        pname: &'static str,
        cp: Rc<crate::vm_code::CProc>,
        src: Value,
        usr: Value,
        pos: &[Value],
    ) -> RtResult<Value> {
        if let Some(res) = self.try_invoke_compiled_pos_frameless(ty, pname, &cp, &src, &usr, pos)? {
            return Ok(res);
        }
        self.invoke_compiled_pos_framed(proc_id, ty, idx, pname, cp, src, usr, pos)
    }

    fn invoke_compiled_pos_framed(
        &mut self,
        proc_id: u32,
        ty: NodeIndex,
        idx: usize,
        pname: &'static str,
        cp: Rc<crate::vm_code::CProc>,
        src: Value,
        usr: Value,
        pos: &[Value],
    ) -> RtResult<Value> {
        let mut f = self.new_frame(src, usr);
        f.proc = Some((ty, idx, pname));
        if cp.is_operator_dot_src {
            f.dot = f.src.clone();
        }
        let fixed_count = cp.fixed_params;
        if cp.pure_leaf
            && pos.len() <= fixed_count
            && !cp.is_operator_dot_src
            && !self.profile.enabled
            && !proc_stats_enabled()
            && !self.export_dot_next
            && !self.has_runnable_gc()
        {
            if cp.num_slots > 0 {
                let mut slots = self.take_value_vec(cp.num_slots as usize);
                for i in 0..fixed_count {
                    slots.push(pos.get(i).cloned().unwrap_or(Value::Null));
                }
                if slots.len() < cp.num_slots as usize {
                    slots.resize(cp.num_slots as usize, Value::Null);
                }
                f.slot_locals = slots;
            }
            for i in 0..fixed_count {
                f.set_slot_declared(i);
            }
            f.cproc = Some(cp.clone());
            self.depth += 1;
            self.call_stack.push((ty, pname));
            let r = self.exec_cproc(&mut f, &cp);
            self.call_stack.pop();
            self.depth -= 1;
            self.recycle_value_vec(std::mem::take(&mut f.slot_locals));
            self.gc_release(&f.dot);
            return match r {
                Ok(_) => self.end_proc(f.dot),
                Err(error) => self.end_failed_proc(&mut f, ty, pname, error),
            };
        }
        if !cp.param_has_code && pos.len() <= fixed_count {
            // Slots own fixed arguments. Push fixed params directly before
            // zero-filling remaining locals to avoid writing & dropping Nulls.
            if cp.num_slots > 0 {
                let mut slots = self.take_value_vec(cp.num_slots as usize);
                for (i, default) in cp.param_defaults.iter().enumerate() {
                    let value = pos.get(i).unwrap_or(&Value::Null);
                    slots.push(match (value, default) {
                        (Value::Null, Some(crate::vm_code::ParamDefault::Literal(v))) => v.clone(),
                        (value, _) => value.clone(),
                    });
                    f.set_slot_declared(i);
                }
                if slots.len() < cp.num_slots as usize {
                    slots.resize(cp.num_slots as usize, Value::Null);
                }
                f.slot_locals = slots;
            }
            f.arg_params = fixed_count;
        } else {
            if cp.num_slots > 0 {
                let mut slots = self.take_value_vec(cp.num_slots as usize);
                slots.resize(cp.num_slots as usize, Value::Null);
                f.slot_locals = slots;
            }
            if fixed_count > 0 || !pos.is_empty() {
                let need = fixed_count.max(pos.len());
                let mut all_args = self.take_value_vec(need);
                for i in 0..fixed_count {
                    all_args.push(pos.get(i).cloned().unwrap_or(Value::Null));
                }
                if pos.len() > fixed_count {
                    all_args.extend(pos[fixed_count..].iter().cloned());
                }
                f.args = all_args;
            }
        }
        f.cproc = Some(cp.clone());
        self.run_compiled_frame(proc_id, ty, pname, f, cp)
    }

    fn invoke_compiled_args(
        &mut self,
        proc_id: u32,
        ty: NodeIndex,
        idx: usize,
        pname: &'static str,
        cp: Rc<crate::vm_code::CProc>,
        src: Value,
        usr: Value,
        args: CallArgs<'_>,
    ) -> RtResult<Value> {
        match args {
            CallArgs::Pos(pos) => self.invoke_compiled_pos(proc_id, ty, idx, pname, cp, src, usr, pos),
            CallArgs::Named(named_args) => {
                if self.recursion_too_deep() {
                    return self.fail_recursion(ty, pname, src, usr);
                }
                let mut f = self.new_frame(src, usr);
                f.proc = Some((ty, idx, pname));
                if cp.is_operator_dot_src {
                    f.dot = f.src.clone();
                }
                let fixed_count = cp.fixed_params;
                if cp.num_slots > 0 {
                    let mut slots = self.take_value_vec(cp.num_slots as usize);
                    slots.resize(cp.num_slots as usize, Value::Null);
                    f.slot_locals = slots;
                }
                let mut values = self.take_value_vec(fixed_count.max(named_args.len()));
                let mut named = HashMap::default();
                for (name, value) in named_args {
                    match name {
                        Some(name) => { named.insert(name, value); }
                        None => values.push(value),
                    }
                }
                if values.len() < fixed_count {
                    values.resize(fixed_count, Value::Null);
                }
                if !named.is_empty() {
                    for (slot, sym) in values.iter_mut().zip(cp.slot_syms.iter()).take(fixed_count) {
                        if let Some(value) = named.remove(self.sym_str(*sym)) {
                            *slot = value;
                        }
                    }
                    if let Some((bad, _)) = named.into_iter().next() {
                        self.recycle_value_vec(std::mem::take(&mut f.slot_locals));
                        self.recycle_value_vec(values);
                        return err(format!("bad arg name '{bad}'"));
                    }
                }
                f.args = values;
                f.cproc = Some(cp.clone());
                self.run_compiled_frame(proc_id, ty, pname, f, cp)
            }
        }
    }

    fn run_compiled_frame(
        &mut self,
        proc_id: u32,
        ty: NodeIndex,
        pname: &'static str,
        mut f: Frame,
        cp: Rc<crate::vm_code::CProc>,
    ) -> RtResult<Value> {
        if std::mem::take(&mut self.export_dot_next) {
            // `waitfor = FALSE`: expose the pinned `f.dot` in the frame that runs `exec_cproc`.
            let ptr: *const Value = &f.dot;
            if let Some(ctx) = self.yielders.last_mut() {
                ctx.set_dot(ptr);
            }
        }
        self.depth += 1;
        self.call_stack.push((ty, pname));
        let fixed_count = cp.fixed_params;
        let frame_guard = if f.arg_params == fixed_count {
            LiveFrameGuard::register(self, &mut f)
        } else if !cp.param_has_code {
            // Literals cannot observe a partially initialized frame or suspend.
            // Move arguments directly into their owning slots before rooting them.
            for (i, default) in cp.param_defaults.iter().enumerate() {
                let given = std::mem::replace(&mut f.args[i], Value::Null);
                f.slot_locals[i] = match (given, default) {
                    (Value::Null, Some(crate::vm_code::ParamDefault::Literal(v))) => v.clone(),
                    (value, _) => value,
                };
                f.set_slot_declared(i);
            }
            f.arg_params = fixed_count;
            LiveFrameGuard::register(self, &mut f)
        } else {
            let guard = LiveFrameGuard::register(self, &mut f);
            for i in 0..fixed_count {
                let given = f.args[i].clone();
                f.set_slot_declared(i);
                if matches!(given, Value::Null) {
                    if let Some(default) = &cp.param_defaults[i] {
                        f.implied = cp.slot_types[i];
                        let result = self.vm_default_arg(&mut f, &cp, default);
                        f.implied = None;
                        match result {
                            Ok(v) => {
                                f.args[i] = v.clone();
                                self.sync_arg_item(&f, i, &v);
                                self.gc_retain(&v);
                                f.slot_locals[i] = v;
                            }
                            Err(error) => {
                                guard.unregister();
                                self.call_stack.pop();
                                self.depth -= 1;
                                self.recycle_value_vec(std::mem::take(&mut f.slot_locals));
                                self.recycle_value_vec(std::mem::take(&mut f.args));
                                return self.end_failed_proc(&mut f, ty, pname, error);
                            }
                        }
                    } else {
                        f.slot_locals[i] = given;
                    }
                } else {
                    f.slot_locals[i] = given;
                }
                f.arg_params = i + 1;
            }
            guard
        };
        let r = if self.profile.enabled || proc_stats_enabled() {
            self.measure_proc_id(proc_id, ty, pname, |vm| vm.exec_cproc(&mut f, &cp))
        } else {
            self.exec_cproc(&mut f, &cp)
        };
        frame_guard.unregister();
        self.call_stack.pop();
        self.depth -= 1;
        self.recycle_value_vec(std::mem::take(&mut f.slot_locals));
        self.recycle_value_vec(std::mem::take(&mut f.args));
        match r {
            Ok(_) => self.end_proc(f.dot),
            Err(e) => self.end_failed_proc(&mut f, ty, pname, e),
        }
    }

    pub(super) fn invoke_body_args(
        &mut self,
        ty: NodeIndex,
        idx: usize,
        pname: &'static str,
        src: Value,
        usr: Value,
        args: CallArgs<'_>,
    ) -> RtResult<Value> {
        let name = pname;
        let Some(pv) = self.active_proc_at(ty, idx, name) else {
            return self.end_proc(Value::Null);
        };
        let Some(code) = pv.code.as_ref() else {
            return self.end_proc(Value::Null);
        };
        if self.recursion_too_deep() {
            return self.fail_recursion(ty, pname, src, usr);
        }
        let compiled = if self.vm_enabled {
            self.get_or_compile_proc(ty, idx, pname)
        } else {
            None
        };
        let mut f = self.new_frame(src, usr);
        f.proc = Some((ty, idx, pname));
        f.set_proc_version(Some(pv));
        if operator_defaults_dot_to_src(pname) {
            f.dot = f.src.clone();
        }
        if let Some(cp) = compiled {
            f.cproc = Some(cp.clone());
            let fixed_count = cp.fixed_params;
            if cp.num_slots > 0 {
                let mut slots = self.take_value_vec(cp.num_slots as usize);
                slots.resize(cp.num_slots as usize, Value::Null);
                f.slot_locals = slots;
            }
            match args {
                CallArgs::Pos(pos) => {
                    if fixed_count > 0 || !pos.is_empty() {
                        let mut all_args = self.take_value_vec(fixed_count.max(pos.len()));
                        for i in 0..fixed_count {
                            all_args.push(pos.get(i).cloned().unwrap_or(Value::Null));
                        }
                        if pos.len() > fixed_count {
                            all_args.extend(pos[fixed_count..].iter().cloned());
                        }
                        f.args = all_args;
                    }
                }
                CallArgs::Named(named_args) => {
                    let mut positional = Vec::new();
                    let mut named = HashMap::default();
                    for (n, v) in named_args {
                        match n {
                            Some(n) => { named.insert(n, v); }
                            None => positional.push(v),
                        }
                    }
                    let parameters = pv.parameters.iter().take_while(|p| p.name != "...");
                    let mut all_args: Vec<Value> = self.take_value_vec(fixed_count.max(positional.len()));
                    for p in parameters {
                        let index = all_args.len();
                        all_args.push(match named.remove(&p.name) {
                            Some(v) => v,
                            None => positional.get(index).cloned().unwrap_or(Value::Null),
                        });
                    }
                    if let Some((bad, _)) = named.into_iter().next() {
                        self.recycle_value_vec(std::mem::take(&mut f.slot_locals));
                        self.recycle_value_vec(all_args);
                        return err(format!("bad arg name '{bad}'"));
                    }
                    all_args.extend(positional.iter().skip(fixed_count).cloned());
                    f.args = all_args;
                }
            }
            return self.run_compiled_frame(u32::MAX, ty, pname, f, cp);
        }
        if self.vm_enabled {
            self.vm_stats.count("ast-context", "interpreted proc call");
        }
        if std::mem::take(&mut self.export_dot_next) {
            // This frame is the body of a `waitfor = FALSE` task: expose `.`.
            let ptr: *const Value = &f.dot;
            if let Some(ctx) = self.yielders.last_mut() {
                ctx.set_dot(ptr);
            }
        }

        let mut positional = Vec::new();
        let mut named = HashMap::default();
        for (n, v) in args.into_named() {
            match n {
                Some(n) => {
                    named.insert(n, v);
                }
                None => positional.push(v),
            }
        }
        // `...` marks variadic arguments; it is not itself a parameter slot.
        let parameters = pv.parameters.iter().take_while(|p| p.name != "...");
        let fixed_count = parameters.clone().count();
        let mut all_args: Vec<Value> = Vec::with_capacity(fixed_count.max(positional.len()));
        for p in parameters.clone() {
            let index = all_args.len();
            all_args.push(match named.remove(&p.name) {
                Some(v) => v,
                None => positional.get(index).cloned().unwrap_or(Value::Null),
            });
        }
        if let Some((bad, _)) = named.into_iter().next() {
            return err(format!("bad arg name '{bad}'"));
        }
        all_args.extend(positional.iter().skip(fixed_count).cloned());
        // Before a parameter is bound, its slot in args is the reference root.
        // Afterwards arg_params skips that slot and the local owns the count.
        f.args = all_args;
        f.arg_params = 0;
        // Default expressions execute in the new frame and may call or sleep.
        // Register it before evaluating them so pointers to earlier arguments
        // and suspended-frame scans can find it.
        self.depth += 1;
        self.call_stack.push((ty, pname));
        let frame_guard = LiveFrameGuard::register(self, &mut f);
        for (i, p) in parameters.enumerate() {
            let sym = self.intern(p.name.as_str());
            let given = f.args[i].clone();
            let declared = self.tree_path_type(&p.var_type.type_path);
            // A null argument, given or not, takes the default (BYOND). The
            // parameter is already in scope: `proc(x = x)` reads it (null).
            let v = match (&given, &p.default) {
                (Value::Null, Some(d)) => {
                    f.insert_local(sym, Value::Null);
                    f.implied = declared;
                    let result = self.eval(&mut f, d);
                    f.implied = None;
                    match result {
                        Ok(value) => value,
                        Err(error) => {
                            frame_guard.unregister();
                            self.call_stack.pop();
                            self.depth -= 1;
                            return self.end_failed_proc(&mut f, ty, pname, error);
                        }
                    }
                }
                _ => given.clone(),
            };
            if let Some(t) = declared {
                f.insert_local_type(sym, t);
            }
            f.args[i] = v.clone();
            self.sync_arg_item(&f, i, &v);
            f.insert_local(sym, v.clone());
            self.gc_release(&given);
            self.gc_retain(&v);
            f.arg_params = i + 1;
        }
        if self.debugger.is_some() {
            self.debug_on_proc_enter(ty, pname);
        }
        let r = if self.profile.enabled || proc_stats_enabled() {
            self.measure_proc(ty, pname, |vm| vm.exec_block(&mut f, code))
        } else {
            self.exec_block(&mut f, code)
        };
        frame_guard.unregister();
        self.call_stack.pop();
        self.depth -= 1;
        match r {
            Ok(_) => self.end_proc(f.dot),
            Err(e) => self.end_failed_proc(&mut f, ty, pname, e),
        }
    }

    #[inline(always)]
    pub(crate) fn end_proc(&mut self, dot: Value) -> RtResult<Value> {
        if self.depth < self.ended_callers.below { self.end_next_caller(dot) } else { Ok(dot) }
    }

    /// An error in a spawned block is reported in the name of its proc
    pub(crate) fn end_failed_spawn(&mut self, f: &mut Frame, e: Box<RtError>) -> RtResult<Value> {
        let Some((ty, _, pname)) = f.proc else { return Err(e) };
        // BYOND runs the catch and the rest of the proc here, that is not supported
        if f.in_try && !e.abort_fiber && !e.deleted_src_return {
            return Err(e);
        }
        self.end_failed_proc(f, ty, pname, e)
    }

    #[inline(always)]
    pub(crate) fn recursion_too_deep(&self) -> bool {
        (self.depth >= MAX_DEPTH || self.stack_is_low()) && self.recursion_is_limited()
    }

    #[inline(always)]
    pub(crate) fn stack_is_low(&self) -> bool {
        crate::tasks::stack_position() < self.stack_floor
    }

    #[inline(always)]
    pub(crate) fn native_stack_low(&self) -> bool {
        self.stack_is_low()
            && (!self.in_error_handler
                || crate::tasks::stack_position() < self.stack_floor.saturating_sub(crate::tasks::stack_reserve() / 2))
    }

    #[cold]
    fn recursion_is_limited(&self) -> bool {
        if self.native_stack_low() {
            return true;
        }
        let limit = if self.in_error_handler { MAX_DEPTH + ERROR_HANDLER_DEPTH } else { MAX_DEPTH };
        self.depth >= limit && (self.depth >= UNCHECKED_DEPTH || self.loop_checks())
    }

    fn loop_checks(&self) -> bool {
        self.obj(self.world).and_then(|w| w.vars.get(&self.syms, "loop_checks")).is_none_or(Value::truthy)
    }

    #[cold]
    fn fail_recursion(&mut self, ty: NodeIndex, pname: &'static str, src: Value, usr: Value) -> RtResult<Value> {
        self.export_dot_next = false;
        let mut f = self.new_frame(src, usr);
        err_stack_overflow().or_else(|e| self.end_failed_proc(&mut f, ty, pname, e))
    }

    /// A runtime error ends only the failing proc, and the caller receives its `.`.
    /// An `abort_fiber` error (stack overflow) ends all callers too, through nested
    /// tasks as well, so recursion loops never hang
    fn end_failed_proc(&mut self, f: &mut Frame, ty: NodeIndex, pname: &'static str, mut e: Box<RtError>) -> RtResult<Value> {
        if e.deleted_src_return {
            return Ok(std::mem::replace(&mut f.dot, Value::Null));
        }
        if e.trace.is_empty() {
            // Innermost frame: remember the DM call stack for the report.
            let mut frames: Vec<(NodeIndex, &str)> = self.call_stack.clone();
            frames.push((ty, pname));
            e.trace = frames.iter().rev().take(40).map(|(t, n)| stack_frame(self.type_path(*t), &self.proc_shown_name(*t, n))).collect();
            e.origin = self.error_origin(ty, pname, &f.src, &f.usr);
        }
        if !e.reported && (self.in_try() || e.abort_fiber && self.outer_try) {
            return Err(e);
        }
        self.report_failed_frame(&mut e, f, ty, pname);
        if !e.abort_fiber {
            return self.end_proc(std::mem::replace(&mut f.dot, Value::Null));
        }
        if self.depth + 1 < self.ended_callers.below {
            self.ended_callers.below = 0;
        }
        // The outermost proc goes on when world/Error() took the report
        if self.calls_below() > usize::from(e.handled) { Err(e) } else { Ok(std::mem::replace(&mut f.dot, Value::Null)) }
    }

    #[cold]
    fn end_next_caller(&mut self, dot: Value) -> RtResult<Value> {
        let ended = self.ended_callers;
        if self.depth + 1 < ended.below {
            self.ended_callers.below = 0;
        }
        if self.calls_below() <= usize::from(ended.handled) {
            return Ok(dot);
        }
        err_stack_overflow().map_err(|mut e| {
            (e.reported, e.handled) = (true, ended.handled);
            e
        })
    }

    /// The caller of an operator goes on with null when the recursion limit ended the callee
    pub(crate) fn callback_value(&mut self, result: RtResult<Value>) -> RtResult<Value> {
        match result {
            Err(mut e) if e.abort_fiber => {
                let f = self.new_frame(Value::Null, Value::Null);
                self.report_failed_frame(&mut e, &f, self.tree.root().index(), "");
                self.end_callers(e)?;
                Ok(Value::Null)
            }
            result => result,
        }
    }

    /// Too deep a recursion ended an operator, a Del() or a `spawn(-1)` block. As on BYOND the proc
    /// that started it runs on until its next call returns, then it ends with all its callers
    pub(crate) fn end_callers(&mut self, e: Box<RtError>) -> RtResult<()> {
        // Only one proc at a time may run on, or a double recursion never ends
        if self.ended_callers.below != 0 {
            return Err(e);
        }
        if self.calls_below() > 0 {
            self.ended_callers = EndedCallers { below: self.depth + 1, handled: e.handled };
        }
        Ok(())
    }

    pub(super) fn report_failed_frame(&mut self, e: &mut RtError, f: &Frame, ty: NodeIndex, pname: &str) {
        if e.reported {
            return;
        }
        let _roots = crate::gc::TemporaryRoots::new(self);
        self.gc_push_expression_root(f.dot.clone());
        self.gc_push_expression_root(f.src.clone());
        self.gc_push_expression_root(f.usr.clone());
        if let Some(thrown) = &e.thrown {
            self.gc_push_expression_root(thrown.clone());
        }
        let reach = self.error_reach;
        if e.abort_fiber && (self.try_depth > 0 || self.outer_try) {
            self.error_reach = reach.max(ErrorReach::Handler);
        }
        e.handled = self.runtime_error(e, ty, pname, &f.src, &f.usr);
        self.error_reach = reach;
        e.reported = true;
    }

    pub fn call_global_pub(&mut self, f: &mut Frame, name: &str, args: Vec<(Option<String>, Value)>) -> RtResult<Value> {
        self.call_global_on(f, Value::Null, name, args)
    }

    #[inline]
    pub(crate) fn resolve_root_user_proc_id(&mut self, sym: Sym) -> Option<u32> {
        let (idx, pname, mut proc_id) = *self.root_user_procs.get(&sym)?;
        if proc_id == u32::MAX {
            let root = self.tree.root().index();
            proc_id = self.resolve_proc_entry(root, idx, sym, pname);
            if let Some(entry) = self.root_user_procs.get_mut(&sym) {
                entry.2 = proc_id;
            }
        }
        Some(proc_id)
    }

    #[inline]
    pub(crate) fn call_global_native_pos(&mut self, f: &mut Frame, name: &str, args: &[Value]) -> RtResult<Value> {
        if let Some(value) = case_passthrough(name, args.first()) { return Ok(value); }
        if native_stats_enabled() {
            let t0 = std::time::Instant::now();
            let r = self.native_global_pos(f, name, args);
            let e = self.native_stats.entry(name.to_string()).or_default();
            e.0 += 1;
            e.1 += t0.elapsed();
            return r;
        }
        self.native_global_pos(f, name, args)
    }

    pub(super) fn call_global(&mut self, f: &mut Frame, name: &str, args: Vec<(Option<String>, Value)>) -> RtResult<Value> {
        self.call_global_on(f, Value::Null, name, args)
    }

    pub(super) fn call_global_on(&mut self, f: &mut Frame, src: Value, name: &str, args: Vec<(Option<String>, Value)>) -> RtResult<Value> {
        let sym = self.intern(name);
        if let Some(&(idx, pname, mut proc_id)) = self.root_user_procs.get(&sym) {
            if proc_id == u32::MAX {
                let root = self.tree.root().index();
                proc_id = self.resolve_proc_entry(root, idx, sym, pname);
                if let Some(entry) = self.root_user_procs.get_mut(&sym) {
                    entry.2 = proc_id;
                }
            }
            return self.invoke_proc_entry_args(proc_id, src, f.usr.clone(), CallArgs::Named(args));
        }
        if let Some(value) = case_passthrough(name, args.first().map(|(_, v)| v)) { return Ok(value); }
        if native_stats_enabled() {
            let t0 = std::time::Instant::now();
            let r = self.native_global(f, name, args);
            let e = self.native_stats.entry(name.to_string()).or_default();
            e.0 += 1;
            e.1 += t0.elapsed();
            return r;
        }
        self.native_global(f, name, args)
    }

}

fn case_passthrough(name: &str, first: Option<&Value>) -> Option<Value> {
    if matches!(name, "lowertext" | "uppertext") {
        return first.filter(|v| !matches!(v, Value::Text(_))).cloned();
    }
    None
}
