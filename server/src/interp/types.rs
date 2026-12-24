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

    pub(super) fn resolve_type_path_uncached(&self, path: &[(PathOp, dm::ast::Ident)]) -> RtResult<NodeIndex> {
        let s: String = path
            .iter()
            .map(|(op, name)| format!("{}{}", if matches!(op, PathOp::Slash) { "/" } else { "." }, name))
            .collect();
        match self.find_type(&s) {
            Some(t) => Ok(t),
            None => err(format!("unknown type {s}")),
        }
    }

    /// `/type/name` is a type, or else the override of the proc `name` on that type.
    pub(crate) fn resolve_path_value(&self, path: &'static [(PathOp, dm::ast::Ident)]) -> RtResult<Value> {
        self.resolve_type_path(path).map(Value::Path).or_else(|e| {
            self.override_ref(path.iter().map(|(_, name)| name.as_str())).ok_or(e)
        })
    }

    pub(crate) fn override_ref<'p>(&self, path: impl Iterator<Item = &'p str>) -> Option<Value> {
        let path: Vec<_> = path.collect();
        let (name, owner) = path.split_last().filter(|(_, owner)| !owner.is_empty())?;
        let ty = self.find_type(&format!("/{}", owner.join("/")))?;
        self.overrides_proc(ty, name).then(|| Value::proc_ref(Some(ty), *name, false))
    }

    /// Whether the code of `ty` itself has a definition of the proc without `proc` or `verb`.
    pub(crate) fn overrides_proc(&self, ty: NodeIndex, name: &str) -> bool {
        self.ty(ty).procs.get(name).is_some_and(|p| {
            let written = p.value.iter().filter(|v| !v.location.is_builtins()).count();
            written > usize::from(p.declaration.as_ref().is_some_and(|d| !d.location.is_builtins()))
        })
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

    /// Compile-time type of a variable or a chain of typed fields. This is
    /// also meaningful when a field's value happens to be null.
    pub(crate) fn expr_decl_type(&self, f: &Frame, expr: &Expression) -> Option<NodeIndex> {
        let Expression::Base { term, follow } = expr else { return None };
        let mut ty = match &term.elem {
            Term::Ident(name) if name == "src" => f.ctx_ty.or_else(|| f.src.as_ref().and_then(|id| self.obj(id)).map(|o| o.ty)),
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
        Value::list(self.verbs_of(ty).into_iter().map(|(n, owner)| Value::proc_ref(Some(owner), n.as_str(), false)).collect())
    }

    /// `set name/category/desc/hidden/...` of a proc, read from the top of its body.
    pub fn proc_settings(&self, owner: NodeIndex, name: &str) -> Vec<(&'static str, Value)> {
        let tree: &'static ObjectTree = self.tree;
        let mut out = Vec::new();
        let pv = if !self.hot_proc_chains.is_empty() {
            self.sym_opt(name)
                .and_then(|s| self.hot_proc_chains.get(&(owner, s)))
                .and_then(|(_, chain)| chain.last().copied())
        } else {
            None
        }
        .or_else(|| {
            tree[owner]
                .procs
                .get(name)
                .and_then(|p| p.value.last())
                .map(|v| self.active_proc(v))
        });
        let Some(code) = pv.and_then(|v| v.code.as_ref()) else {
            return out;
        };
        for st in code.iter() {
            if let dm::ast::Statement::Setting { name: n, value, .. } = &st.elem {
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
                out.push((n.as_str(), v));
            }
        }
        out
    }

    pub(super) fn proc_var(&self, owner: Option<NodeIndex>, proc_name: &str, var: &str) -> Value {
        let owner = owner.unwrap_or_else(|| self.tree.root().index());
        // The proc may be declared on a parent type.
        let sym = (!self.hot_proc_chains.is_empty()).then(|| self.sym_opt(proc_name)).flatten();
        let mut t = Some(owner);
        while let Some(ty) = t {
            if sym.is_some_and(|s| self.hot_proc_chains.contains_key(&(ty, s)))
                || self.ty(ty).procs.contains_key(proc_name)
            {
                break;
            }
            t = self.ty(ty).parent_type_index();
        }
        let settings = t.map(|ty| self.proc_settings(ty, proc_name)).unwrap_or_default();
        let set = |k: &str| settings.iter().find(|(n, _)| *n == k).map(|(_, v)| v.clone());
        match var {
            "name" => set("name").unwrap_or_else(|| Value::str(proc_name)),
            "category" | "desc" => set(var).unwrap_or(Value::Null),
            "hidden" | "instant" | "invisibility" => set(var).unwrap_or(Value::Num(0.0)),
            "type" => Value::proc_ref(Some(owner), proc_name, false),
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
        if idx > 0 {
            return Some((ty, idx - 1));
        }
        self.ty(ty).parent_type_index().and_then(|p| self.find_proc(p, name))
    }
}
