//! Narrow internal helpers bridging the bytecode executor (`vm_exec`) with
//! existing interpreter subsystems without duplicating semantics.

use std::rc::Rc;

use dm::ast::{BinaryOp, Block, Expression, VarStatement};
use dm::objtree::NodeIndex;

use super::{err, Frame, Place, RtResult, Spawned, Sym, Vm};
use crate::value::Value;
use crate::vm_code::CProc;

impl Vm {
    pub(crate) fn init_lazy_proc_static(
        &mut self,
        f: &Frame,
        key: usize,
        v: &'static VarStatement,
        declared: Option<NodeIndex>,
    ) -> RtResult<Value> {
        // Pre-populate the slot with null before evaluating the initializer so
        // re-entrant calls see null instead of recursing forever, matching
        // boot-time `init_proc_statics` + `init_globals` semantics.
        self.proc_statics.insert(key, Value::Null);
        let Some(e) = &v.value else {
            return Ok(Value::Null);
        };
        let root = self.tree.root().index();
        let _roots = crate::gc::TemporaryRoots::new(self);
        let mut init_f = Frame::new(Value::Null, Value::Null);
        init_f.set_ctx_ty(
            f.proc
                .map(|(owner, _, _)| owner)
                .filter(|&owner| owner != root)
                .or_else(|| f.ctx_ty()),
        );
        init_f.proc = f.proc;
        init_f.implied = declared;
        if let Some(cold) = f.cold() {
            if !cold.statics.is_empty() {
                init_f.cold_mut().statics = cold.statics.clone();
            }
        }
        let proc_value = f.proc_version().or_else(|| {
            f.proc.and_then(|(ty, idx, pname)| self.active_proc_at(ty, idx, pname))
        });
        if let Some(pv) = proc_value {
            let local_consts = super::vars::proc_static_local_consts(pv, v);
            self.populate_proc_local_consts(&mut init_f, &local_consts);
        }
        self.vm_stats
            .count("ast-context", "compiled static initializer");
        let val = self.eval(&mut init_f, e)?;
        self.set_proc_static(key, val.clone());
        Ok(val)
    }

    pub(crate) fn bind_frame_static(
        &mut self,
        f: &mut Frame,
        sym: Sym,
        key: usize,
        v: &'static VarStatement,
    ) -> RtResult<()> {
        let declared = self.tree_path_type(&v.var_type.type_path);
        if let Some(t) = declared {
            f.insert_local_type(sym, t);
        }
        if !self.proc_statics.contains_key(&key) {
            self.init_lazy_proc_static(f, key, v, declared)?;
        }
        f.insert_static(sym, key);
        Ok(())
    }

    pub(crate) fn get_proc_static(
        &mut self,
        f: &mut Frame,
        key: usize,
        v: &'static VarStatement,
    ) -> RtResult<Value> {
        if let Some(val) = self.proc_statics.get(&key) {
            return Ok(val.clone());
        }
        let declared = self.tree_path_type(&v.var_type.type_path);
        self.init_lazy_proc_static(f, key, v, declared)
    }

    pub(crate) fn set_proc_static(&mut self, key: usize, val: Value) {
        self.gc_retain(&val);
        if let Some(old) = self.proc_statics.insert(key, val) {
            self.gc_release(&old);
        }
    }

    pub(crate) fn vm_spawn_compiled(
        &mut self,
        f: &mut Frame,
        cp: &Rc<CProc>,
        block_idx: u16,
        ast_block: &'static Block,
        delay: f32,
    ) -> RtResult<()> {
        if delay < 0.0 {
            let mut frame = f.fork(true);
            let source_frame = f.id;
            let cp_clone = cp.clone();
            if let Some(Err(e)) = self.outside_try(|vm| vm.run_task(move |vm| {
                vm.rebase_spawn_frame(source_frame, frame.id);
                vm.exec_spawned_compiled(&mut frame, &cp_clone, block_idx)
            })) {
                if e.abort_fiber { return self.end_callers(e); }
                self.report(&e);
            }
        } else {
            self.task_seq += 1;
            let rebases = self.current_frame_rebases();
            let frame = f.fork(false);
            self.gc_retain_frame(&frame);
            self.spawns.push(Spawned {
                due: self.dm_spawn_deadline(delay),
                seq: self.task_seq,
                block: ast_block,
                compiled: Some((cp.clone(), block_idx)),
                frame,
                rebases,
            });
        }
        Ok(())
    }

