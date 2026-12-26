use super::*;
use dm::bits;

/// Plan for an implicit `for` loop without `in`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DatumLoop {
    /// Not a datum loop (atoms, `/client`, untyped, or `as <input_type>`).
    World,
    /// Uniterable datum-side type (`/image`, `/mutable_appearance`, `/dm_filter`,
    /// `/callee`, `/list`, `/alist`) that yields 0 items in O(1).
    Empty,
    /// Live scan over `ObjTable` iterable datums matching `ty`.
    Scan(NodeIndex),
}

fn empty_list_initializer(
    value: &dm::objtree::VarValue,
    implied_list: bool,
    builtin_list_new: bool,
) -> Option<crate::value::EmptyListInitializer> {
    use crate::value::EmptyListInitializer::{Constructor, Literal};
    use dm::ast::PathOp::Slash;

    if let Some(mut expr) = value.expression.as_ref() {
        // Parentheses preserve the initializer. Any follow chain can observe
        // or change the result and must be evaluated normally.
        while let Some(Term::Expr(inner)) = expr.as_term() {
            expr = inner;
        }
        return match expr.as_term() {
            Some(Term::List(items)) => items.is_empty().then_some(Literal),
            Some(Term::NewImplicit { args }) => {
                (builtin_list_new && implied_list && args.as_ref().is_none_or(|a| a.is_empty()))
                    .then_some(Constructor)
            }
            Some(Term::NewPrefab { prefab, args }) => {
                (builtin_list_new && args.as_ref().is_none_or(|a| a.is_empty())
                    && matches!(&prefab.path[..], [(Slash, name)] if name == "list")
                    && prefab.vars.is_empty()).then_some(Constructor)
            }
            _ => None,
        };
    }
    // A constant-only New is handled by const_value, which does not execute
    // constructors. Source new expressions above retain their AST.
    matches!(&value.constant, Some(Constant::List(items)) if items.is_empty()).then_some(Literal)
}

