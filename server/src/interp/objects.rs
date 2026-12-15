use super::*;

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

impl Vm {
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

    /// A deleted src ends its own DM frame. An explicitly detached (null)
    /// src and other frames waiting in the same coroutine remain runnable.
    pub(crate) fn frame_src_deleted(&self, f: &Frame) -> bool {
        f.src.as_ref().is_some_and(|id| self.obj(id).is_none())
    }

    /// A real throw can enter the deleted caller's handler. Stock lets it
    /// run until another DM call returns or it resumes from a sleep.
    pub(crate) fn enter_frame_catch(&self, f: &mut Frame) {
        if self.frame_src_deleted(f) {
            f.dead_catch = Some((NEXT_FRAME.get(), self.tick_count));
        }
    }

    pub(crate) fn read_frame_src(&self, f: &Frame) -> Value {
        if f.dead_catch.is_some() {
            if let Value::Ref(id) = f.src {
                return Value::DeletedSrc(id);
            }
        }
        self.live(f.src.clone())
    }

    #[inline]
    pub(crate) fn returned_to_deleted_src(&self, f: &Frame, before: usize) -> bool {
        if let Some(stamp) = f.dead_catch {
            stamp != (NEXT_FRAME.get(), self.tick_count) && self.frame_src_deleted(f)
        } else {
            before != self.deleted_count && self.frame_src_deleted(f)
        }
    }

    // -----------------------------------------------------------------------
    // Objects
    pub fn obj(&self, id: ObjId) -> Option<&Obj> {
        self.objs.get(id.0 as usize).and_then(|o| o.as_deref())
    }

    pub fn obj_mut(&mut self, id: ObjId) -> Option<&mut Obj> {
        // Fast field writes and overlay list edits can bypass set_var_sym.
        // Mark the same spatial revision used by the visual recorder.
        if crate::replay_visual::recording() {
            if let Some(o) = self.obj(id).filter(|o| o.kind.is_atom()) {
                if o.kind == Kind::Area {
                    let tiles: Vec<_> = o.contents.iter().filter_map(|id| self.coords(id)).collect();
                    for pos in tiles { self.grid.bump_chunk_rev(pos); }
                } else if let Some(pos) = self.coords(id) {
                    self.grid.bump_chunk_rev(pos);
                }
            }
        }
        let obj = self.objs.get_mut(id.0 as usize)?.as_deref_mut()?;
        if obj.kind == Kind::Appearance {
            self.interned_appearance_changes = self.interned_appearance_changes.saturating_add(1);
        }
        Some(obj)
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
        if let Some(counts) = &mut self.flight_counts {
            counts.add(obj.ty.index());
        }
        self.objs.push(Some(Box::new(obj)));
        ObjId(self.objs.len() as u32 - 1)
    }