    pub(crate) fn call_self_pos(&mut self, f: &mut Frame, args: &[Value]) -> RtResult<Value> {
        let Some((ty, idx, name)) = f.proc else {
            return err(".() outside a proc");
        };
        let sym = self.intern(name);
        self.invoke_resolved_pos(ty, idx, sym, name, f.src.clone(), f.usr.clone(), args)
    }

    pub(crate) fn call_compiled_parent(&mut self, cp: &crate::vm_code::CProc, f: &Frame, explicit: Option<&[Value]>) -> RtResult<Value> {
        let entry = cp.parent_entry.get_or_init(|| {
            let (owner, idx) = self.parent_proc(cp.ty, cp.idx, cp.pname)?;
            let sym = self.intern(cp.pname);
            Some(self.resolve_proc_entry(owner, idx, sym, cp.pname))
        });
        let Some(id) = *entry else { return Ok(Value::Null) };
        let forwarded;
        let args = match explicit {
            Some(args) => args,
            None => {
                forwarded = self.current_arguments(f);
                &forwarded
            }
        };
        self.invoke_proc_entry_pos(id, f.src.clone(), f.usr.clone(), args)
    }

    pub(crate) fn eval_rshift_or_savefile(
        &mut self,
        f: &mut Frame,
        lhs: &'static Expression,
        rhs: &'static Expression,
    ) -> RtResult<Value> {
        if let Some((sf, key)) = self.savefile_source(f, lhs)? {
            let v = self.savefile_read(sf, key.as_deref())?;
            let place = self.place_of(f, rhs)?;
            self.write(f, &place, v)?;
            return Ok(Value::Null);
        }
        let l = self.eval(f, lhs)?;
        let r = self.eval_holding(f, &[&l], rhs)?;
        self.binop(BinaryOp::RShift, l, r)
    }

    pub(crate) fn eval_static_field(
        &mut self,
        declared: Option<NodeIndex>,
        base: &Value,
        sym: Sym,
        name: &str,
    ) -> RtResult<Value> {
        if let Value::ProcRef(pr) = base {
            if sym == super::sym::NAME {
                return Ok(Value::str(&pr.name));
            }
        }
        // A statically declared static is bound to its declaration even when
        // the variable currently holds another subtype or null.
        if let Some(owner) = declared.and_then(|t| self.static_owner_sym(t, sym)) {
            return self.get_static_sym(owner, sym);
        }
        if let Some(t) = self.type_of_value(base) {
            if let Some(owner) = self.static_owner_sym(t, sym) {
                return self.get_static_sym(owner, sym);
            }
            return Ok(self.type_var_default_opt(t, sym)?.unwrap_or(Value::Null));
        }
        if declared.is_some() || matches!(base, Value::Null) {
            Ok(Value::Null)
        } else {
            err(format!("{}::{name} on a non-type value", base.type_name()))
        }
    }

    pub(crate) fn vm_pick_one(&self, chosen: Value) -> RtResult<Value> {
        if let Value::List(l) = &chosen {
            if let Some(owner) = l.borrow().contents_of() {
                let len = self.atom_contents_len(owner);
                if len == 0 {
                    return err("pick() from empty list");
                }
                let i = crate::natives::rand_below(len as u32) as usize;
                let Some(hit) = self.atom_contents_nth(owner, i) else {
                    return err("pick() from empty list");
                };
                return Ok(self.live(Value::Ref(hit)));
            }
            let backing = self.resolve_args_list(l);
            let list = backing.as_ref().unwrap_or(l).borrow();
            let items = &list.items;
            if items.is_empty() {
                return err("pick() from empty list");
            }
            let i = crate::natives::rand_below(items.len() as u32) as usize;
            return Ok(items[i].clone());
        }
        Ok(chosen)
    }