enum HotVarKind<'a> {
    Null,
    Num(f32),
    Text(&'a str),
    Resource(&'a str),
    Const(&'a Constant),
    PrefabExpr(&'a dm::ast::Prefab),
    EmptyList,
}

fn classify_const_expr(expr: &Expression) -> Option<HotVarKind<'_>> {
    match expr {
        Expression::Base { term, follow } => {
            if follow.is_empty() {
                return match &term.elem {
                    Term::Null => Some(HotVarKind::Null),
                    Term::Int(i) => Some(HotVarKind::Num(*i as f32)),
                    Term::Float(f) => Some(HotVarKind::Num(*f)),
                    Term::As(input) => Some(HotVarKind::Num(input.bits() as f32)),
                    Term::String(s) => Some(HotVarKind::Text(s.as_str())),
                    Term::Resource(r) => Some(HotVarKind::Resource(r.as_str())),
                    Term::List(items) if items.is_empty() => Some(HotVarKind::EmptyList),
                    Term::Prefab(p) if p.vars.is_empty() => Some(HotVarKind::PrefabExpr(p)),
                    Term::Expr(inner) => classify_const_expr(inner),
                    _ => None,
                };
            }
            let base = match &term.elem {
                Term::Int(i) => *i as f32,
                Term::Float(f) => *f,
                Term::As(input) => input.bits() as f32,
                Term::Expr(inner) => match classify_const_expr(inner)? {
                    HotVarKind::Num(n) => n,
                    _ => return None,
                },
                _ => return None,
            };
            let mut val = base;
            for f in follow.iter() {
                match &f.elem {
                    Follow::Unary(UnaryOp::Neg) => val = -val,
                    Follow::Unary(UnaryOp::Not) => val = if val == 0.0 { 1.0 } else { 0.0 },
                    Follow::Unary(UnaryOp::BitNot) => {
                        val = bits::fold_not(val);
                    }
                    _ => return None,
                }
            }
            Some(HotVarKind::Num(val))
        }
        Expression::BinaryOp { op, lhs, rhs } => {
            let (HotVarKind::Num(a), HotVarKind::Num(b)) =
                (classify_const_expr(lhs)?, classify_const_expr(rhs)?)
            else {
                return None;
            };
            let res = match op {
                BinaryOp::Add => a + b,
                BinaryOp::Sub => a - b,
                BinaryOp::Mul => a * b,
                BinaryOp::Div if b != 0.0 => a / b,
                BinaryOp::BitOr => bits::or(a, b),
                BinaryOp::BitAnd => bits::and(a, b),
                BinaryOp::BitXor => bits::xor(a, b),
                BinaryOp::LShift => bits::fold_shl(a, b),
                BinaryOp::RShift => bits::fold_shr(a, b),
                _ => return None,
            };
            Some(HotVarKind::Num(res))
        }
        _ => None,
    }
}

fn classify_hot_var_value(value: &dm::objtree::VarValue) -> Option<HotVarKind<'_>> {
    match &value.constant {
        Some(Constant::List(items)) => {
            if items.is_empty() {
                if let Some(mut expr) = value.expression.as_ref() {
                    while let Some(Term::Expr(inner)) = expr.as_term() {
                        expr = inner;
                    }
                    if !matches!(expr.as_term(), Some(Term::List(eitems)) if eitems.is_empty()) {
                        return None;
                    }
                }
                Some(HotVarKind::EmptyList)
            } else {
                None
            }
        }
        Some(Constant::New { .. }) | Some(Constant::Call(..)) => None,
        Some(Constant::Null(_)) => Some(HotVarKind::Null),
        Some(
            c @ (Constant::Float(_)
            | Constant::String(_)
            | Constant::Resource(_)
            | Constant::Prefab(_)),
        ) => Some(HotVarKind::Const(c)),
        None => match value.expression.as_ref() {
            None => Some(HotVarKind::Null),
            Some(expr) => classify_const_expr(expr),
        },
    }
}

impl Vm {
    pub(crate) fn hot_var_initial_value(
        &mut self,
        value: &'static dm::objtree::VarValue,
        lazy_empty_list: bool,
    ) -> Value {
        match classify_hot_var_value(value) {
            Some(HotVarKind::Null) | None => Value::Null,
            Some(HotVarKind::Num(n)) => Value::Num(n),
            Some(HotVarKind::Text(s)) => Value::str(&text::parse_plain(s)),
            Some(HotVarKind::Resource(r)) => Value::cached_resource(r),
            Some(HotVarKind::PrefabExpr(pf)) => {
                if let Some(i) = pf.path.iter().position(|(_, n)| n == "proc" || n == "verb") {
                    if i == 0 && pf.path.len() > 1 {
                        if matches!(pf.path[0].0, PathOp::Slash) {
                            self.declared_proc_ref(None, pf.path[1].1.as_str())
                        } else {
                            Value::proc_ref(None, pf.path[1].1.as_str(), false)
                        }
                    } else if i + 1 < pf.path.len() {
                        let ty = self.resolve_type_path_uncached(&pf.path[..i]).ok();
                        ty.map(|t| self.declared_proc_ref(Some(t), pf.path[i + 1].1.as_str()))
                            .unwrap_or(Value::Null)
                    } else if i > 0 {
                        self.resolve_type_path_uncached(&pf.path[..i])
                            .map(|t| Value::proc_ref(Some(t), pf.path[i].1.as_str(), false))
                            .unwrap_or(Value::Null)
                    } else if pf.path[0].1 == "proc" {
                        Value::proc_ref(None, "proc", true)
                    } else {
                        self.resolve_type_path_uncached(&pf.path)
                            .map(Value::Path)
                            .unwrap_or(Value::Null)
                    }
                } else {
                    self.resolve_path_value(&pf.path).unwrap_or(Value::Null)
                }
            }
            Some(HotVarKind::Const(
                c @ (Constant::String(_) | Constant::Resource(_) | Constant::Prefab(_)),
            )) => {
                let addr = c as *const Constant as usize;
                if let Some(v) = self.caches.inherited_literals.get(&addr) {
                    v.clone()
                } else {
                    let v = self.const_value(c);
                    self.caches.inherited_literals.insert(addr, v.clone());
                    v
                }
            }
            Some(HotVarKind::Const(c)) => self.const_value(c),
            Some(HotVarKind::EmptyList) => {
                if lazy_empty_list {
                    Value::LazyEmptyList
                } else {
                    Value::list(Vec::new())
                }
            }
        }
    }

    pub(crate) fn can_install_hot_var(&self, patch: &HotVarPatch) -> bool {
        let Some(kind) = classify_hot_var_value(&patch.value) else {
            return false;
        };
        let root = self.tree.root().index();
        if patch.ty == root {
            return true;
        }
        let sym = self.sym_opt(&patch.name);
        if !patch.is_static && matches!(kind, HotVarKind::EmptyList) {
            if let Some(s) = sym {
                if self.is_special_list_var_sym(self.kind_of_type(patch.ty), patch.ty, s) {
                    return false;
                }
            }
        }
        let existing_static = self.static_owner_uncached(patch.ty, &patch.name);
        if existing_static.is_some() && !patch.is_static {
            return false;
        }
        if patch.is_static && existing_static.is_none() {
            let mut cur = Some(patch.ty);
            while let Some(t) = cur.filter(|&t| t != root) {
                if let Some(s) = sym {
                    if !self.hot_var_types.is_empty() && self.hot_var_types.contains(&t) {
                        if let Some(entry) = self.hot_var_decls.get(&(t, s)) {
                            if !entry.is_static {
                                return false;
                            }
                        }
                    }
                }
                if self.ty(t).vars.contains_key(&patch.name) {
                    return false;
                }
                cur = self.ty(t).parent_type_index();
            }
        }
        for &sub in self.subtypes_of(patch.ty).iter() {
            if sub == patch.ty {
                continue;
            }
            if let Some(s) = sym {
                if !self.hot_var_types.is_empty() && self.hot_var_types.contains(&sub) {
                    if let Some(entry) = self.hot_var_decls.get(&(sub, s)) {
                        if entry.is_static != patch.is_static {
                            return false;
                        }
                    }
                }
            }
            if let Some(var) = self.ty(sub).vars.get(&patch.name) {
                if let Some(decl) = &var.declaration {
                    if decl.var_type.flags.is_static() != patch.is_static {
                        return false;
                    }
                } else if patch.is_static && existing_static.is_none() {
                    return false;
                }
            }
        }
        true
    }

    pub(crate) fn recompute_declaration_layout(&mut self) {
        let mut stack: Vec<NodeIndex> = self
            .tree
            .iter_types()
            .filter(|ty| ty.parent_type_index().is_none())
            .map(|ty| ty.index())
            .collect();
        while let Some(ty) = stack.pop() {
            let i = ty.index();
            let parent = self.tree[ty].parent_type_index();
            let has_decl = self.tree[ty].vars.values().any(|v| v.declaration.is_some())
                || self.hot_var_types.contains(&ty);
            self.caches.declaration_layout[i] = parent
                .filter(|_| !has_decl)
                .map_or(ty, |p| self.caches.declaration_layout[p.index()]);
            stack.extend(self.caches.children[i].iter().copied());
        }
    }

    fn apply_hot_var_heap_swap(&mut self, affected_types: &HashSet<NodeIndex>) {
        if affected_types.is_empty() {
            return;
        }
        for &t in affected_types {
            self.var_inits.remove(&t);
            self.type_defaults.remove(&t);
            self.caches.synthesized_name_types.remove(&t);
        }
        self.caches
            .initial_literals
            .retain(|&(t, _), _| !affected_types.contains(&t));

        let mut live_types: HashSet<NodeIndex> = HashSet::default();
        for (_, o) in self.objs.iter_live() {
            if affected_types.contains(&o.ty) {
                live_types.insert(o.ty);
            }
        }
        let mut fresh_defaults: HashMap<NodeIndex, Rc<TypeDefaults>> = HashMap::default();
        for lt in live_types {
            let (_, defaults) = self.var_inits(lt);
            fresh_defaults.insert(lt, defaults);
        }
        let type_flags = &self.type_flags;
        let mut swapped_visual = false;
        for (_, o) in self.objs.iter_live_mut() {
            if let Some(new_defaults) = fresh_defaults.get(&o.ty) {
                o.vars.defaults = new_defaults.clone();
                if o.kind != Kind::Appearance {
                    o.vars.bump_rev();
                }
                if o.kind.is_atom()
                    || o.kind == Kind::Appearance
                    || type_flags.get(o.ty.index()).is_some_and(|f| (*f & tflags::IMAGE) != 0)
                {
                    swapped_visual = true;
                }
            }
        }
        if swapped_visual {
            self.atom_app_cache.clear();
            self.appearance_json_cache.clear();
            self.appearance_json_inherited_cache.clear();
            self.caches.native_appearances.clear();
            self.opacity_rev = self.opacity_rev.wrapping_add(1);
            crate::interp::bump_light_rev();
        }
    }

    pub(crate) fn install_hot_vars(&mut self, patches: Vec<HotVarPatch>) -> usize {
        let root = self.tree.root().index();
        let mut installed = 0usize;
        let mut affected_types: HashSet<NodeIndex> = HashSet::default();
        let mut stale_proc_types: HashSet<NodeIndex> = HashSet::default();
        let mut recompute_decl_layout = false;
        let mut cleared_statics_cache = false;

        for patch in patches {
            if !self.can_install_hot_var(&patch) {
                continue;
            }
            let ty = patch.ty;
            let sym = self.intern(&patch.name);
            let is_static = patch.is_static;
            let decl_type_path = patch.decl_type_path;
            let leaked_val: &'static dm::objtree::VarValue = Box::leak(Box::new(patch.value));

            if ty == root {
                self.global_decl_names.insert(sym);
                self.hot_var_decls.insert(
                    (ty, sym),
                    HotVarEntry {
                        value: leaked_val,
                        is_static,
                        decl_type_path,
                    },
                );
                self.hot_var_types.insert(ty);
                if !self.globals.contains_key(&sym) {
                    let v = self.hot_var_initial_value(leaked_val, false);
                    self.gc_retain(&v);
                    self.globals.insert(sym, v);
                }
                self.caches.initial_literals.remove(&(root, sym));
                recompute_decl_layout = true;
                installed += 1;
                continue;
            }

            if is_static {
                self.hot_var_decls.insert(
                    (ty, sym),
                    HotVarEntry {
                        value: leaked_val,
                        is_static: true,
                        decl_type_path,
                    },
                );
                self.hot_var_types.insert(ty);
                self.static_member_names.insert(sym);
                if !self.statics.contains_key(&(ty, sym)) {
                    let v = self.hot_var_initial_value(leaked_val, false);
                    self.gc_retain(&v);
                    self.statics.insert((ty, sym), v);
                }
                cleared_statics_cache = true;
                recompute_decl_layout = true;
                let subs = self.subtypes_of(ty);
                for &sub in subs.iter() {
                    self.caches.initial_literals.remove(&(sub, sym));
                    stale_proc_types.insert(sub);
                }
                installed += 1;
                continue;
            }

            self.hot_var_decls.insert(
                (ty, sym),
                HotVarEntry {
                    value: leaked_val,
                    is_static: false,
                    decl_type_path,
                },
            );
            self.hot_var_types.insert(ty);
            recompute_decl_layout = true;
            let shadows_global = self.global_decl_names.contains(&sym);
            let subs = self.subtypes_of(ty);
            for &sub in subs.iter() {
                affected_types.insert(sub);
                if shadows_global {
                    stale_proc_types.insert(sub);
                }
            }
            installed += 1;
        }

        if recompute_decl_layout {
            self.recompute_declaration_layout();
            self.caches.decl_types.borrow_mut().clear();
        }
        if cleared_statics_cache {
            self.caches.statics.borrow_mut().clear();
        }
        if !stale_proc_types.is_empty() && !crate::compiled_cache::ast_pruning_enabled() {
            self.compiled_procs
                .retain(|&(t, _, _), _| !stale_proc_types.contains(&t));
            for entry in &mut self.proc_entries {
                if stale_proc_types.contains(&entry.ty) {
                    entry.stale = true;
                }
            }
        }
        self.apply_hot_var_heap_swap(&affected_types);
        installed
    }

    pub(crate) fn transfer_hot_state_from(&mut self, prev: &mut Vm) {
        self.hot_procs = std::mem::take(&mut prev.hot_procs);
        self.hot_statics = std::mem::take(&mut prev.hot_statics);
        self.hot_static_names = std::mem::take(&mut prev.hot_static_names);

        let prev_proc_chains = std::mem::take(&mut prev.hot_proc_chains);
        let _ = std::mem::take(&mut prev.hot_proc_types);
        if !prev_proc_chains.is_empty() {
            let root = self.tree.root().index();
            let mut affected_types = HashSet::default();
            let mut changed_names = HashSet::default();
            for ((ty, _old_sym), (pname, chain)) in prev_proc_chains {
                let sym = self.intern(pname);
                if ty == root {
                    let decl_idx = chain
                        .iter()
                        .position(|v| v.is_declaration && !v.location.is_builtins())
                        .or_else(|| chain.iter().position(|v| v.code.is_some() || !v.location.is_builtins()));
                    if let Some(decl_idx) = decl_idx {
                        self.user_proc_names.insert(sym);
                        self.root_user_procs.insert(sym, (decl_idx, pname, u32::MAX));
                    }
                } else if chain.iter().any(|v| v.code.is_some() || !v.location.is_builtins()) {
                    self.user_proc_names.insert(sym);
                    if pname == "operator\"\"" {
                        self.any_op_stringify = true;
                    }
                    if pname.starts_with("operator") {
                        self.any_op_overload = true;
                    }
                }
                self.hot_proc_chains.insert((ty, sym), (pname, chain));
                self.hot_proc_types.insert(ty);
                affected_types.insert(ty);
                changed_names.insert(pname);
            }
            self.invalidate_structural_procs(&affected_types, &changed_names);
        }

        let prev_var_decls = std::mem::take(&mut prev.hot_var_decls);
        let _ = std::mem::take(&mut prev.hot_var_types);
        if !prev_var_decls.is_empty() {
            let root = self.tree.root().index();
            let mut affected_types = HashSet::default();
            let mut cleared_statics = false;
            for ((ty, old_sym), entry) in prev_var_decls {
                let name = prev.sym_str(old_sym).to_owned();
                let sym = self.intern(&name);
                let val_ref = entry.value;
                let is_static = entry.is_static;
                self.hot_var_decls.insert((ty, sym), entry);
                self.hot_var_types.insert(ty);
                if ty == root {
                    self.global_decl_names.insert(sym);
                    if !self.globals.contains_key(&sym) {
                        let v = self.hot_var_initial_value(val_ref, false);
                        self.gc_retain(&v);
                        self.globals.insert(sym, v);
                    }
                } else if is_static {
                    self.static_member_names.insert(sym);
                    if !self.statics.contains_key(&(ty, sym)) {
                        let v = self.hot_var_initial_value(val_ref, false);
                        self.gc_retain(&v);
                        self.statics.insert((ty, sym), v);
                    }
                    cleared_statics = true;
                } else {
                    for &sub in self.subtypes_of(ty).iter() {
                        affected_types.insert(sub);
                    }
                }
            }
            self.recompute_declaration_layout();
            self.caches.decl_types.borrow_mut().clear();
            if cleared_statics {
                self.caches.statics.borrow_mut().clear();
            }
            self.apply_hot_var_heap_swap(&affected_types);
        }
    }
    fn empty_list_field_initializer(
        &self,
        ty: NodeIndex,
        sym: Sym,
        value: &dm::objtree::VarValue,
        decl_ty: Option<NodeIndex>,
    ) -> Option<crate::value::EmptyListInitializer> {
        let list_ty = self.tree.find("/list");
        let initializer = empty_list_initializer(
            value,
            list_ty.is_some_and(|t| decl_ty == Some(t.index())),
            list_ty.is_some_and(|t| t.get_proc("New").is_none_or(|p| p.is_builtin())),
        )?;
        // Built-in fields can have attached list behavior or native readers.
        (!crate::vm_exec::is_special_field_sym(sym)
            && self.tree.find(self.type_path(ty))
                .and_then(|t| t.get_var_declaration(self.sym_str(sym)))
                .is_some_and(|d| !d.location.is_builtins() && !d.var_type.flags.is_static()))
            .then_some(initializer)
    }

    /// The caller's `try` does not catch errors in `body`, it only keeps them out of the log
    pub(crate) fn outside_try<R>(&mut self, body: impl FnOnce(&mut Self) -> R) -> R {
        struct OutsideTryGuard(*mut Vm, usize, bool, ErrorReach, EndedCallers);
        impl Drop for OutsideTryGuard {
            fn drop(&mut self) {
                unsafe {
                    (*self.0).try_depth = self.1;
                    (*self.0).outer_try = self.2;
                    (*self.0).error_reach = self.3;
                    if self.4.below != 0 {
                        (*self.0).ended_callers = self.4;
                    }
                }
            }
        }
        let guard = OutsideTryGuard(self, self.try_depth, self.outer_try, self.error_reach, self.ended_callers);
        if self.try_depth > 0 || self.outer_try {
            self.error_reach = self.error_reach.max(ErrorReach::Handler);
        }
        self.try_depth = 0;
        self.outer_try = false;
        // The return of `body` itself does not end the caller
        self.ended_callers.below = self.ended_callers.below.min(self.depth);
        let result = body(self);
        drop(guard);
        result
    }

    /// A deleted src ends its own DM frame. An explicitly detached (null)
    /// src and other frames waiting in the same coroutine remain runnable.
    pub(crate) fn frame_src_deleted(&self, f: &Frame) -> bool {
        f.src.as_ref().is_some_and(|id| self.obj(id).is_none())
    }

    /// A real throw can enter the deleted caller's handler. Stock lets it
    /// run until another DM call returns or it resumes from a sleep.
    pub(crate) fn enter_frame_catch(&self, f: &mut Frame) {
        if self.frame_src_deleted(f) {
            f.set_dead_catch(Some((NEXT_FRAME.get(), self.sleep_seq)));
        }
    }

    pub(crate) fn read_frame_src(&self, f: &Frame) -> Value {
        if f.dead_catch().is_some() {
            if let Value::Ref(id) = f.src {
                return Value::DeletedSrc(id);
            }
        }
        self.live(f.src.clone())
    }

    #[inline]
    pub(crate) fn returned_to_deleted_src(&self, f: &Frame, before: usize) -> bool {
        if let Some(stamp) = f.dead_catch() {
            stamp != (NEXT_FRAME.get(), self.sleep_seq) && self.frame_src_deleted(f)
        } else {
            before != self.deleted_count && self.frame_src_deleted(f)
        }
    }

    // -----------------------------------------------------------------------
    // Objects
    #[inline]
    pub fn obj(&self, id: ObjId) -> Option<&Obj> {
        if let Some(obj) = self.objs.get(id.0 as usize) {
            return Some(obj);
        }
        #[cfg(test)]
        if let Some(obj) = self.test_high_objs.get(&id) {
            return Some(obj);
        }
        None
    }

    /// Mark the spatial chunk(s) of `id` dirty for visual replay capture.
    ///
    /// Only called when a visual property or spatial placement actually changes,
    /// never on arbitrary `obj_mut()` borrows (such as area `contents` or
    /// non-visual var updates on `/area/space`, which can hold 600k+ turfs).
    #[inline]
    pub(crate) fn mark_replay_dirty(&mut self, id: ObjId) {
        if !crate::replay_visual::recording() {
            return;
        }
        let Some(o) = self.objs.get(id.0 as usize) else {
            return;
        };
        if o.kind == Kind::Area {
            let mut last: Option<(i32, i32, i32)> = None;
            for cid in o.contents.iter() {
                if let Some(t) = self.objs.get(cid.0 as usize) {
                    if t.kind == Kind::Turf {
                        let pos = t.xyz;
                        let ch = (pos.2, (pos.0 - 1) >> 4, (pos.1 - 1) >> 4);
                        if last != Some(ch) {
                            last = Some(ch);
                            self.grid.bump_chunk_rev(pos);
                        }
                    }
                }
            }
            return;
        }
        let is_atom = o.kind.is_atom();
        let has_vis_locs = o.has_vis_locs;
        let has_vis_image_holders =
            !self.vis_image_holders.is_empty() && self.vis_image_holders.contains_key(&id);
        if !is_atom && !has_vis_image_holders {
            return;
        }
        if is_atom {
            if let Some(pos) = self.coords(id) {
                self.grid.bump_chunk_rev(pos);
            }
        }
        // Nullspace atoms (e.g. TG's `/atom/movable/lighting_object` attached via
        // `turf.vis_contents`) and `/image`s attached via `vis_image_holders` have
        // `coords == None`, and placed atoms can also be mirrored via `vis_contents`.
        if has_vis_locs || has_vis_image_holders {
            self.mark_vis_holders_replay_dirty(id);
        }
    }

    fn mark_vis_holders_replay_dirty(&mut self, root: ObjId) {
        // Fast path for the overwhelmingly common single-turf holder case (e.g.
        // `/atom/movable/lighting_object` in `turf.vis_contents`): zero allocations.
        if self.vis_image_holders.is_empty() || !self.vis_image_holders.contains_key(&root) {
            if let Some(vl) = self.vis_locs_lists.get(&root) {
                if let Ok(bm) = vl.try_borrow() {
                    if bm.items.len() == 1 {
                        if let Some(holder) = bm.items[0].as_ref() {
                            if let Some(ho) = self.objs.get(holder.0 as usize) {
                                if ho.kind == Kind::Turf && !ho.has_vis_locs {
                                    let pos = ho.xyz;
                                    drop(bm);
                                    self.grid.bump_chunk_rev(pos);
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        }

        const MAX_DEPTH: u8 = 8;
        const MAX_HOLDERS_VISITED: usize = 65_536;
        let mut stack: Vec<(ObjId, u8)> = Vec::new();
        let mut visited: HashSet<ObjId> = HashSet::default();
        visited.insert(root);
        let mut last_chunk: Option<(i32, i32, i32)> = None;

        let push_holders = |this: &Vm,
                            cur: ObjId,
                            next_depth: u8,
                            visited: &mut HashSet<ObjId>,
                            stack: &mut Vec<(ObjId, u8)>| {
            if let Some(vl) = this.vis_locs_lists.get(&cur) {
                if let Ok(bm) = vl.try_borrow() {
                    for item in &bm.items {
                        if let Some(h) = item.as_ref() {
                            if visited.len() < MAX_HOLDERS_VISITED && visited.insert(h) {
                                stack.push((h, next_depth));
                            }
                        }
                    }
                }
            }
            if !this.vis_image_holders.is_empty() {
                if let Some(holders) = this.vis_image_holders.get(&cur) {
                    for &h in holders {
                        if visited.len() < MAX_HOLDERS_VISITED && visited.insert(h) {
                            stack.push((h, next_depth));
                        }
                    }
                }
            }
        };

        push_holders(self, root, 1, &mut visited, &mut stack);

        while let Some((holder, depth)) = stack.pop() {
            let (h_kind, h_has_vis_locs) = match self.objs.get(holder.0 as usize) {
                Some(ho) => {
                    if ho.kind == Kind::Area {
                        for cid in ho.contents.iter() {
                            if let Some(t) = self.objs.get(cid.0 as usize) {
                                    if t.kind == Kind::Turf {
                                        let pos = t.xyz;
                                        let ch = (pos.2, (pos.0 - 1) >> 4, (pos.1 - 1) >> 4);
                                        if last_chunk != Some(ch) {
                                            last_chunk = Some(ch);
                                            self.grid.bump_chunk_rev(pos);
                                        }
                                    }
                                }
                            }
                        }
                        (ho.kind, ho.has_vis_locs)
                    }
                    None => continue,
                };
            if h_kind != Kind::Area && h_kind.is_atom() {
                if let Some(pos) = self.coords(holder) {
                    let ch = (pos.2, (pos.0 - 1) >> 4, (pos.1 - 1) >> 4);
                    if last_chunk != Some(ch) {
                        last_chunk = Some(ch);
                        self.grid.bump_chunk_rev(pos);
                    }
                }
            }
            if depth < MAX_DEPTH
                && (h_has_vis_locs
                    || (!self.vis_image_holders.is_empty()
                        && self.vis_image_holders.contains_key(&holder)))
            {
                push_holders(self, holder, depth + 1, &mut visited, &mut stack);
            }
        }
    }

    #[inline]
    pub fn obj_mut(&mut self, id: ObjId) -> Option<&mut Obj> {
        let obj = match self.objs.get_mut(id.0 as usize) {
            Some(obj) => obj,
            None => {
                #[cfg(test)]
                {
                    self.test_high_objs.get_mut(&id).map(|o| o.as_mut())?
                }
                #[cfg(not(test))]
                {
                    return None;
                }
            }
        };
        if obj.kind == Kind::Appearance {
            self.interned_appearance_changes = self.interned_appearance_changes.saturating_add(1);
        }
        Some(obj)
    }

    #[cfg(test)]
    pub(crate) fn test_relocate_obj(&mut self, from: ObjId, to: ObjId) {
        assert_ne!(to, CONTENTS_TOMBSTONE, "cannot relocate object to CONTENTS_TOMBSTONE");
        assert!(self.obj(to).is_none(), "target test ObjId {to:?} is already occupied");
        let mut obj = self.objs.take(from.0 as usize)
            .expect("source ObjId must exist for test relocation");
        obj.birth = to;
        self.test_high_objs.insert(to, obj);
        self.gc_invalidate();
    }

    pub fn kind(&self, v: &Value) -> Option<Kind> {
        v.as_ref().and_then(|id| self.obj(id)).map(|o| o.kind)
    }

    /// A new appearance object (vars set explicitly, type /image).
    pub(crate) fn alloc_appearance(&mut self, ty: NodeIndex, mut vars: Vec<(Sym, Value)>, dir_mode: crate::appearance::AppearanceDir) -> ObjId {
        let (_, defaults) = self.var_inits(ty);
        // Immutable scalar values can use the same shared defaults as ordinary
        // objects. Keep lists, references, and other values in the appearance:
        // their identity or mutable contents can be significant.
        vars.retain(|(sym, value)| {
            let same = match (value, defaults.get(*sym)) {
                (Value::Null, Some(Value::Null)) => true,
                (Value::Num(a), Some(Value::Num(b))) => a.to_bits() == b.to_bits(),
                (Value::Path(a), Some(Value::Path(b))) => a == b,
                _ => false,
            };
            !same
        });
        if vars.len() >= VarStore::SORTED_AT {
            vars.sort_unstable_by_key(|a| a.0);
        }
        self.alloc(Obj {
            birth: ObjId(self.objs.len() as u32),
            ty,
            kind: Kind::Appearance,
            dir_mode,
            vars: VarStore::new(vars, defaults),
            loc: None,
            cell_step: false,
            has_vis_locs: false,
            contents: ObjContents::default(),
            xyz: (0, 0, 0),
            initial_name: self.empty_name.clone(),
        })
    }

    pub(super) fn alloc(&mut self, mut obj: Obj) -> ObjId {
        if obj.kind.is_atom() || self.has_type_flag(obj.ty, tflags::IMAGE) {
            obj.vars.rev |= 1;
        }
        if obj.kind.is_atom() {
            self.world_atom_count += 1;
            self.world_by_kind[obj.kind as usize].push(ObjId(self.objs.len() as u32));
        }
        for (name, value) in &obj.vars.own {
            if value.is_gc() && !self.gc_weak_var(obj.ty, *name, value) {
                self.gc_retain(value);
            }
        }
        // Ids are never reused: a stale reference must not reach a new object.
        // Reserve `u32::MAX` for `CONTENTS_TOMBSTONE` and wire sentinels.
        assert!(self.objs.len() < u32::MAX as usize, "ObjId space exhausted");
        if let Some(counts) = &mut self.flight_counts {
            counts.add(obj.ty.index());
        }
        let iterable_datum = obj.kind == Kind::Datum && self.is_iterable_datum_type(obj.ty);
        self.objs.push_with_datum(Some(Box::new(obj)), iterable_datum);
        ObjId(self.objs.len() as u32 - 1)
    }

    /// References to deleted objects read as null (BYOND's `del` semantics).
    #[inline(always)]
    pub fn live(&self, v: Value) -> Value {
        match v {
            Value::Ref(id) => {
                if self.obj(id).is_none() {
                    Value::Null
                } else {
                    Value::Ref(id)
                }
            }
            Value::List(ref l) if l.is_atom_view() => self.live_list_slow(v),
            other => other,
        }
    }

    #[cold]
    fn live_list_slow(&self, v: Value) -> Value {
        if let Value::List(ref l) = v {
            if l.try_borrow()
                .is_ok_and(|b| b.view_owner().is_some_and(|id| self.obj(id).is_none()))
            {
                return Value::Null;
            }
        }
        v
    }

    /// Diagnostics: (dynamic initializer names, number of shared defaults).
    pub fn type_layout(&mut self, ty: NodeIndex) -> (Vec<String>, usize) {
        let (syms, defaults_len): (Vec<Sym>, usize) = {
            let (inits, defaults) = self.var_inits(ty);
            (inits.iter().map(|v| v.name).collect(), defaults.len())
        };
        (syms.into_iter().map(|s| self.sym_str(s).to_string()).collect(), defaults_len)
    }

    /// Per type: shared constant defaults, and the initializers that must run
    /// for every instance (lists, `new`, anything not constant).
    pub(crate) fn var_inits(&mut self, ty: NodeIndex) -> (Rc<Vec<VarInit>>, Rc<TypeDefaults>) {
        if let (Some(v), Some(d)) = (self.var_inits.get(&ty), self.type_defaults.get(&ty)) {
            return (v.clone(), d.clone());
        }
        let root = self.tree.root().index();
        let is_atom = self.has_type_flag(ty, tflags::ATOM);
        if ty != root && self.ty(ty).vars.is_empty() && !self.hot_var_types.contains(&ty) {
            if let Some(parent) = self.ty(ty).parent_type_index() {
                if parent != root {
                    let res = self.var_inits(parent);
                    // Only share parent defaults directly for atoms when the
                    // parent had an explicit text `name` (not synthesized from
                    // the parent's path segment).
                    if !is_atom || !self.caches.synthesized_name_types.contains(&parent) {
                        self.var_inits.insert(ty, res.0.clone());
                        self.type_defaults.insert(ty, res.1.clone());
                        return res;
                    }
                }
            }
        }
        let mut defaults: HashMap<Sym, Value> = HashMap::default();
        // Walk leaf -> root; the first value seen for a name wins.
        let mut seen: HashSet<Sym> = HashSet::default();
        let mut list = Vec::new();
        let mut has_impure_init = false;
        let mut cur = Some(ty);
        let mut statics: HashSet<Sym> = HashSet::default();
        // Collect static declarations first (they live on the declaring type).
        let mut walk = Some(ty);
        while let Some(t) = walk.filter(|t| *t != root) {
            if !self.hot_var_types.is_empty() && self.hot_var_types.contains(&t) {
                for (&(ht, sym), entry) in &self.hot_var_decls {
                    if ht == t && entry.is_static {
                        statics.insert(sym);
                    }
                }
            }
            for (name, var) in &self.ty(t).vars {
                if let Some(decl) = &var.declaration {
                    if decl.var_type.flags.is_static() {
                        statics.insert(self.intern(name.as_str()));
                    }
                }
            }
            walk = self.ty(t).parent_type_index();
        }
        // Root-level vars are globals, not instance vars of every type.
        while let Some(t) = cur.filter(|t| *t != root) {
            if !self.hot_var_types.is_empty() && self.hot_var_types.contains(&t) {
                let hot_entries: Vec<(Sym, &'static dm::objtree::VarValue)> = self
                    .hot_var_decls
                    .iter()
                    .filter_map(|(&(ht, sym), entry)| {
                        (ht == t && !entry.is_static).then_some((sym, entry.value))
                    })
                    .collect();
                for (s, val) in hot_entries {
                    if statics.contains(&s) || !seen.insert(s) {
                        continue;
                    }
                    let v = self.hot_var_initial_value(val, true);
                    defaults.insert(s, v);
                }
            }
            let tyv = self.ty(t);
            for (name, var) in &tyv.vars {
                let s = self.intern(name.as_str());
                if statics.contains(&s) || !seen.insert(s) {
                    continue;
                }
                let is_const = match &var.value.constant {
                    Some(Constant::List(_)) | Some(Constant::New { .. }) | Some(Constant::Call(..)) => false,
                    Some(_) => true,
                    None => var.value.expression.is_none(),
                };
                if is_const {
                    let v = match &var.value.constant {
                        Some(c @ (Constant::String(_) | Constant::Resource(_) | Constant::Prefab(_))) => {
                            // Inheriting types can share the literal itself even when their
                            // other overrides require distinct default maps.
                            let addr = c as *const Constant as usize;
                            if let Some(v) = self.caches.inherited_literals.get(&addr) {
                                v.clone()
                            } else {
                                let v = self.const_value(c);
                                self.caches.inherited_literals.insert(addr, v.clone());
                                v
                            }
                        }
                        Some(c) => self.const_value(c),
                        None => Value::Null,
                    };
                    defaults.insert(s, v);
                    continue;
                }
                let decl_ty = self.declared_type(ty, name);
                let lazy_empty_list = self.empty_list_field_initializer(ty, s, &var.value, decl_ty).is_some();
                if lazy_empty_list && !has_impure_init {
                    // No earlier initializer can read or write `src` fields.
                    // Its marker can be inherited without a private slot.
                    defaults.insert(s, Value::LazyEmptyList);
                } else {
                    if !lazy_empty_list {
                        let pure_list = match (&var.value.expression, &var.value.constant) {
                            (None, Some(Constant::List(_))) => true,
                            (Some(expr), _) => matches!(
                                expr.as_term(),
                                Some(Term::List(items)) if crate::vm_comp::literal_list(items).is_some()
                            ),
                            _ => false,
                        };
                        if !pure_list {
                            has_impure_init = true;
                        }
                    }
                    list.push(VarInit { name: s, value: &var.value, decl_ty, lazy_empty_list });
                }
            }
            cur = tyv.parent_type_index();
        }
        let flags = self.type_flags.get(ty.index()).copied().unwrap_or(0);
        if is_atom || flags & tflags::IMAGE != 0 {
            let kind = self.kind_of_type(ty);
            for (sym, v) in defaults.iter_mut().filter(|(sym, _)| converts_on_write(**sym)) {
                *v = self.stored_value(kind, flags, *sym, std::mem::replace(v, Value::Null));
            }
            if let Some(v) = defaults.get_mut(&sym::TRANSFORM) {
                *v = Value::Null;
            }
            if !list.iter().any(|vi| vi.name == sym::DIR) {
                if let Some(v) = defaults.get_mut(&sym::DIR) {
                    *v = compile_time_dir(v);
                }
            }
        } else if let Some(v) = defaults.get_mut(&sym::TAG) {
            let kind = self.kind_of_type(ty);
            *v = self.stored_value(kind, flags, sym::TAG, std::mem::replace(v, Value::Null));
        }
        // Color assignments can set alpha even if a descendant later replaces
        // the color with an RGB-only value or null. Walk the type overrides
        // backwards until the most recent assignment that affects alpha.
        // Type defaults on /image keep their declared alpha/dir; atoms apply
        // color's alpha, dir=0 -> 2, color normalization, and path-derived name
        // directly in their shared defaults so instances avoid private slots.
        if is_atom {
            let mut current = Some(ty);
            'types: while let Some(t) = current.filter(|t| *t != root) {
                let vars = &self.ty(t).vars;
                let hot_t = !self.hot_var_types.is_empty() && self.hot_var_types.contains(&t);
                let alpha = if hot_t {
                    self.hot_var_decls.get(&(t, sym::ALPHA)).map(|e| e.value)
                } else {
                    None
                }
                .or_else(|| vars.get("alpha").map(|v| &v.value));
                let color = if hot_t {
                    self.hot_var_decls.get(&(t, sym::COLOR)).map(|e| e.value)
                } else {
                    None
                }
                .or_else(|| vars.get("color").map(|v| &v.value));
                if let Some(color) = color {
                    if alpha.is_none_or(|a| color.source_order > a.source_order) {
                        let color_text = match &color.constant {
                            Some(Constant::String(text)) => Some(text.as_str()),
                            None => match classify_hot_var_value(color) {
                                Some(HotVarKind::Text(text)) => Some(text),
                                _ => None,
                            },
                            _ => None,
                        };
                        if let Some(text) = color_text {
                            let (_, component) = crate::appearance::normalize_color(&Value::str(text));
                            if let Some(component) = component {
                                defaults.insert(sym::ALPHA, Value::Num(component));
                                break 'types;
                            }
                        }
                    }
                }
                if alpha.is_some() { break 'types; }
                current = self.ty(t).parent_type_index();
            }
            if !list.iter().any(|vi| vi.name == sym::COLOR) {
                if let Some(original @ Value::Text(_)) = defaults.get(&sym::COLOR) {
                    let (normalized, _) = crate::appearance::normalize_color(original);
                    if normalized.key() != original.key() {
                        defaults.insert(sym::COLOR, normalized);
                    }
                }
            }
            if !list.iter().any(|vi| vi.name == sym::NAME)
                && !matches!(defaults.get(&sym::NAME), Some(Value::Text(_)))
            {
                defaults.insert(sym::NAME, self.implicit_atom_name(ty));
                self.caches.synthesized_name_types.insert(ty);
            }
        }
        let rc = if list.is_empty() {
            self.caches.empty_inits.clone()
        } else {
            list.shrink_to_fit();
            Rc::new(list)
        };
        let mut defaults = TypeDefaults::from_pairs(defaults.into_iter().collect(), &mut self.caches.default_blocks);
        defaults.layouts = self.caches.var_layouts.clone();
        if let Some((keys, (slots, high))) = self.caches.default_keys.get_key_value(&defaults.syms) {
            defaults.syms = keys.clone();
            defaults.low_slots = slots.clone();
            defaults.high_table = high.clone();
        } else {
            // The common built-in fields have small statically assigned symbol
            // IDs. All types with the same keys share both lookup indices.
            let mut slots = Vec::new();
            let mut high_start = 0usize;
            for (i, &Sym(k)) in defaults.syms.iter().enumerate() {
                if k >= 256 {
                    break;
                }
                slots.resize(k as usize + 1, u16::MAX);
                slots[k as usize] = i as u16;
                high_start = i + 1;
            }
            let high_count = defaults.syms.len() - high_start;
            let high: Rc<[u16]> = if high_count > 0 && defaults.syms.len() < u16::MAX as usize {
                let cap = (high_count * 2).next_power_of_two().max(4);
                let mask = cap - 1;
                let mut table = vec![u16::MAX; cap];
                for i in high_start..defaults.syms.len() {
                    let k = defaults.syms[i].0;
                    let mut h = (k.wrapping_mul(0x9e37_79b1) >> 16) as usize & mask;
                    while table[h] != u16::MAX {
                        h = (h + 1) & mask;
                    }
                    table[h] = i as u16;
                }
                table.into()
            } else {
                Rc::from([])
            };
            defaults.low_slots = slots.into();
            defaults.high_table = high;
            self.caches.default_keys.insert(
                defaults.syms.clone(),
                (defaults.low_slots.clone(), defaults.high_table.clone()),
            );
        }
        if is_atom {
            let n = match defaults.get(sym::NAME) {
                Some(Value::Text(t)) => t.flattened(),
                _ => self.empty_name.clone(),
            };
            defaults.initial_name = Some(n);
        }
        // These are constant initializers only (including plain text). Key
        // equality preserves number bits, resource kind and proc owner.
        use std::hash::{Hash, Hasher};
        let mut hash = std::hash::BuildHasher::build_hasher(self.caches.default_maps.hasher());
        defaults.syms.as_ptr().hash(&mut hash);
        for block in &defaults.blocks { block.as_ptr().hash(&mut hash); }
        let bucket = self.caches.default_maps.entry(hash.finish()).or_default();
        let defaults = match bucket.iter().find(|other| {
            Rc::ptr_eq(&other.syms, &defaults.syms)
                && other.initial_name.as_ref().map(Text::as_str) == defaults.initial_name.as_ref().map(Text::as_str)
                && other.blocks.iter().zip(&defaults.blocks).all(|(a, b)| Rc::ptr_eq(a, b))
        }) {
            Some(existing) => existing.clone(),
            None => {
                let defaults = Rc::new(defaults);
                bucket.push(defaults.clone());
                defaults
            }
        };
        self.var_inits.insert(ty, rc.clone());
        self.type_defaults.insert(ty, defaults.clone());
        (rc, defaults)
    }

    /// Allocate and initialise vars; does not place or call New().
    pub fn instantiate(&mut self, ty: NodeIndex) -> RtResult<ObjId> {
        let kind = self.kind_of_type(ty);
        let (inits, defaults) = self.var_inits(ty);
        let fast_atom = kind.is_atom() && inits.is_empty();
        if !inits.is_empty() && self.recursion_too_deep() {
            return err_stack_overflow();
        }
        let initial_name = if fast_atom {
            defaults.initial_name.clone().unwrap_or_else(|| self.empty_name.clone())
        } else {
            self.empty_name.clone()
        };
        let id = self.alloc(Obj {
            birth: ObjId(self.objs.len() as u32),
            ty,
            kind,
            dir_mode: Default::default(),
            vars: VarStore::empty(defaults),
            loc: None,
            cell_step: false,
            has_vis_locs: false,
            contents: ObjContents::default(),
            xyz: (0, 0, 0),
            initial_name,
        });
        if fast_atom {
            return Ok(id);
        }
        if !inits.is_empty() {
            let init_res = self.outside_try(|vm| {
                vm.depth += 1;
                vm.call_stack.push((ty, "(init)"));
                let mut frame = Frame::new(Value::Ref(id), Value::Null);
                let mut res = Ok(());
                for vi in inits.iter() {
                    // After a dynamic initializer, install the marker at its
                    // original position, just as an eager assignment would.
                    if vi.lazy_empty_list {
                        vm.gc_assign_own_sym(id, vi.name, Value::LazyEmptyList);
                        continue;
                    }
                    frame.implied = vi.decl_ty;
                    let mut v = match vm.eval_var_value(&mut frame, vi.value) {
                        Ok(v) => v,
                        Err(e) => {
                            res = Err(e);
                            break;
                        }
                    };
                    if converts_on_write(vi.name) {
                        v = vm.stored_var(id, vi.name, v);
                    } else if vi.name == sym::TRANSFORM && (kind.is_atom() || vm.has_type_flag(ty, tflags::IMAGE)) {
                        v = match vm.stored_transform(v) {
                            Ok(v) => v,
                            Err(e) => {
                                res = Err(e);
                                break;
                            }
                        };
                    } else if vi.name == sym::DIR && (kind.is_atom() || vm.has_type_flag(ty, tflags::IMAGE)) {
                        v = compile_time_dir(&v);
                    }
                    if kind == Kind::World && vm.sym_str(vi.name) == "hub_password" {
                        vm.hub_password_written = true;
                    }
                    vm.gc_assign_own_sym(id, vi.name, v);
                }
                vm.call_stack.pop();
                vm.depth -= 1;
                match res {
                    Ok(()) => Ok(()),
                    Err(mut e) if e.abort_fiber => {
                        if e.trace.is_empty() {
                            let mut frames: Vec<(NodeIndex, &str)> = vm.call_stack.clone();
                            frames.push((ty, "(init)"));
                            e.trace = frames
                                .iter()
                                .rev()
                                .take(40)
                                .map(|(t, n)| stack_frame(vm.type_path(*t), &vm.proc_shown_name(*t, n)))
                                .collect();
                            e.origin = vm.error_origin(ty, "(init)", &frame.src, &frame.usr);
                        }
                        vm.report_failed_frame(&mut e, &frame, ty, "(init)");
                        if vm.calls_below() > usize::from(e.handled) {
                            Err(e)
                        } else {
                            Ok(())
                        }
                    }
                    Err(e) => Err(e),
                }
            });
            if let Err(e) = init_res {
                self.gc_queue_candidate(id);
                return Err(e);
            }
        }
        if kind.is_atom() || self.has_type_flag(ty, tflags::IMAGE) {
            if matches!(self.obj(id).unwrap().vars.get_sym(sym::DIR), Some(Value::Num(0.0))) {
                self.obj_mut(id).unwrap().vars.insert_sym(sym::DIR, Value::Num(2.0));
            }
            if let Some(Value::Text(color)) = self.obj(id).unwrap().vars.get_sym(sym::COLOR).cloned() {
                let original = Value::Text(color);
                let (color, _) = crate::appearance::normalize_color(&original);
                let vars = &mut self.obj_mut(id).unwrap().vars;
                if color.key() != original.key() { vars.insert_sym(sym::COLOR, color); }
            }
        }
        // Built-in list vars (overlays, screen, ...) are created on first read.
        if kind.is_atom() {
            let o = self.obj_mut(id).unwrap();
            let name_missing = !o.vars.get_sym(sym::NAME).is_some_and(|v| matches!(v, Value::Text(_)));
            if name_missing {
                let name = self.implicit_atom_name(ty);
                self.obj_mut(id).unwrap().vars.insert_sym(sym::NAME, name);
            }
            let n = match self.obj(id).unwrap().vars.get_sym(sym::NAME) {
                Some(Value::Text(t)) => t.flattened(),
                _ => self.empty_name.clone(),
            };
            self.obj_mut(id).unwrap().initial_name = n;
        }
        Ok(id)
    }

    /// Default of `name` on type `ty`, evaluated for callers that need a value.
    pub fn type_var_default(&mut self, ty: NodeIndex, name: &str) -> RtResult<Value> {
        self.type_var_default_named(ty, name, false)
    }

    pub(crate) fn initial_type_var(&mut self, ty: NodeIndex, name: &str) -> RtResult<Value> {
        self.type_var_default_named(ty, name, true)
    }

    pub(crate) fn initial_type_var_opt(&mut self, ty: NodeIndex, sym: Sym) -> RtResult<Option<Value>> {
        let Some(value) = self.read_type_var_default(ty, sym, true)? else {
            return Ok(None);
        };
        Ok(Some(self.convert_type_var_default(ty, sym, value, true)?))
    }

    fn type_var_default_named(&mut self, ty: NodeIndex, name: &str, initial: bool) -> RtResult<Value> {
        let sym = self.intern(name);
        match self.read_type_var_default(ty, sym, initial)? {
            Some(value) => self.convert_type_var_default(ty, sym, value, initial),
            None => err(format!("undefined var {}::{name}", self.type_path(ty))),
        }
    }

    fn convert_type_var_default(&mut self, ty: NodeIndex, sym: Sym, value: Value, initial: bool) -> RtResult<Value> {
        let kind = self.kind_of_type(ty);
        let flags = self.type_flags.get(ty.index()).copied().unwrap_or(0);
        let atom_or_img = kind.is_atom() || flags & tflags::IMAGE != 0;
        if atom_or_img && sym == sym::TRANSFORM {
            return if initial {
                self.transform_matrix_or_identity(value)
            } else {
                self.stored_transform(value)
            };
        }
        if atom_or_img && sym == sym::DIR {
            return Ok(compile_time_dir(&value));
        }
        if !initial && converts_on_write(sym) {
            return Ok(self.stored_value(kind, flags, sym, value));
        }
        Ok(value)
    }

    pub(crate) fn type_var_default_opt(&mut self, ty: NodeIndex, sym: Sym) -> RtResult<Option<Value>> {
        self.read_type_var_default(ty, sym, false)
    }

    fn read_type_var_default(&mut self, ty: NodeIndex, sym: Sym, initial: bool) -> RtResult<Option<Value>> {
        match sym {
            sym::TYPE => return Ok(Some(Value::Path(ty))),
            sym::PARENT_TYPE => return Ok(Some(self.ty(ty).parent_type_index().map(Value::Path).unwrap_or(Value::Null))),
            _ => {}
        }
        if let Some(value) = self.caches.initial_literals.get(&(ty, sym)) {
            return Ok(value.clone());
        }
        let value = self.read_declared_default(ty, sym, initial)?;
        if sym == sym::NAME && !matches!(value, Some(Value::Text(_))) && self.kind_of_type(ty).is_atom() {
            let name = self.implicit_atom_name(ty);
            self.caches.initial_literals.insert((ty, sym), Some(name.clone()));
            return Ok(Some(name));
        }
        Ok(value)
    }

    /// Atoms are named after their type unless they set a name.
    fn implicit_atom_name(&self, ty: NodeIndex) -> Value {
        Value::str(&self.type_path(ty).rsplit('/').next().unwrap_or("").replace('_', " "))
    }

    fn read_declared_default(&mut self, ty: NodeIndex, sym: Sym, initial: bool) -> RtResult<Option<Value>> {
        // A static has no per-type default, only its current value.
        if let Some(owner) = self.static_owner_sym(ty, sym) {
            return self.get_static_sym(owner, sym).map(Some);
        }
        let mut cur = Some(ty);
        while let Some(t) = cur {
            if !self.hot_var_types.is_empty() && self.hot_var_types.contains(&t) {
                if let Some(entry) = self.hot_var_decls.get(&(t, sym)) {
                    let val = entry.value;
                    let is_static = entry.is_static;
                    match classify_hot_var_value(val) {
                        Some(HotVarKind::EmptyList) => {
                            if initial && !is_static && !crate::vm_exec::is_special_field_sym(sym) {
                                return Ok(Some(Value::EmptyListInitializer(
                                    crate::value::EmptyListInitializer::Literal,
                                )));
                            }
                            return Ok(Some(Value::list(Vec::new())));
                        }
                        Some(_) => {
                            let value = self.hot_var_initial_value(val, false);
                            self.caches.initial_literals.insert((ty, sym), Some(value.clone()));
                            return Ok(Some(value));
                        }
                        None => {}
                    }
                }
            }
            if let Some((name, var)) = self.ty(t).vars.get_key_value(self.sym_str(sym)) {
                let decl_ty = self.declared_type(ty, name);
                if initial {
                    if let Some(init) = self.empty_list_field_initializer(ty, sym, &var.value, decl_ty) {
                        return Ok(Some(Value::EmptyListInitializer(init)));
                    }
                }
                let mut f = Frame::new(Value::Null, Value::Null);
                f.implied = decl_ty;
                f.set_ctx_ty(Some(ty));
                let value = self.eval_var_value(&mut f, &var.value)?;
                let literal = match &var.value.expression {
                    Some(expr) => match expr.as_term() {
                        Some(Term::Null | Term::Int(_) | Term::Float(_) | Term::String(_) | Term::Resource(_)) => true,
                        Some(Term::Prefab(_)) => matches!(value, Value::Path(_) | Value::ProcRef(_)),
                        _ => false,
                    },
                    None => matches!(
                        var.value.constant,
                        None | Some(
                            Constant::Null(_)
                                | Constant::Float(_)
                                | Constant::String(_)
                                | Constant::Resource(_)
                                | Constant::Prefab(_)
                        )
                    ),
                };
                if literal {
                    self.caches.initial_literals.insert((ty, sym), Some(value.clone()));
                }
                return Ok(Some(value));
            }
            cur = self.ty(t).parent_type_index();
        }
        self.caches.initial_literals.insert((ty, sym), None);
        Ok(None)
    }

    pub(super) fn eval_var_value(&mut self, frame: &mut Frame, v: &'static dm::objtree::VarValue) -> RtResult<Value> {
        if let Some(expr) = &v.expression {
            return self.eval(frame, expr);
        }
        Ok(match &v.constant {
            Some(c) => self.const_value(c),
            None => Value::Null,
        })
    }

    pub(crate) fn const_value(&mut self, c: &Constant) -> Value {
        match c {
            Constant::Null(_) => Value::Null,
            Constant::Float(f) => Value::Num(*f),
            Constant::String(s) => Value::str(&text::parse_plain(s)),
            Constant::Resource(r) => Value::cached_resource(r.as_str()),
            Constant::Prefab(pop) => match pop.path.iter().position(|n| n == "proc" || n == "verb") {
                // `/type/proc/x` as a compile-time value (var defaults): same as in code.
                Some(0) if pop.path.len() > 1 => self.declared_proc_ref(None, pop.path[1].as_str()),
                Some(0) if pop.path[0] == "proc" => Value::proc_ref(None, "proc", true),
                Some(i) if i > 0 => {
                    let ty = self.tree_path_type(&pop.path[..i]);
                    match pop.path.get(i + 1) {
                        Some(name) => ty.map(|t| self.declared_proc_ref(Some(t), name.as_str())).unwrap_or(Value::Null),
                        None => ty.map(|t| Value::proc_ref(Some(t), pop.path[i].as_str(), false)).unwrap_or(Value::Null),
                    }
                }
                _ => self.tree_path_type(&pop.path).map(|t| self.path_or_override(t))
                    .or_else(|| self.override_ref(pop.path.iter().map(String::as_str)))
                    .unwrap_or(Value::Null),
            },
            Constant::List(args) => {
                let l = Value::list(Vec::new());
                if let Value::List(lr) = &l {
                    for (k, v) in args.iter() {
                        let kv = self.const_value(k);
                        lr.borrow_mut().items.push(kv.clone());
                        if let Some(v) = v {
                            let vv = self.const_value(v);
                            lr.borrow_mut().assoc.insert(kv.key(), vv);
                        }
                    }
                }
                l
            }
            _ => Value::Null,
        }
    }

    /// `new /type(loc, ...)`
    pub fn create(&mut self, ty: NodeIndex, args: Vec<(Option<String>, Value)>, usr: Value) -> RtResult<ObjId> {
        self.create_for_global(ty, CallArgs::Named(args), usr, None)
    }

    pub(super) fn create_for_global(&mut self, ty: NodeIndex, args: CallArgs<'_>, usr: Value, global: Option<Sym>) -> RtResult<ObjId> {
        let prefab = std::mem::take(&mut self.prefab_overrides);
        let _prefab_roots = (!prefab.is_empty()).then(|| {
            let roots = crate::gc::TemporaryRoots::new(self);
            for (_, v) in &prefab {
                self.gc_push_root(v.clone());
                self.gc_release(v);
            }
            roots
        });
        let kind = self.kind_of_type(ty);
        let mut replace_target = None;
        if matches!(kind, Kind::Turf | Kind::Atom) {
            if let Some(Value::Ref(old)) = args.first_value() {
                if self.obj(*old).is_some_and(|o| o.kind == Kind::Turf) {
                    replace_target = Some(*old);
                }
            }
            if replace_target.is_none() {
                return err("bad loc");
            }
        }
        let mut _arg_roots = None;
        if let Some(old) = replace_target {
            let old_ty = self.obj(old).map(|o| o.ty);
            if !self.map_preinit && old_ty.is_some_and(|ty| !self.is_noop_turf_lifecycle(ty, sym::DEL_PROC, "Del")) {
                let trailing_has_gc = match &args {
                    CallArgs::Pos(values) => values.get(1..).unwrap_or(&[]).iter().any(Value::is_gc),
                    CallArgs::Named(values) => values.get(1..).unwrap_or(&[]).iter().any(|(_, v)| v.is_gc()),
                };
                if trailing_has_gc {
                    _arg_roots = Some(crate::gc::TemporaryRoots::new(self));
                    match &args {
                        CallArgs::Pos(values) => {
                            for v in values.get(1..).unwrap_or(&[]) {
                                self.gc_push_expression_root(v.clone());
                            }
                        }
                        CallArgs::Named(values) => {
                            for (_, v) in values.get(1..).unwrap_or(&[]) {
                                self.gc_push_expression_root(v.clone());
                            }
                        }
                    }
                }
                let del_usr = self.live(usr.clone());
                self.run_hook(old, sym::DEL_PROC, "Del", None, del_usr)?;
            }
        }
        let fresh = self.instantiate(ty)?;
        if kind.is_movable() {
            if let Some(Value::Ref(loc)) = args.first_value() {
                self.place_at(fresh, Some(*loc))?;
                if self.obj(fresh).is_none() { return Ok(fresh) }
            }
        }
        let mut id = fresh;
        if let Some(old) = replace_target {
            // `new /turf/x(old_turf)` changes the turf in place: references to
            // the old turf now see the new one (a turf is its location).
            if self.obj(old).is_some_and(|o| o.kind == Kind::Turf) {
                self.replace_turf(old, fresh);
                id = old;
            }
        }
        if let Some(name) = global {
            self.gc_retain_id(id);
            if let Some(old_global) = self.globals.insert(name, Value::Ref(id)) {
                self.gc_release(&old_global);
            }
        }
        // `new /type{var = value}(...)`: the overrides apply before New().
        for (name, v) in prefab {
            self.set_var_sym(&Value::Ref(id), name, v)?;
        }
        drop(_arg_roots);
        drop(_prefab_roots);
        if !self.map_preinit {
            let result = self.call_proc_args(Value::Ref(id), sym::NEW, "New", args, usr);
            // A built-in New() is a call too
            if let Err(e) = result.and_then(|dot| self.end_proc(dot)) {
                if self.ended_callers.below != 0 {
                    // Its Del() could start the same recursion again, without end
                    self.gc_keep_survivor(id);
                }
                return Err(e);
            }
        }
        self.gc_queue_candidate(id);
        Ok(id)
    }

    /// `del(operand)` in the AST interpreter. True when the calling proc ends with it.
    pub(crate) fn delete_operand(&mut self, f: &mut Frame, operand: &'static Expression, val: Value) -> RtResult<bool> {
        let _roots = crate::gc::TemporaryRoots::new(self);
        self.gc_push_expression_root(val.clone());
        let mut target = operand;
        while let Some(Term::Expr(inner)) = target.as_term() {
            target = inner;
        }
        if matches!(target.as_term(), Some(Term::Null)) {
            return err("writing to read-only variable");
        }
        let is_src = matches!(target.as_term(), Some(Term::Ident(name)) if name == "src");
        let is_index = matches!(
            target,
            Expression::Base { follow, .. }
                if matches!(follow.last().map(|f| &f.elem), Some(Follow::Index(..)))
        );
        if !is_src && is_del_clearable(f, self, target) {
            let place = self.place_of(f, target)?;
            if matches!(place, Place::Void) {
                return Ok(false);
            }
            if is_index {
                self.write(f, &place, Value::Null)?;
            } else {
                self.clear_del_place(f, &place)?;
            }
        }
        self.check_del_operand(&val)?;
        if let Value::Ref(id) = self.live(val) {
            let usr = f.usr.clone();
            self.delete_with_usr(id, usr)?;
            return Ok(is_src);
        }
        Ok(false)
    }

    /// True if `sym` is a root `/var/const/...` global.
    #[inline]
    pub(crate) fn is_global_const_sym(&self, sym: Sym) -> bool {
        self.tree
            .root()
            .get()
            .vars
            .get(self.sym_str(sym))
            .and_then(|v| v.declaration.as_ref())
            .is_some_and(|d| d.var_type.flags.is_const())
    }

    fn has_const_member(&self, ty: NodeIndex, sym: Sym) -> bool {
        let name = self.sym_str(sym);
        let root = self.tree.root().index();
        let mut cur = Some(ty);
        while let Some(t) = cur {
            if t == root {
                return false;
            }
            if let Some(decl) = self.ty(t).vars.get(name).and_then(|v| v.declaration.as_ref()) {
                return decl.var_type.flags.is_const();
            }
            cur = self.ty(t).parent_type_index();
        }
        false
    }

    /// True when `del(place)` must not pre-clear `place` to `null` before validating
    /// the operand (global/member `var/const` and built-in read-only prototype/world/turf/area
    /// fields). Preserves write errors for `atom.verbs`, `savefile.dir`, `appearance.*`,
    /// `args`, and indexed `vars["..."]`.
    pub(crate) fn is_del_readonly_place(&mut self, place: &Place) -> bool {
        match place {
            Place::Global(sym) => *sym == sym::VARS || self.is_global_const_sym(*sym),
            Place::Static(owner, sym) => self.is_const_member_sym(*sym) && self.has_const_member(*owner, *sym),
            Place::Var(target, sym) => match target {
                Value::Global => *sym == sym::VARS || self.is_global_const_sym(*sym),
                Value::List(l) => {
                    matches!(*sym, sym::TYPE | sym::PARENT_TYPE | sym::VARS)
                        && l.borrow().filters_of().is_none()
                }
                Value::Ref(id) => {
                    let Some((ty, kind)) = self.obj(*id).map(|o| (o.ty, o.kind)) else {
                        return false;
                    };
                    if matches!(*sym, sym::VARS | sym::TYPE | sym::PARENT_TYPE) {
                        return true;
                    }
                    if kind == Kind::World {
                        return matches!(
                            *sym,
                            sym::CONTENTS
                                | sym::TURF
                                | sym::AREA
                                | sym::BYOND_VERSION
                                | sym::BYOND_BUILD
                                | sym::SYSTEM_TYPE
                                | sym::TIME
                                | sym::REALTIME
                                | sym::TIMEOFDAY
                                | sym::TIMEZONE
                                | sym::PROCESS
                                | sym::CPU
                                | sym::MAP_CPU
                                | sym::PORT
                                | sym::ADDRESS
                                | sym::PARAMS
                                | sym::REACHABLE
                                | sym::ICON_SIZE
                                | sym::MAP_FORMAT
                                | sym::URL
                                | sym::TICK_USAGE
                                | sym::LOG
                        );
                    }
                    if matches!(kind, Kind::Turf | Kind::Area)
                        && matches!(*sym, sym::X | sym::Y | sym::Z | sym::LOC)
                    {
                        return true;
                    }
                    self.is_const_member_sym(*sym) && self.has_const_member(ty, *sym)
                }
                _ => false,
            },
            _ => false,
        }
    }

    pub(crate) fn clear_del_place(&mut self, f: &mut Frame, place: &Place) -> RtResult<()> {
        if self.is_del_readonly_place(place) {
            return Ok(());
        }
        self.write(f, place, Value::Null)
    }

    /// `del()` takes objects and plain lists. BYOND clears the operand before it complains
    pub(crate) fn check_del_operand(&self, v: &Value) -> RtResult<()> {
        let bad = match v {
            Value::Num(_) | Value::Text(_) | Value::Path(_) | Value::ProcRef(_) | Value::Resource(_) | Value::WorldLog => true,
            Value::Ref(id) => self.obj(*id).is_some_and(|o| {
                o.kind == Kind::Appearance || self.has_type_flag(o.ty, tflags::CALLEE)
            }),
            Value::List(l) => {
                let l = l.borrow();
                l.alist || l.global_vars || l.is_atom_view() || l.client_list().is_some()
            }
            _ => false,
        };
        if bad { err("bad del") } else { Ok(()) }
    }

    /// `datum.vars` cannot be written, so `del()` complains about it without clearing it
    pub(crate) fn is_del_clearable_follow(follow: &Follow) -> bool {
        match follow {
            Follow::Field(_, name) => name.as_str() != "vars",
            Follow::StaticField(_) | Follow::Index(..) | Follow::Unary(UnaryOp::Dereference) => true,
            _ => false,
        }
    }

    pub fn delete(&mut self, id: ObjId) -> RtResult<()> {
        self.delete_with_usr(id, Value::Null).map(|_| ())
    }

    /// Deletes `id`, returning `Ok(true)` if a sleeping `Del()` detached into a background task.
    pub(crate) fn delete_with_usr(&mut self, id: ObjId, usr: Value) -> RtResult<bool> {
        if self.is_placed_turf(id) {
            return self.delete_placed_turf(id, usr).map(|()| false);
        }
        let Some(object) = self.obj(id) else { return Ok(false) };
        let (ty, kind) = (object.ty, object.kind);
        let plain = !matches!(kind, Kind::Area | Kind::Client | Kind::Turf | Kind::World) && object.contents.is_empty();
        if plain
            && (kind != Kind::Mob || self.mob_client(id).is_none())
            && !self.del_in_progress.contains(&id)
            && !self.has_own_del_ty(ty)
        {
            self.destroy_without_del(id);
            return Ok(false);
        }
        if id == self.world {
            if self.standby_mode {
                crate::standby::abort_standby("del(world)");
            }
            // del(world) shuts the server down
            if self.defer_savefile_exit(false) { return Ok(false); }
            self.flush_extension_audit();
            self.flush_savefiles_at_exit()?;
            self.finalize_recordings()?;
            crate::exit_world(0, None);
        }
        // Unreferenced objects (collected) and non-atom datums receive null usr in Del() (BYOND 516).
        let collected = self.gc_unreferenced(id);
        let usr = if collected || !kind.is_atom() { Value::Null } else { usr };
        let roots = crate::gc::TemporaryRoots::new(self);
        self.gc_push_id_root(id);
        let del_res = self.call_del(id, usr);
        drop(roots);
        let detached = matches!(del_res, Ok(true));
        if collected {
            self.gc_keep_survivor(id);
        }
        if kind == Kind::Client && !detached {
            // Also release a closed connection if the override never reached ..().
            // detach_client removes the connection before dispatching Logout
            self.detach_client(id);
        }
        if !detached && matches!(kind, Kind::Client | Kind::Turf) {
            self.destroy_without_del(id);
        }
        del_res
    }

    /// True when calling `sym` (`"Del"` or `"New"`) on a placed `Kind::Turf` or `Kind::Area`
    /// of type `ty` is guaranteed to be a no-op with no user code, overrides, tracing, or profiling.
    #[inline]
    pub(crate) fn is_noop_turf_lifecycle(&mut self, ty: NodeIndex, sym: Sym, pname: &'static str) -> bool {
        if self.has_type_flag(ty, tflags::IMAGE)
            || !self.overrides.is_empty()
            || trace_active()
            || proc_stats_enabled()
            || native_stats_enabled()
            || self.profile.enabled
            || self.profile.maps_enabled
        {
            return false;
        }
        match self.resolve_proc_dispatch(ty, sym, pname) {
            None => true,
            Some(proc_id) => {
                self.refresh_entry(proc_id);
                let e = &self.proc_entries[proc_id as usize];
                !e.has_code && !e.has_override
            }
        }
    }

    /// The map has no holes: a deleted placed turf runs its `Del()` in an isolated task,
    /// is replaced in place by a new `world.turf`, and runs `world.turf/New()` in an isolated task.
    fn delete_placed_turf(&mut self, id: ObjId, usr: Value) -> RtResult<()> {
        let old_ty = self.obj(id).map(|o| o.ty);
        let run_del = !self.map_preinit
            && old_ty.is_some_and(|ty| !self.is_noop_turf_lifecycle(ty, sym::DEL_PROC, "Del"));
        let new_ty = self.world_turf_type();
        let run_new = !self.map_preinit
            && !self.is_noop_turf_lifecycle(new_ty, sym::NEW, "New");

        if !run_del && !run_new {
            if !self.map_preinit {
                self.task_count += 1;
            }
            if !self.is_placed_turf(id) {
                return Ok(());
            }
            let _roots = crate::gc::TemporaryRoots::new(self);
            self.gc_push_id_root(id);
            let fresh = self.instantiate(new_ty)?;
            self.replace_turf(id, fresh);
            if !self.map_preinit {
                self.task_count += 1;
            }
            return Ok(());
        }

        let _roots = crate::gc::TemporaryRoots::new(self);
        self.gc_push_id_root(id);
        self.gc_push_expression_root(usr.clone());
        if !self.map_preinit {
            if run_del {
                self.run_hook(id, sym::DEL_PROC, "Del", None, self.live(usr.clone()))?;
            } else {
                self.task_count += 1;
            }
        }
        if !self.is_placed_turf(id) {
            return Ok(());
        }
        let ty = self.world_turf_type();
        let fresh = self.instantiate(ty)?;
        self.replace_turf(id, fresh);
        if !self.map_preinit {
            if self.is_noop_turf_lifecycle(ty, sym::NEW, "New") {
                self.task_count += 1;
            } else {
                self.run_hook(id, sym::NEW, "New", Some(Value::Ref(id)), self.live(usr))?;
            }
        }
        Ok(())
    }

    /// Runs `Del()` or `New()` as its own task, a sleep in it does not hold up the caller.
    /// Returns `Ok(true)` if the hook suspended (detached), `Ok(false)` if it finished synchronously.
    pub(crate) fn run_hook_detached(&mut self, id: ObjId, sym: Sym, name: &'static str, arg: Option<Value>, usr: Value) -> RtResult<bool> {
        let Some(ty) = self.obj(id).map(|o| o.ty) else { return Ok(false) };
        self.outside_try(|vm| {
            let task_usr = usr.clone();
            let result = vm.run_task(move |vm| match arg {
                Some(a) => vm.call_proc_pos(Value::Ref(id), sym, name, &[a], task_usr),
                None => vm.call_proc_pos(Value::Ref(id), sym, name, &[], task_usr),
            });
            match result {
                None => Ok(true),
                Some(Ok(_)) => Ok(false),
                Some(Err(e)) => vm.end_failed_hook(e, id, ty, name, &usr).map(|()| false),
            }
        })
    }

    /// Runs `Del()` or `New()` as its own task, a sleep in it does not hold up the caller
    pub(crate) fn run_hook(&mut self, id: ObjId, sym: Sym, name: &'static str, arg: Option<Value>, usr: Value) -> RtResult<()> {
        self.run_hook_detached(id, sym, name, arg, usr).map(|_| ())
    }

    /// An error in Del() ends only Del(), also inside a `try`, while still invoking `world.Error()`.
    /// Uses zero-coroutine inline fast paths for built-in `Del()` and statically non-sleeping `Del()` overrides.
    /// Returns `Ok(true)` if a sleeping `Del()` detached into a background task.
    fn call_del(&mut self, id: ObjId, usr: Value) -> RtResult<bool> {
        let Some(object) = self.obj(id) else { return Ok(false) };
        let (ty, kind) = (object.ty, object.kind);
        if kind == Kind::Client {
            if self.deleting_clients.contains(&id) {
                return Ok(true);
            }
            if self.del_may_sleep(ty) {
                return self.outside_try(|vm| {
                    let result = vm.run_task(move |vm| {
                        let r = vm.call_client_del(id);
                        vm.detach_client(id);
                        vm.destroy_without_del(id);
                        r
                    });
                    match result {
                        None => Ok(true),
                        Some(Ok(_)) => Ok(false),
                        Some(Err(e)) if e.abort_fiber => Err(e),
                        Some(Err(e)) => vm.end_failed_hook(e, id, ty, "Del", &usr).map(|()| false),
                    }
                });
            }
            return self.outside_try(|vm| {
                match vm.call_client_del(id) {
                    Ok(_) => Ok(false),
                    Err(e) if e.abort_fiber => Err(e),
                    Err(e) => vm.end_failed_hook(e, id, ty, "Del", &usr).map(|()| false),
                }
            });
        }
        if !self.has_own_del_ty(ty) {
            return self.outside_try(|vm| {
                let result = match kind {
                    Kind::Area => {
                        vm.destroy_area(id);
                        Ok(())
                    }
                    Kind::World | Kind::Turf => Ok(()),
                    _ => vm.destroy_with_contents(id),
                };
                match result {
                    Ok(()) => Ok(false),
                    Err(e) => vm.end_failed_hook(e, id, ty, "Del", &usr).map(|()| false),
                }
            });
        }
        if !self.del_may_sleep(ty) {
            return self.outside_try(|vm| {
                match vm.call_proc_pos(Value::Ref(id), sym::DEL_PROC, "Del", &[], usr.clone()) {
                    Ok(_) => Ok(false),
                    Err(e) => vm.end_failed_hook(e, id, ty, "Del", &usr).map(|()| false),
                }
            });
        }
        self.run_hook_detached(id, sym::DEL_PROC, "Del", None, usr)
    }

    fn end_failed_hook(&mut self, mut e: Box<RtError>, id: ObjId, ty: NodeIndex, name: &str, usr: &Value) -> RtResult<()> {
        e.handled = self.runtime_error(&e, ty, name, &Value::Ref(id), usr);
        e.reported = true;
        if e.abort_fiber { self.end_callers(e) } else { Ok(()) }
    }

    /// The built-in Del(): the contents go first, one by one, then the object
    pub(crate) fn destroy_with_contents(&mut self, id: ObjId) -> RtResult<()> {
        if self.del_in_progress.contains(&id) {
            return Ok(());
        }
        match self.obj(id) {
            None => return Ok(()),
            Some(o) if o.contents.is_empty() => {
                self.destroy_without_del(id);
                return Ok(());
            }
            Some(_) => {}
        }
        let Some(_guard) = DelGuard::enter(self, id) else { return Ok(()) };
        let result = self.delete_contents(id, false);
        self.destroy_without_del(id);
        result
    }

    /// Runs Del() for everything inside `owner`. When `isolated`, endless recursion in a Del() does not stop the rest
    pub(crate) fn delete_contents(&mut self, owner: ObjId, isolated: bool) -> RtResult<()> {
        if self.obj(owner).is_none_or(|o| o.contents.is_empty()) {
            return Ok(());
        }
        let mut result = Ok(());
        let mut survivors = Vec::new();
        let roots = crate::gc::TemporaryRoots::new(self);
        self.gc_push_id_root(owner);
        // Containers without their own Del() are opened here, a deep nest must not recurse
        let mut open: Vec<(ObjId, Option<DelGuard>, HashSet<ObjId>)> = vec![(owner, None, HashSet::default())];
        while let Some((parent, _, attempted)) = open.last_mut() {
            let parent = *parent;
            let next = self.obj(parent).and_then(|o| {
                o.contents
                    .iter()
                    .find(|&c| !attempted.contains(&c) && self.obj(c).and_then(|co| co.loc) == Some(parent))
            });
            let Some(child) = next else {
                if parent != owner {
                    self.destroy_without_del(parent);
                }
                open.pop();
                continue;
            };
            // Detach before child.Del() so child.loc reads null during Del(), matching BYOND 516.
            self.relocate(child, None);
            if !self.has_own_del(child) {
                if self.del_in_progress.contains(&child) {
                    attempted.insert(child);
                } else if self.obj(child).is_some_and(|o| o.contents.is_empty()) {
                    self.destroy_without_del(child);
                } else {
                    self.gc_push_id_root(child);
                    if let Some(guard) = DelGuard::enter(self, child) {
                        open.push((child, Some(guard), HashSet::default()));
                    } else {
                        attempted.insert(child);
                    }
                }
                continue;
            }
            let collected = self.gc_unreferenced(child);
            self.gc_push_id_root(child);
            result = self.call_del(child, Value::Null).map(|_| ());
            if isolated {
                result = Ok(());
            } else if result.is_err() {
                break;
            }
            if self.obj(child).is_some() {
                attempted.insert(child);
                survivors.push((child, collected));
            }
        }
        drop(roots);
        for (id, collected) in survivors {
            if collected {
                self.gc_keep_survivor(id);
            }
        }
        result
    }

    /// The turfs of a deleted area fall back to `world.area`
    pub(crate) fn destroy_area(&mut self, id: ObjId) {
        self.areas.retain(|_, area| *area != id);
        let turfs = self.destroy_without_del(id);
        if turfs.is_empty() {
            return;
        }
        let known = self.areas.len();
        let home = self.default_area();
        if let Some(area) = home.filter(|_| self.areas.len() != known) {
            let _ = self.call_proc(Value::Ref(area), "New", Vec::new(), Value::Null);
        }
        for turf in turfs {
            if self.obj(turf).is_some_and(|o| o.kind == Kind::Turf && o.loc.is_none()) {
                self.relocate(turf, home);
            }
        }
    }

    #[inline]
    fn has_own_del_ty(&mut self, ty: NodeIndex) -> bool {
        trace_active() || self.resolve_proc_dispatch(ty, sym::DEL_PROC, "Del").is_some_and(|proc_id| {
            self.refresh_entry(proc_id);
            let entry = &self.proc_entries[proc_id as usize];
            entry.has_code || entry.is_user_empty || entry.has_override
        })
    }

    #[inline]
    fn has_own_del(&mut self, id: ObjId) -> bool {
        let Some(ty) = self.obj(id).map(|o| o.ty) else { return false };
        self.has_own_del_ty(ty)
    }

    /// True if `ty`'s `Del()` override chain may suspend the current fiber.
    /// Cached per type and invalidated on proc hot-reload.
    pub(crate) fn del_may_sleep(&mut self, ty: NodeIndex) -> bool {
        if !self.overrides.is_empty() {
            return true;
        }
        if let Some(&cached) = self.del_may_sleep_cache.get(&ty) {
            return cached;
        }
        let may_sleep = self.compute_del_may_sleep(ty);
        self.del_may_sleep_cache.insert(ty, may_sleep);
        may_sleep
    }

    fn compute_del_may_sleep(&mut self, ty: NodeIndex) -> bool {
        use crate::vm_code::{
            MAY_SLEEP_DIRECT, MAY_SLEEP_LIST_METHOD, MAY_SLEEP_OPERATOR, MAY_SLEEP_PARENT, MAY_SLEEP_STRINGIFY,
        };
        let mut cur = self.find_proc_sym(ty, sym::DEL_PROC);
        while let Some((cur_ty, cur_idx)) = cur {
            let Some(pv) = self.active_proc_at(cur_ty, cur_idx, "Del") else {
                return true;
            };
            if pv.code.is_none() {
                // Built-in Del() or empty user Del() never suspends the caller.
                return false;
            }
            let Some(cp) = self.get_or_compile_proc(cur_ty, cur_idx, "Del") else {
                return true;
            };
            let flags = cp.may_sleep;
            if (flags & MAY_SLEEP_DIRECT) != 0 {
                return true;
            }
            if (flags & MAY_SLEEP_OPERATOR) != 0 && self.any_op_overload {
                return true;
            }
            if (flags & MAY_SLEEP_STRINGIFY) != 0 && self.any_op_stringify {
                return true;
            }
            if (flags & MAY_SLEEP_LIST_METHOD) != 0 {
                let shadowed_pos = (0..cp.call_ics.len()).any(|i| {
                    let sym = cp.call_ics.read(i, |ic| ic.sym);
                    crate::vm_comp::is_pure_list_method_sym(sym) && self.user_proc_names.contains(&sym)
                });
                let shadowed_named = cp.named_calls.iter().any(|nc| {
                    crate::vm_comp::is_pure_list_method_sym(nc.sym) && self.user_proc_names.contains(&nc.sym)
                });
                if shadowed_pos || shadowed_named {
                    return true;
                }
            }
            if (flags & MAY_SLEEP_PARENT) != 0 {
                cur = self.parent_proc(cur_ty, cur_idx, "Del");
            } else {
                return false;
            }
        }
        false
    }

    /// Record that `list` (an `/alist`) holds `key` when `key` is a datum ref so
    /// `destroy_without_del` can prune dead datum keys in O(1) amortized time.
    pub(crate) fn register_alist_ref_key(&mut self, list: &ListRef, key: &Value) {
        if let Value::Ref(id) = *key {
            let entry = self.alist_ref_keys.entry(id).or_default();
            let ptr = Rc::as_ptr(list);
            if !entry.iter().any(|w| w.as_ptr() == ptr) {
                entry.retain(|w| w.strong_count() > 0);
                entry.push(Rc::downgrade(list));
            }
        }
    }

    /// Prune any dead datum `Value::Ref` keys from an `/alist` and release their GC counts.
    #[allow(dead_code)]
    pub(crate) fn prune_alist_dead_keys_in(&mut self, list: &ListRef) {
        let dead: Vec<Value> = {
            let Ok(b) = list.try_borrow() else { return };
            if !b.alist {
                return;
            }
            b.items
                .iter()
                .filter(|v| matches!(v, Value::Ref(id) if self.obj(*id).is_none()))
                .cloned()
                .collect()
        };
        if dead.is_empty() {
            return;
        }
        let mut removed = Vec::new();
        {
            let Ok(mut bm) = list.try_borrow_mut() else { return };
            for k in &dead {
                bm.remove_first_collecting(k, Some(&mut removed));
            }
        }
        for v in removed {
            self.gc_list_release_item(list, &v);
        }
    }

    fn prune_alist_dead_key(&mut self, id: ObjId) {
        if self.alist_ref_keys.is_empty() {
            return;
        }
        let Some(lists) = self.alist_ref_keys.remove(&id) else {
            return;
        };
        let key = Value::Ref(id);
        for weak in lists {
            let Some(lr) = weak.upgrade() else { continue };
            let mut removed = Vec::new();
            let did_remove = {
                let Ok(mut bm) = lr.try_borrow_mut() else { continue };
                if !bm.alist {
                    continue;
                }
                bm.remove_first_collecting(&key, Some(&mut removed))
            };
            if did_remove {
                for v in removed {
                    self.gc_list_release_item(&lr, &v);
                }
            }
        }
    }

    /// Destroys `id` without invoking `Del()`, detaching any remaining owned contents to null.
    pub(crate) fn destroy_without_del(&mut self, id: ObjId) -> Vec<ObjId> {
        if let Some(o) = self.obj(id) { o.vars.invalidate_huds(); }
        if crate::replay_visual::recording() {
            if let Some(pos) = self.coords(id) { self.grid.bump_chunk_rev(pos); }
        }
        if self.obj(id).is_none() {
            return Vec::new();
        }
        let player = self.mob_client(id).filter(|client| !self.deleting_clients.contains(client));
        self.relocate(id, None);
        let contents = self.obj(id).map(|o| o.contents.to_vec()).unwrap_or_default();
        let mut detached = Vec::new();
        for c in contents {
            if self.obj(c).and_then(|o| o.loc) == Some(id) {
                self.relocate(c, None);
                detached.push(c);
            } else if let Some(extra) = self.ext.bound_locs.get_mut(&c) {
                if let Some(pos) = extra.iter().position(|&t| t == id) {
                    extra.swap_remove(pos);
                    if extra.is_empty() {
                        self.ext.bound_locs.remove(&c);
                    }
                    if let Some(to) = self.obj_mut(id) {
                        if to.contents.remove(c) {
                            self.gc_release_id(c);
                        }
                    }
                }
            }
        }
        // A tag lookup must not retain a dead object's string indefinitely.
        // Del() can retag the object, or another object can have taken the tag.
        if let Some(Value::Text(tag)) = self.obj(id).and_then(|o| o.vars.get_sym(sym::TAG)) {
            let tag = tag.flat();
            if self.tags.get(tag.as_ref()) == Some(&id) {
                self.tags.remove(tag.as_ref());
            }
            if !tag.is_empty() {
                self.gc_release_id(id);
            }
        }
        if self.obj(id).is_some_and(|o| o.kind == Kind::Mob) {
            self.clear_player_step(id);
            if self.obj(id).and_then(|o| o.vars.get_sym(sym::KEY))
                .is_some_and(|k| matches!(k, Value::Text(t) if !t.is_empty()))
            {
                self.gc_release_id(id);
            }
        }
        self.ext.animations.remove(&id);
        self.ext.chains.remove(&id);
        self.remove_oversized_entry(id);
        self.non_default_bounds.remove(&id);
        self.area_var_coords_cache.borrow_mut().remove(&id);
        let was_appearance = self.obj(id).is_some_and(|o| o.kind == Kind::Appearance);
        if was_appearance {
            self.interned_appearance_changes = self.interned_appearance_changes.saturating_add(1);
            self.invalidate_appearance_json_cache(id);
        } else {
            self.atom_app_cache.remove(&id);
        }
        let released: Vec<Value> = self.obj(id).map(|object| {
            (&object.vars.own).into_iter()
                .filter(|(name, value)| value.is_gc() && !self.gc_weak_var(object.ty, **name, value))
                .map(|(_, value)| value.clone())
                .collect()
        }).unwrap_or_default();
        self.prune_alist_dead_key(id);
        self.vis_clear_holder(id);
        self.vis_clear_child(id);
        self.vis_contents_lists.remove(&id);
        self.vis_locs_lists.remove(&id);
        self.contents_lists.remove(&id);
        if self.obj(id).is_some_and(|o| o.kind.is_atom() && o.vars.get_sym(sym::OPACITY).is_some_and(Value::truthy)) {
            self.invalidate_atom_opacity(id);
        }
        if self.obj(id).is_some_and(|o| {
            o.kind.is_atom()
                && o.vars.get_sym(sym::LIGHT_RANGE).and_then(Value::as_num).is_some_and(|r| r > 0.0)
                && o.vars.get_sym(sym::LIGHT_POWER).and_then(Value::as_num).is_some_and(|p| p > 0.0)
        }) {
            if let Some(pos) = self.coords(id) {
                self.grid.bump_chunk_light_rev(pos);
            }
        }
        if let Some(kind) = self.obj(id).map(|o| o.kind).filter(|k| k.is_atom()) {
            self.world_by_kind[kind as usize].remove(id);
            self.world_atom_count = self.world_atom_count.saturating_sub(1);
        }
        #[cfg(test)]
        if id.0 as usize >= self.objs.len() {
            if let Some(obj) = self.test_high_objs.remove(&id) {
                if let Some(counts) = &mut self.flight_counts {
                    counts.remove(obj.ty.index());
                }
            }
        } else if let Some(obj) = self.objs.take(id.0 as usize) {
            if let Some(counts) = &mut self.flight_counts {
                counts.remove(obj.ty.index());
            }
        }
        #[cfg(not(test))]
        if let Some(obj) = self.objs.take(id.0 as usize) {
            if let Some(counts) = &mut self.flight_counts {
                counts.remove(obj.ty.index());
            }
        }
        // Outgoing variables and containment edges are released below. Keep
        // the cache live so a deletion storm does not rebuild it per object.
        // These side tables own native resources, which otherwise outlive the
        // deleted object and can retain substantial pixel or savefile data.
        self.remove_icon_obj(id);
        self.ext.regexes.remove(&id);
        if let Some(generator) = self.ext.generators.remove(&id) {
            self.gc_release_generator(&generator);
        }
        let walks: Vec<(ObjId, Value)> = self.ext.walks.iter().filter(|walk| walk.mover == id).map(|walk| (walk.mover, walk.target.clone())).collect();
        self.ext.walks.retain(|walk| walk.mover != id);
        for (mover, target) in walks {
            self.gc_release_id(mover);
            self.gc_release(&target);
        }
        self.ext.db.open.remove(&id);
        self.ext.db.errors.remove(&id);
        self.ext.db.queries.remove(&id);
        self.callee_depth.remove(&id);
        self.gc_survivors.remove(&id);
        self.savefile_closed(id);
        self.deleted_count += 1;
        for value in released {
            self.gc_release(&value);
        }
        // References elsewhere become dangling ids; reads treat them as null.
        if let Some(client) = player {
            // A deleted mob takes its player along: client/Del() without Logout()
            let _roots = crate::gc::TemporaryRoots::new(self);
            detached.iter().for_each(|&id| self.gc_push_id_root(id));
            self.disconnect_in_del(client);
        }
        detached
    }

    /// Adds in order up to the first item that does not fit. An area runs Enter(), so the rest is rooted.
    pub fn contents_add_all(&mut self, owner: ObjId, items: &[Value]) -> RtResult<()> {
        if !items.is_empty() && self.obj(owner).is_some_and(|o| o.kind == Kind::Area) {
            let _roots = crate::gc::TemporaryRoots::new(self);
            for v in items {
                self.gc_push_expression_root(v.clone());
            }
            return items.iter().try_for_each(|v| self.contents_add(owner, v));
        }
        items.iter().try_for_each(|v| self.contents_add(owner, v))
    }

    /// `owner.contents += v`: v moves into owner (a turf into an area, an image updates its loc).
    fn contents_add(&mut self, owner: ObjId, v: &Value) -> RtResult<()> {
        let Some(ok) = self.obj(owner).map(|o| o.kind) else { return Ok(()) };
        let Some((id, ik)) = v.as_ref().and_then(|id| Some((id, self.obj(id)?.kind))) else { return err("cannot append to list") };
        let fits = match ik {
            Kind::Turf => ok == Kind::Area,
            Kind::Obj | Kind::Mob | Kind::Movable => ok.is_atom(),
            _ => false,
        };
        let is_image = ik != Kind::Appearance && self.obj_has_type_flag(v, tflags::IMAGE);
        if !fits && !is_image {
            return err("cannot append to list");
        }
        if is_image {
            self.gc_assign_own_sym(id, sym::LOC, Value::Ref(owner));
        } else if ik.is_movable() || self.obj(id).and_then(|o| o.loc) != Some(owner) {
            self.place_at(id, Some(owner))?;
        }
        Ok(())
    }

    /// Return the canonical lazy live-view `DmList` for `id.contents` (`atom` or `world`).
    pub fn contents_list(&mut self, id: ObjId) -> Value {
        if let Some(existing) = self.contents_lists.get(&id) {
            return Value::List(existing.clone());
        }
        let mut list = DmList::default();
        list.set_contents_of(id);
        let lr = ListCell::new_rc(list);
        self.contents_lists.insert(id, lr.clone());
        Value::List(lr)
    }

    /// An atom's (or `world`'s) contents as DM sees them: an area holds its turfs and what
    /// lies directly on them.
    pub fn atom_contents(&self, id: ObjId) -> Vec<ObjId> {
        let Some(o) = self.obj(id) else { return Vec::new() };
        if o.kind == Kind::World {
            return self.filtered_world_objects(None, None);
        }
        if o.kind != Kind::Area {
            return o.contents.to_vec();
        }
        let mut out = Vec::with_capacity(o.contents.len());
        for t in o.contents.iter() {
            out.push(t);
            if let Some(turf) = self.obj(t) {
                turf.contents.extend_into(&mut out);
            }
        }
        out
    }

    /// Length of `id.contents` without allocating a `Vec`.
    pub fn atom_contents_len(&self, id: ObjId) -> usize {
        let Some(o) = self.obj(id) else { return 0 };
        if o.kind == Kind::World {
            return self.world_atom_count;
        }
        if o.kind != Kind::Area {
            return o.contents.len();
        }
        o.contents.iter().map(|t| 1 + self.obj(t).map_or(0, |turf| turf.contents.len())).sum()
    }

    /// 0-based index lookup into `id.contents` without allocating a full list.
    pub fn atom_contents_nth(&self, id: ObjId, mut idx: usize) -> Option<ObjId> {
        let o = self.obj(id)?;
        if o.kind == Kind::World {
            let mut rem = idx;
            for (i, obj) in self.objs.iter_live() {
                if obj.kind.is_atom() {
                    if rem == 0 {
                        return Some(ObjId(i as u32));
                    }
                    rem -= 1;
                }
            }
            return None;
        }
        if o.kind != Kind::Area {
            return o.contents.nth(idx);
        }
        for t in o.contents.iter() {
            if idx == 0 {
                return Some(t);
            }
            idx -= 1;
            if let Some(turf) = self.obj(t) {
                let len = turf.contents.len();
                if idx < len {
                    return turf.contents.nth(idx);
                }
                idx -= len;
            }
        }
        None
    }

    /// Materialize items of any `ListRef` (`args`, `contents_of`, or ordinary list).
    pub fn list_items_vec(&self, l: &ListRef) -> Vec<Value> {
        if let Some(owner) = l.borrow().contents_of() {
            return self.atom_contents(owner).into_iter().map(Value::Ref).collect();
        }
        let backing = self.resolve_args_list(l);
        let items = backing.as_ref().unwrap_or(l).borrow().items.to_vec();
        items
    }

    /// Length of any `ListRef` without materializing `contents_of`.
    pub fn list_len(&self, l: &ListRef) -> usize {
        if let Some(owner) = l.borrow().contents_of() {
            return self.atom_contents_len(owner);
        }
        let backing = self.resolve_args_list(l);
        let len = backing.as_ref().unwrap_or(l).borrow().items.len();
        len
    }

    /// Detached `DmList` copy of any `ListRef` (including `contents_of` snapshots).
    pub fn copy_list_value(&self, l: &ListRef) -> DmList {
        if let Some(owner) = l.borrow().contents_of() {
            let mut copy = DmList::default();
            copy.items = self.atom_contents(owner).into_iter().map(Value::Ref).collect();
            return copy;
        }
        let backing = self.resolve_args_list(l);
        let copy = backing.as_ref().unwrap_or(l).borrow().copy();
        copy
    }

    pub(crate) fn locate_first_in_atom_contents(&self, id: ObjId, ty: NodeIndex) -> Option<ObjId> {
        let o = self.obj(id)?;
        if o.kind == Kind::World {
            return self.locate_world_type(ty).as_ref();
        }
        if o.kind != Kind::Area {
            return o.contents.iter().find(|&c| {
                self.obj(c).is_some_and(|co| co.kind != Kind::Appearance && self.is_subtype(co.ty, ty))
            });
        }
        let turf_plan = self.filter_kind_plan(Kind::Turf, Some(ty), None);
        let mob_plan = self.filter_kind_plan(Kind::Mob, Some(ty), None);
        let obj_plan = self.filter_kind_plan(Kind::Obj, Some(ty), None);
        let mov_plan = self.filter_kind_plan(Kind::Movable, Some(ty), None);
        let mov_possible = mob_plan.0 || obj_plan.0 || mov_plan.0;
        if !turf_plan.0 && !mov_possible {
            return None;
        }
        for t in o.contents.iter() {
            let Some(turf) = self.obj(t) else { continue };
            if turf_plan.0 && (turf_plan.1 || self.is_subtype(turf.ty, ty)) {
                return Some(t);
            }
            if mov_possible && !turf.contents.is_empty() {
                if let Some(hit) = turf.contents.iter().find(|&c| {
                    self.obj(c).is_some_and(|co| co.kind != Kind::Appearance && self.is_subtype(co.ty, ty))
                }) {
                    return Some(hit);
                }
            }
        }
        None
    }

    pub(crate) fn atom_contents_find(&self, id: ObjId, target: &Value, start: usize, end: Option<usize>) -> usize {
        let Some(target_id) = target.as_ref() else { return 0 };
        if self.obj(id).is_none() || self.obj(target_id).is_none() {
            return 0;
        }
        if id != self.world && !self.in_contents(target_id, id) {
            return 0;
        }
        let items = self.atom_contents(id);
        let limit = end.map_or(items.len(), |e| e.min(items.len()));
        if start >= limit {
            return 0;
        }
        items[start..limit].iter().position(|&c| c == target_id).map_or(0, |p| start + p + 1)
    }

    #[inline]
    fn kind_root(&self, kind: Kind) -> Option<NodeIndex> {
        let ty = match kind {
            Kind::Area => self.root_kinds[0].0,
            Kind::Turf => self.root_kinds[1].0,
            Kind::Obj => self.root_kinds[2].0,
            Kind::Mob => self.root_kinds[3].0,
            Kind::Movable => self.root_kinds[6].0,
            Kind::Atom => self.root_kinds[7].0,
            _ => return None,
        };
        (ty != NodeIndex::end()).then_some(ty)
    }

    #[inline]
    fn filter_kind_plan(
        &self,
        kind: Kind,
        filter_ty: Option<NodeIndex>,
        input_type: Option<dm::ast::InputType>,
    ) -> (bool, bool) {
        if let Some(it) = input_type {
            let ok = match kind {
                Kind::Mob => it.contains(dm::ast::InputType::MOB),
                Kind::Obj | Kind::Movable => it.contains(dm::ast::InputType::OBJ),
                Kind::Turf => it.contains(dm::ast::InputType::TURF),
                Kind::Area => it.contains(dm::ast::InputType::AREA),
                _ => false,
            };
            if !ok {
                return (false, false);
            }
        }
        let Some(ft) = filter_ty else { return (true, true) };
        let Some(root) = self.kind_root(kind) else { return (false, false) };
        if self.is_subtype(root, ft) {
            (true, true)
        } else if self.is_subtype(ft, root) {
            (true, false)
        } else {
            (false, false)
        }
    }

    #[inline]
    pub(crate) fn obj_matches_filter(
        &self,
        o: &Obj,
        filter_ty: Option<NodeIndex>,
        input_type: Option<dm::ast::InputType>,
    ) -> bool {
        if o.kind == Kind::Appearance {
            return false;
        }
        if let Some(ty) = filter_ty {
            if !self.is_subtype(o.ty, ty) {
                return false;
            }
        }
        if let Some(it) = input_type {
            let ok = match o.kind {
                Kind::Mob => it.contains(dm::ast::InputType::MOB),
                Kind::Obj => it.contains(dm::ast::InputType::OBJ),
                Kind::Turf => it.contains(dm::ast::InputType::TURF),
                Kind::Area => it.contains(dm::ast::InputType::AREA),
                k if k.is_movable() => it.contains(dm::ast::InputType::OBJ),
                _ => false,
            };
            if !ok {
                return false;
            }
        }
        true
    }

    /// Filtered `atom_contents` for `for(var/T in atom)` loops without
    /// expanding hundreds of thousands of non-matching turfs in large areas.
    pub(crate) fn filtered_atom_contents(
        &self,
        id: ObjId,
        filter_ty: Option<NodeIndex>,
        input_type: Option<dm::ast::InputType>,
    ) -> Vec<ObjId> {
        if filter_ty.is_none() && input_type.is_none() {
            return self.atom_contents(id);
        }
        let Some(o) = self.obj(id) else { return Vec::new() };
        if o.kind != Kind::Area {
            let mut out = Vec::new();
            for c in o.contents.iter() {
                if self.obj(c).is_some_and(|co| self.obj_matches_filter(co, filter_ty, input_type)) {
                    out.push(c);
                }
            }
            return out;
        }
        let turf_plan = self.filter_kind_plan(Kind::Turf, filter_ty, input_type);
        let mob_plan = self.filter_kind_plan(Kind::Mob, filter_ty, input_type);
        let obj_plan = self.filter_kind_plan(Kind::Obj, filter_ty, input_type);
        let mov_plan = self.filter_kind_plan(Kind::Movable, filter_ty, input_type);
        let mov_possible = mob_plan.0 || obj_plan.0 || mov_plan.0;
        if !turf_plan.0 && !mov_possible {
            return Vec::new();
        }
        let mut out = if turf_plan.1 {
            Vec::with_capacity(o.contents.len())
        } else {
            Vec::new()
        };
        for t in o.contents.iter() {
            let Some(turf) = self.obj(t) else { continue };
            if turf_plan.0 && (turf_plan.1 || self.obj_matches_filter(turf, filter_ty, input_type)) {
                out.push(t);
            }
            if mov_possible && !turf.contents.is_empty() {
                for c in turf.contents.iter() {
                    if self.obj(c).is_some_and(|co| self.obj_matches_filter(co, filter_ty, input_type)) {
                        out.push(c);
                    }
                }
            }
        }
        out
    }

    pub(crate) fn implicit_loop_objects(&self, filter: Option<NodeIndex>, input: Option<dm::ast::InputType>) -> Vec<ObjId> {
        if filter.is_some_and(|ty| self.type_path(ty) == "/client") {
            let mut clients: Vec<_> = self.clients.keys().copied().collect();
            clients.sort_unstable();
            return clients;
        }
        self.filtered_world_objects(filter, input)
    }

    /// True when instances of `ty` are live-iterable via `for(var/datum/.../X)`.
    #[inline]
    pub(crate) fn is_iterable_datum_type(&self, ty: NodeIndex) -> bool {
        self.kind_of_type(ty) == Kind::Datum
            && !self.has_type_flag(ty, tflags::IMAGE | tflags::MUTABLE_APPEARANCE | tflags::DM_FILTER | tflags::CALLEE)
    }

    /// Classify an implicit `for` loop without `in`.
    pub(crate) fn datum_loop_plan(&self, filter: Option<NodeIndex>, input: Option<dm::ast::InputType>) -> DatumLoop {
        let Some(ty) = filter.filter(|&ty| input.is_none() && self.kind_of_type(ty) == Kind::Datum) else {
            return DatumLoop::World;
        };
        if !self.is_iterable_datum_type(ty)
            || matches!(self.type_path(ty), "/list" | "/alist")
            || self.find_type("/list").is_some_and(|l| self.is_subtype(ty, l))
            || self.find_type("/alist").is_some_and(|l| self.is_subtype(ty, l))
        {
            return DatumLoop::Empty;
        }
        DatumLoop::Scan(ty)
    }

    /// Live like on BYOND: a datum created during the loop is visited too.
    pub(crate) fn next_loop_datum(&self, ty: NodeIndex, next: &mut usize) -> Option<ObjId> {
        while let Some((index, obj)) = self.objs.next_datum(*next) {
            *next = index + 1;
            if self.is_subtype(obj.ty, ty) && self.is_iterable_datum_type(obj.ty) {
                return Some(ObjId(index as u32));
            }
        }
        None
    }

    pub(crate) fn filtered_world_objects(
        &self,
        filter_ty: Option<NodeIndex>,
        input_type: Option<dm::ast::InputType>,
    ) -> Vec<ObjId> {
        let mut out = Vec::new();
        for kind in [Kind::Mob, Kind::Obj, Kind::Area, Kind::Turf, Kind::Movable, Kind::Atom] {
            let (possible, all) = self.filter_kind_plan(kind, filter_ty, input_type);
            if !possible {
                continue;
            }
            let ids = self.world_by_kind[kind as usize].iter();
            if all {
                out.extend(ids);
            } else {
                let ft = filter_ty.unwrap();
                out.extend(ids.filter(|&id| self.obj(id).is_some_and(|o| self.is_subtype(o.ty, ft))));
            }
        }
        out
    }

    /// `x in container`, for an atom container (see atom_contents).
    pub fn in_contents(&self, x: ObjId, container: ObjId) -> bool {
        let Some(loc) = self.obj(x).and_then(|o| o.loc) else { return false };
        loc == container
            || self.obj(container).is_some_and(|c| c.kind == Kind::Turf && c.contents.contains(x))
            || (self.obj(container).is_some_and(|c| c.kind == Kind::Area)
                && self.obj(loc).is_some_and(|t| t.kind == Kind::Turf && t.loc == Some(container)))
    }

    /// `owner.contents = list(...)` (or another atom/world): existing direct
    /// contents leave to a null loc first (including an area's turfs), then
    /// the RHS items are added in order.
    pub fn contents_assign(&mut self, owner: ObjId, v: &Value) -> RtResult<()> {
        let items: Vec<Value> = match v {
            Value::List(l) => self.list_items_vec(l),
            Value::Ref(src) if self.obj(*src).is_some_and(|o| o.kind.is_atom() || o.kind == Kind::World) => {
                self.atom_contents(*src).into_iter().map(Value::Ref).collect()
            }
            _ => Vec::new(),
        };
        let current = self.obj(owner).map(|o| o.contents.to_vec()).unwrap_or_default();
        let area = self.obj(owner).is_some_and(|o| o.kind == Kind::Area);
        for c in current {
            if self.obj(c).and_then(|o| o.loc) != Some(owner) {
                continue;
            }
            match self.obj(c).map(|o| o.kind) {
                // BYOND leaves a turf taken out of an area with no area.
                Some(Kind::Turf) if area => self.relocate(c, None),
                Some(k) if k.is_movable() => self.relocate(c, None),
                _ => {}
            }
        }
        self.contents_add_all(owner, &items)
    }

    /// `owner.contents -= v`: a movable (or a turf in an area, or an image at owner) leaves to null.
    pub fn contents_remove(&mut self, owner: ObjId, v: &Value) -> bool {
        let Some(id) = v.as_ref() else { return false };
        let owner_is_area = self.obj(owner).is_some_and(|o| o.kind == Kind::Area);
        let Some(o) = self.obj(id) else { return false };
        if (o.kind.is_movable() || (owner_is_area && o.kind == Kind::Turf)) && o.loc == Some(owner) {
            self.relocate(id, None);
            return true;
        }
        if o.kind != Kind::Appearance
            && self.has_type_flag(o.ty, tflags::IMAGE)
            && o.vars.get_sym(sym::LOC).and_then(|v| v.as_ref()) == Some(owner)
        {
            self.gc_assign_own_sym(id, sym::LOC, Value::Null);
            return true;
        }
        false
    }

    /// Cut range `[start..end)` from `owner.contents`.
    pub fn contents_cut(&mut self, owner: ObjId, start: usize, end: usize) {
        if start >= end {
            return;
        }
        let items = self.atom_contents(owner);
        let end = end.min(items.len());
        if start >= end {
            return;
        }
        let area = self.obj(owner).is_some_and(|o| o.kind == Kind::Area);
        for &c in &items[start..end] {
            if self.obj(c).and_then(|o| o.loc) != Some(owner) {
                continue;
            }
            match self.obj(c).map(|o| o.kind) {
                Some(Kind::Turf) if area => self.relocate(c, None),
                Some(k) if k.is_movable() => self.relocate(c, None),
                _ => {}
            }
        }
    }

    #[inline]
    pub(crate) fn atom_bounds_i32(&self, o: &Obj) -> (i32, i32, i32, i32, i32, i32) {
        let num = |s: Sym, d: i32| o.vars.get_sym(s).and_then(Value::as_num).map_or(d, |n| n as i32);
        let (tw, th) = (i32::from(self.icon_size.0), i32::from(self.icon_size.1));
        (
            num(sym::STEP_X, 0),
            num(sym::STEP_Y, 0),
            num(sym::BOUND_X, 0),
            num(sym::BOUND_Y, 0),
            num(sym::BOUND_WIDTH, tw),
            num(sym::BOUND_HEIGHT, th),
        )
    }

    #[inline]
    pub(crate) fn atom_bounds_f64(&self, o: &Obj) -> (f64, f64, i32, i32, i32, i32) {
        let num_f64 = |s: Sym| o.vars.get_sym(s).and_then(Value::as_num).map_or(0.0, f64::from);
        let num_i32 = |s: Sym, d: i32| o.vars.get_sym(s).and_then(Value::as_num).map_or(d, |n| n as i32);
        let (tw, th) = (i32::from(self.icon_size.0), i32::from(self.icon_size.1));
        (
            num_f64(sym::STEP_X),
            num_f64(sym::STEP_Y),
            num_i32(sym::BOUND_X, 0),
            num_i32(sym::BOUND_Y, 0),
            num_i32(sym::BOUND_WIDTH, tw),
            num_i32(sym::BOUND_HEIGHT, th),
        )
    }

    #[inline]
    pub(crate) fn has_default_bounds(&self, o: &Obj) -> bool {
        let (tw, th) = (i32::from(self.icon_size.0), i32::from(self.icon_size.1));
        let (sx, sy, bx, by, bw, bh) = self.atom_bounds_f64(o);
        o.cell_step || (sx == 0.0 && sy == 0.0 && (bx, by, bw, bh) == (0, 0, tw, th))
    }

    #[inline]
    pub(crate) fn has_default_bounds_id(&self, id: ObjId) -> bool {
        self.obj(id).is_none_or(|o| !o.kind.is_movable() || self.has_default_bounds(o))
    }

    /// All turfs overlapped by `id`'s bounding box when placed at `loc_turf` (`Kind::Turf`).
    pub(crate) fn bounds_turfs_at(&self, id: ObjId, loc_turf: ObjId) -> Vec<ObjId> {
        self.bounds_turfs_at_offset(id, loc_turf, None)
    }

    pub(crate) fn bounds_turfs_at_offset(&self, id: ObjId, loc_turf: ObjId, offset: Option<(i32, i32)>) -> Vec<ObjId> {
        let (Some(o), Some(to)) = (self.obj(id), self.obj(loc_turf)) else {
            return Vec::new();
        };
        if !o.kind.is_movable() || to.kind != Kind::Turf {
            return Vec::new();
        }
        if o.cell_step && offset.is_none() {
            return vec![loc_turf];
        }
        let (tw_i, th_i) = (i32::from(self.icon_size.0), i32::from(self.icon_size.1));
        let (sx, sy, bx, by, bw, bh) = self.atom_bounds_f64(o);
        let (sx, sy) = offset.map_or((sx, sy), |(ox, oy)| (f64::from(ox), f64::from(oy)));
        if sx == 0.0 && sy == 0.0 && (bx, by, bw, bh) == (0, 0, tw_i, th_i) {
            return vec![loc_turf];
        }
        if !sx.is_finite() || !sy.is_finite() {
            return vec![loc_turf];
        }
        let (lx, ly, lz) = to.xyz;
        let (tw, th) = (f64::from(tw_i), f64::from(th_i));
        let span = |p0: f64, size: i32, tile: f64| -> (i32, i32) {
            let d0 = (p0 / tile).floor() as i32;
            let d1 = if size <= 0 {
                d0
            } else {
                (((p0 + f64::from(size)) / tile).ceil() as i32).saturating_sub(1)
            };
            (d0, d1.max(d0))
        };
        let (dx0, dx1) = span(sx + f64::from(bx), bw, tw);
        let (dy0, dy1) = span(sy + f64::from(by), bh, th);
        let x0 = lx.saturating_add(dx0).max(1);
        let x1 = lx.saturating_add(dx1).min(self.maxx);
        let y0 = ly.saturating_add(dy0).max(1);
        let y1 = ly.saturating_add(dy1).min(self.maxy);
        if x0 > x1 || y0 > y1 {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(((x1 - x0 + 1) * (y1 - y0 + 1)).min(64) as usize);
        for y in y0..=y1 {
            for x in x0..=x1 {
                if let Some(&t) = self.grid.get(&(x, y, lz)) {
                    out.push(t);
                }
            }
        }
        out
    }

    /// `atom/movable.locs`: overlapped map turfs (or `list(loc)` if inside a non-turf atom).
    pub fn movable_locs(&self, id: ObjId) -> Vec<ObjId> {
        let Some(o) = self.obj(id) else { return Vec::new() };
        if !o.kind.is_movable() {
            return Vec::new();
        }
        let Some(loc) = o.loc else { return Vec::new() };
        let Some(lo) = self.obj(loc) else { return Vec::new() };
        if lo.kind != Kind::Turf {
            return vec![loc];
        }
        self.bounds_turfs_at(id, loc)
    }

    /// Synchronize extra (`!= loc`) turf `contents` entries for `id`'s bounding box.
    pub fn sync_bounds_locs(&mut self, id: ObjId) {
        let mut has_custom_bounds = false;
        let extra = match self.obj(id) {
            Some(o) if o.kind.is_movable() => match o.loc {
                Some(loc) if !self.has_default_bounds(o) => {
                    has_custom_bounds = true;
                    if self.obj(loc).is_some_and(|lo| lo.kind == Kind::Turf) {
                        let mut turfs = self.bounds_turfs_at(id, loc);
                        turfs.retain(|&t| t != loc);
                        turfs
                    } else {
                        Vec::new()
                    }
                }
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        if has_custom_bounds {
            self.non_default_bounds.insert(id);
        } else {
            self.non_default_bounds.remove(&id);
        }
        if extra.is_empty() && !self.ext.bound_locs.contains_key(&id) {
            return;
        }
        let old = self.ext.bound_locs.remove(&id).unwrap_or_default();
        if old == extra {
            if !extra.is_empty() {
                self.ext.bound_locs.insert(id, extra);
            }
            return;
        }
        if self.obj(id).is_some_and(|o| o.vars.get_sym(sym::OPACITY).is_some_and(Value::truthy)) {
            self.opacity_rev = self.opacity_rev.wrapping_add(1).max(1);
            for &tile in old.iter().chain(&extra) { self.dirty_opacity_tile(tile); }
        }
        let mut removed_any = false;
        for &t in &old {
            if !extra.contains(&t) {
                if let Some(to) = self.obj_mut(t) {
                    if to.contents.remove(id) {
                        self.gc_release_id(id);
                        removed_any = true;
                    }
                }
            }
        }
        for &t in &extra {
            if !old.contains(&t) {
                self.ensure_contents_ranked(t);
                if let Some(to) = self.obj_mut(t) {
                    if !to.contents.contains(id) {
                        to.contents.push_ranked(id, 3);
                        self.gc_retain_id(id);
                    }
                }
            }
        }
        if !extra.is_empty() {
            self.ext.bound_locs.insert(id, extra);
        }
        if removed_any {
            self.gc_queue_candidate(id);
        }
    }

    /// `new /obj(A)`, `loc = A`, `A.contents += obj` and `Move(A)`
    /// probe turf.Enter after unlinking the mover. Keep the original area
    /// as the constructor argument / Move event target. Map assembly, raw
    /// containment maintenance and turf reassignment never run these hooks.
    pub(crate) fn place_at(&mut self, id: ObjId, new: Option<ObjId>) -> RtResult<()> {
        if let Some(dest) = new {
            if self.obj(dest).is_some_and(|o| o.kind == Kind::Area)
                && self.obj(id).is_some_and(|o| o.kind.is_movable()) {
                return self.place_in_area(id, dest);
            }
        }
        self.relocate(id, new);
        Ok(())
    }

    fn place_in_area(&mut self, id: ObjId, area: ObjId) -> RtResult<()> {
        let _roots = crate::gc::TemporaryRoots::new(self);
        self.gc_push_id_root(id);
        self.gc_push_id_root(area);
        self.relocate(id, None);
        // Areas can acquire tiles in arbitrary order. Probe a snapshot of
        // their coordinates, never hold a contents borrow across DM code.
        let mut tiles: Vec<_> = self.obj(area).unwrap().contents.iter().filter_map(|t| {
            let tile = self.obj(t)?;
            let (x, y, z) = tile.xyz;
            (tile.kind == Kind::Turf).then_some((z, y, x, t))
        }).collect();
        tiles.sort_unstable();
        // The 516 search starts at the area's actual first (z,y,x)
        // coordinate. The lower x/y bounds stay fixed across rows and z.
        let (min_x, min_y) = tiles.first().map(|&(_, y, x, _)| (x, y)).unwrap_or_default();
        let usr = if self.obj(id).is_some_and(|o| o.kind == Kind::Mob) { Value::Ref(id) } else { Value::Null };
        let mut dest = area;
        for (_, y, x, tile) in tiles {
            if x < min_x || y < min_y { continue }
            if !self.obj(tile).is_some_and(|t| t.loc == Some(area)) { continue }
            // An Enter probe is not a failed Move. Don't leak its obstacle
            // to a surrounding Move or dispatch a Bump for rejected tiles.
            let previous = self.last_obstacle.take();
            // An outer Enter may already have found a blocker. Transfer
            // its reference to this task while nested DM runs or sleeps.
            // A local ObjId alone is invisible to the GC census.
            let saved = previous.map(|blocker| {
                let guard = crate::gc::TemporaryRoots::new(self);
                self.gc_push_id_root(blocker);
                self.gc_release_id(blocker);
                guard
            });
            let result = self.outside_try(|vm| {
                vm.call_proc(Value::Ref(tile), "Enter",
                    vec![(None, Value::Ref(id)), (None, Value::Null)], usr.clone())
            });
            if let Some(obstacle) = self.last_obstacle.take() {
                self.gc_release_id(obstacle);
            }
            if let Some(blocker) = previous.filter(|&b| self.obj(b).is_some()) {
                self.gc_retain_id(blocker);
                self.last_obstacle = Some(blocker);
            }
            drop(saved);
            let accepted = result?.truthy();
            if self.obj(id).is_none() { return Ok(()) }
            if accepted && self.obj(tile).is_some() {
                dest = tile;
                break;
            }
        }
        // An empty area, or one with no accessible turf, is itself a loc.
        self.relocate(id, Some(dest));
        Ok(())
    }

    fn dirty_opacity_tile(&mut self, tile: ObjId) {
        // Record nullspace edits too, without invalidating any map chunk.
        let pos = self.coords(tile).unwrap_or_default();
        self.grid.invalidate_opacity(pos, self.opacity_rev);
    }

    pub(crate) fn invalidate_atom_opacity(&mut self, id: ObjId) {
        self.opacity_rev = self.opacity_rev.wrapping_add(1).max(1);
        self.dirty_opacity_tile(id);
        if let Some(extra) = self.ext.bound_locs.get(&id) {
            for &tile in extra {
                if let Some(pos) = self.coords(tile) {
                    self.grid.invalidate_opacity(pos, self.opacity_rev);
                }
            }
        }
    }

    /// BYOND ignores a move that would put an atom inside itself.
    pub fn relocate(&mut self, id: ObjId, new: Option<ObjId>) {
        // New() may receive a client or another datum as its first argument.
        // Constructors still see that argument, but only atoms can be a loc.
        let new = new.filter(|&dest| self.obj(dest).is_some_and(|o| o.kind.is_atom()));
        if new.is_some_and(|dest| self.is_inside(dest, id)) { return }
        let old = self.obj(id).and_then(|o| o.loc);
        if crate::replay_visual::recording() {
            if let Some(pos) = self.obj(id).filter(|o| o.kind == Kind::Turf).map(|o| o.xyz) {
                self.grid.bump_chunk_rev(pos);
            }
            for turf in [old, new].into_iter().flatten() {
                if let Some(pos) = self.coords(turf) {
                    self.grid.bump_chunk_rev(pos);
                }
            }
        }
        if (old != new || self.ext.bound_locs.contains_key(&id))
            && self.obj(id).is_some_and(|o| o.kind.is_atom() && o.vars.get_sym(sym::OPACITY).is_some_and(Value::truthy)) {
            self.invalidate_atom_opacity(id);
            if let Some(dest) = new { self.dirty_opacity_tile(dest); }
        }
        if let Some(old_extra) = self.ext.bound_locs.remove(&id) {
            for t in old_extra {
                if let Some(to) = self.obj_mut(t) {
                    if to.contents.remove(id) {
                        self.gc_release_id(id);
                    }
                }
            }
        }
        if old != new {
            self.clear_player_step(id);
            if self.obj(id).is_some_and(|o| {
                o.kind.is_atom()
                    && o.vars.get_sym(sym::LIGHT_RANGE).and_then(Value::as_num).is_some_and(|r| r > 0.0)
                    && o.vars.get_sym(sym::LIGHT_POWER).and_then(Value::as_num).is_some_and(|p| p > 0.0)
            }) {
                for loc_id in [old, new].into_iter().flatten() {
                    if let Some(pos) = self.coords(loc_id) {
                        self.grid.bump_chunk_light_rev(pos);
                    }
                }
            }
        }
        if let Some(old) = old {
            if let Some(o) = self.obj_mut(old) {
                o.contents.remove(id);
            }
        }
        if let Some(o) = self.obj_mut(id) {
            if old != new { o.vars.bump_rev(); }
            o.loc = new;
        }
        if let Some(new) = new {
            let rank = self.contents_rank(new, id);
            self.ensure_contents_ranked(new);
            if let Some(o) = self.obj_mut(new) {
                o.contents.push_ranked(id, rank);
            }
        }
        if old.is_some() {
            self.gc_release_id(id);
        }
        if let Some(old) = old {
            self.gc_release_id(old);
        }
        if let Some(new) = new {
            self.gc_retain_id(id);
            self.gc_retain_id(new);
        }
        if old != new {
            if let Some(xyz) = self.obj(id).filter(|o| o.kind == Kind::Turf).map(|o| o.xyz) {
                let mut cache = self.area_var_coords_cache.borrow_mut();
                if let Some(old_area) = old {
                    cache.remove(&old_area);
                }
                if let Some(new_area) = new {
                    if let Some(cur) = cache.get_mut(&new_area) {
                        if cur.2 == 0 || (xyz.2, xyz.1, xyz.0) < (cur.2, cur.1, cur.0) {
                            *cur = xyz;
                        }
                    }
                }
            }
        }
        if new.is_some() {
            self.sync_bounds_locs(id);
        } else {
            self.non_default_bounds.remove(&id);
        }
        if self.obj(id).is_some_and(|o| o.kind.is_movable()) {
            let new_turf_xyz = new
                .and_then(|l| self.obj(l))
                .filter(|o| o.kind == Kind::Turf)
                .map(|o| o.xyz);
            match new_turf_xyz {
                Some((x, y, z)) => {
                    if !self.ext.oversized_entries.is_empty()
                        && self.ext.oversized_entries.contains_key(&id)
                    {
                        self.move_oversized_entry(id, x, y, z);
                    } else {
                        let old_was_turf = old
                            .and_then(|l| self.obj(l))
                            .is_some_and(|o| o.kind == Kind::Turf);
                        if !old_was_turf {
                            self.sync_oversized_transform(id);
                        }
                    }
                }
                None => {
                    if !self.ext.oversized_entries.is_empty() {
                        self.remove_oversized_entry(id);
                    }
                }
            }
        }
        if old != new {
            self.note_early_view_atom_moved(id);
        }
    }

    /// BYOND contents rank: 0 = owned Turf, 1 = owned Obj/Movable, 2 = owned Mob,
    /// 3 = non-owned overlapping wide movable (or fallback tail).
    #[inline]
    fn contents_rank(&self, holder: ObjId, id: ObjId) -> u8 {
        let Some(o) = self.obj(id) else { return 3 };
        if o.loc != Some(holder) {
            return 3;
        }
        match o.kind {
            Kind::Turf => 0,
            Kind::Obj | Kind::Movable => 1,
            Kind::Mob => 2,
            _ => 3,
        }
    }

    /// Lazily upgrades an unranked container (e.g. restored from a snapshot) once.
    #[inline]
    fn ensure_contents_ranked(&mut self, holder: ObjId) {
        if self.obj(holder).is_some_and(|o| !o.contents.is_ranked()) {
            let items = self.obj(holder).unwrap().contents.to_vec();
            let ranks: Vec<u8> = items.iter().map(|&item| self.contents_rank(holder, item)).collect();
            if let Some(o) = self.obj_mut(holder) {
                o.contents.rebuild_ranked(&items, &ranks);
            }
        }
    }

    /// The turf an atom is ultimately on.
    fn containing_turf(&self, id: ObjId) -> Option<(ObjId, &Obj)> {
        let mut cur = id;
        for _ in 0..64 {
            let o = self.obj(cur)?;
            match o.kind {
                Kind::Turf => return Some((cur, o)),
                Kind::Area => return None,
                _ => cur = o.loc?,
            }
        }
        None
    }

    pub fn turf_of(&self, id: ObjId) -> Option<ObjId> {
        self.containing_turf(id).map(|(id, _)| id)
    }

    pub fn coords(&self, id: ObjId) -> Option<(i32, i32, i32)> {
        self.containing_turf(id).map(|(_, tile)| tile.xyz)
    }

    /// Whether `inner` is `outer` or lies anywhere in its contents.
    fn is_inside(&self, inner: ObjId, outer: ObjId) -> bool {
        let mut cur = Some(inner);
        while let Some(o) = cur.and_then(|id| self.obj(id)).filter(|o| o.kind.is_movable()) {
            if cur == Some(outer) { return true }
            cur = o.loc;
        }
        false
    }

    /// Atom coordinate vars differ from get_dist(): contained movables have
    /// zero coordinates, while an area uses its lowest z/y/x contained turf.
    pub(crate) fn atom_var_coords(&self, id: ObjId) -> (i32, i32, i32) {
        let Some(obj) = self.obj(id) else { return (0, 0, 0) };
        match obj.kind {
            Kind::Turf => obj.xyz,
            Kind::Area => {
                if let Some(&cached) = self.area_var_coords_cache.borrow().get(&id) {
                    return cached;
                }
                let coords = obj.contents.iter().filter_map(|id| self.obj(id))
                    .filter(|turf| turf.kind == Kind::Turf)
                    .map(|turf| turf.xyz)
                    .min_by_key(|&(x, y, z)| (z, y, x)).unwrap_or((0, 0, 0));
                self.area_var_coords_cache.borrow_mut().insert(id, coords);
                coords
            }
            _ => obj.loc.and_then(|id| self.obj(id)).filter(|loc| loc.kind == Kind::Turf)
                .map(|loc| loc.xyz).unwrap_or((0, 0, 0)),
        }
    }

    /// Name carried by a filter, used for lookup in attached filter lists.
    pub fn filter_name(&self, value: &Value) -> Option<Rc<str>> {
        let obj = self.obj(value.as_ref()?)?;
        if !self.has_type_flag(obj.ty, tflags::DM_FILTER) { return None; }
        match obj.vars.get_sym(sym::NAME) {
            Some(Value::Text(name)) if !name.flat().is_empty() => Some(name.flat()),
            _ => None,
        }
    }

    pub(crate) fn new_value(&mut self, ty: NodeIndex, args: CallArgs<'_>, usr: Value, global: Option<Sym>) -> RtResult<Value> {
        if self.type_path(ty) == "/list" {
            // new /list(2, 3): two lists of three nulls each (any depth).
            const MAX_TOTAL_ELEMS: usize = 1 << 26;
            fn log_oom(vm: &Vm) {
                if !vm.out_of_memory_logged.replace(true) {
                    vm.emit_world_log("BUG: Out of memory.");
                }
            }
            fn dims(vm: &Vm, d: &[f32], remaining: &mut usize) -> Value {
                let [len, rest @ ..] = d else { return Value::list(Vec::new()) };
                let Some(len) = vm.list_room(*len) else { return Value::Null };
                if len > *remaining {
                    log_oom(vm);
                    return Value::Null;
                }
                *remaining -= len;
                let mut items = Vec::new();
                if items.try_reserve_exact(len).is_err() {
                    log_oom(vm);
                    return Value::Null;
                }
                if rest.is_empty() {
                    items.resize(len, Value::Null);
                    return Value::list(items);
                }
                for _ in 0..len {
                    items.push(dims(vm, rest, remaining));
                }
                Value::list(items)
            }
            let d: Vec<f32> = args.into_values().iter().map(|v| v.as_num().unwrap_or(0.0)).collect();
            // Reject multi-dimensional shapes whose cumulative element tree exceeds
            // the budget upfront so e.g. `new /list(1000, 1000000)` returns null
            // without allocating ~1 GiB first. Keep single-dimension OOM shapes like
            // `new /list(2, 1.#INF)` flowing into `dims()` to match BYOND's `list(null, null)`.
            if d.len() > 1 {
                let mut nodes: usize = 1;
                let mut total: usize = 0;
                for &raw in &d {
                    let dim = raw.max(0.0) as usize;
                    if dim == 0 || dim > MAX_TOTAL_ELEMS {
                        break;
                    }
                    let Some(level) = nodes.checked_mul(dim) else {
                        log_oom(self);
                        return Ok(Value::Null);
                    };
                    let Some(next_total) = total.checked_add(level) else {
                        log_oom(self);
                        return Ok(Value::Null);
                    };
                    if next_total > MAX_TOTAL_ELEMS {
                        log_oom(self);
                        return Ok(Value::Null);
                    }
                    total = next_total;
                    nodes = level;
                }
            }
            let mut remaining = MAX_TOTAL_ELEMS;
            return Ok(dims(self, &d, &mut remaining));
        }
        if self.type_path(ty) == "/alist" {
            let l = Value::list(Vec::new());
            let Value::List(lr) = &l else { unreachable!() };
            lr.borrow_mut().alist = true;
            for (key, val) in args.into_named() {
                if let Some(k) = key {
                    let kv = Value::str(&k);
                    let known = lr.borrow().contains(&kv);
                    if !known {
                        self.gc_list_retain_item(lr, &kv);
                    }
                    self.gc_list_retain_item(lr, &val);
                    let old = {
                        let mut lm = lr.borrow_mut();
                        if !known {
                            lm.items.push(kv.clone());
                        }
                        lm.assoc.insert(kv.key(), val)
                    };
                    if let Some(prev) = old {
                        self.gc_list_release_item(lr, &prev);
                    }
                } else {
                    let known = lr.borrow().contains(&val);
                    if !known {
                        self.gc_list_retain_item(lr, &val);
                        self.register_alist_ref_key(lr, &val);
                        lr.borrow_mut().items.push(val);
                    }
                }
            }
            return Ok(l);
        }
        if self.type_path(ty) == "/pixloc" {
            return self.native_pixloc(&args.into_values());
        }
        Ok(Value::Ref(self.create_for_global(ty, args, usr, global)?))
    }

    // BYOND exposes fields on appearances and filters, but no datum
    // membership or methods. The /dm_filter type path itself still exists.
    #[inline]
    pub(crate) fn reflected_type(&self, id: ObjId) -> Option<NodeIndex> {
        let o = self.obj(id)?;
        (o.kind != Kind::Appearance && self.ty_dm_filter != Some(o.ty)).then_some(o.ty)
    }

    pub fn istype(&self, v: &Value, t: NodeIndex) -> bool {
        match v {
            Value::Ref(id) => self.reflected_type(*id).is_some_and(|ty| self.is_subtype(ty, t)),
            Value::List(l) => match self.type_path(t) {
                // A filters collection supports islist() and list operations
                // but does not pass istype(collection, /list) on 516.
                "/list" => {
                    let list = l.borrow();
                    !list.alist && list.filters_of().is_none()
                }
                "/alist" => l.borrow().alist,
                _ => false,
            },
            _ => false,
        }
    }

    pub(crate) fn list_type(&self, l: &ListRef) -> NodeIndex {
        self.find_type(l.borrow().type_path()).unwrap()
    }

    /// `initial(L.name)`: a `.vars` proxy delegates to the owner's type;
    /// otherwise only an `/alist` knows its `.type`.
    pub(crate) fn initial_list_var(&mut self, l: &ListRef, name: &str) -> RtResult<Value> {
        if let Some(owner) = l.borrow().vars_of() {
            let Some(ty) = self.obj(owner).map(|o| o.ty) else { return Ok(Value::Null) };
            let sym = self.intern(name);
            return Ok(self.initial_type_var_opt(ty, sym)?.unwrap_or(Value::Null));
        }
        Ok(if name == "type" && l.borrow().alist { Value::Path(self.list_type(l)) } else { Value::Null })
    }

    /// `locate(type_or_proto) in list` matches both instances (`istype`) and
    /// typepaths that are subtypes of `t`, matching BYOND 516 semantics.
    #[inline]
    pub(crate) fn locate_matches_type(&self, v: &Value, t: NodeIndex) -> bool {
        self.istype(v, t) || matches!(v, Value::Path(p) if self.is_subtype(*p, t))
    }

    /// `in world`: every atom, in BYOND's order: mobs, objs, areas, turfs
    /// (tg relies on objects initializing before the turfs they are on).
    pub fn all_objects(&self) -> Vec<Value> {
        let mut out = Vec::new();
        for kind in [Kind::Mob, Kind::Obj, Kind::Area, Kind::Turf] {
            out.extend(self.world_by_kind[kind as usize].iter().map(Value::Ref));
        }
        out
    }

    /// The first type match in the same order as `all_objects`, without
    /// constructing a snapshot of the whole world for a single lookup.
    pub fn locate_world_type(&self, ty: NodeIndex) -> Value {
        for kind in [Kind::Mob, Kind::Obj, Kind::Area, Kind::Turf] {
            let (possible, _) = self.filter_kind_plan(kind, Some(ty), None);
            if !possible {
                continue;
            }
            if let Some(id) = self.world_by_kind[kind as usize].iter().find(|&id| {
                self.obj(id).is_some_and(|o| self.is_subtype(o.ty, ty))
            }) {
                return Value::Ref(id);
            }
        }
        Value::Null
    }

    #[inline]
    pub(crate) fn is_vis_holder(&self, id: ObjId) -> bool {
        self.obj(id).is_some_and(|o| {
            o.kind.is_atom() || (o.kind != Kind::Appearance && self.has_type_flag(o.ty, tflags::IMAGE))
        })
    }

    #[inline]
    pub(crate) fn is_vis_item(&self, id: ObjId) -> bool {
        self.obj(id).is_some_and(|o| {
            o.kind == Kind::Turf
                || o.kind.is_movable()
                || o.kind == Kind::Appearance
                || self.has_type_flag(o.ty, tflags::IMAGE)
        })
    }

    #[inline]
    pub(crate) fn has_vis_locs(&self, id: ObjId) -> bool {
        self.obj(id).is_some_and(|o| o.kind == Kind::Turf || o.kind.is_movable())
    }

    /// Return (creating lazily if unset) the canonical `vis_contents` list for `holder`.
    pub(crate) fn ensure_vis_contents_list(&mut self, holder: ObjId) -> Option<ListRef> {
        if !self.is_vis_holder(holder) {
            return None;
        }
        if let Some(existing) = self.vis_contents_lists.get(&holder) {
            return Some(existing.clone());
        }
        let mut list = DmList::default();
        list.set_vis_contents_of(holder);
        let lr = ListCell::new_rc(list);
        self.obj_mut(holder)?.vars.bump_rev();
        self.vis_contents_lists.insert(holder, lr.clone());
        if let Some(Value::List(init_list)) = self.obj(holder)?.vars.get_sym(sym::VIS_CONTENTS).cloned() {
            let items = self.list_items_vec(&init_list);
            self.gc_assign_own_sym(holder, sym::VIS_CONTENTS, Value::Null);
            for item in &items {
                self.vis_link_at(holder, item, None);
            }
        }
        Some(lr)
    }

    /// Return (creating lazily if unset) the canonical weak `vis_locs` list for `child`.
    pub(crate) fn ensure_vis_locs_list(&mut self, child: ObjId) -> Option<ListRef> {
        if !self.has_vis_locs(child) {
            return None;
        }
        if let Some(existing) = self.vis_locs_lists.get(&child) {
            return Some(existing.clone());
        }
        let mut list = DmList::default();
        list.set_vis_locs_of(child);
        let lr = ListCell::new_rc(list);
        self.vis_locs_lists.insert(child, lr.clone());
        if let Some(o) = self.objs.get_mut(child.0 as usize) {
            o.has_vis_locs = true;
        }
        Some(lr)
    }

    pub(crate) fn vis_link_at(&mut self, holder: ObjId, v: &Value, at: Option<usize>) -> bool {
        let Some(child) = v.as_ref() else { return false };
        if !self.is_vis_holder(holder) || !self.is_vis_item(child) {
            return false;
        }
        let Some(vc) = self.ensure_vis_contents_list(holder) else { return false };
        if vc.borrow().items.iter().any(|x| x.as_ref() == Some(child)) {
            return false;
        }
        let item = Value::Ref(child);
        self.gc_retain_id(child);
        {
            let mut bm = vc.borrow_mut();
            match at {
                Some(pos) => {
                    let idx = pos.min(bm.items.len());
                    bm.items.insert(idx, item);
                }
                None => bm.items.push(item),
            }
        }
        if let Some(vl) = self.ensure_vis_locs_list(child) {
            // The forward edge was absent; all insertions update both lists here.
            // Many thousands of turfs can reference the same weather overlay.
            vl.borrow_mut().items.push(Value::Ref(holder));
        } else {
            self.vis_image_holders.entry(child).or_default().push(holder);
        }
        self.mark_replay_dirty(holder);
        true
    }

    pub(crate) fn vis_unlink(&mut self, holder: ObjId, child: ObjId) -> bool {
        let mut removed = 0usize;
        if let Some(vc) = self.vis_contents_lists.get(&holder).cloned() {
            let mut bm = vc.borrow_mut();
            let before = bm.items.len();
            bm.items.retain(|x| x.as_ref() != Some(child));
            removed = before - bm.items.len();
        }
        for _ in 0..removed {
            self.gc_release_id(child);
        }
        if let Some(vl) = self.vis_locs_lists.get(&child).cloned() {
            vl.borrow_mut().items.retain(|x| x.as_ref() != Some(holder));
        }
        if let Some(holders) = self.vis_image_holders.get_mut(&child) {
            holders.retain(|&h| h != holder);
            if holders.is_empty() {
                self.vis_image_holders.remove(&child);
            }
        }
        if removed > 0 {
            self.mark_replay_dirty(holder);
        }
        removed > 0
    }

    pub(crate) fn vis_remove_value(&mut self, list: &ListRef, v: &Value) -> bool {
        let Some(id) = v.as_ref() else { return false };
        let (vc_of, vl_of) = {
            let b = list.borrow();
            (b.vis_contents_of(), b.vis_locs_of())
        };
        if let Some(holder) = vc_of {
            self.vis_unlink(holder, id)
        } else if let Some(child) = vl_of {
            self.vis_unlink(id, child)
        } else {
            false
        }
    }

    pub(crate) fn vis_add_all(&mut self, list: &ListRef, v: &Value) {
        let (vc_of, vl_of) = {
            let b = list.borrow();
            (b.vis_contents_of(), b.vis_locs_of())
        };
        let items: Vec<Value> = match v {
            Value::List(o) => self.list_items_vec(o),
            other => vec![other.clone()],
        };
        if let Some(holder) = vc_of {
            for it in &items {
                self.vis_link_at(holder, it, None);
            }
        } else if let Some(child) = vl_of {
            let cv = Value::Ref(child);
            for it in &items {
                if let Some(holder) = it.as_ref() {
                    self.vis_link_at(holder, &cv, None);
                }
            }
        }
    }

    pub(crate) fn vis_insert_value(&mut self, list: &ListRef, v: &Value, pos: &mut usize) {
        let (vc_of, vl_of) = {
            let b = list.borrow();
            (b.vis_contents_of(), b.vis_locs_of())
        };
        let items: Vec<Value> = match v {
            Value::List(o) => self.list_items_vec(o),
            other => vec![other.clone()],
        };
        if let Some(holder) = vc_of {
            for it in &items {
                if self.vis_link_at(holder, it, Some(*pos)) {
                    *pos += 1;
                }
            }
        } else if let Some(child) = vl_of {
            let cv = Value::Ref(child);
            for it in &items {
                if let Some(holder) = it.as_ref() {
                    // Add parent at end/anywhere; vis_locs reflects active vis_contents holders.
                    if self.vis_link_at(holder, &cv, None) {
                        *pos += 1;
                    }
                }
            }
        }
    }

    pub(crate) fn vis_cut(&mut self, list: &ListRef, start: usize, end: usize) {
        if start >= end {
            return;
        }
        let (vc_of, vl_of, ids) = {
            let b = list.borrow();
            let end = end.min(b.items.len());
            if start >= end {
                return;
            }
            let ids: Vec<ObjId> = b.items[start..end].iter().filter_map(Value::as_ref).collect();
            (b.vis_contents_of(), b.vis_locs_of(), ids)
        };
        if let Some(holder) = vc_of {
            for child in ids {
                self.vis_unlink(holder, child);
            }
        } else if let Some(child) = vl_of {
            for holder in ids {
                self.vis_unlink(holder, child);
            }
        }
    }

    pub(crate) fn vis_retain_only(&mut self, list: &ListRef, keep: &Value) {
        let keep_items: Vec<Value> = match keep {
            Value::List(o) => self.list_items_vec(o),
            other => vec![other.clone()],
        };
        let (vc_of, vl_of, to_remove) = {
            let b = list.borrow();
            let to_remove: Vec<ObjId> = b
                .items
                .iter()
                .filter(|item| !keep_items.iter().any(|k| k.dm_eq(item)))
                .filter_map(Value::as_ref)
                .collect();
            (b.vis_contents_of(), b.vis_locs_of(), to_remove)
        };
        if let Some(holder) = vc_of {
            for child in to_remove {
                self.vis_unlink(holder, child);
            }
        } else if let Some(child) = vl_of {
            for holder in to_remove {
                self.vis_unlink(holder, child);
            }
        }
    }

    pub(crate) fn vis_clear_holder(&mut self, holder: ObjId) {
        let Some(vc) = self.vis_contents_lists.get(&holder).cloned() else {
            return;
        };
        let children: Vec<ObjId> = vc.borrow().items.iter().filter_map(Value::as_ref).collect();
        for child in children {
            self.vis_unlink(holder, child);
        }
    }

    pub(crate) fn vis_clear_child(&mut self, child: ObjId) {
        let mut holders = Vec::new();
        if let Some(vl) = self.vis_locs_lists.get(&child).cloned() {
            holders.extend(vl.borrow().items.iter().filter_map(Value::as_ref));
        }
        if let Some(img_holders) = self.vis_image_holders.remove(&child) {
            holders.extend(img_holders);
        }
        for holder in holders {
            self.vis_unlink(holder, child);
        }
        if let Some(vl) = self.vis_locs_lists.get(&child).cloned() {
            vl.borrow_mut().items.clear();
        }
    }

    pub(crate) fn vis_assign_contents(&mut self, holder: ObjId, v: &Value) {
        let items: Vec<Value> = match v {
            Value::Null => Vec::new(),
            Value::List(o) => self.list_items_vec(o),
            other => vec![other.clone()],
        };
        self.vis_clear_holder(holder);
        let _ = self.ensure_vis_contents_list(holder);
        for item in &items {
            self.vis_link_at(holder, item, None);
        }
    }

    pub(crate) fn vis_assign_locs(&mut self, child: ObjId, v: &Value) {
        let items: Vec<Value> = match v {
            Value::Null => Vec::new(),
            Value::List(o) => self.list_items_vec(o),
            other => vec![other.clone()],
        };
        self.vis_clear_child(child);
        let _ = self.ensure_vis_locs_list(child);
        let cv = Value::Ref(child);
        for item in &items {
            if let Some(holder) = item.as_ref() {
                self.vis_link_at(holder, &cv, None);
            }
        }
    }

}

/// Marks an object whose built-in Del() is running, a second one does nothing
struct DelGuard(*mut Vm, ObjId);

impl DelGuard {
    fn enter(vm: &mut Vm, id: ObjId) -> Option<Self> {
        vm.del_in_progress.insert(id).then(|| Self(vm, id))
    }
}

impl Drop for DelGuard {
    fn drop(&mut self) {
        unsafe { (*self.0).del_in_progress.remove(&self.1); }
    }
}

fn is_del_clearable(f: &Frame, vm: &Vm, e: &Expression) -> bool {
    let Expression::Base { term, follow } = e else { return false };
    match follow.last() {
        None => match &term.elem {
            Term::Ident(name) => match name.as_str() {
                "src" | "world" | "global" => false,
                "callee" | "caller" | "vars" => {
                    vm.sym_opt(name.as_str()).is_some_and(|s| f.has_local(s) || f.has_static(s))
                }
                _ => true,
            },
            Term::GlobalIdent(_) => true,
            _ => false,
        },
        Some(last) => Vm::is_del_clearable_follow(&last.elem),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loop_without_in_goes_over_live_datums() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        std::fs::write(&dme, r#"
/datum/d
    var/name
    New(name)
        src.name = name
/world/New()
    var/list/held = list(new /datum/d("first"))
    world.maxx = 70
    world.maxy = 70
    held += new /datum/d("second")
    for(var/datum/d/X)
        world.log << X.name
        if(X.name == "second")
            held += new /datum/d("third")
        if(X.name == "first")
            del(X)
    var/n = 0
    for(var/datum/X)
        n++
    world.log << n
"#).unwrap();
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.gc_verify_override = Some((1, true));
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            let output = vm.log_sink.take().unwrap().into_inner();
            assert_eq!(output, ["first", "second", "third", "2"], "compiled {compiled}");
        }
    }

    #[test]
    fn errors_in_the_del_and_new_of_a_turf_do_not_reach_the_try_around_it() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        std::fs::write(&dme, r#"
/world/maxx = 1
/world/maxy = 1
/world/turf = /turf/base
/var/loud = 0
/proc/fails()
    throw EXCEPTION("bang")
/turf/base/New()
    if(loud)
        fails()
        world.log << "new goes on"
/turf/t/Del()
    fails()
    world.log << "del goes on"
/turf/sleeps/Del()
    sleep(1)
    world.log << "woke as [type]"
/world/New()
    try
        var/turf/T = new /turf/t(locate(1, 1, 1))
        loud = 1
        del(T)
        loud = 0
        T = new /turf/t(locate(1, 1, 1))
        T = new /turf/sleeps(T)
        T = new /turf(T)
        world.log << "replaced by [T.type]"
        fails()
    catch(var/exception/e)
        world.log << "caught [e.name]"
"#).unwrap();
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.gc_verify_override = Some((1, true));
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            for _ in 0..4 {
                vm.tick_start = std::time::Instant::now();
                vm.tick();
            }
            let output = vm.log_sink.take().unwrap().into_inner();
            assert_eq!(
                output,
                ["del goes on", "new goes on", "del goes on", "replaced by /turf", "caught bang", "woke as /turf"],
                "compiled {compiled}"
            );
        }
    }

    #[test]
    fn turf_replacement_roots_trailing_new_args_across_old_del() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        std::fs::write(&dme, r#"
/world/maxx = 1
/world/maxy = 1
/datum/payload
    var/label = "alive"
    Del()
        world.log << "payload deleted"
        ..()
/turf/old/Del()
    var/x = 1
    x += 1
    world.log << "old del [x]"
/turf/rep/New(loc, datum/payload/P)
    ..()
    world.log << "rep new [istype(P) ? P.label : "null"]"
/world/New()
    var/turf/T = new /turf/old(locate(1, 1, 1))
    new /turf/rep(T, new /datum/payload())
    new /turf/old(T)
    new /turf/rep(T, P = new /datum/payload())
    world.log << "done"
"#).unwrap();
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.gc_verify_override = Some((1, true));
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            let output = vm.log_sink.take().unwrap().into_inner();
            assert_eq!(
                output,
                [
                    "old del 2",
                    "rep new alive",
                    "payload deleted",
                    "old del 2",
                    "rep new alive",
                    "payload deleted",
                    "done",
                ],
                "compiled {compiled}"
            );
        }
    }

    #[test]
    fn del_does_not_wait_for_a_sleeping_del() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        std::fs::write(&dme, r#"
/var/count = 0
/obj/sleeper/Del()
    world.log << "sleeps"
    sleep(1)
    world.log << "wakes [isnull(loc)]"
    ..()
/obj/plain/Del()
    world.log << "plain"
    ..()
/datum/link
    var/datum/link/next
    Del()
        count++
        ..()
/proc/chain()
    var/datum/link/head
    for(var/i in 1 to 1000)
        var/datum/link/link = new
        link.next = head
        head = link
/world/New()
    var/obj/box = new
    var/list/L = list(box, new /obj/sleeper(box), new /obj/plain(box))
    del(box)
    world.log << "returned [isnull(L[1])] [isnull(L[2])] [isnull(L[3])]"
    sleep(2)
    world.log << "later [isnull(L[2])]"
    chain()
    while(count < 1000)
        sleep(1)
    world.log << "chain [count]"
"#).unwrap();
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            for _ in 0..1000 {
                vm.tick_start = std::time::Instant::now();
                vm.tick();
                if vm.log_sink.as_ref().unwrap().borrow().len() == 6 { break }
            }
            let output = vm.log_sink.take().unwrap().into_inner();
            assert_eq!(
                output,
                ["sleeps", "plain", "returned 1 0 1", "wakes 1", "later 1", "chain 1000"],
                "compiled {compiled}"
            );
        }
    }

    #[test]
    fn non_sleeping_del_chain_runs_inline_without_spawning_fibers() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("chain.dme");
        std::fs::write(&dme, r#"
/var/count = 0
/datum/chain_node
    var/datum/chain_node/next
    Del()
        count++
        if(next)
            del(next)
        ..()
/world/New()
    var/datum/chain_node/head
    for(var/i in 1 to 250)
        var/datum/chain_node/n = new
        n.next = head
        head = n
    del(head)
    world.log << "deleted [count]"
"#).unwrap();
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            let output = vm.log_sink.take().unwrap().into_inner();
            assert_eq!(output, ["deleted 250"], "compiled {compiled}");
            // Only the top-level world/New task should have been created (no per-Del fibers).
            assert!(
                vm.task_count < 10,
                "expected zero-coroutine inline Del() fast path, got task_count={} (compiled={compiled})",
                vm.task_count
            );
            let chain_ty = vm.find_type("/datum/chain_node").unwrap();
            assert!(!vm.del_may_sleep(chain_ty), "chain_node/Del must be statically non-sleeping");
        }
    }

    #[test]
    fn explicit_del_of_sleeping_client_detaches_and_disconnects_on_wake() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("client_del_sleep.dme");
        std::fs::write(&dme, r#"
/client/Del()
    world.log << "client del start"
    sleep(1)
    world.log << "client del wake"
    ..()
/world/proc/kick(client/C)
    del(C)
    world.log << "kick returned [isnull(C)]"
"#).unwrap();
        let login = crate::net::Login {
            key: "Sleeper".into(),
            locale: "en".into(),
            token: String::new(),
            cid: String::new(),
            address: "127.0.0.1".into(),
            view_delta: false,
        };
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            let (tx, _rx) = std::sync::mpsc::channel();
            let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));
            vm.top_level(move |vm| {
                vm.call_proc(Value::Ref(vm.world), "kick", vec![(None, Value::Ref(client))], Value::Null)
            });
            assert!(vm.obj(client).is_some(), "sleeping client/Del() has not completed yet (compiled={compiled})");
            for _ in 0..3 {
                vm.tick_start = std::time::Instant::now();
                vm.tick();
            }
            assert!(vm.obj(client).is_none(), "client must be destroyed after sleeping Del() completes (compiled={compiled})");
            assert!(!vm.clients.contains_key(&client));
            assert_eq!(
                vm.log_sink.take().unwrap().into_inner(),
                ["client del start", "kick returned 1", "client del wake"],
                "compiled {compiled}"
            );
        }
    }

    #[test]
    fn an_atom_is_never_placed_inside_itself() {
        let dir = tempfile::tempdir().unwrap();
        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            dir.path().into(),
            Default::default(),
        );
        let ty = vm.find_type("/obj").unwrap();
        let [outer, bag, item] = [(); 3].map(|()| vm.instantiate(ty).unwrap());
        vm.relocate(bag, Some(outer));
        vm.relocate(item, Some(bag));
        for dest in [outer, bag, item] {
            vm.relocate(outer, Some(dest));
            assert_eq!(vm.obj(outer).unwrap().loc, None);
        }
        vm.relocate(bag, Some(item));
        assert_eq!(vm.obj(bag).unwrap().loc, Some(outer));
        assert_eq!(vm.atom_contents(outer), [bag]);
        assert_eq!(vm.atom_contents(item), []);
        vm.relocate(item, Some(outer));
        assert_eq!(vm.atom_contents(outer), [bag, item]);
    }

    #[test]
    fn a_deleted_turf_is_replaced_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 2
    maxy = 1
    maxz = 1
/turf/custom/proc/suicide()
    . = "dot"
    del(src)
    return "end"
/turf/custom/proc/through_variable()
    var/turf/T = src
    del(T)
    return "[isnull(T)] [src.type]"
/world/New()
    var/turf/custom/T = new(locate(2, 1, 1))
    var/obj/O = new(T)
    var/list/L = list(T)
    del(L[1])
    world.log << "[isnull(L[1])] [T.type] [O.loc == T] [locate(2, 1, 1) == T]"
    T = new(T)
    world.log << "[T.suicide()] [T.type]"
    T = new(T)
    world.log << T.through_variable()
    try
        T = new /turf/custom
        world.log << "bad_turf ok"
    catch(var/exception/e)
        world.log << "bad_turf [e.name]"
"#).unwrap();
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            let output = vm.log_sink.take().unwrap().into_inner();
            assert_eq!(output, ["1 /turf 1 1", "dot /turf", "1 /turf", "bad_turf bad loc"], "compiled {compiled}");
            // Deleting an unplaced turf destroys it instead of replacing in place.
            let unplaced = vm.instantiate(vm.find_type("/turf/custom").unwrap()).unwrap();
            vm.delete(unplaced).unwrap();
            assert!(vm.obj(unplaced).is_none(), "compiled {compiled}");
        }
    }

    #[test]
    fn del_compiles_without_ast_expr_fallback_and_handles_shadowed_and_safe_nav() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 3
    maxy = 1
    maxz = 1
    turf = /turf/base
/turf/base
/turf/custom
/obj/holder
    var/turf/field
/var/cnt = 0
/proc/get_h_null(obj/holder/H)
    cnt++
    return cnt == 1 ? H : null
/proc/del_suite()
    if(1)
        var/obj/T = new
        world.log << "obj1 [T.type]"
    if(1)
        var/turf/T = new /turf/custom(locate(2, 1, 1))
        del(T)
        world.log << "sib [isnull(T)] [locate(2, 1, 1):type]"
    if(1)
        var/static/obj/S = new
        world.log << "stat1 [S.type]"
    if(1)
        var/turf/S = new /turf/custom(locate(2, 1, 1))
        del(S)
        world.log << "stat_sib [isnull(S)] [locate(2, 1, 1):type]"
    var/obj/holder/H = new
    var/turf/T2 = new /turf/custom(locate(3, 1, 1))
    H.field = T2
    cnt = 0
    del(get_h_null(H)?.field)
    world.log << "safe_void [H.field == T2] [T2.type] [cnt]"
    var/list/L = list(T2)
    var/ptr = &T2
    del(*ptr)
    world.log << "deref [isnull(T2)] [locate(3, 1, 1):type] [L[1]:type]"
    del(locate(3, 1, 1))
/world/New()
    del_suite()
"#).unwrap();
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            let output = vm.log_sink.take().unwrap().into_inner();
            assert_eq!(
                output,
                [
                    "obj1 /obj",
                    "sib 1 /turf/base",
                    "stat1 /obj",
                    "stat_sib 1 /turf/base",
                    "safe_void 1 /turf/custom 2",
                    "deref 1 /turf/base /turf/base",
                ],
                "compiled {compiled}"
            );
            if compiled {
                let root = vm.tree.root().index();
                let cp = vm.get_or_compile_proc(root, 0, "del_suite").expect("compiled del_suite");
                assert!(cp.exprs.is_empty(), "del_suite must not retain AST expressions for del()");
            }
        }
    }

    #[test]
    fn del_of_anything_but_an_object_or_a_plain_list_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        std::fs::write(&dme, r#"
/obj/holder
    var/value
/proc/attempt(which)
    var/obj/holder/H = new
    var/obj/inside = new(H)
    H.name = "holder"
    H.value = list("number" = 5, "zero" = 0, "text" = "a", "path" = /obj, "proc" = /proc/attempt, "file" = file("a"), "log" = world.log, "list" = list(1), "datum" = new /datum)[which]
    try
        switch(which)
            if("literal")
                del(5)
            if("null")
                del(null)
            if("contents")
                del(H.contents)
            if("vars")
                del(H.vars)
            if("overlays")
                del(H.overlays)
            if("underlays")
                del(H.underlays)
            if("vis_contents")
                del(H.vis_contents)
            if("appearance")
                H.value = H.appearance
                del(H.value)
            else
                del(H.value)
        . = "fine"
    catch(var/exception/e)
        . = e.name
    world.log << "[which]: [.], [isnull(H.value)] [H.name] [isnull(inside)]"
/world/New()
    for(var/which in list("number", "zero", "text", "path", "proc", "file", "log", "literal", "contents", "vars", "overlays", "underlays", "vis_contents", "appearance", "null", "list", "datum"))
        attempt(which)
"#).unwrap();
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.gc_verify_override = Some((1, true));
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            let output = vm.log_sink.take().unwrap().into_inner();
            for (line, which) in output.iter().zip([
                "number", "zero", "text", "path", "proc", "file", "log", "literal", "contents", "vars", "overlays", "underlays", "vis_contents", "appearance",
            ]) {
                assert_eq!(line, &format!("{which}: bad del, 1 holder 0"), "compiled {compiled}");
            }
            assert_eq!(
                output[14..],
                ["null: writing to read-only variable, 1 holder 0", "list: fine, 1 holder 0", "datum: fine, 1 holder 0"],
                "compiled {compiled}"
            );
        }
    }

    #[test]
    fn world_turf_type_ignores_non_turf_paths_and_world_turf_area_are_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 2
    maxy = 1
    maxz = 1