    /// References to deleted objects read as null (BYOND's `del` semantics).
    #[inline]
    pub fn live(&self, v: Value) -> Value {
        match v {
            Value::Ref(id) if self.obj(id).is_none() => Value::Null,
            Value::List(ref l)
                if l.try_borrow().is_ok_and(|b| {
                    b.contents_of().is_some_and(|id| self.obj(id).is_none())
                        || b.vis_contents_of().is_some_and(|id| self.obj(id).is_none())
                        || b.vis_locs_of().is_some_and(|id| self.obj(id).is_none())
                }) =>
            {
                Value::Null
            }
            other => other,
        }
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
        if ty != root && self.ty(ty).vars.is_empty() {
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
                let alpha = vars.get("alpha");
                if let Some(color) = vars.get("color") {
                    if alpha.is_none_or(|a| color.value.source_order > a.value.source_order) {
                        if let Some(Constant::String(text)) = &color.value.constant {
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
            if !list.iter().any(|vi| vi.name == sym::DIR)
                && matches!(defaults.get(&sym::DIR), Some(Value::Num(0.0)))
            {
                defaults.insert(sym::DIR, Value::Num(2.0));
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
                let last = self.type_path(ty).rsplit('/').next().unwrap_or("");
                defaults.insert(sym::NAME, Value::str(last));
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
        if let Some((keys, slots)) = self.caches.default_keys.get_key_value(&defaults.syms) {
            defaults.syms = keys.clone();
            defaults.low_slots = slots.clone();
        } else {
            // The common built-in fields have small statically assigned symbol
            // IDs. All types with the same keys share this direct index.
            let mut slots = Vec::new();
            for (i, &Sym(k)) in defaults.syms.iter().enumerate().take_while(|(_, k)| k.0 < 256) {
                slots.resize(k as usize + 1, u16::MAX);
                slots[k as usize] = i as u16;
            }
            defaults.low_slots = slots.into();
            self.caches.default_keys.insert(defaults.syms.clone(), defaults.low_slots.clone());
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
        let id = self.alloc(Obj {
            birth: ObjId(self.objs.len() as u32),
            ty,
            kind,
            dir_mode: Default::default(),
            vars: VarStore::empty(defaults),
            loc: None,
            cell_step: false,
            contents: ObjContents::default(),
            xyz: (0, 0, 0),
            initial_name: self.empty_name.clone(),
        });
        if !inits.is_empty() {
            let mut frame = Frame::new(Value::Ref(id), Value::Null);
            for vi in inits.iter() {
                // After a dynamic initializer, install the marker at its
                // original position, just as an eager assignment would.
                if vi.lazy_empty_list {
                    self.gc_assign_own_sym(id, vi.name, Value::LazyEmptyList);
                    continue;
                }
                frame.implied = vi.decl_ty;
                let v = self.eval_var_value(&mut frame, vi.value)?;
                if kind == Kind::World && self.sym_str(vi.name) == "hub_password" {
                    self.hub_password_written = true;
                }
                self.gc_assign_own_sym(id, vi.name, v);
            }
        }
        if (kind.is_atom() || self.has_type_flag(ty, tflags::IMAGE))
            && matches!(self.obj(id).unwrap().vars.get_sym(sym::DIR), Some(Value::Num(0.0))) {
            self.obj_mut(id).unwrap().vars.insert_sym(sym::DIR, Value::Num(2.0));
        }
        if let Some(Value::Text(color)) = self.obj(id).unwrap().vars.get_sym(sym::COLOR).cloned() {
            if kind.is_atom() || self.has_type_flag(ty, tflags::IMAGE) {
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
                let last = self.type_path(ty).rsplit('/').next().unwrap_or("").to_string();
                self.obj_mut(id).unwrap().vars.insert_sym(sym::NAME, Value::str(&last));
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
        self.read_type_var_default(ty, sym, true)
    }

    fn type_var_default_named(&mut self, ty: NodeIndex, name: &str, initial: bool) -> RtResult<Value> {
        let sym = self.intern(name);
        match self.read_type_var_default(ty, sym, initial)? {
            Some(value) => Ok(value),
            None => err(format!("undefined var {}::{name}", self.type_path(ty))),
        }
    }

    pub(super) fn type_var_default_opt(&mut self, ty: NodeIndex, sym: Sym) -> RtResult<Option<Value>> {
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
        let mut cur = Some(ty);
        while let Some(t) = cur {
            if let Some((name, var)) = self.ty(t).vars.get_key_value(self.sym_str(sym)) {
                let decl_ty = self.declared_type(ty, name);
                if initial {
                    if let Some(init) = self.empty_list_field_initializer(ty, sym, &var.value, decl_ty) {
                        return Ok(Some(Value::EmptyListInitializer(init)));
                    }
                }
                let mut f = Frame::new(Value::Null, Value::Null);
                f.implied = decl_ty;
                f.ctx_ty = Some(ty);
                let value = self.eval_var_value(&mut f, &var.value)?;
                let literal = match &var.value.expression {
                    Some(expr) => matches!(expr.as_term(), Some(Term::Null | Term::Int(_) | Term::Float(_) | Term::String(_) | Term::Resource(_))),
                    None => matches!(var.value.constant, None | Some(Constant::Null(_) | Constant::Float(_) | Constant::String(_) | Constant::Resource(_))),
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
                Some(0) if pop.path.len() > 1 => Value::proc_ref(None, pop.path[1].as_str(), true),
                Some(i) => {
                    let ty = self.tree_path_type(&pop.path[..i]);
                    let name: SharedName = pop.path.get(i + 1).map(|n| n.as_str()).unwrap_or("").into();
                    ty.map(|t| Value::proc_ref(Some(t), name, false)).unwrap_or(Value::Null)
                }
                None => self.tree_path_type(&pop.path).map(Value::Path).unwrap_or(Value::Null),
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
        if kind == Kind::Turf {
            if let Some(Value::Ref(old)) = args.first_value() {
                if self.obj(*old).is_some_and(|o| o.kind == Kind::Turf) {
                    replace_target = Some(*old);
                }
            }
        }
        if let Some(old) = replace_target {
            if !self.map_preinit {
                self.call_proc(Value::Ref(old), "Del", Vec::new(), Value::Null)?;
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
        drop(_prefab_roots);
        if !self.map_preinit {
            self.call_proc_args(Value::Ref(id), sym::NEW, "New", args, usr)?;
        }
        self.gc_queue_candidate(id);
        Ok(id)
    }

    pub fn delete(&mut self, id: ObjId) -> RtResult<()> {
        if let Some(o) = self.obj(id) { o.vars.invalidate_huds(); }
        if crate::replay_visual::recording(){if let Some(pos)=self.coords(id){self.grid.bump_chunk_rev(pos);}}
        if self.obj(id).is_none() {
            return Ok(());
        }
        if id == self.world {
            if self.standby_mode {crate::standby::request_reboot()}
            // del(world) shuts the server down.
            if self.defer_savefile_exit(false) { return Ok(()); }
            self.flush_extension_audit();
            self.flush_savefiles_at_exit()?;
            self.finalize_recordings()?;
            crate::exit_world(0, None);
        }
        // Del() edits and the relocation/value releases below update the
        // cached reference counts incrementally; deleting the object itself
        // does not require rescanning every other live object.
        let is_client = self.obj(id).is_some_and(|o| o.kind == Kind::Client);
        let del_result = self.call_proc(Value::Ref(id), "Del", Vec::new(), Value::Null).map(|_| ());
        if is_client {
            // Also release a closed connection if the override never reached ..().
            // detach_client removes the connection before dispatching Logout.
            self.detach_client(id);
            if self.obj(id).is_none() { return del_result; }
        } else if let Err(e) = del_result {
            return Err(e);
        }
        self.relocate(id, None);
        let contents = self.obj(id).map(|o| o.contents.to_vec()).unwrap_or_default();
        for c in contents {
            if self.obj(c).and_then(|o| o.loc) == Some(id) {
                self.relocate(c, None);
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
        self.ext.animations.remove(&id);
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
        self.vis_clear_holder(id);
        self.vis_clear_child(id);
        self.vis_contents_lists.remove(&id);
        self.vis_locs_lists.remove(&id);
        self.contents_lists.remove(&id);
        if self.obj(id).is_some_and(|o| o.kind.is_atom() && o.vars.get_sym(sym::OPACITY).is_some_and(Value::truthy)) {
            self.invalidate_atom_opacity(id);
        }
        if let Some(kind) = self.obj(id).map(|o| o.kind).filter(|k| k.is_atom()) {
            self.world_by_kind[kind as usize].remove(id);
            self.world_atom_count = self.world_atom_count.saturating_sub(1);
        }
        if let (Some(counts), Some(obj)) = (&mut self.flight_counts, &self.objs[id.0 as usize]) {
            counts.remove(obj.ty.index());
        }
        self.objs[id.0 as usize] = None;
        // Outgoing variables and containment edges are released below. Keep
        // the cache live so a deletion storm does not rebuild it per object.
        // These side tables own native resources, which otherwise outlive the
        // deleted object and can retain substantial pixel or savefile data.
        self.ext.icons.remove(&id);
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
        self.savefile_closed(id);
        self.deleted_count += 1;
        for value in released {
            self.gc_release(&value);
        }
        // References elsewhere become dangling ids; reads treat them as null.
        del_result
    }

    /// `owner.contents += v`: v moves into owner (a turf into an area).
    pub fn contents_add(&mut self, owner: ObjId, v: &Value) -> RtResult<()> {
        let Some(id) = v.as_ref() else { return Ok(()) };
        let (Some(ok), Some(ik)) = (self.obj(owner).map(|o| o.kind), self.obj(id).map(|o| o.kind)) else { return Ok(()) };
        let fits = match ik {
            Kind::Turf => ok == Kind::Area,
            Kind::Obj | Kind::Mob | Kind::Movable => ok.is_atom(),
            _ => false,
        };
        if fits && ((ok == Kind::Area && ik.is_movable()) || self.obj(id).and_then(|o| o.loc) != Some(owner)) {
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
        let lr = Rc::new(std::cell::RefCell::new(list));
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
            for (i, slot) in self.objs.iter().enumerate() {
                if slot.as_ref().is_some_and(|obj| obj.kind.is_atom()) {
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

    /// `owner.contents = list(...)`: what is not in the list leaves (to a null
    /// loc, also an area's turfs), the rest moves in.
    pub fn contents_assign(&mut self, owner: ObjId, v: &Value) -> RtResult<()> {
        let items: Vec<Value> = match v {
            Value::List(l) => self.list_items_vec(l),
            _ => Vec::new(),
        };
        let keep: crate::fast::HashSet<ObjId> = items.iter().filter_map(|x| x.as_ref()).collect();
        let current = self.obj(owner).map(|o| o.contents.to_vec()).unwrap_or_default();
        let area = self.obj(owner).is_some_and(|o| o.kind == Kind::Area);
        for c in current {
            if keep.contains(&c) {
                continue;
            }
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
        for x in &items {
            self.contents_add(owner, x)?;
        }
        Ok(())
    }

    /// `owner.contents -= v`: a movable inside owner leaves to null.
    pub fn contents_remove(&mut self, owner: ObjId, v: &Value) -> bool {
        let Some(id) = v.as_ref() else { return false };
        if self.obj(id).is_some_and(|o| o.kind.is_movable() && o.loc == Some(owner)) {
            self.relocate(id, None);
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
    pub(crate) fn has_default_bounds(&self, o: &Obj) -> bool {
        let (tw, th) = (i32::from(self.icon_size.0), i32::from(self.icon_size.1));
        let (sx, sy, bx, by, bw, bh) = self.atom_bounds_i32(o);
        o.cell_step || (sx, sy, bx, by, bw, bh) == (0, 0, 0, 0, tw, th)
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
        let (tw, th) = (i32::from(self.icon_size.0), i32::from(self.icon_size.1));
        let (sx, sy, bx, by, bw, bh) = self.atom_bounds_i32(o);
        let (sx, sy) = offset.unwrap_or((sx, sy));
        if (sx, sy, bx, by, bw, bh) == (0, 0, 0, 0, tw, th) {
            return vec![loc_turf];
        }
        let (lx, ly, lz) = to.xyz;
        let px0 = sx + bx;
        let py0 = sy + by;
        let px1 = px0 + (bw - 1).max(0);
        let py1 = py0 + (bh - 1).max(0);
        let (dx0, dx1) = (px0.div_euclid(tw), px1.div_euclid(tw));
        let (dy0, dy1) = (py0.div_euclid(th), py1.div_euclid(th));
        let mut out = Vec::with_capacity(((dx1 - dx0 + 1).max(0) * (dy1 - dy0 + 1).max(0)).min(64) as usize);
        for dy in dy0..=dy1 {
            for dx in dx0..=dx1 {
                if let Some(&t) = self.grid.get(&(lx + dx, ly + dy, lz)) {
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
        let extra = match self.obj(id) {
            Some(o) if o.kind.is_movable() => match o.loc {
                Some(loc) if self.obj(loc).is_some_and(|lo| lo.kind == Kind::Turf) && !self.has_default_bounds(o) => {
                    let mut turfs = self.bounds_turfs_at(id, loc);
                    turfs.retain(|&t| t != loc);
                    turfs
                }
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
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
                if let Some(to) = self.obj_mut(t) {
                    if !to.contents.contains(id) {
                        to.contents.push(id);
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
            let result = self.call_proc(Value::Ref(tile), "Enter",
                vec![(None, Value::Ref(id)), (None, Value::Null)], usr.clone());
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

    pub(super) fn invalidate_atom_opacity(&mut self, id: ObjId) {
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

    pub fn relocate(&mut self, id: ObjId, new: Option<ObjId>) {
        // New() may receive a client or another datum as its first argument.
        // Constructors still see that argument, but only atoms can be a loc.
        let new = new.filter(|&dest| self.obj(dest).is_some_and(|o| o.kind.is_atom()));
        let old = self.obj(id).and_then(|o| o.loc);
        if crate::replay_visual::recording(){
            for turf in [old,new].into_iter().flatten(){
                if let Some(pos)=self.coords(turf){self.grid.bump_chunk_rev(pos);}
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
        if old != new { self.clear_player_step(id); }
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
            if let Some(o) = self.obj_mut(new) {
                o.contents.push(id);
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
        if new.is_some() {
            self.sync_bounds_locs(id);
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

    /// Atom coordinate vars differ from get_dist(): contained movables have
    /// zero coordinates, while an area uses its lowest z/y/x contained turf.
    pub(crate) fn atom_var_coords(&self, id: ObjId) -> (i32, i32, i32) {
        let Some(obj) = self.obj(id) else { return (0, 0, 0) };
        match obj.kind {
            Kind::Turf => obj.xyz,
            Kind::Area => obj.contents.iter().filter_map(|id| self.obj(id))
                .filter(|turf| turf.kind == Kind::Turf)
                .map(|turf| turf.xyz)
                .min_by_key(|&(x, y, z)| (z, y, x)).unwrap_or((0, 0, 0)),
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
            fn dims(d: &[usize]) -> Value {
                match d {
                    [] => Value::list(Vec::new()),
                    [n] => Value::list(vec![Value::Null; *n]),
                    [n, rest @ ..] => Value::list((0..*n).map(|_| dims(rest)).collect()),
                }
            }
            let d: Vec<usize> = args.into_values().iter().map(|v| v.as_num().unwrap_or(0.0).max(0.0) as usize).collect();
            return Ok(dims(&d));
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
                "/list" => l.borrow().filters_of().is_none(),
                "/alist" => l.borrow().alist,
                _ => false,
            },
            _ => false,
        }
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
        let lr = Rc::new(std::cell::RefCell::new(list));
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
        let lr = Rc::new(std::cell::RefCell::new(list));
        self.vis_locs_lists.insert(child, lr.clone());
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
