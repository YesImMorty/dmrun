use super::*;

impl Vm {
    // -----------------------------------------------------------------------
    // Types
    pub fn ty(&self, idx: NodeIndex) -> &'static Type {
        let tree: &'static ObjectTree = self.tree;
        &tree[idx]
    }

    pub fn type_path(&self, idx: NodeIndex) -> &'static str {
        let p = &self.ty(idx).path;
        if p.is_empty() {
            "/"
        } else {
            p
        }
    }

    pub fn find_type(&self, path: &str) -> Option<NodeIndex> {
        match self.caches.type_by_path.get(path) {
            Some(t) => Some(*t),
            None => self.tree.find(path).map(|t| t.index()),
        }
    }

    /// The type and every type below it, ordered like the type list.
    pub fn subtypes_of(&self, ty: NodeIndex) -> Rc<Vec<NodeIndex>> {
        if let Some(v) = self.caches.subtypes.borrow().get(&ty) {
            return v.clone();
        }
        let mut out = Vec::new();
        let mut stack = vec![ty];
        while let Some(t) = stack.pop() {
            out.push(t);
            if let Some(c) = self.caches.children.get(t.index()) {
                stack.extend(c.iter().rev().copied());
            }
        }
        let out = Rc::new(out);
        self.caches.subtypes.borrow_mut().insert(ty, out.clone());
        out
    }

    #[inline]
    pub fn is_subtype(&self, ty: NodeIndex, parent: NodeIndex) -> bool {
        self.caches.subtree_ranges[parent.index()].contains(&self.caches.subtree_ranges[ty.index()].start)
    }

    pub fn kind_of_type(&self, ty: NodeIndex) -> Kind {
        self.caches.kinds[ty.index()]
    }

    pub(crate) fn resolve_type_path(&self, path: &'static [(PathOp, dm::ast::Ident)]) -> RtResult<NodeIndex> {
        // Code paths live in the (static) AST: resolve each one once. A prefix
        // of a path shares its address, so the length is part of the key.
        let key = path.as_ptr() as usize ^ (path.len() << 48);
        if let Some(Some(t)) = self.caches.ast_paths.borrow().get(&key) {
            return Ok(*t);
        }
        let r = self.resolve_type_path_uncached(path);
        if let Ok(t) = &r {
            self.caches.ast_paths.borrow_mut().insert(key, Some(*t));
        }
        r
    }

    fn lookup_type_path_uncached(&self, path: &[(PathOp, dm::ast::Ident)]) -> Option<NodeIndex> {
        let mut s = String::with_capacity(path.iter().map(|(_, n)| n.len() + 1).sum());
        for (op, name) in path {
            s.push(if matches!(op, PathOp::Slash) { '/' } else { '.' });
            s.push_str(name);
        }
        self.find_type(&s)
    }

    pub(super) fn resolve_type_path_uncached(&self, path: &[(PathOp, dm::ast::Ident)]) -> RtResult<NodeIndex> {
        let mut s = String::with_capacity(path.iter().map(|(_, n)| n.len() + 1).sum());
        for (op, name) in path {
            s.push(if matches!(op, PathOp::Slash) { '/' } else { '.' });
            s.push_str(name);
        }
        match self.find_type(&s) {
            Some(t) => Ok(t),
            None => err(format!("unknown type {s}")),
        }
    }

    /// If `ty` shares its path with a user-written overriding proc on its lexical parent
    /// (proc defined before subtype), BYOND resolves the path to that overriding proc.
    pub(crate) fn path_or_override(&self, ty: NodeIndex) -> Value {
        let t = self.ty(ty);
        if let Some(parent) = t.parent_path_index() {
            let name = t.name();
            if let Some(idx) = self.first_override_slot(parent, name) {
                let is_root = parent == self.tree.root().index();
                return Value::proc_ref_at((!is_root).then_some(parent), name, is_root, Some(idx));
            }
        }
        Value::Path(ty)
    }

    /// `/type/name` is a type, or else the override of the proc `name` on that type.
    pub(crate) fn resolve_path_value(&self, path: &'static [(PathOp, dm::ast::Ident)]) -> RtResult<Value> {
        let key = path.as_ptr() as usize ^ (path.len() << 48);
        if let Some(Some(t)) = self.caches.ast_paths.borrow().get(&key) {
            return Ok(self.path_or_override(*t));
        }
        if let Some(t) = self.lookup_type_path_uncached(path) {
            self.caches.ast_paths.borrow_mut().insert(key, Some(t));
            return Ok(self.path_or_override(t));
        }
        if path.iter().all(|(op, _)| matches!(op, PathOp::Slash)) {
            if let Some(v) = self.override_ref_path(path) {
                return Ok(v);
            }
        }
        self.resolve_type_path_uncached(path).map(Value::Path)
    }

    pub(crate) fn override_ref_path(&self, path: &[(PathOp, dm::ast::Ident)]) -> Option<Value> {
        let ((_, name), owner) = path.split_last()?;
        if owner.is_empty() {
            let root = self.tree.root().index();
            let idx = self.first_override_slot(root, name.as_str())?;
            return Some(Value::proc_ref_at(None, name.as_str(), true, Some(idx)));
        }
        let mut buf = String::with_capacity(owner.iter().map(|(_, s)| s.len() + 1).sum());
        for (_, seg) in owner {
            buf.push('/');
            buf.push_str(seg);
        }
        let ty = self.find_type(&buf)?;
        let idx = self.first_override_slot(ty, name.as_str())?;
        Some(Value::proc_ref_at(Some(ty), name.as_str(), false, Some(idx)))
    }

    pub(crate) fn override_ref<'p>(&self, path: impl Iterator<Item = &'p str>) -> Option<Value> {
        let path: Vec<_> = path.collect();
        let (name, owner) = path.split_last()?;
        if owner.is_empty() {
            let root = self.tree.root().index();
            let idx = self.first_override_slot(root, name)?;
            return Some(Value::proc_ref_at(None, *name, true, Some(idx)));
        }
        let mut buf = String::with_capacity(owner.iter().map(|s| s.len() + 1).sum());
        for seg in owner {
            buf.push('/');
            buf.push_str(seg);
        }
        let ty = self.find_type(&buf)?;
        let idx = self.first_override_slot(ty, name)?;
        Some(Value::proc_ref_at(Some(ty), *name, false, Some(idx)))
    }

    /// User-written `proc/` or `verb/` declaration kind on `ty` itself (ignoring builtins).
    pub(crate) fn user_proc_decl(&self, ty: NodeIndex, name: &str) -> Option<dm::ast::ProcDeclKind> {
        self.ty(ty)
            .procs
            .get(name)
            .and_then(|p| p.declaration.as_deref())
            .filter(|d| !d.location.is_builtins())
            .map(|d| d.kind)
    }

    /// Returns `(declared_slot, first_override_slot)` for `name` on `ty`, respecting `hot_proc_chains`.
    fn proc_slot_info(&self, ty: NodeIndex, name: &str) -> Option<(Option<usize>, Option<usize>)> {
        let mut decl_slot = None;
        let mut first_override = None;
        let mut visit = |idx: usize, pv: &dm::objtree::ProcValue| {
            if pv.is_declaration {
                if decl_slot.is_none() {
                    decl_slot = Some(idx);
                }
            } else if !pv.location.is_builtins() && first_override.is_none() {
                first_override = Some(idx);
            }
        };
        if !self.hot_proc_chains.is_empty() {
            if let Some(sym) = self.sym_opt(name) {
                if let Some((_, chain)) = self.hot_proc_chains.get(&(ty, sym)) {
                    for (idx, pv) in chain.iter().enumerate() {
                        visit(idx, pv);
                    }
                    return Some((decl_slot, first_override));
                }
            }
        }
        let p = self.ty(ty).procs.get(name)?;
        for (idx, pv) in p.value.iter().enumerate() {
            visit(idx, self.active_proc(pv));
        }
        Some((decl_slot, first_override))
    }

    /// Slot index of the user-written `proc/` or `verb/` declaration on `ty`, if any.
    pub(crate) fn declared_proc_slot(&self, ty: NodeIndex, name: &str) -> Option<usize> {
        self.proc_slot_info(ty, name).and_then(|(decl, _)| decl)
    }

    /// Slot index of the first user-written override (without `proc`/`verb`) on `ty`, if any.
    pub(crate) fn first_override_slot(&self, ty: NodeIndex, name: &str) -> Option<usize> {
        self.proc_slot_info(ty, name).and_then(|(_, ov)| ov)
    }

    /// Build a `ProcRef` for a `/type/proc/name`, `/type/verb/name`, `/proc/name`, or `/verb/name` reference.
    pub(crate) fn declared_proc_ref(&self, ty: Option<NodeIndex>, name: impl Into<SharedName>) -> Value {
        let name: SharedName = name.into();
        let owner = ty.unwrap_or_else(|| self.tree.root().index());
        let idx = self.declared_proc_slot(owner, name.as_ref());
        Value::proc_ref_at(ty, name, ty.is_none(), idx)
    }

    /// Whether the code of `ty` itself has a definition of the proc without `proc` or `verb`.
    pub(crate) fn overrides_proc(&self, ty: NodeIndex, name: &str) -> bool {
        self.first_override_slot(ty, name).is_some()
    }

    pub(crate) fn tree_path_type(&self, path: &[String]) -> Option<NodeIndex> {
        if path.is_empty() {
            return None;
        }
        // `var/list/obj/L` / `var/alist/obj/A`: the element type is advisory.
        if path[0] == "list" {
            return self.find_type("/list");
        }
        if path[0] == "alist" {
            return self.find_type("/alist");
        }
        let key = path.as_ptr() as usize ^ (path.len() << 48);
        if let Some(t) = self.caches.ast_paths.borrow().get(&key) {
            return *t;
        }
        let t = self.find_type(&format!("/{}", path.join("/")));
        self.caches.ast_paths.borrow_mut().insert(key, t);
        t
    }

    pub(crate) fn type_of_value(&self, v: &Value) -> Option<NodeIndex> {
        match v {
            Value::Path(t) => Some(*t),
            Value::Ref(id) => self.obj(*id).map(|o| o.ty),
            _ => None,
        }
    }

    /// Compile-time type of a bare identifier (local, src var, or global).
    pub(super) fn ident_decl_type(&self, f: &Frame, name: &str) -> Option<NodeIndex> {
        if let Some(sym) = self.sym_opt(name) {
            if let Some(t) = f.local_decl_type(sym) {
                return Some(t);
            }
            if f.has_local(sym) {
                return None;
            }
        }
        if let Some(src_ty) = f.src.as_ref().and_then(|id| self.obj(id)).map(|o| o.ty) {
            if let Some(t) = self.declared_type(src_ty, name) {
                return Some(t);
            }
        }
        self.declared_type(self.tree.root().index(), name)
    }

    /// Declared type of the last `target` in the `target = null` of a for loop.
    pub(super) fn reset_decl_type(&self, f: &Frame, reset: &[Expression]) -> Option<NodeIndex> {
        match reset.last() {
            Some(Expression::AssignOp { lhs, .. }) => self.loop_target_decl_type(f, lhs),
            _ => None,
        }
    }

    /// Compile-time filter type for an assignable `for` loop target.
    /// BYOND filters `.` and `:` chains, never `?.`, `?:`, or `::` static fields,
    /// and `src` has no static type in a global proc.
    fn loop_target_decl_type(&self, f: &Frame, expr: &Expression) -> Option<NodeIndex> {
        let Expression::Base { term, follow } = expr else { return None };
        let root = self.tree.root().index();
        let mut ty = match &term.elem {
            Term::Ident(name) if name == "src" => f
                .proc
                .map(|(owner, _, _)| owner)
                .filter(|&owner| owner != root)
                .or_else(|| f.ctx_ty().filter(|&ty| ty != root)),
            Term::Ident(name) if name == "global" => Some(root),
            Term::Ident(name) => self.ident_decl_type(f, name),
            Term::GlobalIdent(name) => self.declared_type(root, name),
            Term::Expr(inner) => self.loop_target_decl_type(f, inner),
            _ => None,
        }?;
        for part in follow {
            ty = match &part.elem {
                Follow::Field(PropertyAccessKind::Dot | PropertyAccessKind::Colon, name) => {
                    self.declared_type(ty, name)?
                }
                _ => return None,
            };
        }
        Some(ty)
    }

    /// Compile-time type of a variable or a chain of typed fields. This is
    /// also meaningful when a field's value happens to be null.
    pub(crate) fn expr_decl_type(&self, f: &Frame, expr: &Expression) -> Option<NodeIndex> {
        let Expression::Base { term, follow } = expr else { return None };
        let mut ty = match &term.elem {
            Term::Ident(name) if name == "src" => f.ctx_ty().or_else(|| f.src.as_ref().and_then(|id| self.obj(id)).map(|o| o.ty)),
            Term::Ident(name) if name == "global" => Some(self.tree.root().index()),
            Term::Ident(name) => self.ident_decl_type(f, name),
            Term::GlobalIdent(name) => self.declared_type(self.tree.root().index(), name),
            Term::Expr(inner) => self.expr_decl_type(f, inner),
            _ => None,
        }?;
        for part in follow {
            ty = match &part.elem {
                Follow::Field(_, name) | Follow::StaticField(name) => self.declared_type(ty, name)?,
                _ => return None,
            };
        }
        Some(ty)
    }

    /// DM resolves `typed_ref.static_var` at compile time, so it works even
    /// when the reference is null (tg's `GLOB.x` before GLOB exists).
    pub(crate) fn static_member(&self, f: &Frame, term: &Term, name: &'static str) -> Option<Place> {
        let Term::Ident(id) = term else { return None };
        let sym = self.sym_opt(name)?;
        if !self.static_member_names.contains(&sym) { return None; }
        let ty = self.ident_decl_type(f, id)?;
        self.static_owner_sym(ty, sym).map(|owner| Place::Static(owner, sym))
    }

    pub(crate) fn declared_type_sym(&self, ty: NodeIndex, sym: Sym) -> Option<NodeIndex> {
        let ty = self.caches.declaration_layout[ty.index()];
        if let Some(&cached) = self.caches.decl_types.borrow().get(&(ty, sym)) {
            return cached;
        }
        let name = self.sym_str(sym);
        let found = self.declared_type_uncached(ty, name);
        self.caches.decl_types.borrow_mut().insert((ty, sym), found);
        found
    }

    pub(crate) fn declared_type(&self, ty: NodeIndex, name: &str) -> Option<NodeIndex> {
        if let Some(sym) = self.sym_opt(name) {
            return self.declared_type_sym(ty, sym);
        }
        self.declared_type_uncached(ty, name)
    }

    pub(crate) fn resolve_hot_type_path(&self, path: &[String]) -> Option<NodeIndex> {
        if path.is_empty() {
            return None;
        }
        if path[0] == "list" {
            return self.find_type("/list");
        }
        if path[0] == "alist" {
            return self.find_type("/alist");
        }
        self.find_type(&format!("/{}", path.join("/")))
    }

    fn declared_type_uncached(&self, ty: NodeIndex, name: &str) -> Option<NodeIndex> {
        let sym = (!self.hot_var_types.is_empty()).then(|| self.sym_opt(name)).flatten();
        let mut cur = Some(ty);
        while let Some(t) = cur {
            if let Some(s) = sym {
                if self.hot_var_types.contains(&t) {
                    if let Some(entry) = self.hot_var_decls.get(&(t, s)) {
                        if let Some(path) = entry.decl_type_path.as_deref() {
                            return self.resolve_hot_type_path(path);
                        }
                    }
                }
            }
            if let Some(d) = self.ty(t).vars.get(name).and_then(|v| v.declaration.as_ref()) {
                return self.tree_path_type(&d.var_type.type_path);
            }
            cur = self.ty(t).parent_type_index();
        }
        None
    }

    pub(super) fn type_verbs_list(&self, ty: NodeIndex) -> Value {
        let root = self.tree.root().index();
        let mut out = Vec::new();
        let mut cur = Some(ty);
        while let Some(t) = cur {
            if t == root {
                break;
            }
            let mut entries: Vec<(bool, usize, &'static str, usize)> = Vec::new();
            for (name, p) in &self.ty(t).procs {
                let name = name.as_str();
                if !self.is_verb(t, name) {
                    continue;
                }
                if let Some(chain) = self.hot_proc_chain(t, name) {
                    for (idx, pv) in chain.iter().enumerate() {
                        if !pv.location.is_builtins() {
                            entries.push((!pv.is_declaration, pv.declaration_order, name, idx));
                        }
                    }
                } else {
                    for (idx, pv) in p.value.iter().enumerate() {
                        let active = self.active_proc(pv);
                        if !active.location.is_builtins() {
                            entries.push((!active.is_declaration, active.declaration_order, name, idx));
                        }
                    }
                }
            }
            if !self.hot_proc_chains.is_empty() && self.hot_proc_types.contains(&t) {
                for (&(ht, _), &(name, ref chain)) in &self.hot_proc_chains {
                    if ht != t || self.ty(t).procs.contains_key(name) || !self.is_verb(t, name) {
                        continue;
                    }
                    for (idx, pv) in chain.iter().enumerate() {
                        if !pv.location.is_builtins() {
                            entries.push((!pv.is_declaration, pv.declaration_order, name, idx));
                        }
                    }
                }
            }
            // BYOND lists overrides before declarations on each type, newest declaration first.
            entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)).then_with(|| b.3.cmp(&a.3)));
            for (_, _, name, idx) in entries {
                out.push(Value::proc_ref_at(Some(t), name, false, Some(idx)));
            }
            cur = self.ty(t).parent_type_index();
        }
        Value::list(out)
    }

    /// `set name/category/desc/hidden/...` of a proc, read from the top of its body.
    pub fn proc_settings(&self, owner: NodeIndex, name: &str) -> Vec<(&'static str, Value)> {
        self.proc_settings_at(owner, name, None)
    }

    fn proc_settings_at(&self, owner: NodeIndex, name: &str, max_idx: Option<usize>) -> Vec<(&'static str, Value)> {
        let mut out = Vec::new();
        let mut collect_from = |pv: &'static dm::objtree::ProcValue| {
            let Some(code) = pv.code.as_ref() else { return };
            for st in code.iter() {
                if let dm::ast::Statement::Setting { name: n, value, .. } = &st.elem {
                    let key = n.as_str();
                    if out.iter().any(|(existing, _)| *existing == key) {
                        continue;
                    }
                    let v = match value {
                        dm::ast::Expression::Base { term, follow } if follow.is_empty() => match &term.elem {
                            dm::ast::Term::String(s) => Value::str(s),
                            dm::ast::Term::Int(i) => Value::Num(*i as f32),
                            dm::ast::Term::Float(f) => Value::Num(*f),
                            dm::ast::Term::Null => Value::Null,
                            _ => continue,
                        },
                        _ => continue,
                    };
                    out.push((key, v));
                }
            }
        };
        let decl_slot = self.declared_proc_slot(owner, name);
        fn visit_slots(
            len: usize,
            max_idx: Option<usize>,
            decl_slot: Option<usize>,
            mut visit: impl FnMut(usize),
        ) {
            match (max_idx, decl_slot) {
                (Some(i), Some(d)) if i < len => {
                    visit(i);
                    if i != d && d < len {
                        visit(d);
                    }
                }
                _ => {
                    let end = max_idx.map_or(len, |i| (i + 1).min(len));
                    for idx in (0..end).rev() {
                        visit(idx);
                    }
                }
            }
        }
        if !self.hot_proc_chains.is_empty() {
            if let Some(sym) = self.sym_opt(name) {
                if let Some((_, chain)) = self.hot_proc_chains.get(&(owner, sym)) {
                    visit_slots(chain.len(), max_idx, decl_slot, |idx| collect_from(chain[idx]));
                    return out;
                }
            }
        }
        if let Some(p) = self.ty(owner).procs.get(name) {
            visit_slots(p.value.len(), max_idx, decl_slot, |idx| collect_from(self.active_proc(&p.value[idx])));
        }
        out
    }

    pub(super) fn proc_var(&self, pr: &Rc<ProcRef>, var: &str) -> Value {
        let proc_name = pr.name.as_ref();
        if var == "type" {
            return Value::Text(self.to_text(&Value::ProcRef(pr.clone())));
        }
        let owner = pr.ty.unwrap_or_else(|| self.tree.root().index());
        // Walk up the parent_type_index() chain, most-derived setting winning per key.
        let mut settings: Vec<(&'static str, Value)> = Vec::new();
        let mut cur = Some((owner, pr.idx));
        while let Some((ty, max_idx)) = cur {
            for (k, v) in self.proc_settings_at(ty, proc_name, max_idx) {
                if !settings.iter().any(|(existing, _)| *existing == k) {
                    settings.push((k, v));
                }
            }
            cur = self.ty(ty).parent_type_index().map(|parent| (parent, None));
        }
        let set = |k: &str| settings.iter().find(|(n, _)| *n == k).map(|(_, v)| v.clone());
        match var {
            "name" => set("name").unwrap_or_else(|| Value::str(&proc_name.replace('_', " "))),
            "category" | "desc" => set(var).unwrap_or(Value::Null),
            "hidden" | "instant" | "invisibility" => set(var).unwrap_or(Value::Num(0.0)),
            _ => Value::Null,
        }
    }

    // -----------------------------------------------------------------------
    // Procs
    /// Method lookup along the type chain. The root type holds global procs,
    /// which are not methods, so it is never searched here.
    pub fn find_proc(&self, ty: NodeIndex, name: &str) -> Option<(NodeIndex, usize)> {
        let sym = self.sym_opt(name)?;
        self.find_proc_sym(ty, sym)
    }

    #[inline]
    pub fn find_proc_sym(&self, ty: NodeIndex, sym: Sym) -> Option<(NodeIndex, usize)> {
        let ty = self.method_layout(ty);
        if let Some(r) = self.caches.procs.borrow().get(&(ty, sym)) {
            return *r;
        }
        let r = self.find_proc_uncached(ty, self.sym_str(sym));
        self.caches.procs.borrow_mut().insert((ty, sym), r);
        r
    }

    #[inline]
    pub(crate) fn method_layout(&self, ty: NodeIndex) -> NodeIndex {
        self.caches.method_layout[ty.index()]
    }

    pub(super) fn find_proc_uncached(&self, ty: NodeIndex, name: &str) -> Option<(NodeIndex, usize)> {
        let root = self.tree.root().index();
        let sym = (!self.hot_proc_chains.is_empty()).then(|| self.sym_opt(name)).flatten();
        let mut cur = Some(ty);
        while let Some(t) = cur {
            if t == root {
                return None;
            }
            if let Some(s) = sym {
                if let Some((_, chain)) = self.hot_proc_chains.get(&(t, s)) {
                    if !chain.is_empty() {
                        return Some((t, chain.len() - 1));
                    }
                }
            }
            if let Some(p) = self.ty(t).procs.get(name) {
                if !p.value.is_empty() {
                    return Some((t, p.value.len() - 1));
                }
            }
            cur = self.ty(t).parent_type_index();
        }
        None
    }

    pub(crate) fn parent_proc(&self, ty: NodeIndex, idx: usize, name: &str) -> Option<(NodeIndex, usize)> {
        if ty == self.tree.root().index() {
            return None;
        }
        if idx > 0 {
            return Some((ty, idx - 1));
        }
        self.ty(ty).parent_type_index().and_then(|p| self.find_proc(p, name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overridden_stdlib_proc_keeps_declared_path_and_builtin_dispatch() {
        let src = r#"
var/global/list/OUT = list()

/regex/Replace()
    return "OVERRIDDEN"

/world/New()
    var/regex/R = new("a", "g")
    OUT["path_proc"] = "[/regex.proc/Replace]"
    OUT["path_over"] = "[/regex.Replace]"
    OUT["direct"] = R.Replace("banana", "o")
    OUT["call_proc"] = call(R, /regex.proc/Replace)("banana", "o")
    OUT["call_over"] = call(R, /regex.Replace)("banana", "o")
    OUT["call_name"] = call(R, "Replace")("banana", "o")
"#;
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("stdlib_override.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();
            let out = vm.get_global("OUT").unwrap().unwrap();
            let mut get = |key: &str| {
                let v = vm.index_value(&out, &Value::str(key)).unwrap();
                vm.flat(&v).to_string()
            };
            assert_eq!(get("path_proc"), "/regex/proc/Replace", "vm_enabled={vm_enabled}");
            assert_eq!(get("path_over"), "/regex/Replace", "vm_enabled={vm_enabled}");
            assert_eq!(get("direct"), "OVERRIDDEN", "vm_enabled={vm_enabled}");
            assert_eq!(get("call_proc"), "bonono", "vm_enabled={vm_enabled}");
            assert_eq!(get("call_over"), "OVERRIDDEN", "vm_enabled={vm_enabled}");
            assert_eq!(get("call_name"), "OVERRIDDEN", "vm_enabled={vm_enabled}");
        }
    }
}