/world/New()
    var/exception/e
    try
        world.vars["turf"] = /obj
        world.log << "turf ok"
    catch(e)
        world.log << e.name
    try
        world.vars["area"] = /obj
        world.log << "area ok"
    catch(e)
        world.log << e.name
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.headless = true;
        vm.log_sink = Some(Default::default());
        vm.boot(&[]).unwrap();
        let output = vm.log_sink.take().unwrap().into_inner();
        assert_eq!(output, ["Cannot write to world.turf.", "Cannot write to world.area."]);

        let obj_ty = vm.find_type("/obj").unwrap();
        let turf_ty = vm.find_type("/turf").unwrap();
        let world_id = vm.world;
        vm.obj_mut(world_id).unwrap().vars.insert_sym(sym::TURF, Value::Path(obj_ty));
        assert_eq!(vm.world_turf_type(), turf_ty);
    }

    #[test]
    fn the_built_in_del_deletes_the_contents_and_then_the_object() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        std::fs::write(&dme, r#"
/obj/o/Del()
    world.log << "[name] [length(contents)] [isnull(loc)]"
    if(name == "stays")
        return
    if(name == "broken")
        CRASH("bang")
    ..()
    world.log << "not reached"
/datum/stays/Del()
    world.log << "collected"
/proc/put(where, name)
    var/obj/o/O = new(where)
    O.name = name
    return O
/world/New()
    var/obj/bag = new
    put(put(new /obj(bag), "outer"), "inner")
    var/obj/stays = put(bag, "stays")
    var/obj/coin = put(stays, "coin")
    var/list/L = list(bag)
    del(bag)
    world.log << "[isnull(L[1])] [isnull(stays)] [stays.loc == null] [coin.loc == stays]"
    try
        var/obj/broken = put(null, "broken")
        L[1] = broken
        del(broken)
        world.log << "[isnull(broken)] [isnull(L[1])]"
        L[1]:name = "fixed"
    catch
        world.log << "caught"
    L[1] = new /datum/stays
    L.Cut()
    bag = new
    put(bag, "stays")
    del(bag)
    sleep(1)
    world.log << "end"
"#).unwrap();
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.gc_verify_override = Some((1, true));
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            for _ in 0..4 {
                vm.tick_start = std::time::Instant::now();
                vm.tick();
            }
            let output = vm.log_sink.take().unwrap().into_inner();
            assert_eq!(
                output,
                ["outer 1 1", "inner 0 1", "stays 1 1", "1 0 1 1", "broken 0 1", "1 0", "fixed 0 1", "collected", "stays 0 1", "end"],
                "compiled {compiled}"
            );
        }
    }

    #[test]
    fn recursive_del_of_movable_containers_matches_byond_depth_first_order() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 3
    maxy = 3
    maxz = 1