    pub(crate) fn vm_locate(&self, needle: &Value, container: Option<Value>) -> Value {
        let container = match container {
            Some(Value::List(list)) => Some(Value::List(self.resolve_args_list(&list).unwrap_or(list))),
            other => other,
        };
        if let Value::Text(t) = needle {
            let t = t.as_str();
            // locate("[0x1f]"): resolve a \ref string.
            if let Some(val) = self.locate_ref(t) {
                return if self.vm_locate_container_has(&container, &val) { val } else { Value::Null };
            }
            // locate("tag") or locate("[tag]"): the object with that tag.
            let tag = match t.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
                Some(inner) if inner.contains(['%', '+']) => std::borrow::Cow::Owned(crate::natives::url_decode(inner)),
                Some(inner) => std::borrow::Cow::Borrowed(inner),
                None => std::borrow::Cow::Borrowed(t),
            };
            if let Some(&id) = self.tags.get(tag.as_ref()) {
                let live = self.obj(id).is_some_and(|o| matches!(o.vars.get_sym(super::sym::TAG), Some(Value::Text(x)) if x.as_str() == tag));
                return if live && self.vm_locate_container_has(&container, &Value::Ref(id)) { Value::Ref(id) } else { Value::Null };
            }
            if let Some(list) = self.locate_tagged_list(tag.as_ref()) {
                let val = Value::List(list);
                return if self.vm_locate_container_has(&container, &val) { val } else { Value::Null };
            }
            return Value::Null;
        }
        let world = container.is_none() || matches!(container, Some(Value::Ref(id)) if id == self.world);
        let t = match needle {
            Value::Path(t) if world => return self.locate_world_type(*t),
            Value::Path(t) => *t,
            // An instance supplies a prototype only in a container search.
            // An explicit world.contents list is also such a container.
            _ if world => return Value::Null,
            Value::Ref(id) => match self.obj(*id) {
                Some(obj) => obj.ty,
                None => return Value::Null,
            },
            Value::List(l) if l.borrow().filters_of().is_none() => self.list_type(l),
            value @ Value::Num(_) => {
                let found = matches!(&container, Some(Value::List(list)) if list.borrow().items.iter().any(|item| item.dm_eq(value)));
                return if found { value.clone() } else { Value::Null };
            }
            _ => return Value::Null,
        };
        // A type search does not mutate the container, so avoid cloning all
        // its contents (often a large area) just to find the first match.
        let found = match container {
            Some(Value::List(l)) => {
                if let Some(owner) = l.borrow().contents_of() {
                    self.locate_first_in_atom_contents(owner, t).map(Value::Ref)
                } else {
                    l.borrow().items.iter().find(|v| self.locate_matches_type(v, t)).cloned()
                }
            }
            Some(Value::Ref(id)) => self.locate_first_in_atom_contents(id, t).map(Value::Ref),
            _ => None,
        };
        found.unwrap_or(Value::Null)
    }

    fn vm_locate_container_has(&self, container: &Option<Value>, val: &Value) -> bool {
        match container {
            None => true,
            Some(Value::Ref(world)) if *world == self.world => true,
            Some(Value::Ref(owner)) => matches!(val, Value::Ref(id) if self.in_contents(*id, *owner)),
            Some(Value::List(list)) => {
                if let Some(owner) = list.borrow().contents_of() {
                    if owner == self.world {
                        self.kind(val).is_some_and(|k| k.is_atom())
                    } else {
                        val.as_ref().is_some_and(|id| self.in_contents(id, owner))
                    }
                } else {
                    list.borrow().items.iter().any(|item| item.dm_eq(val))
                }
            }
            _ => false,
        }
    }


    pub(crate) fn vm_member_owner(&self, f: &Frame, var: &str, field: Sym) -> Option<NodeIndex> {
        self.ident_decl_type(f, var).and_then(|ty| self.static_owner_sym(ty, field))
    }

    pub(crate) fn vm_place_type(&self, f: &Frame, place: &Place) -> Option<NodeIndex> {
        match place {
            Place::Local(n) | Place::LocalSlot(_, n) => f.local_decl_type(*n),
            Place::ProcStatic(key) => f.cold().and_then(|c| {
                c.statics
                    .iter()
                    .find_map(|(n, k)| (k == key).then(|| f.local_decl_type(*n)).flatten())
            }),
            Place::Global(n) | Place::Var(Value::Global, n) => self.declared_type_sym(self.tree.root().index(), *n),
            Place::Static(owner, n) => self.declared_type_sym(*owner, *n),
            Place::Var(receiver, n) => self.var_decl_type_sym(receiver, *n),
            _ => None,
        }
    }

    pub(crate) fn resolve_procref_target(&self, owner: NodeIndex, name: &str, idx: Option<usize>) -> Option<(NodeIndex, usize)> {
        if let Some(i) = idx {
            if i < self.active_proc_chain_len(owner, name) {
                return Some((owner, i));
            }
        }
        self.find_proc(owner, name)
    }

    pub(crate) fn call_global_procref(
        &mut self,
        f: &mut Frame,
        src: Value,
        pr: &crate::value::ProcRef,
        args: Vec<(Option<String>, Value)>,
    ) -> RtResult<Value> {
        if let Some(idx) = pr.idx {
            let root = self.tree.root().index();
            if idx < self.active_proc_chain_len(root, &pr.name) {
                return self.invoke(root, idx, &pr.name, src, f.usr.clone(), args);
            }
        }
        self.call_global_on(f, src, &pr.name, args)
    }

    pub(crate) fn dynamic_call(&mut self, f: &mut Frame, a: &[(Option<String>, Value)], args: Vec<(Option<String>, Value)>) -> RtResult<Value> {
        match (a.first().map(|x| &x.1), a.get(1).map(|x| &x.1)) {
            (Some(Value::Text(library)), Some(Value::Text(symbol))) => {
                let args: Vec<_> = args.into_iter().map(|(_, value)| value).collect();
                self.call_ext(&library.flat(), &symbol.flat(), &args, f.usr.clone())
            }
            (Some(obj @ Value::Ref(id)), Some(Value::Text(name))) => {
                self.call_text(*id, obj, name.as_str(), args, f.usr.clone())
            }
            (Some(Value::List(l)), Some(Value::Text(name))) => {
                let name = name.as_str();
                if matches!(
                    name,
                    "Add" | "Find" | "Copy" | "Cut" | "Remove" | "RemoveAll" | "Insert" | "Join" | "Swap" | "Splice"
                ) {
                    let pos: Vec<Value> = args.into_iter().map(|(_, v)| v).collect();
                    self.call_value_method(Value::List(l.clone()), name, pos)
                } else {
                    err(format!("undefined proc or verb {}/{name}().\n", l.borrow().type_path()))
                }
            }
            (Some(Value::List(l)), Some(_)) => {
                err(format!("undefined proc or verb {}/().\n", l.borrow().type_path()))
            }
            (Some(obj @ Value::Ref(_)), Some(Value::ProcRef(pr))) if pr.global => {
                self.call_global_procref(f, obj.clone(), pr, args)
            }
            (Some(obj @ Value::Ref(_)), Some(Value::ProcRef(pr))) => {
                if let Some(owner) = pr.ty {
                    let Some((ty, idx)) = self.resolve_procref_target(owner, &pr.name, pr.idx) else {
                        return err(format!("undefined proc {}.{}()", self.type_path(owner), pr.name));
                    };
                    self.invoke(ty, idx, &pr.name, obj.clone(), f.usr.clone(), args)
                } else {
                    self.call_proc(obj.clone(), &pr.name, args, f.usr.clone())
                }
            }
            (Some(Value::Null), Some(Value::ProcRef(pr))) if pr.global => {
                self.call_global_procref(f, Value::Null, pr, args)
            }
            (Some(Value::Null), Some(Value::ProcRef(pr))) if pr.ty.is_some() => {
                let owner = pr.ty.unwrap();
                let Some((ty, idx)) = self.resolve_procref_target(owner, &pr.name, pr.idx) else {
                    return err(format!("undefined proc {}.{}()", self.type_path(owner), pr.name));
                };
                self.invoke(ty, idx, &pr.name, Value::Null, f.usr.clone(), args)
            }
            (Some(Value::Path(ty)), Some(Value::Text(name))) => {
                let path = self.type_path(*ty);
                err(format!("Cannot execute {path} ({path}).{}().", name.as_str()))
            }
            (Some(Value::Null), Some(Value::Text(name))) => {
                err(format!("Cannot execute null.{}().", name.as_str()))
            }
            (Some(Value::ProcRef(pr)), None) if pr.global => {
                self.call_global_procref(f, Value::Null, pr, args)
            }
            (Some(Value::Global), Some(Value::ProcRef(pr))) => {
                self.call_global_procref(f, Value::Null, pr, args)
            }
            (Some(Value::ProcRef(pr)), None) if !pr.global && pr.ty.is_some() => {
                let owner = pr.ty.unwrap();
                let name = pr.name.clone();
                let Some((ty, idx)) = self.resolve_procref_target(owner, &name, pr.idx) else {
                    return err(format!("undefined proc {}.{name}()", self.type_path(owner)));
                };
                self.invoke(ty, idx, &name, Value::Null, f.usr.clone(), args)
            }
            // call("/proc/name")(...): a proc path as text; plain names are a "bad proc".
            (Some(Value::Text(name)), None) => {
                let name = name.as_str();
                let parsed = if let Some(g) = name.strip_prefix("/proc/") {
                    Some((self.tree.root().index(), dm::ast::ProcDeclKind::Proc, g))
                } else if let Some(g) = name.strip_prefix("/verb/") {
                    Some((self.tree.root().index(), dm::ast::ProcDeclKind::Verb, g))
                } else if let Some((owner, pname)) = name.rsplit_once("/proc/") {
                    self.find_type(owner).map(|ty| (ty, dm::ast::ProcDeclKind::Proc, pname))
                } else if let Some((owner, pname)) = name.rsplit_once("/verb/") {
                    self.find_type(owner).map(|ty| (ty, dm::ast::ProcDeclKind::Verb, pname))
                } else {
                    None
                };
                let Some((owner, expected_kind, pname)) = parsed else {
                    return err("bad proc");
                };
                let decl_kind = self
                    .ty(owner)
                    .procs
                    .get(pname)
                    .and_then(|p| p.declaration.as_deref())
                    .map(|d| d.kind)
                    .or_else(|| {
                        let chain = self.hot_proc_chain(owner, pname)?;
                        chain
                            .iter()
                            .any(|pv| pv.is_declaration && !pv.location.is_builtins())
                            .then_some(dm::ast::ProcDeclKind::Proc)
                    });
                if decl_kind != Some(expected_kind) {
                    return err("bad proc");
                }
                let Some(idx) = self.declared_proc_slot(owner, pname) else {
                    return err("bad proc");
                };
                self.invoke(owner, idx, pname, Value::Null, f.usr.clone(), args)
            }
            (Some(Value::Ref(id)), Some(_)) if self.obj(*id).is_some() => {
                err(format!("undefined proc or verb {}/().\n", self.type_path(self.obj(*id).unwrap().ty)))
            }
            _ => return err("call() form not supported"),
        }
    }

    pub(crate) fn vm_expand_args(&mut self, value: Value, out: &mut Vec<(Option<String>, Value)>) {
        let Value::List(l) = value else { return };
        if l.borrow().contents_of().is_some() {
            for value in self.list_items_vec(&l) {
                self.gc_push_expression_root(value.clone());
                out.push((None, value));
            }
        } else {
            let backing = self.resolve_args_list(&l);
            let list = backing.as_ref().unwrap_or(&l).borrow();
            for item in &list.items {
                // Only an associated text key contributes a named argument.
                // Positional mapload flags need neither a hash lookup nor a GC root.
                let named = match item {
                    Value::Text(k) if !list.assoc.is_empty() => list.assoc.get(&item.key())
                        .map(|v| (Some(k.as_str().to_owned()), v)),
                    _ => None,
                };
                let (name, value) = named.unwrap_or((None, item));
                if value.is_gc() { self.gc_push_expression_root(value.clone()); }
                out.push((name, value.clone()));
            }
        }
    }
}