/var/list/ev = list()
/obj/box
    var/rescue = 0
    var/spawn_child = 0
    var/del_parent = 0
    var/do_throw = 0
    Del()
        ev += "[name](loc=[isnull(loc)?"null":loc:name],len=[contents.len])"
        if(rescue)
            for(var/atom/movable/A in contents)
                A.loc = locate(1, 1, 1)
        if(spawn_child)
            var/obj/box/N = new(src)
            N.name = "spawned"
        if(del_parent && loc)
            del(loc)
        if(do_throw)
            CRASH("boom_child")
        ..()
/mob/m
    Del()
        ev += "[name](loc=[isnull(loc)?"null":loc:name],len=[contents.len])"
        ..()
/atom/movable/am
    Del()
        ev += "[name](loc=[isnull(loc)?"null":loc:name],len=[contents.len])"
        ..()
/area/myarea
    name = "myarea"
/world/New()
    var/turf/T = locate(2, 2, 1)
    T.name = "T"

    // 1. Nested obj + mob depth-first order: C1 -> C2 -> I1 -> M1
    var/obj/box/C1 = new(T); C1.name = "C1"
    var/obj/box/C2 = new(C1); C2.name = "C2"
    var/obj/box/I1 = new(C2); I1.name = "I1"
    var/mob/m/M1 = new(C1); M1.name = "M1"
    del(C1)
    world.log << "nested:[jointext(ev, "->")]|[isnull(C1)],[isnull(C2)],[isnull(I1)],[isnull(M1)]"
    ev = list()

    // 2. Child rescued during parent Del() survives
    var/obj/box/R = new(T); R.name = "R"; R.rescue = 1
    var/obj/box/Rc = new(R); Rc.name = "Rc"
    del(R)
    world.log << "rescue:[jointext(ev, "->")]|[isnull(R)],[isnull(Rc)]"
    ev = list()

    // 3. Child spawned inside parent Del() is recursively deleted
    var/obj/box/S = new(T); S.name = "S"; S.spawn_child = 1
    del(S)
    world.log << "spawn:[jointext(ev, "->")]"
    ev = list()

    // 4. Re-entrant child del(parent) does not loop
    var/obj/box/E = new(T); E.name = "E"
    var/obj/box/Ec = new(E); Ec.name = "Ec"; Ec.del_parent = 1
    del(E)
    world.log << "reent:[jointext(ev, "->")]|[isnull(E)],[isnull(Ec)]"
    ev = list()

    // 5. Throwing child still allows sibling and parent deletion
    var/obj/box/F = new(T); F.name = "F"
    var/obj/box/F1 = new(F); F1.name = "F1"; F1.do_throw = 1
    var/obj/box/F2 = new(F); F2.name = "F2"
    del(F)
    world.log << "throw:[jointext(ev, "->")]|[isnull(F)],[isnull(F2)]"
    ev = list()

    // 6. Direct /atom/movable also deletes children, /area does not delete turf movables
    var/atom/movable/am/AM = new(T); AM.name = "AM"
    var/obj/box/AMc = new(AM); AMc.name = "AMc"
    del(AM)
    world.log << "am:[jointext(ev, "->")]|[isnull(AM)],[isnull(AMc)]"
    ev = list()

    var/area/myarea/A = new
    A.contents += locate(3, 3, 1)
    var/obj/box/AO = new(locate(3, 3, 1)); AO.name = "AO"
    del(A)
    world.log << "area:[isnull(A)],[isnull(AO)]"
"#).unwrap();
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.gc_verify_override = Some((1, true));
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            let output = vm.log_sink.take().unwrap().into_inner();
            assert!(output.iter().any(|l| l == "runtime error: boom_child"), "compiled {compiled}: {output:?}");
            let lines: Vec<String> = output
                .into_iter()
                .filter(|l| {
                    ["nested:", "rescue:", "spawn:", "reent:", "throw:", "am:", "area:"]
                        .iter()
                        .any(|p| l.starts_with(p))
                })
                .collect();
            assert_eq!(
                lines,
                [
                    "nested:C1(loc=T,len=2)->C2(loc=null,len=1)->I1(loc=null,len=0)->M1(loc=null,len=0)|1,1,1,1",
                    "rescue:R(loc=T,len=1)|1,0",
                    "spawn:S(loc=T,len=0)->spawned(loc=null,len=0)",
                    "reent:E(loc=T,len=1)->Ec(loc=null,len=0)|1,1",
                    "throw:F(loc=T,len=2)->F1(loc=null,len=0)->F2(loc=null,len=0)|1,1",
                    "am:AM(loc=T,len=1)->AMc(loc=null,len=0)|1,1",
                    "area:1,0",
                ],
                "compiled {compiled}"
            );
        }
    }

    #[test]
    fn bad_loc_new_atom_turf_area_pixloc_string_ref_and_proxy_invalidation() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 4
    maxy = 4
    maxz = 1
/atom/sub
/area/empty_a
/area/placed_a
/turf/custom
/world/New()
    // 1. /area.pixloc (A-03)
    var/area/empty_a/EA = new
    var/area/placed_a/PA = new
    PA.contents += locate(3, 2, 1)
    PA.contents += locate(2, 3, 1)
    PA.contents += locate(4, 1, 1)
    world.log << "area_pixloc:[isnull(EA.pixloc)]|[PA.pixloc]|[bound_pixloc(PA, 0)]"

    // 2. new /atom() and new /turf() validation (A-04 / B-10)
    var/list/errs = list()
    for(var/p in list(/atom, /atom/sub, /atom/movable, /turf, /turf/custom))
        var/msg = "OK"
        try
            var/x = new p()
            if(isnull(x)) msg = "NULL"
        catch(var/exception/E)
            msg = E.name
        errs += "[p]=[msg]"
    var/turf/T = locate(2, 2, 1)
    var/a = new /atom/sub(T)
    world.log << "new:[jointext(errs, ",")]|atom_T=[a == T],[T.type]"

    // 3. String ref locate("\ref[str]") == str (B-15)
    var/s = "hello world"
    var/e = ""
    world.log << "strref:[locate("\ref[s]") == s],[locate(ref(s)) == s],[locate("\ref[e]") == e]"

    // 4. Zero-coroutine del(turf) fast path preserves task_count and replaces cleanly (PERF-08)
    var/turf/T3 = locate(3, 3, 1)
    new /turf/custom(T3)
    del(T3)
    world.log << "del_turf_fast:[locate(3, 3, 1):type]"
"#).unwrap();
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.gc_verify_override = Some((1, true));
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            let output = vm.log_sink.take().unwrap().into_inner();
            assert_eq!(
                output,
                [
                    "area_pixloc:1|pixloc(97,1,1)|pixloc(113,17,1)",
                    "new:/atom=bad loc,/atom/sub=bad loc,/atom/movable=OK,/turf=bad loc,/turf/custom=bad loc|atom_T=1,/atom/sub",
                    "strref:1,1,1",
                    "del_turf_fast:/turf",
                ],
                "compiled {compiled}"
            );
            assert!(!vm.any_op_stringify);
            assert!(vm.ty_sound.is_some());
            assert!(vm.ty_matrix.is_some());
            assert!(vm.ty_vector.is_some());
            assert!(vm.ty_pixloc.is_some());

            // Verify D-07 live_list_slow invalidation for vars/appearances/verbs/savedir (and not filters).
            let obj_id = vm.instantiate(vm.find_type("/obj").unwrap()).unwrap();
            let make_proxy = |setup: fn(&mut DmList, ObjId)| {
                let mut dl = DmList::default();
                setup(&mut dl, obj_id);
                let lr = ListCell::new_rc(dl);
                lr.mark_atom_view();
                Value::List(lr)
            };
            let pv = make_proxy(DmList::set_vars_of);
            let po = make_proxy(DmList::set_appearances);
            let pvb = make_proxy(DmList::set_verbs_of);
            let psd = make_proxy(DmList::set_savedir_of);
            let pf = make_proxy(DmList::set_filters_of);
            assert!(!matches!(vm.live(pv.clone()), Value::Null));
            vm.delete(obj_id).unwrap();
            assert!(matches!(vm.live(pv), Value::Null));
            assert!(matches!(vm.live(po), Value::Null));
            assert!(matches!(vm.live(pvb), Value::Null));
            assert!(matches!(vm.live(psd), Value::Null));
            assert!(!matches!(vm.live(pf), Value::Null), "filters proxy stays alive in BYOND 516");

            // Verify D-08 alist datum key pruning on del(K) under GC verification.
            let datum_ty = vm.find_type("/datum").unwrap();
            let k1 = vm.instantiate(datum_ty).unwrap();
            let k2 = vm.instantiate(datum_ty).unwrap();
            let al = vm.new_value(
                vm.find_type("/alist").unwrap(),
                CallArgs::Pos(&[Value::Ref(k1), Value::Ref(k2)]),
                Value::Null,
                None,
            ).unwrap();
            let Value::List(ref lr) = al else { unreachable!() };
            assert_eq!(lr.borrow().items.len(), 2);
            vm.delete(k1).unwrap();
            assert_eq!(lr.borrow().items.len(), 1);
            assert_eq!(lr.borrow().items[0].as_ref(), Some(k2));
        }
    }

    #[test]
    fn del_operand_parity_for_del_src_proxies_consts_and_readonly_fields() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 3
    maxy = 3
    maxz = 1

/var/const/G_CONST_NUM = 7
/var/const/G_CONST_NULL = null

/obj/holder
    var/const/C_NUM = 9
    var/const/C_NULL = null

    proc/del_reassigned_src(mode)
        var/msg = "OK"
        try
            if(mode == "num")
                src = 5
                del(src)
            else if(mode == "str")
                src = "hi"
                del(src)
            else if(mode == "app")
                src = appearance
                del(src)
        catch(var/exception/e)
            msg = e.name
        return msg

    proc/test_unqualified()
        var/list/out = list()
        for(var/which in list("vars", "shadow_vars", "C_NUM", "C_NULL", "type", "parent_type"))
            var/msg = "OK"
            try
                switch(which)
                    if("vars")
                        del(vars)
                    if("shadow_vars")
                        var/vars = 5
                        try
                            del(vars)
                        catch(var/exception/se)
                            msg = "[se.name]:[isnull(vars)]"
                    if("C_NUM")
                        del(C_NUM)
                    if("C_NULL")
                        del(C_NULL)
                    if("type")
                        del(type)
                    if("parent_type")
                        del(parent_type)
            catch(var/exception/e)
                msg = e.name
            out += "[which]=[msg]"
        out += "C_NUM_kept=[C_NUM]"
        return jointext(out, "|")

/proc/test_callee_caller()
    var/list/out = list()
    for(var/which in list("callee", "caller", "stored"))
        var/msg = "OK"
        try
            if(which == "callee")
                del(callee)
            else if(which == "caller")
                del(caller)
            else
                var/C = callee
                try
                    del(C)
                catch(var/exception/se)
                    msg = "[se.name]:[isnull(C)]"
        catch(var/exception/e)
            msg = e.name
        out += "[which]=[msg]"
    return jointext(out, "|")

/world/New()
    var/turf/T = locate(2, 2, 1)
    var/obj/holder/H = new(T)
    world.log << "delsrc:[H.del_reassigned_src("num")],[H.del_reassigned_src("str")],[H.del_reassigned_src("app")]"
    world.log << "unq:[H.test_unqualified()]"
    world.log << "cc:[test_callee_caller()]"

    var/alist/AL = alist("a" = 1)
    var/AL2 = AL
    var/err = "OK"
    try
        del(AL)
    catch(var/exception/e)
        err = e.name
    world.log << "alist:[err],[isnull(AL)],[AL2["a"]]"

    var/obj/vis_h = new(T)
    var/obj/vis_k = new(T)
    vis_h.vis_contents += vis_k
    var/VL = vis_k.vis_locs
    err = "OK"
    try
        del(VL)
    catch(var/exception/e)
        err = e.name
    var/err2 = "OK"
    try
        del(vis_k.vis_locs)
    catch(var/exception/e)
        err2 = e.name
    world.log << "vis_locs:[err],[isnull(VL)],[err2],[length(vis_k.vis_locs)]"

    var/GV = global.vars
    err = "OK"
    try
        del(global.vars)
    catch(var/exception/e)
        err = e.name
    err2 = "OK"
    try
        del(GV)
    catch(var/exception/e)
        err2 = e.name
    world.log << "gvars:[err],[err2],[isnull(GV)]"

    var/VB = H.verbs
    err = "OK"
    try
        del(VB)
    catch(var/exception/e)
        err = e.name
    world.log << "verbs_stored:[err],[isnull(VB)]"

    var/savefile/S = new("del_test.sav")
    var/SD = S.dir
    err = "OK"
    try
        del(SD)
    catch(var/exception/e)
        err = e.name
    err2 = "OK"
    try
        del(S.dir)
    catch(var/exception/e)
        err2 = e.name
    world.log << "savedir:[err],[isnull(SD)],[err2]"

    var/list/ro = list()
    for(var/which in list("w_contents", "w_area", "g_const", "g_const_col", "g_const_glob", "g_const_null", "h_c_num", "h_c_null", "h_type", "h_ptype", "t_x", "o_x", "vars_idx_const", "gvars_idx_const"))
        var/m = "OK"
        try
            switch(which)
                if("w_contents") del(world.contents)
                if("w_area") del(world.area)
                if("g_const") del(G_CONST_NUM)
                if("g_const_col") del(::G_CONST_NUM)
                if("g_const_glob") del(global.G_CONST_NUM)
                if("g_const_null") del(G_CONST_NULL)
                if("h_c_num") del(H.C_NUM)
                if("h_c_null") del(H.C_NULL)
                if("h_type") del(H.type)
                if("h_ptype") del(H.parent_type)
                if("t_x") del(T.x)
                if("o_x") del(H.x)
                if("vars_idx_const") del(H.vars["C_NUM"])
                if("gvars_idx_const") del(global.vars["G_CONST_NUM"])
        catch(var/exception/e)
            m = e.name
        ro += "[which]=[m]"
    world.log << "ro:[jointext(ro, "|")]"
    world.log << "kept:G=[G_CONST_NUM],C=[H.C_NUM],Tx=[T.x],Hloc=[isnull(H.loc)]"
"#).unwrap();
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.gc_verify_override = Some((1, true));
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            let output = vm.log_sink.take().unwrap().into_inner();
            assert_eq!(
                output,
                [
                    "delsrc:bad del,bad del,bad del",
                    "unq:vars=bad del|shadow_vars=bad del:1|C_NUM=bad del|C_NULL=OK|type=bad del|parent_type=bad del|C_NUM_kept=9",
                    "cc:callee=bad del|caller=bad del|stored=bad del:1",
                    "alist:bad del,1,1",
                    "vis_locs:bad del,1,bad del,0",
                    "gvars:bad del,bad del,1",
                    "verbs_stored:bad del,1",
                    "savedir:bad del,1,Cannot write to file.dir.",
                    "ro:w_contents=bad del|w_area=bad del|g_const=bad del|g_const_col=bad del|g_const_glob=bad del|g_const_null=OK|h_c_num=bad del|h_c_null=OK|h_type=bad del|h_ptype=bad del|t_x=bad del|o_x=bad del|vars_idx_const=Cannot write to /obj/holder/var/const/C_NUM|gvars_idx_const=Cannot modify G_CONST_NUM.",
                    "kept:G=7,C=9,Tx=2,Hloc=1",
                ],
                "compiled={compiled}"
            );
            // Also verify client.screen / client.images proxy lists are rejected by check_del_operand.
            let mut screen = DmList::default();
            screen.set_client_list(ObjId(1), ClientList::Screen);
            assert!(vm.check_del_operand(&Value::List(ListCell::new_rc(screen))).is_err());
            let mut images = DmList::default();
            images.set_client_list(ObjId(1), ClientList::Images);
            assert!(vm.check_del_operand(&Value::List(ListCell::new_rc(images))).is_err());
        }
    }

    #[test]
    fn del_inside_try_reports_world_error_propagates_abort_and_fixes_datum_usr_and_area() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 2
    maxy = 2
    maxz = 1

/world/Error(exception/e)
    world.log << "WORLD_ERROR:[istype(e) ? e.name : e]"

/proc/boom()
    CRASH("helper_boom")

/obj/h/Del()
    world.log << "h_start"
    boom()
    world.log << "h_after"
    ..()

/obj/t/Del()
    world.log << "t_start"
    throw "raw_throw"

/obj/c/Del()
    world.log << "c_start"
    CRASH("direct_boom")

/obj/rec/Del()
    del(new /obj/rec)
    ..()

/datum/d_usr/Del()
    world.log << "datum_usr:[isnull(usr) ? "null" : usr.name]"
    ..()

/obj/o_usr/Del()
    world.log << "obj_usr:[isnull(usr) ? "null" : usr.name]"
    ..()

/area/custom
    name = "custom"

/var/list/pinned = list()

/world/New()
    try
        var/obj/h/H = new
        pinned += H
        del(H)
        world.log << "H_alive:[!isnull(pinned[1])]"

        var/obj/t/T = new
        pinned += T
        del(T)
        world.log << "T_alive:[!isnull(pinned[2])]"

        var/obj/c/C = new
        pinned += C
        del(C)
        world.log << "C_alive:[!isnull(pinned[3])]"

        new /obj/c(locate(2, 2, 1))
        world.maxy = 1
        world.log << "after_shrink:[world.maxy]"
    catch(var/e)
        world.log << "CAUGHT:[e]"

    usr = new /mob
    usr.name = "Hero"
    var/datum/d_usr/DU = new
    var/list/keep = list(DU)
    del(DU)
    var/obj/o_usr/OU = new
    keep[1] = OU
    del(OU)
    usr = null

    // Recursive Del() abort_fiber must unwind cleanly without hanging.
    var/obj/rec/R = new
    del(R)
    world.log << "goes_on_after_abort"
"#).unwrap();
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.gc_verify_override = Some((1, true));
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            let output = vm.log_sink.take().unwrap().into_inner();
            assert_eq!(
                output,
                [
                    "h_start",
                    "WORLD_ERROR:helper_boom",
                    "h_after",
                    "H_alive:0",
                    "t_start",
                    "WORLD_ERROR:raw_throw",
                    "T_alive:1",
                    "c_start",
                    "WORLD_ERROR:direct_boom",
                    "C_alive:1",
                    "c_start",
                    "WORLD_ERROR:direct_boom",
                    "after_shrink:1",
                    "datum_usr:null",
                    "obj_usr:Hero",
                    "WORLD_ERROR:Maximum recursion level reached (perhaps there is an infinite loop)",
                    "To avoid this safety check, set world.loop_checks=0.",
                    "goes_on_after_abort",
                ],
                "compiled={compiled}"
            );

            // Verify destroy_area() relocates turfs to world.area but leaves directly-contained movables in nullspace.
            let area_ty = vm.find_type("/area/custom").unwrap();
            let obj_ty = vm.find_type("/obj").unwrap();
            let area = vm.instantiate(area_ty).unwrap();
            let turf = *vm.grid.get(&(1, 1, 1)).unwrap();
            let movable = vm.instantiate(obj_ty).unwrap();
            vm.relocate(turf, Some(area));
            vm.relocate(movable, Some(area));
            vm.destroy_area(area);
            let default_area = vm.default_area();
            assert_eq!(vm.obj(turf).unwrap().loc, default_area, "compiled={compiled}");
            assert_eq!(vm.obj(movable).unwrap().loc, None, "compiled={compiled}");
        }
    }
}
