use std::rc::Rc;

use dm::ast::*;
use dm::bits;
use dm::objtree::{NodeIndex, ProcValue};
use dm::Location;

use crate::fast::{HashMap, HashSet};
use crate::interp::{sym, Sym, Vm};
use crate::text::{self, Template};
use crate::value::{DmList, Value};
use crate::vm_code::*;

#[derive(Debug)]
struct Unsupported(&'static str);

type CResult<T = ()> = Result<T, Unsupported>;

struct LoopScope {
    labels: Vec<&'static str>,
    is_label_block: bool,
    iter_depth: usize,
    range_depth: usize,
    switch_depth: usize,
    try_depth: usize,
}

impl LoopScope {
    fn has_label(&self, name: &str) -> bool {
        self.labels.iter().any(|&l| l == name)
    }
}

fn is_loop_stmt(stmt: &Statement) -> bool {
    matches!(
        stmt,
        Statement::While { .. }
            | Statement::DoWhile { .. }
            | Statement::ForInfinite { .. }
            | Statement::ForLoop { .. }
            | Statement::ForList(_)
            | Statement::ForKeyValue(_)
            | Statement::ForRange(_)
    )
}

/// If `block` is a single loop statement (possibly wrapped in chained
/// single-statement `Statement::Label`s like `a: b: for(...)`), return the
/// inner label names in outer-to-inner order along with the loop statement.
fn unwrap_labeled_loop(mut block: &'static Block) -> Option<(Vec<&'static str>, &'static Spanned<Statement>)> {
    let mut inner_labels = Vec::new();
    loop {
        let [only] = block.as_ref() else { return None };
        match &only.elem {
            Statement::Label { name, block: inner } => {
                inner_labels.push(name.as_str());
                block = inner;
            }
            stmt if is_loop_stmt(stmt) => return Some((inner_labels, only)),
            _ => return None,
        }
    }
}

#[derive(Clone)]
struct LabelTarget {
    name: &'static str,
    start_pc: usize,
    iter_depth: usize,
    range_depth: usize,
    switch_depth: usize,
    try_depth: usize,
}

struct CompProc<'a> {
    vm: &'a mut Vm,
    owner_ty: NodeIndex,
    proc_idx: usize,
    pname: &'static str,
    proc_assigns_src: bool,
    slot_syms: Vec<Sym>,
    slot_types: Vec<Option<NodeIndex>>,
    typed_slots: HashMap<(Sym, Option<NodeIndex>), u16>,
    sym_slot_counts: HashMap<Sym, u32>,
    any_local_syms: HashSet<Sym>,
    const_map: HashMap<(u8, usize), u32>,
    folded_strs: HashMap<String, u32>,
    consts: Vec<ConstVal>,
    sym_map: HashMap<Sym, u32>,
    syms: Vec<(Sym, &'static str)>,
    field_ics: Vec<FieldIC>,
    call_ics: Vec<CallIC>,
    unscoped_call_ics: Vec<UnscopedCallIC>,
    global_call_ics: Vec<GlobalCallIC>,
    static_vars: Vec<StaticVarSpec>,
    static_members: Vec<StaticMemberSpec>,
    member_safes: Vec<MemberSafeSpec>,
    inputs: Vec<InputSpec>,
    iter_lists: Vec<IterListSpec>,
    iter_range_turfs: Vec<IterRangeTurfsSpec>,
    iter_kvs: Vec<IterKvSpec>,
    try_handlers: Vec<TryHandlerSpec>,
    list_specs: Vec<ListSpec>,
    literal_lists: Vec<DmList>,
    interps: Vec<InterpSpec>,
    news: Vec<NewSpec>,
    named_calls: Vec<NamedCallSpec>,
    assigns: Vec<AssignSpec>,
    switch_tables: Vec<SwitchTable>,
    spawn_specs: Vec<SpawnSpec>,
    exprs: Vec<&'static Expression>,
    expr_map: HashMap<usize, u32>,
    spawns: Vec<(Vec<Op>, Vec<Location>)>,
}

struct BlockCtx {
    code: Vec<Op>,
    locs: Vec<Location>,
    bound_locals: HashMap<Sym, u16>,
    bound_statics: HashMap<Sym, usize>,
    lexical_types: HashMap<Sym, Option<NodeIndex>>,
    ambiguous: HashSet<Sym>,
    numeric_range_vars: HashSet<Sym>,
    loops: Vec<LoopScope>,
    labels: Vec<LabelTarget>,
    patches: Vec<(usize, PatchKind)>,
    iter_depth: usize,
    range_depth: usize,
    switch_depth: usize,
    try_depth: usize,
}

#[derive(Clone, Copy)]
enum PatchKind {
    LoopBreak(usize),
    LoopContinue(usize),
    LabelStart(&'static str),
}

impl BlockCtx {
    fn new(bound_locals: HashMap<Sym, u16>, lexical_types: HashMap<Sym, Option<NodeIndex>>) -> Self {
        Self {
            code: Vec::new(),
            locs: Vec::new(),
            bound_locals,
            bound_statics: HashMap::default(),
            lexical_types,
            ambiguous: HashSet::default(),
            numeric_range_vars: HashSet::default(),
            loops: Vec::new(),
            labels: Vec::new(),
            patches: Vec::new(),
            iter_depth: 0,
            range_depth: 0,
            switch_depth: 0,
            try_depth: 0,
        }
    }

    #[inline]
    fn emit(&mut self, op: Op) -> usize {
        let pc = self.code.len();
        self.code.push(op);
        pc
    }

    #[inline]
    fn patch_jump(&mut self, at: usize, target: usize) {
        let t = target as u32;
        match &mut self.code[at] {
            Op::Jump(x)
            | Op::JumpIfFalse(x)
            | Op::JumpIfFalseKeep(x)
            | Op::JumpIfTrueKeep(x)
            | Op::JumpIfNullKeep(x)
            | Op::PlaceAnd(x)
            | Op::PlaceOr(x)
            | Op::ReadMemberSafe(_, x)
            | Op::PlaceMemberSafe(_, x)
            | Op::SavefileCheck(x)
            | Op::IterNext(x)
            | Op::RangeNext(x)
            | Op::SwitchMatchExact(x)
            | Op::SwitchMatchRange(x) => *x = t,
            other => panic!("attempted to patch non-jump op {other:?}"),
        }
    }

    fn emit_unwind(&mut self, to_iter: usize, to_range: usize, to_switch: usize, to_try: usize) {
        if self.switch_depth > to_switch {
            for _ in 0..(self.switch_depth - to_switch) {
                self.emit(Op::SwitchPop);
            }
        }
        if self.range_depth > to_range {
            self.emit(Op::RangePop((self.range_depth - to_range) as u16));
        }
        if self.iter_depth > to_iter {
            self.emit(Op::IterPop((self.iter_depth - to_iter) as u16));
        }
        if self.try_depth > to_try {
            for _ in 0..(self.try_depth - to_try) {
                self.emit(Op::LeaveTry);
            }
        }
    }
}

impl<'a> CompProc<'a> {
    fn new(vm: &'a mut Vm, owner_ty: NodeIndex, proc_idx: usize, pname: &'static str, proc_assigns_src: bool) -> Self {
        Self {
            vm,
            owner_ty,
            proc_idx,
            pname,
            proc_assigns_src,
            slot_syms: Vec::new(),
            slot_types: Vec::new(),
            typed_slots: HashMap::default(),
            sym_slot_counts: HashMap::default(),
            any_local_syms: HashSet::default(),
            const_map: HashMap::default(),
            folded_strs: HashMap::default(),
            consts: Vec::new(),
            sym_map: HashMap::default(),
            syms: Vec::new(),
            field_ics: Vec::new(),
            call_ics: Vec::new(),
            unscoped_call_ics: Vec::new(),
            global_call_ics: Vec::new(),
            static_vars: Vec::new(),
            static_members: Vec::new(),
            member_safes: Vec::new(),
            inputs: Vec::new(),
            iter_lists: Vec::new(),
            iter_range_turfs: Vec::new(),
            iter_kvs: Vec::new(),
            try_handlers: Vec::new(),
            list_specs: Vec::new(),
            literal_lists: Vec::new(),
            interps: Vec::new(),
            news: Vec::new(),
            named_calls: Vec::new(),
            assigns: Vec::new(),
            switch_tables: Vec::new(),
            spawn_specs: Vec::new(),
            exprs: Vec::new(),
            expr_map: HashMap::default(),
            spawns: Vec::new(),
        }
    }

    fn alloc_new_slot(&mut self, sym: Sym, decl_ty: Option<NodeIndex>) -> CResult<u16> {
        if self.slot_syms.len() >= u16::MAX as usize {
            return Err(Unsupported("local slot limit"));
        }
        let idx = self.slot_syms.len() as u16;
        self.slot_syms.push(sym);
        self.slot_types.push(decl_ty);
        self.typed_slots.entry((sym, decl_ty)).or_insert(idx);
        *self.sym_slot_counts.entry(sym).or_default() += 1;
        self.any_local_syms.insert(sym);
        Ok(idx)
    }

    fn alloc_param_slot(&mut self, name: &str, decl_ty: Option<NodeIndex>) -> CResult<(u16, Sym)> {
        let sym = self.vm.intern(name);
        if let Some(&idx) = self.typed_slots.get(&(sym, decl_ty)) {
            return Ok((idx, sym));
        }
        let idx = self.alloc_new_slot(sym, decl_ty)?;
        Ok((idx, sym))
    }

    fn alloc_lexical_slot(&mut self, bctx: &BlockCtx, name: &str, decl_ty: Option<NodeIndex>) -> CResult<(u16, Sym)> {
        let sym = self.vm.intern(name);
        if let Some(&existing) = bctx.bound_locals.get(&sym) {
            if self.slot_types[existing as usize] == decl_ty {
                return Ok((existing, sym));
            }
        } else if let Some(&reused) = self.typed_slots.get(&(sym, decl_ty)) {
            return Ok((reused, sym));
        }
        let idx = self.alloc_new_slot(sym, decl_ty)?;
        Ok((idx, sym))
    }

    fn collect_local_names_block(&mut self, block: &'static Block) {
        for s in block.iter() {
            self.collect_local_names_stmt(&s.elem);
        }
    }

    fn collect_local_names_stmt(&mut self, stmt: &'static Statement) {
        match stmt {
            Statement::Var(v) => {
                let sym = self.vm.intern(v.name.as_str());
                self.any_local_syms.insert(sym);
            }
            Statement::Vars(vs) => {
                for v in vs.iter() {
                    let sym = self.vm.intern(v.name.as_str());
                    self.any_local_syms.insert(sym);
                }
            }
            Statement::ForList(fl) => {
                if fl.var_type.is_some() {
                    let sym = self.vm.intern(fl.name.as_str());
                    self.any_local_syms.insert(sym);
                }
                self.collect_local_names_block(&fl.block);
            }
            Statement::ForKeyValue(kv) => {
                let ks = self.vm.intern(kv.key.as_str());
                let vs = self.vm.intern(kv.value.as_str());
                self.any_local_syms.insert(ks);
                self.any_local_syms.insert(vs);
                if kv.var_type.is_some() && kv.value == LOOP_VALUE && kv.key != LOOP_KEY {
                    self.any_local_syms.insert(self.vm.intern(LOOP_KEY));
                }
                self.collect_local_names_block(&kv.block);
            }
            Statement::ForRange(fr) => {
                if fr.var_type.is_some() {
                    let sym = self.vm.intern(fr.name.as_str());
                    self.any_local_syms.insert(sym);
                }
                self.collect_local_names_block(&fr.block);
            }
            Statement::TryCatch { try_block, catch_params, catch_block } => {
                self.collect_local_names_block(try_block);
                if let Some(p) = catch_params.first() {
                    if let Some(name) = p.last() {
                        let sym = self.vm.intern(name.as_str());
                        self.any_local_syms.insert(sym);
                    }
                }
                self.collect_local_names_block(catch_block);
            }
            Statement::If { arms, else_arm } => {
                for (_, b) in arms.iter() {
                    self.collect_local_names_block(b);
                }
                if let Some(b) = else_arm {
                    self.collect_local_names_block(b);
                }
            }
            Statement::While { block, .. }
            | Statement::DoWhile { block, .. }
            | Statement::ForInfinite { block }
            | Statement::Spawn { block, .. }
            | Statement::Label { block, .. }
            | Statement::Block(block) => self.collect_local_names_block(block),
            Statement::ForLoop { init, inc, block, .. } => {
                if let Some(init) = init {
                    self.collect_local_names_stmt(init);
                }
                if let Some(inc) = inc {
                    self.collect_local_names_stmt(inc);
                }
                self.collect_local_names_block(block);
            }
            Statement::Switch { cases, default, .. } => {
                for (_, b) in cases.iter() {
                    self.collect_local_names_block(b);
                }
                if let Some(b) = default {
                    self.collect_local_names_block(b);
                }
            }
            _ => {}
        }
    }

    fn emit_fold_val(&mut self, bctx: &mut BlockCtx, val: FoldVal) {
        match val {
            FoldVal::Null => { bctx.emit(Op::LoadNull); }
            FoldVal::Num(n) => { bctx.emit(Op::LoadNum(n)); }
            FoldVal::Str(s) => {
                let idx = if let Some(&existing) = self.folded_strs.get(&s) {
                    existing
                } else {
                    let idx = self.consts.len() as u32;
                    self.consts.push(ConstVal::Text(crate::text::Text::plain(&s)));
                    self.folded_strs.insert(s, idx);
                    idx
                };
                bctx.emit(Op::LoadConst(idx));
            }
        }
    }

    fn emit_runtime_error(&mut self, bctx: &mut BlockCtx, msg: String) {
        let key = self.consts.len() | 0x8000_0000;
        let idx = self.add_const(9, key, |_| ConstVal::Text(crate::text::Text::plain(&msg)));
        bctx.emit(Op::LoadConst(idx));
        bctx.emit(Op::Crash(true));
    }

    fn resolve_tree_path(&self, path: &[String]) -> Option<NodeIndex> {
        if path.is_empty() {
            return None;
        }
        if path[0] == "list" {
            return self.vm.find_type("/list");
        }
        if path[0] == "alist" {
            return self.vm.find_type("/alist");
        }
        let mut buf = String::with_capacity(path.iter().map(|s| s.len() + 1).sum());
        for seg in path {
            buf.push('/');
            buf.push_str(seg);
        }
        self.vm.find_type(&buf)
    }

    fn resolve_prefab_path(&self, path: &[(PathOp, dm::ast::Ident)]) -> crate::interp::RtResult<NodeIndex> {
        let mut buf = String::with_capacity(path.iter().map(|(_, s)| s.len() + 1).sum());
        for (op, name) in path {
            buf.push(if matches!(op, PathOp::Slash) { '/' } else { '.' });
            buf.push_str(name);
        }
        match self.vm.find_type(&buf) {
            Some(t) => Ok(t),
            None => crate::interp::err(format!("unknown type {buf}")),
        }
    }

    fn add_member_safe(&mut self, base_name: &str, field_ic_or_sym: u32) -> CResult<u16> {
        let base_sym = self.vm.intern(base_name);
        let base_name = intern_static_str(base_name);
        let idx = u16::try_from(self.member_safes.len()).map_err(|_| Unsupported("member_safe limit"))?;
        self.member_safes.push(MemberSafeSpec { base_sym, base_name, field_ic_or_sym });
        Ok(idx)
    }

    fn intern_sym(&mut self, name: &str) -> u32 {
        let sym = self.vm.intern(name);
        if let Some(&idx) = self.sym_map.get(&sym) {
            return idx;
        }
        let idx = self.syms.len() as u32;
        self.syms.push((sym, intern_static_str(name)));
        self.sym_map.insert(sym, idx);
        idx
    }

    fn add_expr(&mut self, e: &'static Expression) -> u32 {
        let ptr = e as *const Expression as usize;
        if let Some(&idx) = self.expr_map.get(&ptr) {
            return idx;
        }
        let idx = self.exprs.len() as u32;
        self.exprs.push(e);
        self.expr_map.insert(ptr, idx);
        idx
    }

    fn add_const(&mut self, tag: u8, key: usize, make: impl FnOnce(&mut Self) -> ConstVal) -> u32 {
        if let Some(&idx) = self.const_map.get(&(tag, key)) {
            return idx;
        }
        let val = make(self);
        let idx = self.consts.len() as u32;
        self.consts.push(val);
        self.const_map.insert((tag, key), idx);
        idx
    }

    fn add_field_ic(&mut self, name: &'static str) -> u32 {
        let sym = self.vm.intern(name);
        let idx = self.field_ics.len() as u32;
        let mut flags = 0u8;
        if sym.0 < 256 {
            flags |= FIELD_IC_LOW_SYM;
        }
        let not_const = !self.vm.is_const_member_sym(sym);
        if not_const {
            flags |= FIELD_IC_NOT_CONST;
        }
        if !self.vm.static_member_names.contains(&sym) {
            if !crate::vm_exec::is_special_read_field_sym(sym) {
                flags |= FIELD_IC_PLAIN_READ;
            }
            if crate::vm_exec::is_plain_writable_field_sym(sym) && sym != self.vm.sym_anchored {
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
        self.field_ics.push(FieldIC::new(sym, flags));
        idx
    }

    /// True iff bare identifier `name` (`sym`) is statically proven to resolve to a plain
    /// writable instance variable on `self.src` (declared on `owner_ty` or an ancestor,
    /// not shadowed by any local/param/proc-static/global/type-static/special name,
    /// not declared `var/const` on `owner_ty`'s chain, and `src` is never reassigned).
    fn is_provably_self_plain_writable_ident(&self, bctx: &BlockCtx, sym: Sym, name: &str) -> bool {
        let root = self.vm.tree.root().index();
        if self.owner_ty == root
            || self.proc_assigns_src
            || bctx.ambiguous.contains(&sym)
            || bctx.bound_locals.contains_key(&sym)
            || bctx.bound_statics.contains_key(&sym)
            || self.any_local_syms.contains(&sym)
            || self.vm.global_decl_names.contains(&sym)
            || self.vm.static_member_names.contains(&sym)
            || matches!(
                sym,
                sym::DOT
                    | sym::SRC
                    | sym::USR
                    | sym::ARGS
                    | sym::WORLD
                    | sym::GLOBAL
                    | sym::CALLEE
                    | sym::CALLER
                    | sym::VARS
            )
            || !crate::vm_exec::is_plain_writable_field_sym(sym)
            || sym == self.vm.sym_anchored
        {
            return false;
        }
        let mut cur = Some(self.owner_ty);
        let mut declared = false;
        while let Some(t) = cur.filter(|t| *t != root) {
            if !self.vm.hot_var_types.is_empty() && self.vm.hot_var_types.contains(&t) {
                if let Some(h) = self.vm.hot_var_decls.get(&(t, sym)) {
                    match h {
                        crate::interp::HotVarEntry::Defined {
                            decl_flags,
                            is_static,
                            ..
                        } => {
                            if *is_static {
                                return false;
                            }
                            declared = true;
                            if let Some(flags) = decl_flags {
                                if flags.is_const() || flags.is_static() {
                                    return false;
                                }
                                break;
                            }
                            cur = self.vm.parent_type_of(t);
                            continue;
                        }
                        crate::interp::HotVarEntry::Removed => {
                            cur = self.vm.parent_type_of(t);
                            continue;
                        }
                    }
                }
            }
            if let Some(var) = self.vm.ty(t).vars.get(name) {
                declared = true;
                if let Some(decl) = &var.declaration {
                    if decl.var_type.flags.is_const() || decl.var_type.flags.is_static() {
                        return false;
                    }
                    break;
                }
            }
            cur = self.vm.parent_type_of(t);
        }
        declared
    }

    /// True iff an unscoped call `name(...)` inside `self.owner_ty` is statically guaranteed
    /// to resolve to global `/proc/name` (or global native) and can never hit a member proc.
    fn can_devirtualize_unscoped_to_global(&self, name: &str, sym: Sym) -> bool {
        let root = self.vm.tree.root().index();
        // Fast path: no non-root type anywhere defines `sym` as a member proc or builtin method.
        if !self.vm.member_proc_names.contains(&sym) && !self.vm.builtin_method_names.contains(&sym) {
            return true;
        }
        // If another type defines member proc `sym`, we can only devirtualize inside a
        // non-root owner type whose `src` is never reassigned, and only when neither
        // `owner_ty`, its ancestors, nor any of its subtypes define `name`.
        if self.owner_ty == root || self.proc_assigns_src {
            return false;
        }
        if !self.vm.root_user_procs.contains_key(&sym) {
            return false;
        }
        if self.vm.find_proc_sym(self.owner_ty, sym).is_some() {
            return false;
        }
        let range = &self.vm.caches.subtree_ranges[self.owner_ty.index()];
        if range.end.saturating_sub(range.start) > 1024 {
            return false;
        }
        let mut stack: Vec<NodeIndex> = self.vm.caches.children[self.owner_ty.index()].clone();
        while let Some(sub) = stack.pop() {
            if self.vm.active_proc_chain_len(sub, name) > 0 {
                return false;
            }
            stack.extend(self.vm.caches.children[sub.index()].iter().copied());
        }
        for &rem in &self.vm.removed_types {
            if self.vm.is_subtype(rem, self.owner_ty)
                && self.vm.active_proc_chain_len(rem, name) > 0
            {
                return false;
            }
        }
        true
    }

    /// True iff evaluating `cond` (whose bytecode is `ops`) can neither push expression roots
    /// nor invoke DM code nor queue GC candidates, so `StmtEnd` after `JumpIfFalse` is a no-op.
    fn cond_is_root_and_gc_free(&self, bctx: &BlockCtx, cond: &Expression, ops: &[Op]) -> bool {
        let numeric_expr = is_provably_numeric_expr(bctx, self.vm, cond);
        ops.iter().all(|&op| match op {
            Op::LoadNull
            | Op::LoadNum(_)
            | Op::LoadConst(_)
            | Op::LoadSlot(_)
            | Op::LoadSrc
            | Op::LoadUsr
            | Op::LoadWorld
            | Op::LoadGlobalObj
            | Op::LoadDot
            | Op::LoadInstanceVar(_)
            | Op::Eq
            | Op::NotEq
            | Op::Not
            | Op::Jump(_)
            | Op::JumpIfFalse(_)
            | Op::JumpIfFalseKeep(_)
            | Op::JumpIfTrueKeep(_)
            | Op::JumpIfNullKeep(_) => true,
            Op::GetField(ic) | Op::LoadSelfField(ic) | Op::LoadSlotField(_, ic) => {
                (self.field_ics[ic as usize].flags & FIELD_IC_PLAIN_READ) != 0
            }
            Op::Add
            | Op::Sub
            | Op::Mul
            | Op::Div
            | Op::Mod
            | Op::FloatMod
            | Op::BitAnd
            | Op::BitOr
            | Op::BitXor
            | Op::LShift
            | Op::RShift
            | Op::Less
            | Op::Greater
            | Op::LessEq
            | Op::GreaterEq
            | Op::LessOrGreater
            | Op::Neg
            | Op::BitNot
            | Op::KeepExprRoot => numeric_expr,
            _ => false,
        })
    }

    fn add_call_ic(&mut self, name: &str) -> u32 {
        let sym = self.vm.intern(name);
        let idx = self.call_ics.len() as u32;
        self.call_ics.push(CallIC::new(sym, intern_static_str(name)));
        idx
    }

    fn add_unscoped_call_ic(&mut self, name: &str) -> u32 {
        let sym = self.vm.intern(name);
        let idx = self.unscoped_call_ics.len() as u32;
        self.unscoped_call_ics.push(UnscopedCallIC::new(sym, intern_static_str(name)));
        idx
    }

    fn add_global_call_ic(&mut self, name: &str) -> u32 {
        let sym = self.vm.intern(name);
        let idx = self.global_call_ics.len() as u32;
        self.global_call_ics.push(GlobalCallIC::new(sym, intern_static_str(name)));
        idx
    }

    fn add_template(&mut self, lead: &Ident2, parts: &'static [(Option<Expression>, Box<str>)]) -> Rc<Template> {
        if crate::compiled_cache::ast_pruning_enabled() {
            return Rc::new(Template::new(lead, parts.iter().map(|(_, tail)| tail.as_ref())));
        }
        let k = parts.as_ptr() as usize ^ (lead.as_str().as_ptr() as usize).rotate_left(17);
        if let Some(t) = self.vm.tpl_cache.get(&k) {
            return t.clone();
        }
        let t = Rc::new(Template::new(lead, parts.iter().map(|(_, tail)| tail.as_ref())));
        self.vm.tpl_cache.insert(k, t.clone());
        t
    }

    fn global_before_subtype_field(&self, sym: Sym) -> bool {
        let root = self.vm.tree.root().index();
        if !self.vm.global_decl_names.contains(&sym) {
            return false;
        }
        if self.owner_ty == root {
            return true;
        }
        let name_str = self.vm.sym_str(sym);
        let mut cur = Some(self.owner_ty);
        while let Some(t) = cur.filter(|t| *t != root) {
            if !self.vm.hot_var_types.is_empty() && self.vm.hot_var_types.contains(&t) {
                if let Some(h) = self.vm.hot_var_decls.get(&(t, sym)) {
                    match h {
                        crate::interp::HotVarEntry::Defined { .. } => return false,
                        crate::interp::HotVarEntry::Removed => {
                            cur = self.vm.parent_type_of(t);
                            continue;
                        }
                    }
                }
            }
            if self.vm.ty(t).vars.contains_key(name_str) {
                return false;
            }
            cur = self.vm.parent_type_of(t);
        }
        true
    }

    fn compile_block_body(&mut self, bctx: &mut BlockCtx, block: &'static Block) -> CResult<()> {
        let has_goto = block.iter().any(|s| contains_goto_or_label(&s.elem));
        let label_count_before = bctx.labels.len();
        for s in block.iter() {
            if let Statement::Label { name, .. } = &s.elem {
                bctx.labels.push(LabelTarget {
                    name: name.as_str(),
                    start_pc: usize::MAX,
                    iter_depth: bctx.iter_depth,
                    range_depth: bctx.range_depth,
                    switch_depth: bctx.switch_depth,
                    try_depth: bctx.try_depth,
                });
            }
        }
        for s in block.iter() {
            self.emit_stmt(bctx, s, has_goto)?;
        }
        for p in std::mem::take(&mut bctx.patches) {
            match p {
                (pc, PatchKind::LabelStart(lname)) => {
                    if let Some(lbl) = bctx.labels[label_count_before..].iter().rfind(|l| l.name == lname) {
                        debug_assert_ne!(lbl.start_pc, usize::MAX);
                        bctx.patch_jump(pc, lbl.start_pc);
                    } else {
                        bctx.patches.push(p);
                    }
                }
                other => bctx.patches.push(other),
            }
        }
        bctx.labels.truncate(label_count_before);
        Ok(())
    }

    fn emit_stmt(&mut self, bctx: &mut BlockCtx, s: &'static Spanned<Statement>, has_goto: bool) -> CResult<()> {
        self.emit_stmt_inner(bctx, &s.elem, s.location, has_goto)
    }

    fn emit_stmt_inner(&mut self, bctx: &mut BlockCtx, stmt: &'static Statement, loc: Location, has_goto: bool) -> CResult<()> {
        self.emit_stmt_labeled(bctx, stmt, loc, has_goto, Vec::new())
    }

    fn emit_stmt_labeled(
        &mut self,
        bctx: &mut BlockCtx,
        stmt: &'static Statement,
        loc: Location,
        has_goto: bool,
        loop_labels: Vec<&'static str>,
    ) -> CResult<()> {
        let loc_idx = bctx.locs.len() as u32;
        bctx.locs.push(loc);
        bctx.emit(Op::Stmt(loc_idx));

        match stmt {
            Statement::Setting { .. } => {}
            Statement::Expr(e) => {
                self.emit_expr_discard(bctx, e)?;
                bctx.emit(Op::StmtEnd);
            }
            Statement::Return(None) => {
                bctx.emit(Op::RetVoid);
            }
            Statement::Return(Some(e)) => {
                self.emit_expr(bctx, e)?;
                bctx.emit(Op::Ret);
            }
            Statement::Throw(e) => {
                self.emit_expr(bctx, e)?;
                bctx.emit(Op::Throw);
            }
            Statement::Del(e) => {
                let mut target: &'static Expression = e;
                while let Some(Term::Expr(inner)) = target.as_term() {
                    target = inner;
                }
                if matches!(target.as_term(), Some(Term::Null)) {
                    self.emit_runtime_error(bctx, "writing to read-only variable".to_owned());
                } else if matches!(target.as_term(), Some(Term::Ident(name)) if name == "src") {
                    self.emit_expr(bctx, target)?;
                    bctx.emit(Op::DelSrc);
                } else if let Expression::Base { term, follow } = target {
                    if follow.is_empty() {
                        match &term.elem {
                            Term::Ident(name)
                                if !matches!(name.as_str(), "world" | "global")
                                    && (!matches!(name.as_str(), "callee" | "caller" | "vars")
                                        || bctx.bound_locals.contains_key(&self.vm.intern(name.as_str()))
                                        || bctx.bound_statics.contains_key(&self.vm.intern(name.as_str()))
                                        || bctx.ambiguous.contains(&self.vm.intern(name.as_str()))) =>
                            {
                                let sym = self.vm.intern(name.as_str());
                                let skip_global_const = !bctx.ambiguous.contains(&sym)
                                    && !bctx.bound_statics.contains_key(&sym)
                                    && !bctx.bound_locals.contains_key(&sym)
                                    && !matches!(sym, sym::DOT | sym::USR)
                                    && self.global_before_subtype_field(sym)
                                    && self.vm.is_global_const_sym(sym);
                                if skip_global_const {
                                    self.emit_expr(bctx, target)?;
                                    bctx.emit(Op::Del);
                                } else {
                                    self.emit_expr(bctx, target)?;
                                    bctx.emit(Op::KeepExprRoot);
                                    bctx.emit(Op::LoadNull);
                                    if !bctx.ambiguous.contains(&sym) {
                                        if let Some(&key) = bctx.bound_statics.get(&sym) {
                                            let kidx = key_idx_or_push(&mut self.static_vars, sym, key);
                                            bctx.emit(Op::StoreProcStatic(kidx));
                                        } else if let Some(&slot) = bctx.bound_locals.get(&sym) {
                                            bctx.emit(Op::StoreSlot(slot));
                                        } else {
                                            match sym {
                                                sym::DOT => { bctx.emit(Op::StoreDotPop); }
                                                sym::USR => { bctx.emit(Op::StoreUsrPop); }
                                                sym if self.global_before_subtype_field(sym) => {
                                                    let si = self.intern_sym(name.as_str());
                                                    bctx.emit(Op::StoreGlobal(si));
                                                }
                                                _ => {
                                                    let si = self.intern_sym(name.as_str());
                                                    bctx.emit(Op::PlaceIdent(si));
                                                    bctx.emit(Op::WritePlace);
                                                    bctx.emit(Op::Pop);
                                                }
                                            }
                                        }
                                    } else {
                                        let si = self.intern_sym(name.as_str());
                                        bctx.emit(Op::PlaceIdent(si));
                                        bctx.emit(Op::WritePlace);
                                        bctx.emit(Op::Pop);
                                    }
                                    bctx.emit(Op::Del);
                                }
                            }
                            Term::GlobalIdent(name) => {
                                let sym = self.vm.intern(name.as_str());
                                self.emit_expr(bctx, target)?;
                                if !self.vm.is_global_const_sym(sym) {
                                    let si = self.intern_sym(name.as_str());
                                    bctx.emit(Op::KeepExprRoot);
                                    bctx.emit(Op::LoadNull);
                                    bctx.emit(Op::StoreGlobal(si));
                                }
                                bctx.emit(Op::Del);
                            }
                            _ => {
                                self.emit_expr(bctx, target)?;
                                bctx.emit(Op::Del);
                            }
                        }
                    } else if Vm::is_del_clearable_follow(&follow.last().unwrap().elem) {
                        self.emit_expr(bctx, target)?;
                        bctx.emit(Op::KeepExprRoot);
                        bctx.emit(Op::LoadNull);
                        let null_jumps = self.emit_place(bctx, &term.elem, follow, None)?;
                        bctx.emit(Op::WritePlace);
                        bctx.emit(Op::Pop);
                        bctx.emit(Op::Del);
                        if !null_jumps.is_empty() {
                            let j_done = bctx.emit(Op::Jump(0));
                            let nulled_pc = bctx.code.len();
                            for j in null_jumps {
                                bctx.patch_jump(j, nulled_pc);
                            }
                            bctx.emit(Op::Pop);
                            bctx.emit(Op::Pop);
                            bctx.emit(Op::Pop);
                            bctx.patch_jump(j_done, bctx.code.len());
                        }
                    } else {
                        self.emit_expr(bctx, target)?;
                        bctx.emit(Op::Del);
                    }
                } else {
                    self.emit_expr(bctx, target)?;
                    bctx.emit(Op::Del);
                }
                bctx.emit(Op::StmtEnd);
            }
            Statement::Crash(None) => {
                bctx.emit(Op::Crash(false));
            }
            Statement::Crash(Some(e)) => {
                self.emit_expr(bctx, e)?;
                bctx.emit(Op::Crash(true));
            }
            Statement::Var(v) => {
                self.emit_var(bctx, v, has_goto)?;
                bctx.emit(Op::StmtEnd);
            }
            Statement::Vars(vs) => {
                for v in vs.iter() {
                    self.emit_var(bctx, v, has_goto)?;
                }
                bctx.emit(Op::StmtEnd);
            }
            Statement::If { arms, else_arm } => {
                let mut exit_jumps = Vec::with_capacity(arms.len());
                let saved = bctx.bound_locals.clone();
                let saved_statics = bctx.bound_statics.clone();
                let saved_types = bctx.lexical_types.clone();
                let mut always_taken = false;
                let has_else = else_arm.is_some();
                let mut last_arm_needs_false_stmt_end = false;
                for (arm_i, (cond, block)) in arms.iter().enumerate() {
                    bctx.bound_locals = saved.clone();
                    bctx.bound_statics = saved_statics.clone();
                    bctx.lexical_types = saved_types.clone();
                    if let Some(cv) = try_fold_const(&cond.elem) {
                        if !cv.truthy() {
                            if !block.iter().any(|s| contains_goto_or_label(&s.elem)) {
                                continue;
                            }
                        } else {
                            let rest_has_label = arms[arm_i + 1..]
                                .iter()
                                .any(|(_, b)| b.iter().any(|s| contains_goto_or_label(&s.elem)))
                                || else_arm.as_ref().is_some_and(|b| b.iter().any(|s| contains_goto_or_label(&s.elem)));
                            if !rest_has_label {
                                bctx.emit(Op::StmtEnd);
                                self.compile_block_body(bctx, block)?;
                                always_taken = true;
                                break;
                            }
                        }
                    }
                    if arm_i > 0 {
                        let cond_loc_idx = bctx.locs.len() as u32;
                        bctx.locs.push(cond.location);
                        bctx.emit(Op::Stmt(cond_loc_idx));
                    }
                    let cond_start = bctx.code.len();
                    self.emit_expr(bctx, &cond.elem)?;
                    let jf = bctx.emit(Op::JumpIfFalse(0));
                    let cond_gc_free = self.cond_is_root_and_gc_free(bctx, &cond.elem, &bctx.code[cond_start..jf]);
                    if !cond_gc_free {
                        bctx.emit(Op::StmtEnd);
                    }
                    self.compile_block_body(bctx, block)?;
                    if !has_else && arm_i + 1 == arms.len() {
                        let next_pc = bctx.code.len();
                        bctx.patch_jump(jf, next_pc);
                        last_arm_needs_false_stmt_end = !cond_gc_free;
                    } else {
                        let jend = bctx.emit(Op::Jump(0));
                        exit_jumps.push(jend);
                        let next_pc = bctx.code.len();
                        bctx.patch_jump(jf, next_pc);
                        if !cond_gc_free {
                            bctx.emit(Op::StmtEnd);
                        }
                    }
                }
                bctx.bound_locals = saved.clone();
                bctx.bound_statics = saved_statics.clone();
                bctx.lexical_types = saved_types.clone();
                if !always_taken {
                    if let Some(block) = else_arm {
                        self.compile_block_body(bctx, block)?;
                    }
                }
                let end_pc = bctx.code.len();
                for j in exit_jumps {
                    bctx.patch_jump(j, end_pc);
                }
                if last_arm_needs_false_stmt_end {
                    bctx.emit(Op::StmtEnd);
                }
                bctx.bound_locals = saved;
                bctx.bound_statics = saved_statics;
                bctx.lexical_types = saved_types;
            }
            Statement::While { condition, block } => {
                if let Some(cv) = try_fold_const(condition) {
                    if !cv.truthy() && !block.iter().any(|s| contains_goto_or_label(&s.elem)) {
                        bctx.emit(Op::StmtEnd);
                        return Ok(());
                    }
                    if cv.truthy() {
                        let loop_idx = bctx.loops.len();
                        let top_pc = bctx.code.len();
                        bctx.emit(Op::StmtEnd);
                        bctx.loops.push(LoopScope {
                            labels: loop_labels,
                            is_label_block: false,
                            iter_depth: bctx.iter_depth,
                            range_depth: bctx.range_depth,
                            switch_depth: bctx.switch_depth,
                            try_depth: bctx.try_depth,
                        });
                        let saved = bctx.bound_locals.clone();
                        let saved_statics = bctx.bound_statics.clone();
                        let saved_types = bctx.lexical_types.clone();
                        self.compile_block_body(bctx, block)?;
                        bctx.bound_locals = saved;
                        bctx.bound_statics = saved_statics;
                        bctx.lexical_types = saved_types;
                        bctx.emit(Op::Jump(top_pc as u32));
                        let break_pc = bctx.code.len();
                        self.patch_loop(bctx, loop_idx, break_pc, top_pc);
                        bctx.loops.pop();
                        bctx.emit(Op::StmtEnd);
                        return Ok(());
                    }
                }
                let loop_idx = bctx.loops.len();
                let top_pc = bctx.code.len();
                self.emit_expr(bctx, condition)?;
                let jf = bctx.emit(Op::JumpIfFalse(0));
                bctx.emit(Op::StmtEnd);
                bctx.loops.push(LoopScope {
                    labels: loop_labels,
                    is_label_block: false,
                    iter_depth: bctx.iter_depth,
                    range_depth: bctx.range_depth,
                    switch_depth: bctx.switch_depth,
                    try_depth: bctx.try_depth,
                });
                let saved = bctx.bound_locals.clone();
                let saved_statics = bctx.bound_statics.clone();
                let saved_types = bctx.lexical_types.clone();
                self.compile_block_body(bctx, block)?;
                bctx.bound_locals = saved;
                bctx.bound_statics = saved_statics;
                bctx.lexical_types = saved_types;
                bctx.emit(Op::Jump(top_pc as u32));
                let break_pc = bctx.code.len();
                bctx.patch_jump(jf, break_pc);
                self.patch_loop(bctx, loop_idx, break_pc, top_pc);
                bctx.loops.pop();
                bctx.emit(Op::StmtEnd);
            }
            Statement::DoWhile { block, condition } => {
                let loop_idx = bctx.loops.len();
                let body_pc = bctx.code.len();
                bctx.loops.push(LoopScope {
                    labels: loop_labels,
                    is_label_block: false,
                    iter_depth: bctx.iter_depth,
                    range_depth: bctx.range_depth,
                    switch_depth: bctx.switch_depth,
                    try_depth: bctx.try_depth,
                });
                let saved = bctx.bound_locals.clone();
                let saved_statics = bctx.bound_statics.clone();
                let saved_types = bctx.lexical_types.clone();
                self.compile_block_body(bctx, block)?;
                bctx.bound_locals = saved;
                bctx.bound_statics = saved_statics;
                bctx.lexical_types = saved_types;
                let cont_pc = bctx.code.len();
                self.emit_expr(bctx, &condition.elem)?;
                let jf = bctx.emit(Op::JumpIfFalse(0));
                bctx.emit(Op::StmtEnd);
                bctx.emit(Op::Jump(body_pc as u32));
                let break_pc = bctx.code.len();
                bctx.patch_jump(jf, break_pc);
                self.patch_loop(bctx, loop_idx, break_pc, cont_pc);
                bctx.loops.pop();
                bctx.emit(Op::StmtEnd);
            }
            Statement::ForInfinite { block } => {
                let loop_idx = bctx.loops.len();
                let top_pc = bctx.code.len();
                bctx.loops.push(LoopScope {
                    labels: loop_labels,
                    is_label_block: false,
                    iter_depth: bctx.iter_depth,
                    range_depth: bctx.range_depth,
                    switch_depth: bctx.switch_depth,
                    try_depth: bctx.try_depth,
                });
                let saved = bctx.bound_locals.clone();
                let saved_statics = bctx.bound_statics.clone();
                let saved_types = bctx.lexical_types.clone();
                self.compile_block_body(bctx, block)?;
                bctx.bound_locals = saved;
                bctx.bound_statics = saved_statics;
                bctx.lexical_types = saved_types;
                bctx.emit(Op::Jump(top_pc as u32));
                let break_pc = bctx.code.len();
                self.patch_loop(bctx, loop_idx, break_pc, top_pc);
                bctx.loops.pop();
            }
            Statement::ForLoop { init, test, inc, block } => {
                let saved = bctx.bound_locals.clone();
                let saved_statics = bctx.bound_statics.clone();
                let saved_types = bctx.lexical_types.clone();
                let loop_idx = bctx.loops.len();
                bctx.loops.push(LoopScope {
                    labels: loop_labels,
                    is_label_block: false,
                    iter_depth: bctx.iter_depth,
                    range_depth: bctx.range_depth,
                    switch_depth: bctx.switch_depth,
                    try_depth: bctx.try_depth,
                });
                if let Some(init) = init {
                    match &**init {
                        Statement::Var(v) => {
                            self.emit_var_inner(bctx, v, has_goto, true)?;
                            bctx.emit(Op::StmtEnd);
                        }
                        Statement::Vars(vs) => {
                            for v in vs {
                                self.emit_var_inner(bctx, v, has_goto, true)?;
                            }
                            bctx.emit(Op::StmtEnd);
                        }
                        _ => self.compile_sub_stmt(bctx, init, has_goto, loc)?,
                    }
                }
                let test_pc = bctx.code.len();
                let jf = if let Some(t) = test {
                    if let Some(cv) = try_fold_const(t) {
                        if cv.truthy() {
                            None
                        } else {
                            Some(bctx.emit(Op::Jump(0)))
                        }
                    } else {
                        self.emit_expr(bctx, t)?;
                        Some(bctx.emit(Op::JumpIfFalse(0)))
                    }
                } else {
                    None
                };
                bctx.emit(Op::StmtEnd);
                self.compile_block_body(bctx, block)?;
                let cont_pc = bctx.code.len();
                if let Some(inc) = inc {
                    self.compile_sub_stmt(bctx, inc, has_goto, loc)?;
                }
                bctx.emit(Op::Jump(test_pc as u32));
                let break_pc = bctx.code.len();
                if let Some(jf) = jf {
                    bctx.patch_jump(jf, break_pc);
                }
                self.patch_loop(bctx, loop_idx, break_pc, cont_pc);
                bctx.loops.pop();
                bctx.bound_locals = saved;
                bctx.bound_statics = saved_statics;
                bctx.lexical_types = saved_types;
            }
            Statement::ForList(fl) => {
                let saved = bctx.bound_locals.clone();
                let saved_statics = bctx.bound_statics.clone();
                let saved_types = bctx.lexical_types.clone();
                let sym = self.vm.intern(fl.name.as_str());
                let decl_ty = fl.var_type.as_ref().and_then(|vt| self.resolve_tree_path(&vt.type_path));
                let input_type = fl.input_type.filter(|t| !t.is_empty() && !t.contains(InputType::ANYTHING));
                let anything = fl.input_type.is_some_and(|t| t.contains(InputType::ANYTHING));
                let filter_ty = if anything || input_type.is_some() {
                    None
                } else if fl.name == LOOP_VALUE {
                    self.reset_decl_ty(bctx, &fl.reset)
                } else if fl.var_type.is_some() {
                    decl_ty
                } else {
                    self.try_ident_decl_ty(bctx, fl.name.as_str())
                };
                let slot = if fl.var_type.is_some() {
                    Some(self.alloc_lexical_slot(bctx, fl.name.as_str(), decl_ty)?.0)
                } else {
                    None
                };
                let datum_plan = if fl.in_list.is_none() {
                    self.vm.datum_loop_plan(filter_ty, input_type)
                } else {
                    crate::interp::DatumLoop::World
                };
                let spatial_turf_fast = if let (Some(e), Some(fty)) = (&fl.in_list, filter_ty) {
                    let is_turf = self.vm.ty_turf.is_some_and(|tt| fty == tt || self.vm.is_subtype(fty, tt));
                    if is_turf {
                        if let Expression::Base { term, follow } = e {
                            if follow.is_empty() {
                                match &term.elem {
                                    Term::Call(name, args)
                                        if matches!(name.as_str(), "range" | "orange" | "view" | "oview")
                                            && args.len() <= 2
                                            && is_pure_pos_args(args) =>
                                    {
                                        let rsym = self.vm.intern(name.as_str());
                                        let root_idx = self.vm.tree.root().index();
                                        (!self.vm.user_proc_names.contains(&rsym)
                                            && !(self.owner_ty != root_idx && self.vm.builtin_method_names.contains(&rsym)))
                                            .then_some((
                                                fty,
                                                matches!(name.as_str(), "view" | "oview"),
                                                name.starts_with('o'),
                                                args.as_ref(),
                                            ))
                                    }
                                    Term::GlobalCall(name, args)
                                        if matches!(name.as_str(), "range" | "orange" | "view" | "oview")
                                            && args.len() <= 2
                                            && is_pure_pos_args(args) =>
                                    {
                                        let rsym = self.vm.intern(name.as_str());
                                        (!self.vm.root_user_procs.contains_key(&rsym)).then_some((
                                            fty,
                                            matches!(name.as_str(), "view" | "oview"),
                                            name.starts_with('o'),
                                            args.as_ref(),
                                        ))
                                    }
                                    _ => None,
                                }
                            } else { None }
                        } else { None }
                    } else { None }
                } else { None };

                if let Some((fty, is_view, exclude_center, args)) = spatial_turf_fast {
                    for (i, a) in args.iter().enumerate() {
                        self.emit_expr(bctx, a)?;
                        if i + 1 < args.len() {
                            bctx.emit(Op::KeepExprRoot);
                        }
                    }
                    let spec_idx = self.iter_range_turfs.len() as u32;
                    self.iter_range_turfs.push(IterRangeTurfsSpec {
                        filter_ty: fty,
                        exclude_center,
                        arg_count: args.len() as u8,
                    });
                    bctx.emit(if is_view {
                        Op::IterStartViewTurfs(spec_idx)
                    } else {
                        Op::IterStartRangeTurfs(spec_idx)
                    });
                } else {
                    let has_in_list = if let Some(e) = &fl.in_list {
                        self.emit_expr(bctx, e)?;
                        true
                    } else if matches!(datum_plan, crate::interp::DatumLoop::Scan(_)) {
                        if let Some(slot) = slot {
                            bctx.emit(Op::LoadNum(slot as f32));
                        } else {
                            bctx.emit(Op::LoadWorld);
                        }
                        false
                    } else {
                        bctx.emit(Op::LoadWorld);
                        false
                    };
                    let spec_idx = self.iter_lists.len() as u32;
                    self.iter_lists.push(IterListSpec {
                        has_in_list,
                        filter_ty,
                        input_type,
                    });
                    bctx.emit(Op::IterStart(spec_idx));
                }
                enum LoopVarTarget {
                    InitSlot(u16),
                    StoreSlot(u16),
                    StoreIdent(u32),
                }
                let target = if let Some(slot) = slot {
                    LoopVarTarget::InitSlot(slot)
                } else if let Some(&existing) = bctx.bound_locals.get(&sym).filter(|_| !bctx.ambiguous.contains(&sym) && !bctx.bound_statics.contains_key(&sym)) {
                    LoopVarTarget::StoreSlot(existing)
                } else {
                    LoopVarTarget::StoreIdent(self.intern_sym(fl.name.as_str()))
                };
                bctx.iter_depth += 1;
                let loop_idx = bctx.loops.len();
                let next_pc = bctx.code.len();
                let j_done = bctx.emit(Op::IterNext(0));
                match target {
                    LoopVarTarget::InitSlot(slot) => {
                        bctx.emit(Op::InitSlot(slot));
                        if has_goto {
                            bctx.ambiguous.insert(sym);
                        } else {
                            bctx.bound_locals.insert(sym, slot);
                        }
                        if fl.name != LOOP_VALUE {
                            bctx.lexical_types.insert(sym, decl_ty);
                        }
                    }
                    LoopVarTarget::StoreSlot(existing) => {
                        bctx.emit(Op::StoreSlot(existing));
                    }
                    LoopVarTarget::StoreIdent(si) => {
                        bctx.emit(Op::StoreIdent(si));
                    }
                }
                bctx.emit(Op::StmtEnd);
                bctx.loops.push(LoopScope {
                    labels: loop_labels,
                    is_label_block: false,
                    iter_depth: bctx.iter_depth,
                    range_depth: bctx.range_depth,
                    switch_depth: bctx.switch_depth,
                    try_depth: bctx.try_depth,
                });
                self.compile_block_body(bctx, &fl.block)?;
                bctx.emit(Op::Jump(next_pc as u32));
                let exhausted_pc = bctx.code.len();
                bctx.patch_jump(j_done, exhausted_pc);
                // BYOND clears pre-existing loop variables to null on normal
                // exhaustion (including empty/null/non-container/filtered sources),
                // while preserving the active value on early break/goto.
                // Loop-declared datum slots (`LoopVarTarget::InitSlot`) are cleared
                // and undeclared directly by `IterNext` on normal exhaustion so they
                // never shadow outer `src.X` or globals in `has_goto` procs.
                match target {
                    LoopVarTarget::InitSlot(_) => {}
                    LoopVarTarget::StoreSlot(existing) => {
                        bctx.emit(Op::LoadNull);
                        bctx.emit(Op::StoreSlot(existing));
                        bctx.emit(Op::StmtEnd);
                    }
                    LoopVarTarget::StoreIdent(si) => {
                        bctx.emit(Op::LoadNull);
                        bctx.emit(Op::StoreIdent(si));
                        bctx.emit(Op::StmtEnd);
                    }
                }
                self.emit_loop_reset(bctx, &fl.reset)?;
                let exit_pc = bctx.code.len();
                self.patch_loop(bctx, loop_idx, exit_pc, next_pc);
                bctx.loops.pop();
                bctx.iter_depth -= 1;
                bctx.emit(Op::IterPop(1));
                bctx.bound_locals = saved;
                bctx.bound_statics = saved_statics;
                bctx.lexical_types = saved_types;
            }
            Statement::ForKeyValue(kv) => {
                let saved = bctx.bound_locals.clone();
                let saved_statics = bctx.bound_statics.clone();
                let saved_types = bctx.lexical_types.clone();
                let Some(e) = &kv.in_list else {
                    self.emit_runtime_error(bctx, "for(k, v) needs a list".to_owned());
                    return Ok(());
                };
                self.emit_expr(bctx, e)?;
                let deferred_key = kv.var_type.is_some() && kv.value == LOOP_VALUE && kv.key != LOOP_KEY;
                let decl_ty = if kv.key == LOOP_KEY {
                    self.reset_decl_ty(bctx, &kv.reset)
                } else if let Some(vt) = &kv.var_type {
                    self.resolve_tree_path(&vt.type_path)
                } else {
                    self.try_ident_decl_ty(bctx, kv.key.as_str())
                };
                enum KvVarTarget {
                    InitSlot(u16, Sym),
                    StoreSlot(u16),
                    StoreIdent(u32),
                }
                let deferred_key_slot = if deferred_key {
                    Some(self.alloc_lexical_slot(bctx, kv.key.as_str(), decl_ty)?)
                } else {
                    None
                };
                let key_target = if deferred_key {
                    let (slot, sym) = self.alloc_lexical_slot(bctx, LOOP_KEY, None)?;
                    KvVarTarget::InitSlot(slot, sym)
                } else if kv.var_type.is_some() {
                    let (slot, sym) = self.alloc_lexical_slot(bctx, kv.key.as_str(), decl_ty)?;
                    KvVarTarget::InitSlot(slot, sym)
                } else {
                    let sym = self.vm.intern(kv.key.as_str());
                    if let Some(&existing) = bctx.bound_locals.get(&sym).filter(|_| !bctx.ambiguous.contains(&sym) && !bctx.bound_statics.contains_key(&sym)) {
                        KvVarTarget::StoreSlot(existing)
                    } else {
                        KvVarTarget::StoreIdent(self.intern_sym(kv.key.as_str()))
                    }
                };
                let val_target = if kv.var_type.is_some() {
                    if !deferred_key && kv.value == kv.key {
                        match key_target {
                            KvVarTarget::InitSlot(slot, sym) => KvVarTarget::InitSlot(slot, sym),
                            _ => unreachable!(),
                        }
                    } else {
                        let (slot, sym) = self.alloc_lexical_slot(bctx, kv.value.as_str(), None)?;
                        KvVarTarget::InitSlot(slot, sym)
                    }
                } else {
                    let sym = self.vm.intern(kv.value.as_str());
                    if let Some(&existing) = bctx.bound_locals.get(&sym).filter(|_| !bctx.ambiguous.contains(&sym) && !bctx.bound_statics.contains_key(&sym)) {
                        KvVarTarget::StoreSlot(existing)
                    } else {
                        KvVarTarget::StoreIdent(self.intern_sym(kv.value.as_str()))
                    }
                };
                let spec_idx = self.iter_kvs.len() as u32;
                self.iter_kvs.push(IterKvSpec { decl_ty });
                bctx.emit(Op::IterStartKv(spec_idx));
                bctx.iter_depth += 1;
                if let Some((key_slot, key_sym)) = deferred_key_slot {
                    bctx.emit(Op::LoadNull);
                    bctx.emit(Op::InitSlot(key_slot));
                    if has_goto {
                        bctx.ambiguous.insert(key_sym);
                    } else {
                        bctx.bound_locals.insert(key_sym, key_slot);
                    }
                    bctx.lexical_types.insert(key_sym, decl_ty);
                }
                let loop_idx = bctx.loops.len();
                let next_pc = bctx.code.len();
                let j_done = bctx.emit(Op::IterNext(0));
                match val_target {
                    KvVarTarget::InitSlot(slot, _) => { bctx.emit(Op::InitSlot(slot)); }
                    KvVarTarget::StoreSlot(existing) => { bctx.emit(Op::StoreSlot(existing)); }
                    KvVarTarget::StoreIdent(si) => { bctx.emit(Op::StoreIdent(si)); }
                }
                match key_target {
                    KvVarTarget::InitSlot(slot, _) => { bctx.emit(Op::InitSlot(slot)); }
                    KvVarTarget::StoreSlot(existing) => { bctx.emit(Op::StoreSlot(existing)); }
                    KvVarTarget::StoreIdent(si) => { bctx.emit(Op::StoreIdent(si)); }
                }
                if let KvVarTarget::InitSlot(key_slot, key_sym) = key_target {
                    if has_goto {
                        bctx.ambiguous.insert(key_sym);
                    } else {
                        bctx.bound_locals.insert(key_sym, key_slot);
                    }
                    if !deferred_key && kv.key != LOOP_KEY {
                        bctx.lexical_types.insert(key_sym, decl_ty);
                    }
                }
                if let KvVarTarget::InitSlot(val_slot, val_sym) = val_target {
                    if has_goto {
                        bctx.ambiguous.insert(val_sym);
                    } else {
                        bctx.bound_locals.insert(val_sym, val_slot);
                    }
                    if !deferred_key && kv.value != kv.key && kv.value != LOOP_VALUE {
                        bctx.lexical_types.insert(val_sym, None);
                    }
                }
                bctx.emit(Op::StmtEnd);
                bctx.loops.push(LoopScope {
                    labels: loop_labels,
                    is_label_block: false,
                    iter_depth: bctx.iter_depth,
                    range_depth: bctx.range_depth,
                    switch_depth: bctx.switch_depth,
                    try_depth: bctx.try_depth,
                });
                self.compile_block_body(bctx, &kv.block)?;
                bctx.emit(Op::Jump(next_pc as u32));
                let exhausted_pc = bctx.code.len();
                bctx.patch_jump(j_done, exhausted_pc);
                if kv.var_type.is_none() {
                    for t in [&key_target, &val_target] {
                        bctx.emit(Op::LoadNull);
                        match *t {
                            KvVarTarget::StoreSlot(existing) => { bctx.emit(Op::StoreSlot(existing)); }
                            KvVarTarget::StoreIdent(si) => { bctx.emit(Op::StoreIdent(si)); }
                            KvVarTarget::InitSlot(_, _) => {}
                        }
                    }
                    bctx.emit(Op::StmtEnd);
                }
                self.emit_loop_reset(bctx, &kv.reset)?;
                let exit_pc = bctx.code.len();
                self.patch_loop(bctx, loop_idx, exit_pc, next_pc);
                bctx.loops.pop();
                bctx.iter_depth -= 1;
                bctx.emit(Op::IterPop(1));
                bctx.bound_locals = saved;
                bctx.bound_statics = saved_statics;
                bctx.lexical_types = saved_types;
            }
            Statement::ForRange(fr) => {
                let saved = bctx.bound_locals.clone();
                let saved_statics = bctx.bound_statics.clone();
                let saved_types = bctx.lexical_types.clone();
                let saved_range_vars = bctx.numeric_range_vars.clone();
                self.emit_expr(bctx, &fr.start)?;
                self.emit_expr(bctx, &fr.end)?;
                match &fr.step {
                    Some(step) => self.emit_expr(bctx, step)?,
                    None => { bctx.emit(Op::LoadNum(1.0)); }
                }
                bctx.emit(Op::RangeInit);
                bctx.range_depth += 1;
                let sym = self.vm.intern(fr.name.as_str());
                let is_decl = fr.var_type.is_some();
                let si = self.intern_sym(fr.name.as_str());
                let decl_slot = if let Some(vt) = &fr.var_type {
                    let decl_ty = self.resolve_tree_path(&vt.type_path);
                    let (slot, _) = self.alloc_lexical_slot(bctx, fr.name.as_str(), decl_ty)?;
                    bctx.emit(Op::LoadNull);
                    bctx.emit(Op::InitSlot(slot));
                    if has_goto {
                        bctx.ambiguous.insert(sym);
                    } else {
                        bctx.bound_locals.insert(sym, slot);
                    }
                    if fr.name != LOOP_VALUE {
                        bctx.lexical_types.insert(sym, decl_ty);
                    }
                    Some(slot)
                } else {
                    None
                };
                if !has_goto && !block_mutates_ident(&fr.block, fr.name.as_str()) {
                    bctx.numeric_range_vars.insert(sym);
                } else {
                    bctx.numeric_range_vars.remove(&sym);
                }
                let loop_idx = bctx.loops.len();
                let next_pc = bctx.code.len();
                let j_done = bctx.emit(Op::RangeNext(0));
                if let Some(slot) = decl_slot {
                    bctx.emit(Op::StoreSlot(slot));
                } else if let Some(&slot) = bctx.bound_locals.get(&sym).filter(|_| !bctx.ambiguous.contains(&sym) && !bctx.bound_statics.contains_key(&sym)) {
                    bctx.emit(Op::StoreSlot(slot));
                } else {
                    bctx.emit(Op::StoreIdent(si));
                }
                let _ = is_decl;
                bctx.emit(Op::StmtEnd);
                bctx.loops.push(LoopScope {
                    labels: loop_labels,
                    is_label_block: false,
                    iter_depth: bctx.iter_depth,
                    range_depth: bctx.range_depth,
                    switch_depth: bctx.switch_depth,
                    try_depth: bctx.try_depth,
                });
                self.compile_block_body(bctx, &fr.block)?;
                bctx.emit(Op::Jump(next_pc as u32));
                let exit_pc = bctx.code.len();
                bctx.patch_jump(j_done, exit_pc);
                self.patch_loop(bctx, loop_idx, exit_pc, next_pc);
                bctx.loops.pop();
                bctx.range_depth -= 1;
                bctx.emit(Op::RangePop(1));
                bctx.bound_locals = saved;
                bctx.bound_statics = saved_statics;
                bctx.lexical_types = saved_types;
                bctx.numeric_range_vars = saved_range_vars;
            }
            Statement::Switch { input, cases, default } => {
                self.emit_switch(bctx, input, cases, default.as_ref())?;
                bctx.emit(Op::StmtEnd);
            }
            Statement::TryCatch { try_block, catch_params, catch_block } => {
                let handler_idx = self.try_handlers.len() as u32;
                self.try_handlers.push(TryHandlerSpec { catch_pc: 0 });
                bctx.emit(Op::EnterTry(handler_idx));
                bctx.try_depth += 1;
                let saved = bctx.bound_locals.clone();
                let saved_statics = bctx.bound_statics.clone();
                let saved_types = bctx.lexical_types.clone();
                self.compile_block_body(bctx, try_block)?;
                bctx.try_depth -= 1;
                bctx.emit(Op::LeaveTry);
                let j_after = bctx.emit(Op::Jump(0));

                let catch_pc = bctx.code.len();
                self.try_handlers[handler_idx as usize].catch_pc = catch_pc as u32;
                bctx.bound_locals = saved.clone();
                bctx.bound_statics = saved_statics.clone();
                bctx.lexical_types = saved_types.clone();
                if let Some(p) = catch_params.first() {
                    if let Some(name) = p.last() {
                        let start = usize::from(p.first().is_some_and(|s| s == "var"));
                        let type_path = &p[start..p.len() - 1];
                        let decl_ty = (!type_path.is_empty())
                            .then(|| self.resolve_tree_path(type_path))
                            .flatten();
                        let (slot, sym) = self.alloc_lexical_slot(bctx, name.as_str(), decl_ty)?;
                        bctx.emit(Op::CatchBindSlot(slot));
                        if has_goto {
                            bctx.ambiguous.insert(sym);
                        } else {
                            bctx.bound_locals.insert(sym, slot);
                        }
                        bctx.lexical_types.insert(sym, decl_ty);
                    }
                }
                self.compile_block_body(bctx, catch_block)?;
                let after_pc = bctx.code.len();
                bctx.patch_jump(j_after, after_pc);
                bctx.bound_locals = saved;
                bctx.bound_statics = saved_statics;
                bctx.lexical_types = saved_types;
            }
            Statement::Break(label) => {
                let target_idx = if let Some(lbl) = label {
                    bctx.loops.iter().rposition(|l| l.has_label(lbl.as_str()))
                } else {
                    bctx.loops.iter().rposition(|l| !l.is_label_block)
                };
                if let Some(target_idx) = target_idx {
                    let target = &bctx.loops[target_idx];
                    let (ti, tr, ts, tt) = (target.iter_depth, target.range_depth, target.switch_depth, target.try_depth);
                    bctx.emit_unwind(ti, tr, ts, tt);
                    let j = bctx.emit(Op::Jump(0));
                    bctx.patches.push((j, PatchKind::LoopBreak(target_idx)));
                } else {
                    bctx.emit_unwind(0, 0, 0, 0);
                    bctx.emit(Op::RetVoid);
                }
            }
            Statement::Continue(label) => {
                let target_idx = if let Some(lbl) = label {
                    bctx.loops.iter().rposition(|l| l.has_label(lbl.as_str()))
                } else {
                    bctx.loops.iter().rposition(|l| !l.is_label_block)
                };
                if let Some(target_idx) = target_idx {
                    let target = &bctx.loops[target_idx];
                    let (ti, tr, ts, tt) = (target.iter_depth, target.range_depth, target.switch_depth, target.try_depth);
                    bctx.emit_unwind(ti, tr, ts, tt);
                    let j = bctx.emit(Op::Jump(0));
                    bctx.patches.push((j, PatchKind::LoopContinue(target_idx)));
                } else {
                    bctx.emit_unwind(0, 0, 0, 0);
                    bctx.emit(Op::RetVoid);
                }
            }
            Statement::Label { name, block } => {
                let start_pc = bctx.code.len();
                let name_static = if let Some(l) = bctx.labels.iter_mut().rfind(|l| l.name == name.as_str()) {
                    l.start_pc = start_pc;
                    l.name
                } else {
                    let n = name.as_str();
                    bctx.labels.push(LabelTarget {
                        name: n,
                        start_pc,
                        iter_depth: bctx.iter_depth,
                        range_depth: bctx.range_depth,
                        switch_depth: bctx.switch_depth,
                        try_depth: bctx.try_depth,
                    });
                    n
                };
                if let Some((inner_labels, loop_stmt)) = unwrap_labeled_loop(block) {
                    let inner_label_base = bctx.labels.len();
                    let mut attached_labels = Vec::with_capacity(1 + inner_labels.len());
                    attached_labels.push(name_static);
                    for inner_name in inner_labels {
                        bctx.labels.push(LabelTarget {
                            name: inner_name,
                            start_pc,
                            iter_depth: bctx.iter_depth,
                            range_depth: bctx.range_depth,
                            switch_depth: bctx.switch_depth,
                            try_depth: bctx.try_depth,
                        });
                        attached_labels.push(inner_name);
                    }
                    let loop_has_goto = attached_labels.len() > 1 || contains_goto_or_label(&loop_stmt.elem);
                    let res = self.emit_stmt_labeled(bctx, &loop_stmt.elem, loop_stmt.location, loop_has_goto, attached_labels);
                    bctx.labels.truncate(inner_label_base);
                    res?;
                } else {
                    let loop_idx = bctx.loops.len();
                    bctx.loops.push(LoopScope {
                        labels: vec![name_static],
                        is_label_block: true,
                        iter_depth: bctx.iter_depth,
                        range_depth: bctx.range_depth,
                        switch_depth: bctx.switch_depth,
                        try_depth: bctx.try_depth,
                    });
                    let saved = bctx.bound_locals.clone();
                    let saved_statics = bctx.bound_statics.clone();
                    let saved_types = bctx.lexical_types.clone();
                    self.compile_block_body(bctx, block)?;
                    bctx.bound_locals = saved;
                    bctx.bound_statics = saved_statics;
                    bctx.lexical_types = saved_types;
                    let end_pc = bctx.code.len();
                    self.patch_loop(bctx, loop_idx, end_pc, end_pc);
                    bctx.loops.pop();
                }
            }
            Statement::Block(block) => {
                self.compile_block_body(bctx, block)?;
            }
            Statement::Goto(name) => {
                if let Some(target) = bctx.labels.iter().rfind(|l| l.name == name.as_str()).cloned() {
                    bctx.emit_unwind(target.iter_depth, target.range_depth, target.switch_depth, target.try_depth);
                    if target.start_pc != usize::MAX {
                        bctx.emit(Op::Jump(target.start_pc as u32));
                    } else {
                        let j = bctx.emit(Op::Jump(0));
                        bctx.patches.push((j, PatchKind::LabelStart(target.name)));
                    }
                } else {
                    bctx.emit_unwind(0, 0, 0, 0);
                    bctx.emit(Op::RetVoid);
                }
            }
            Statement::Spawn { delay, block } => {
                let has_delay = if let Some(d) = delay {
                    self.emit_expr(bctx, d)?;
                    true
                } else {
                    false
                };
                let block_idx = self.spawns.len() as u16;
                // Reserve this slot before compiling the spawn body so nested spawns get later indices.
                self.spawns.push((Vec::new(), Vec::new()));
                let mut sub = BlockCtx::new(bctx.bound_locals.clone(), bctx.lexical_types.clone());
                sub.bound_statics = bctx.bound_statics.clone();
                sub.ambiguous = bctx.ambiguous.clone();
                self.compile_block_body(&mut sub, block)?;
                sub.emit(Op::RetVoid);
                self.spawns[block_idx as usize] = (sub.code, sub.locs);
                let spec_idx = self.spawn_specs.len() as u16;
                self.spawn_specs.push(SpawnSpec { has_delay, ast_block: block, block_idx });
                bctx.emit(Op::Spawn(spec_idx));
                bctx.emit(Op::StmtEnd);
            }
        }
        Ok(())
    }

    fn compile_sub_stmt(&mut self, bctx: &mut BlockCtx, stmt: &'static Statement, has_goto: bool, loc: Location) -> CResult<()> {
        self.emit_stmt_inner(bctx, stmt, loc, has_goto)
    }

    fn patch_loop(&self, bctx: &mut BlockCtx, loop_idx: usize, break_pc: usize, cont_pc: usize) {
        let mut remaining = Vec::new();
        for p in std::mem::take(&mut bctx.patches) {
            match p {
                (pc, PatchKind::LoopBreak(idx)) if idx == loop_idx => bctx.patch_jump(pc, break_pc),
                (pc, PatchKind::LoopContinue(idx)) if idx == loop_idx => bctx.patch_jump(pc, cont_pc),
                other => remaining.push(other),
            }
        }
        bctx.patches = remaining;
    }

    fn emit_var(&mut self, bctx: &mut BlockCtx, v: &'static VarStatement, has_goto: bool) -> CResult<()> {
        self.emit_var_inner(bctx, v, has_goto, false)
    }

    fn emit_var_inner(&mut self, bctx: &mut BlockCtx, v: &'static VarStatement, has_goto: bool, predeclare: bool) -> CResult<()> {
        let sym = self.vm.intern(v.name.as_str());
        let decl_ty = self.resolve_tree_path(&v.var_type.type_path);
        if v.var_type.flags.is_static() {
            let site = v as *const VarStatement as usize;
            let key = self.vm.hot_statics.get(&site).copied().unwrap_or(site);
            let spec_idx = self.static_vars.len() as u32;
            self.static_vars.push(StaticVarSpec { sym, var_stmt: v, key });
            bctx.emit(Op::BindProcStatic(spec_idx));
            if has_goto {
                bctx.ambiguous.insert(sym);
            } else {
                bctx.bound_statics.insert(sym, key);
            }
            bctx.lexical_types.insert(sym, decl_ty);
            return Ok(());
        }
        let (slot, _) = self.alloc_lexical_slot(bctx, v.name.as_str(), decl_ty)?;
        let predecl_now = predeclare
            && v.value.as_ref().is_some_and(|e| expr_mentions_ident(e, v.name.as_str()));
        if predecl_now {
            bctx.emit(Op::LoadNull);
            bctx.emit(Op::InitSlot(slot));
            if has_goto {
                bctx.ambiguous.insert(sym);
            } else {
                bctx.bound_locals.insert(sym, slot);
            }
            bctx.lexical_types.insert(sym, decl_ty);
        }
        if let Some(e) = &v.value {
            if expr_uses_implied(e) {
                if !self.try_emit_simple_implied(bctx, e, decl_ty)? {
                    bctx.emit(Op::ImpliedType(decl_ty.unwrap_or_else(NodeIndex::end)));
                    self.emit_expr(bctx, e)?;
                    bctx.emit(Op::RestoreImplied);
                }
            } else {
                self.emit_expr(bctx, e)?;
            }
        } else {
            bctx.emit(Op::LoadNull);
        }
        if predecl_now {
            bctx.emit(Op::StoreSlot(slot));
        } else {
            bctx.emit(Op::InitSlot(slot));
            if has_goto {
                bctx.ambiguous.insert(sym);
            } else {
                bctx.bound_locals.insert(sym, slot);
            }
            bctx.lexical_types.insert(sym, decl_ty);
        }
        bctx.numeric_range_vars.remove(&sym);
        Ok(())
    }

    fn try_emit_simple_implied(&mut self, bctx: &mut BlockCtx, e: &'static Expression, decl: Option<NodeIndex>) -> CResult<bool> {
        let Expression::Base { term, follow } = &*e else {
            return Ok(false);
        };
        if !follow.is_empty() {
            return Ok(false);
        }
        match &term.elem {
            Term::Locate { args, in_list } if args.is_empty() && !in_list.as_ref().is_some_and(|e| expr_uses_implied(e)) => {
                if let Some(ty) = decl {
                    let idx = self.add_const(4, ty.index(), |_| ConstVal::Path(ty));
                    bctx.emit(Op::LoadConst(idx));
                } else {
                    bctx.emit(Op::LoadNull);
                }
                if let Some(container) = in_list {
                    self.emit_expr(bctx, container)?;
                }
                bctx.emit(Op::Locate(in_list.is_some()));
                Ok(true)
            }
            Term::NewImplicit { args } if decl.is_some() && !args.as_deref().is_some_and(|a| a.iter().any(expr_uses_implied)) => {
                self.emit_new_implicit(bctx, args.as_deref(), decl.unwrap())?;
                Ok(true)
            }
            Term::Call(name, args) | Term::GlobalCall(name, args)
                if name == "astype"
                    && args.len() == 1
                    && !expr_uses_implied(&args[0])
                    && !self.vm.sym_opt("astype").is_some_and(|s| self.vm.user_proc_names.contains(&s)) =>
            {
                self.emit_expr(bctx, &args[0])?;
                bctx.emit(Op::KeepExprRoot);
                if let Some(ty) = decl {
                    let idx = self.add_const(4, ty.index(), |_| ConstVal::Path(ty));
                    bctx.emit(Op::LoadConst(idx));
                } else {
                    bctx.emit(Op::LoadNull);
                }
                let si = self.intern_sym("astype");
                bctx.emit(Op::CallBuiltinSlice(pack_u24_u8(si, 2)));
                Ok(true)
            }
            Term::__IMPLIED_TYPE__ => {
                if let Some(ty) = decl {
                    let idx = self.add_const(4, ty.index(), |_| ConstVal::Path(ty));
                    bctx.emit(Op::LoadConst(idx));
                } else {
                    bctx.emit(Op::LoadNull);
                }
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn emit_switch(
        &mut self,
        bctx: &mut BlockCtx,
        input: &'static Expression,
        cases: &'static SwitchCases,
        default: Option<&'static Block>,
    ) -> CResult<()> {
        self.emit_expr(bctx, input)?;
        bctx.emit(Op::SwitchPush);
        bctx.switch_depth += 1;
        let saved = bctx.bound_locals.clone();
        let saved_statics = bctx.bound_statics.clone();
        let saved_types = bctx.lexical_types.clone();

        // Pure numeric/text/null switch with >= 3 cases uses an O(1) lookup table.
        if let Some(table_entries) = try_const_switch(cases) {
            let table_idx = self.switch_tables.len() as u32;
            self.switch_tables.push(SwitchTable {
                nums: HashMap::default(),
                strs: HashMap::default(),
                null_target: None,
                default_target: 0,
            });
            let _j_table = bctx.emit(Op::SwitchTable(table_idx));
            bctx.switch_depth -= 1;
            let mut arm_pcs = Vec::with_capacity(cases.len());
            let mut exit_jumps = Vec::with_capacity(cases.len() + 1);
            for (_, block) in cases.iter() {
                bctx.bound_locals = saved.clone();
                bctx.bound_statics = saved_statics.clone();
                bctx.lexical_types = saved_types.clone();
                arm_pcs.push(bctx.code.len() as u32);
                self.compile_block_body(bctx, block)?;
                exit_jumps.push(bctx.emit(Op::Jump(0)));
            }
            bctx.bound_locals = saved.clone();
            bctx.bound_statics = saved_statics.clone();
            bctx.lexical_types = saved_types.clone();
            let default_pc = bctx.code.len() as u32;
            if let Some(def) = default {
                self.compile_block_body(bctx, def)?;
            }
            let end_pc = bctx.code.len();
            for j in exit_jumps {
                bctx.patch_jump(j, end_pc);
            }
            let mut nums = HashMap::default();
            let mut strs = HashMap::default();
            let mut null_target = None;
            for (lit, arm_idx) in table_entries {
                let target = arm_pcs[arm_idx];
                match lit {
                    SwitchLit::Null => { null_target.get_or_insert(target); }
                    SwitchLit::Num(bits) => { nums.entry(bits).or_insert(target); }
                    SwitchLit::Str(s) => { strs.entry(s).or_insert(target); }
                }
            }
            self.switch_tables[table_idx as usize] = SwitchTable { nums, strs, null_target, default_target: default_pc };
            bctx.bound_locals = saved;
            bctx.bound_statics = saved_statics;
            bctx.lexical_types = saved_types;
            return Ok(());
        }

        let mut arm_jumps: Vec<(usize, usize)> = Vec::new();
        for (arm_idx, (case_list, _)) in cases.iter().enumerate() {
            for case in case_list.elem.iter() {
                match case {
                    Case::Exact(e) => {
                        self.emit_expr(bctx, e)?;
                        let j = bctx.emit(Op::SwitchMatchExact(0));
                        arm_jumps.push((j, arm_idx));
                    }
                    Case::Range(a, b) => {
                        self.emit_expr(bctx, a)?;
                        self.emit_expr(bctx, b)?;
                        let j = bctx.emit(Op::SwitchMatchRange(0));
                        arm_jumps.push((j, arm_idx));
                    }
                }
            }
        }
        bctx.emit(Op::SwitchPop);
        bctx.switch_depth -= 1;
        bctx.bound_locals = saved.clone();
        bctx.bound_statics = saved_statics.clone();
        bctx.lexical_types = saved_types.clone();
        if let Some(def) = default {
            self.compile_block_body(bctx, def)?;
        }
        let mut exit_jumps = Vec::new();
        exit_jumps.push(bctx.emit(Op::Jump(0)));
        let mut arm_pcs = Vec::with_capacity(cases.len());
        for (_, block) in cases.iter() {
            bctx.bound_locals = saved.clone();
            bctx.bound_statics = saved_statics.clone();
            bctx.lexical_types = saved_types.clone();
            arm_pcs.push(bctx.code.len());
            self.compile_block_body(bctx, block)?;
            exit_jumps.push(bctx.emit(Op::Jump(0)));
        }
        let end_pc = bctx.code.len();
        for (j, arm_idx) in arm_jumps {
            bctx.patch_jump(j, arm_pcs[arm_idx]);
        }
        for j in exit_jumps {
            bctx.patch_jump(j, end_pc);
        }
        bctx.bound_locals = saved;
        bctx.bound_statics = saved_statics;
        bctx.lexical_types = saved_types;
        Ok(())
    }

    fn emit_expr_discard(&mut self, bctx: &mut BlockCtx, e: &'static Expression) -> CResult<()> {
        match e {
            Expression::AssignOp { op, lhs, rhs } => self.emit_assign(bctx, *op, lhs, rhs, true),
            _ => {
                self.emit_expr(bctx, e)?;
                bctx.emit(Op::Pop);
                Ok(())
            }
        }
    }

    fn emit_expr(&mut self, bctx: &mut BlockCtx, e: &'static Expression) -> CResult<()> {
        let saved_code = bctx.code.len();
        let saved_locs = bctx.locs.len();
        match self.emit_expr_inner(bctx, e) {
            Ok(()) => Ok(()),
            Err(_) => {
                bctx.code.truncate(saved_code);
                bctx.locs.truncate(saved_locs);
                let idx = self.add_expr(e);
                bctx.emit(Op::EvalExpr(idx));
                Ok(())
            }
        }
    }

    fn emit_expr_inner(&mut self, bctx: &mut BlockCtx, e: &'static Expression) -> CResult<()> {
        let should_fold = match e {
            Expression::BinaryOp { .. } | Expression::TernaryOp { .. } => true,
            Expression::Base { term, follow } => !follow.is_empty() || matches!(term.elem, Term::Expr(_)),
            Expression::AssignOp { .. } => false,
        };
        if should_fold {
            if let Some(val) = try_fold_const(e) {
                self.emit_fold_val(bctx, val);
                return Ok(());
            }
        }
        match e {
            Expression::Base { term, follow } => self.emit_base(bctx, &term.elem, follow),
            Expression::BinaryOp { op, lhs, rhs } => self.emit_binop(bctx, e, *op, lhs, rhs),
            Expression::AssignOp { op, lhs, rhs } => self.emit_assign(bctx, *op, lhs, rhs, false),
            Expression::TernaryOp { cond, if_, else_ } => {
                if let Some(cv) = try_fold_const(cond) {
                    return self.emit_expr(bctx, if cv.truthy() { if_ } else { else_ });
                }
                self.emit_expr(bctx, cond)?;
                let jf = bctx.emit(Op::JumpIfFalse(0));
                self.emit_expr(bctx, if_)?;
                let jend = bctx.emit(Op::Jump(0));
                let else_pc = bctx.code.len();
                bctx.patch_jump(jf, else_pc);
                self.emit_expr(bctx, else_)?;
                let end_pc = bctx.code.len();
                bctx.patch_jump(jend, end_pc);
                Ok(())
            }
        }
    }

    fn emit_binop(
        &mut self,
        bctx: &mut BlockCtx,
        full_expr: &'static Expression,
        op: BinaryOp,
        lhs: &'static Expression,
        rhs: &'static Expression,
    ) -> CResult<()> {
        match op {
            BinaryOp::And => {
                if let Some(lv) = try_fold_const(lhs) {
                    if !lv.truthy() {
                        self.emit_fold_val(bctx, lv);
                    } else {
                        self.emit_expr(bctx, rhs)?;
                    }
                    return Ok(());
                }
                self.emit_expr(bctx, lhs)?;
                let jf = bctx.emit(Op::JumpIfFalseKeep(0));
                self.emit_expr(bctx, rhs)?;
                let end = bctx.code.len();
                bctx.patch_jump(jf, end);
                Ok(())
            }
            BinaryOp::Or => {
                if let Some(lv) = try_fold_const(lhs) {
                    if lv.truthy() {
                        self.emit_fold_val(bctx, lv);
                    } else {
                        self.emit_expr(bctx, rhs)?;
                    }
                    return Ok(());
                }
                self.emit_expr(bctx, lhs)?;
                let jt = bctx.emit(Op::JumpIfTrueKeep(0));
                self.emit_expr(bctx, rhs)?;
                let end = bctx.code.len();
                bctx.patch_jump(jt, end);
                Ok(())
            }
            BinaryOp::In => {
                self.emit_expr(bctx, lhs)?;
                bctx.emit(Op::KeepExprRoot);
                let mut inner_rhs = rhs;
                while let Expression::Base { term, follow } = inner_rhs {
                    if follow.is_empty() {
                        if let Term::Expr(inner) = &term.elem {
                            inner_rhs = inner;
                            continue;
                        }
                    }
                    break;
                }
                if let Expression::BinaryOp { op: BinaryOp::To, lhs: a, rhs: b } = inner_rhs {
                    self.emit_expr(bctx, a)?;
                    bctx.emit(Op::KeepExprRoot);
                    self.emit_expr(bctx, b)?;
                    bctx.emit(Op::InRange);
                } else {
                    self.emit_expr(bctx, rhs)?;
                    bctx.emit(Op::InList);
                }
                Ok(())
            }
            BinaryOp::LShift => {
                // `savefile["key"] << v` requires raw savefile receiver before index eval.
                if let Expression::Base { term, follow } = lhs {
                    if let Some((last, prefix)) = follow.split_last() {
                        if let Follow::Index(_, idx) = &last.elem {
                            self.emit_base(bctx, &term.elem, prefix)?;
                            bctx.emit(Op::KeepExprRoot);
                            self.emit_expr(bctx, idx)?;
                            bctx.emit(Op::KeepExprRoot);
                            bctx.emit(Op::LShiftIndexPrep);
                            self.emit_expr(bctx, rhs)?;
                            bctx.emit(Op::LShiftIndexFinish);
                            let _ = full_expr;
                            return Ok(());
                        }
                    }
                }
                self.emit_expr(bctx, lhs)?;
                bctx.emit(Op::KeepExprRoot);
                self.emit_expr(bctx, rhs)?;
                bctx.emit(Op::LShift);
                Ok(())
            }
            BinaryOp::RShift if has_savefile_source_shape(lhs) && !is_provably_numeric_range_ident(bctx, self.vm, lhs) => {
                let Expression::Base { term, follow } = lhs else { unreachable!() };
                if let Some((last, prefix)) = follow.split_last() {
                    if let Follow::Index(_, idx) = &last.elem {
                        self.emit_base(bctx, &term.elem, prefix)?;
                        bctx.emit(Op::KeepExprRoot);
                        let j_not_sf = bctx.emit(Op::SavefileCheck(0));
                        self.emit_expr(bctx, idx)?;
                        bctx.emit(Op::SavefileReadKey);
                        self.emit_savefile_store(bctx, rhs)?;
                        let j_end = bctx.emit(Op::Jump(0));
                        bctx.patch_jump(j_not_sf, bctx.code.len());
                        self.emit_expr(bctx, idx)?;
                        bctx.emit(Op::GetIndex);
                        bctx.emit(Op::KeepExprRoot);
                        self.emit_expr(bctx, rhs)?;
                        bctx.emit(Op::RShift);
                        bctx.patch_jump(j_end, bctx.code.len());
                        return Ok(());
                    }
                }
                self.emit_base(bctx, &term.elem, follow)?;
                let j_not_sf = bctx.emit(Op::SavefileCheck(0));
                bctx.emit(Op::SavefileRead);
                self.emit_savefile_store(bctx, rhs)?;
                let j_end = bctx.emit(Op::Jump(0));
                bctx.patch_jump(j_not_sf, bctx.code.len());
                bctx.emit(Op::KeepExprRoot);
                self.emit_expr(bctx, rhs)?;
                bctx.emit(Op::RShift);
                bctx.patch_jump(j_end, bctx.code.len());
                Ok(())
            }
            BinaryOp::To => {
                self.emit_runtime_error(bctx, "invalid range expression".to_owned());
                bctx.emit(Op::LoadNull);
                Ok(())
            }
            _ => {
                self.emit_expr(bctx, lhs)?;
                bctx.emit(Op::KeepExprRoot);
                self.emit_expr(bctx, rhs)?;
                let op_code = match op {
                    BinaryOp::Add => Op::Add,
                    BinaryOp::Sub => Op::Sub,
                    BinaryOp::Mul => Op::Mul,
                    BinaryOp::Div => Op::Div,
                    BinaryOp::Pow => Op::Pow,
                    BinaryOp::Mod => Op::Mod,
                    BinaryOp::FloatMod => Op::FloatMod,
                    BinaryOp::BitAnd => Op::BitAnd,
                    BinaryOp::BitXor => Op::BitXor,
                    BinaryOp::BitOr => Op::BitOr,
                    BinaryOp::LShift => Op::LShift,
                    BinaryOp::RShift => Op::RShift,
                    BinaryOp::Eq => Op::Eq,
                    BinaryOp::NotEq => Op::NotEq,
                    BinaryOp::Less => Op::Less,
                    BinaryOp::Greater => Op::Greater,
                    BinaryOp::LessEq => Op::LessEq,
                    BinaryOp::GreaterEq => Op::GreaterEq,
                    BinaryOp::LessOrGreater => Op::LessOrGreater,
                    BinaryOp::Equiv => Op::Equiv,
                    BinaryOp::NotEquiv => Op::NotEquiv,
                    BinaryOp::And | BinaryOp::Or | BinaryOp::In | BinaryOp::To => unreachable!(),
                };
                bctx.emit(op_code);
                Ok(())
            }
        }
    }

    fn emit_assign(&mut self, bctx: &mut BlockCtx, op: AssignOp, lhs: &'static Expression, rhs: &'static Expression, discard: bool) -> CResult<()> {
        let rhs_implied = expr_uses_implied(rhs);
        if let Expression::Base { term, follow } = lhs {
            if follow.is_empty() {
                if let Term::Ident(name) = &term.elem {
                    let sym = self.vm.intern(name.as_str());
                    if op == AssignOp::Assign {
                        if !bctx.ambiguous.contains(&sym) {
                            if let Some(&key) = bctx.bound_statics.get(&sym) {
                                if !rhs_implied {
                                    let kidx = key_idx_or_push(&mut self.static_vars, sym, key);
                                    self.emit_expr(bctx, rhs)?;
                                    bctx.emit(if discard { Op::StoreProcStatic(kidx) } else { Op::StoreProcStaticKeep(kidx) });
                                    return Ok(());
                                }
                            } else if let Some(&slot) = bctx.bound_locals.get(&sym) {
                                let decl = self.slot_types[slot as usize];
                                if rhs_implied {
                                    if self.try_emit_simple_implied(bctx, rhs, decl)? {
                                        bctx.emit(if discard { Op::StoreSlot(slot) } else { Op::StoreSlotKeep(slot) });
                                        return Ok(());
                                    }
                                } else {
                                    self.emit_expr(bctx, rhs)?;
                                    bctx.emit(if discard { Op::StoreSlot(slot) } else { Op::StoreSlotKeep(slot) });
                                    return Ok(());
                                }
                            } else if !rhs_implied {
                                match sym {
                                    sym::DOT => {
                                        self.emit_expr(bctx, rhs)?;
                                        bctx.emit(if discard { Op::StoreDotPop } else { Op::StoreDot });
                                        return Ok(());
                                    }
                                    sym::SRC => {
                                        self.emit_expr(bctx, rhs)?;
                                        bctx.emit(if discard { Op::StoreSrcPop } else { Op::StoreSrc });
                                        return Ok(());
                                    }
                                    sym::USR => {
                                        self.emit_expr(bctx, rhs)?;
                                        bctx.emit(if discard { Op::StoreUsrPop } else { Op::StoreUsr });
                                        return Ok(());
                                    }
                                    sym if self.global_before_subtype_field(sym) => {
                                        let si = self.intern_sym(name.as_str());
                                        self.emit_expr(bctx, rhs)?;
                                        bctx.emit(if discard { Op::StoreGlobal(si) } else { Op::StoreGlobalKeep(si) });
                                        return Ok(());
                                    }
                                    _ => {}
                                }
                            }
                        }
                        if !rhs_implied {
                            if self.is_provably_self_plain_writable_ident(bctx, sym, name.as_str()) {
                                let ic = self.add_field_ic(name.as_str());
                                self.emit_expr(bctx, rhs)?;
                                if discard {
                                    bctx.emit(Op::StoreSelfField(ic));
                                } else {
                                    bctx.emit(Op::LoadSrc);
                                    bctx.emit(Op::SetField(ic));
                                }
                                return Ok(());
                            }
                            let si = self.intern_sym(name.as_str());
                            self.emit_expr(bctx, rhs)?;
                            bctx.emit(if discard { Op::StoreIdent(si) } else { Op::StoreIdentKeep(si) });
                            return Ok(());
                        }
                    }
                    // Compound assignment on a statically known local slot (`+=`, `-=`, etc.)
                    if !rhs_implied
                        && !bctx.ambiguous.contains(&sym)
                        && !bctx.bound_statics.contains_key(&sym)
                        && !matches!(op, AssignOp::AndAssign | AssignOp::OrAssign)
                    {
                        if let Some(&slot) = bctx.bound_locals.get(&sym) {
                            self.emit_expr(bctx, rhs)?;
                            match op {
                                AssignOp::AddAssign if discard => { bctx.emit(Op::SlotAddNum(slot)); }
                                AssignOp::SubAssign if discard => { bctx.emit(Op::SlotSubNum(slot)); }
                                _ => {
                                    bctx.emit(Op::SlotCompound(pack_slot_op(slot, op)));
                                    if discard {
                                        bctx.emit(Op::Pop);
                                    }
                                }
                            }
                            return Ok(());
                        }
                    }
                    // Compound assignment on an explicit global or bare ident (`field`/`global`).
                    if !rhs_implied
                        && (bctx.ambiguous.contains(&sym) || !bctx.bound_statics.contains_key(&sym))
                        && !matches!(sym, sym::DOT | sym::SRC | sym::USR)
                        && !matches!(op, AssignOp::Assign | AssignOp::AndAssign | AssignOp::OrAssign)
                    {
                        if self.is_provably_self_plain_writable_ident(bctx, sym, name.as_str()) {
                            let ic = self.add_field_ic(name.as_str());
                            if let Ok(ic16) = u16::try_from(ic) {
                                self.emit_expr(bctx, rhs)?;
                                bctx.emit(if discard {
                                    Op::SelfFieldCompoundPop(ic16, op)
                                } else {
                                    Op::SelfFieldCompound(ic16, op)
                                });
                                return Ok(());
                            }
                        }
                        let si = self.intern_sym(name.as_str());
                        if let Ok(si16) = u16::try_from(si) {
                            let is_global = !bctx.ambiguous.contains(&sym) && self.global_before_subtype_field(sym);
                            self.emit_expr(bctx, rhs)?;
                            bctx.emit(if is_global {
                                Op::GlobalCompound(pack_slot_op(si16, op))
                            } else {
                                Op::IdentCompound(pack_slot_op(si16, op))
                            });
                            if discard {
                                bctx.emit(Op::Pop);
                            }
                            return Ok(());
                        }
                    }
                } else if let Term::GlobalIdent(name) = &term.elem {
                    if !rhs_implied {
                        if op == AssignOp::Assign {
                            let si = self.intern_sym(name.as_str());
                            self.emit_expr(bctx, rhs)?;
                            bctx.emit(if discard { Op::StoreGlobal(si) } else { Op::StoreGlobalKeep(si) });
                            return Ok(());
                        } else if !matches!(op, AssignOp::AndAssign | AssignOp::OrAssign) {
                            let si = self.intern_sym(name.as_str());
                            if let Ok(si16) = u16::try_from(si) {
                                self.emit_expr(bctx, rhs)?;
                                bctx.emit(Op::GlobalCompound(pack_slot_op(si16, op)));
                                if discard {
                                    bctx.emit(Op::Pop);
                                }
                                return Ok(());
                            }
                        }
                    }
                }
            } else if !rhs_implied
                && !has_safe_nav(follow)
                && !self.may_have_static_member(bctx, &term.elem, &follow[0].elem)
                && !matches!(op, AssignOp::AndAssign | AssignOp::OrAssign)
            {
                let saved_code = bctx.code.len();
                let saved_locs = bctx.locs.len();
                let last = &follow[follow.len() - 1].elem;
                let fast: CResult<()> = match last {
                    Follow::Field(_, name) => (|| {
                        let ic = self.add_field_ic(name.as_str());
                        if op == AssignOp::Assign {
                            self.emit_expr(bctx, rhs)?;
                            bctx.emit(Op::KeepExprRoot);
                            self.emit_base(bctx, &term.elem, &follow[..follow.len() - 1])?;
                            bctx.emit(if discard { Op::SetFieldPop(ic) } else { Op::SetField(ic) });
                            Ok(())
                        } else if let Ok(ic16) = u16::try_from(ic) {
                            self.emit_expr(bctx, rhs)?;
                            bctx.emit(Op::KeepExprRoot);
                            self.emit_base(bctx, &term.elem, &follow[..follow.len() - 1])?;
                            bctx.emit(Op::FieldCompound(pack_slot_op(ic16, op)));
                            if discard {
                                bctx.emit(Op::Pop);
                            }
                            Ok(())
                        } else {
                            Err(Unsupported("expression"))
                        }
                    })(),
                    Follow::Index(_, idx_expr) => (|| {
                        let prefix = &follow[..follow.len() - 1];
                        if op == AssignOp::Assign {
                            if prefix.is_empty() && matches!(&term.elem, Term::Ident(id) if id == "vars") {
                                self.emit_expr(bctx, rhs)?;
                                bctx.emit(Op::KeepExprRoot);
                                self.emit_expr(bctx, idx_expr)?;
                                bctx.emit(if discard { Op::SetSrcVarsIndexPop } else { Op::SetSrcVarsIndex });
                                return Ok(());
                            }
                            if let Some(last_p) = prefix.last() {
                                if matches!(&last_p.elem, Follow::Field(fkind, fname) if fname.as_str() == "vars" && matches!(fkind, PropertyAccessKind::Dot | PropertyAccessKind::Colon)) {
                                    self.emit_expr(bctx, rhs)?;
                                    bctx.emit(Op::KeepExprRoot);
                                    self.emit_base(bctx, &term.elem, &prefix[..prefix.len() - 1])?;
                                    bctx.emit(Op::KeepExprRoot);
                                    self.emit_expr(bctx, idx_expr)?;
                                    bctx.emit(if discard { Op::SetVarsIndexPop } else { Op::SetVarsIndex });
                                    return Ok(());
                                }
                            }
                            self.emit_expr(bctx, rhs)?;
                            bctx.emit(Op::KeepExprRoot);
                            self.emit_base(bctx, &term.elem, prefix)?;
                            bctx.emit(Op::KeepExprRoot);
                            self.emit_expr(bctx, idx_expr)?;
                            bctx.emit(if discard { Op::SetIndexPop } else { Op::SetIndex });
                            return Ok(());
                        }
                        let is_vars = (prefix.is_empty() && matches!(&term.elem, Term::Ident(id) if id == "vars"))
                            || prefix.last().is_some_and(|p| matches!(&p.elem, Follow::Field(fkind, fname) if fname.as_str() == "vars" && matches!(fkind, PropertyAccessKind::Dot | PropertyAccessKind::Colon)));
                        if is_vars {
                            return Err(Unsupported("expression"));
                        }
                        self.emit_expr(bctx, rhs)?;
                        bctx.emit(Op::KeepExprRoot);
                        self.emit_base(bctx, &term.elem, prefix)?;
                        bctx.emit(Op::KeepExprRoot);
                        self.emit_expr(bctx, idx_expr)?;
                        bctx.emit(Op::IndexCompound(op as u8));
                        if discard {
                            bctx.emit(Op::Pop);
                        }
                        Ok(())
                    })(),
                    _ => Err(Unsupported("expression")),
                };
                if fast.is_ok() {
                    return Ok(());
                }
                bctx.code.truncate(saved_code);
                bctx.locs.truncate(saved_locs);
            }
        }
        if let Expression::Base { term, follow } = lhs {
            let mark = bctx.code.len();
            let loc_mark = bctx.locs.len();
            let compiled = (|| {
                let lazy = matches!(op, AssignOp::AndAssign | AssignOp::OrAssign);
                let safe = has_safe_nav(follow);
                let mut skip_jumps: Vec<usize> = Vec::new();
                let mut skip_rhs = None;
                let mut safe_vars_key: Option<&'static Expression> = None;
                if lazy {
                    skip_jumps = self.emit_place(bctx, &term.elem, follow, None)?;
                    skip_rhs = Some(bctx.emit(if op == AssignOp::AndAssign { Op::PlaceAnd(0) } else { Op::PlaceOr(0) }));
                } else if safe {
                    let (last, prefix) = follow.split_last().unwrap();
                    if !matches!(
                        last.elem,
                        Follow::Field(..)
                            | Follow::Index(..)
                            | Follow::StaticField(..)
                            | Follow::Unary(UnaryOp::Dereference)
                    ) {
                        return Err(Unsupported("lvalue"));
                    }
                    if let (Some((vars_fo, receiver)), Follow::Index(ikind, key)) = (prefix.split_last(), &last.elem) {
                        if matches!(&vars_fo.elem, Follow::Field(_, fname) if fname == "vars")
                            && !(receiver.is_empty() && self.may_have_static_member(bctx, &term.elem, &vars_fo.elem))
                        {
                            self.emit_base_collecting(bctx, &term.elem, receiver, &mut skip_jumps, false)?;
                            if matches!(vars_fo.elem, Follow::Field(PropertyAccessKind::SafeDot | PropertyAccessKind::SafeColon, _)) {
                                skip_jumps.push(bctx.emit(Op::JumpIfNullKeep(0)));
                            }
                            bctx.emit(Op::PrepareVarsPlace);
                            if matches!(ikind, ListAccessKind::Safe) {
                                skip_jumps.push(bctx.emit(Op::JumpIfNullKeep(0)));
                            }
                            bctx.emit(Op::KeepExprRoot);
                            safe_vars_key = Some(key);
                        }
                    }
                    if safe_vars_key.is_none() {
                        self.emit_base_collecting(bctx, &term.elem, prefix, &mut skip_jumps, false)?;
                        if matches!(
                            last.elem,
                            Follow::Field(PropertyAccessKind::SafeDot | PropertyAccessKind::SafeColon, _)
                                | Follow::Index(ListAccessKind::Safe, _)
                        ) {
                            skip_jumps.push(bctx.emit(Op::JumpIfNullKeep(0)));
                        }
                        bctx.emit(Op::KeepExprRoot);
                    }
                }
                if rhs_implied {
                    if lazy { bctx.emit(Op::ImpliedForPlace); }
                    else { bctx.emit(Op::ImpliedForLhs(self.add_expr(lhs))); }
                }
                self.emit_expr(bctx, rhs)?;
                if rhs_implied { bctx.emit(Op::RestoreImplied); }
                if !lazy {
                    bctx.emit(Op::KeepExprRoot);
                    if safe {
                        bctx.emit(Op::Swap);
                        if let Some(key) = safe_vars_key {
                            bctx.emit(Op::KeepExprRoot);
                            self.emit_expr(bctx, key)?;
                            bctx.emit(Op::VarsPlace);
                        } else {
                            self.emit_place_suffix(bctx, &follow.last().unwrap().elem, None)?;
                        }
                    } else {
                        let _ = self.emit_place(bctx, &term.elem, follow, None)?;
                    }
                }
                bctx.emit(if op == AssignOp::Assign || lazy { Op::WritePlace } else { Op::ApplyPlace(op) });
                if let Some(j) = skip_rhs { bctx.patch_jump(j, bctx.code.len()); }
                let end_pc = bctx.code.len();
                for j in skip_jumps { bctx.patch_jump(j, end_pc); }
                if discard { bctx.emit(Op::Pop); }
                Ok(())
            })();
            if compiled.is_ok() { return Ok(()); }
            bctx.code.truncate(mark);
            bctx.locs.truncate(loc_mark);
        }
        let spec_idx = self.assigns.len() as u32;
        self.assigns.push(AssignSpec { op, lhs, rhs });
        bctx.emit(Op::ExecAssign(spec_idx));
        if discard {
            bctx.emit(Op::Pop);
        }
        Ok(())
    }

    fn emit_savefile_store(&mut self, bctx: &mut BlockCtx, rhs: &'static Expression) -> CResult<()> {
        if let Expression::Base { term, follow } = rhs {
            let mark = bctx.code.len();
            let loc_mark = bctx.locs.len();
            if let Ok(null_jumps) = self.emit_place(bctx, &term.elem, follow, None) {
                bctx.emit(Op::WritePlace);
                bctx.emit(Op::Pop);
                bctx.emit(Op::LoadNull);
                if !null_jumps.is_empty() {
                    let j_done = bctx.emit(Op::Jump(0));
                    let nulled_pc = bctx.code.len();
                    for j in null_jumps {
                        bctx.patch_jump(j, nulled_pc);
                    }
                    bctx.emit(Op::Pop); // pop Null pushed by safe nav
                    bctx.emit(Op::Pop); // pop value read from savefile
                    bctx.emit(Op::LoadNull);
                    bctx.patch_jump(j_done, bctx.code.len());
                }
                return Ok(());
            }
            bctx.code.truncate(mark);
            bctx.locs.truncate(loc_mark);
        }
        bctx.emit(Op::Pop);
        self.emit_runtime_error(bctx, "invalid assignment target".to_owned());
        bctx.emit(Op::LoadNull);
        Ok(())
    }

    // Keep a resolved target across a lazy RHS. An index expression or receiver may
    // mutate its own source variable, so reloading either one would target another object.
    fn emit_place(
        &mut self,
        bctx: &mut BlockCtx,
        term: &'static Term,
        follows: &'static [Spanned<Follow>],
        increment: Option<i8>,
    ) -> CResult<Vec<usize>> {
        let Some((last, prefix)) = follows.split_last() else {
            match term {
                Term::Ident(n) => {
                    let sym = self.vm.intern(n.as_str());
                    if !bctx.ambiguous.contains(&sym) && !bctx.bound_statics.contains_key(&sym) {
                        if let Some(&slot) = bctx.bound_locals.get(&sym) {
                            bctx.emit(Op::PlaceSlot(slot));
                        } else {
                            bctx.emit(Op::PlaceIdent(self.intern_sym(n.as_str())));
                        }
                    } else {
                        bctx.emit(Op::PlaceIdent(self.intern_sym(n.as_str())));
                    }
                }
                Term::GlobalIdent(n) => {
                    bctx.emit(Op::PlaceGlobal(self.intern_sym(n.as_str())));
                }
                Term::Expr(inner) => {
                    if let Expression::Base { term: t2, follow: f2 } = inner.as_ref() {
                        return self.emit_place(bctx, &t2.elem, f2, increment);
                    }
                    return Err(Unsupported("lvalue"));
                }
                Term::Call(n, args) if n == "initial" && args.len() == 1 => {
                    if let Expression::Base { term: t2, follow: f2 } = &args[0] {
                        return self.emit_place(bctx, &t2.elem, f2, increment);
                    }
                    return Err(Unsupported("lvalue"));
                }
                _ => return Err(Unsupported("lvalue")),
            }
            if let Some(delta) = increment { bctx.emit(Op::IncrPlace(delta)); }
            return Ok(Vec::new());
        };
        if follows.len() == 1 && self.may_have_static_member(bctx, term, &last.elem) {
            let (Term::Ident(id), Follow::Field(kind, field)) = (term, &last.elem) else { unreachable!() };
            let field_si = self.intern_sym(field.as_str());
            if matches!(kind, PropertyAccessKind::SafeDot | PropertyAccessKind::SafeColon) {
                let spec = self.add_member_safe(id.as_str(), field_si)?;
                let j = bctx.emit(Op::PlaceMemberSafe(spec, 0));
                if let Some(delta) = increment { bctx.emit(Op::IncrPlace(delta)); }
                return Ok(vec![j]);
            }
            if let Ok(id16) = u16::try_from(self.intern_sym(id.as_str())) {
                bctx.emit(Op::PlaceMember(id16, field_si));
            } else {
                let spec = self.add_member_safe(id.as_str(), field_si)?;
                let j = bctx.emit(Op::PlaceMemberSafe(spec, 0));
                bctx.patch_jump(j, bctx.code.len());
            }
            if let Some(delta) = increment { bctx.emit(Op::IncrPlace(delta)); }
            return Ok(Vec::new());
        }
        if self.vars_target(term, follows) {
            let Follow::Index(ikind, key) = &last.elem else { unreachable!() };
            if prefix.is_empty() {
                // Bare `vars[key]` — only special when `vars` is not shadowed as a known local/static/global.
                let shadowed = !bctx.ambiguous.contains(&sym::VARS)
                    && (bctx.bound_locals.contains_key(&sym::VARS)
                        || bctx.bound_statics.contains_key(&sym::VARS)
                        || self.global_before_subtype_field(sym::VARS));
                if !shadowed && !matches!(ikind, ListAccessKind::Safe) {
                    self.emit_expr(bctx, key)?;
                    bctx.emit(Op::SrcVarsPlace);
                    if let Some(delta) = increment { bctx.emit(Op::IncrPlace(delta)); }
                    return Ok(Vec::new());
                }
            } else if let Some((vars, receiver)) = prefix.split_last() {
                if !receiver.is_empty() || !self.may_have_static_member(bctx, term, &vars.elem) {
                    let mut null_jumps = Vec::new();
                    self.emit_base_collecting(bctx, term, receiver, &mut null_jumps, false)?;
                    if matches!(vars.elem, Follow::Field(PropertyAccessKind::SafeDot | PropertyAccessKind::SafeColon, _)) {
                        null_jumps.push(bctx.emit(Op::JumpIfNullKeep(0)));
                    }
                    bctx.emit(Op::PrepareVarsPlace);
                    if matches!(ikind, ListAccessKind::Safe) {
                        null_jumps.push(bctx.emit(Op::JumpIfNullKeep(0)));
                    }
                    bctx.emit(Op::KeepExprRoot);
                    self.emit_expr(bctx, key)?;
                    bctx.emit(Op::VarsPlace);
                    if let Some(delta) = increment { bctx.emit(Op::IncrPlace(delta)); }
                    return Ok(null_jumps);
                }
            }
        }
        let mut null_jumps = Vec::new();
        self.emit_base_collecting(bctx, term, prefix, &mut null_jumps, false)?;
        let last_safe = matches!(
            last.elem,
            Follow::Field(PropertyAccessKind::SafeDot | PropertyAccessKind::SafeColon, _)
                | Follow::Index(ListAccessKind::Safe, _)
        );
        if last_safe {
            null_jumps.push(bctx.emit(Op::JumpIfNullKeep(0)));
        }
        self.emit_place_suffix(bctx, &last.elem, increment)?;
        Ok(null_jumps)
    }

    fn vars_target(&self, term: &Term, follows: &[Spanned<Follow>]) -> bool {
        let Some((last, prefix)) = follows.split_last() else { return false };
        matches!(last.elem, Follow::Index(..)) && (prefix.last().is_some_and(|f| matches!(&f.elem, Follow::Field(_, n) if n == "vars"))
            || (prefix.is_empty() && matches!(term, Term::Ident(n) if n == "vars")))
    }

    fn emit_place_suffix(&mut self, bctx: &mut BlockCtx, last: &'static Follow, increment: Option<i8>) -> CResult<()> {
        match last {
            Follow::Field(_, name) => {
                bctx.emit(Op::PlaceField(self.intern_sym(name.as_str())));
                if let Some(delta) = increment { bctx.emit(Op::IncrPlace(delta)); }
            }
            Follow::StaticField(name) => {
                bctx.emit(Op::PlaceStaticField(self.intern_sym(name.as_str())));
                if let Some(delta) = increment { bctx.emit(Op::IncrPlace(delta)); }
            }
            Follow::Index(_, key) => {
                bctx.emit(Op::KeepExprRoot);
                self.emit_expr(bctx, key)?;
                bctx.emit(increment.map_or(Op::PlaceIndex, Op::IncrIndex));
            }
            Follow::Unary(UnaryOp::Dereference) => {
                bctx.emit(Op::PlaceDeref);
                if let Some(delta) = increment { bctx.emit(Op::IncrPlace(delta)); }
            }
            _ => return Err(Unsupported("lvalue")),
        }
        Ok(())
    }

    fn emit_base(&mut self, bctx: &mut BlockCtx, term: &'static Term, follows: &'static [Spanned<Follow>]) -> CResult<()> {
        let mut null_jumps = Vec::new();
        self.emit_base_collecting(bctx, term, follows, &mut null_jumps, true)?;
        if !null_jumps.is_empty() {
            let target = bctx.code.len();
            for j in null_jumps {
                bctx.patch_jump(j, target);
            }
        }
        Ok(())
    }

    fn emit_base_collecting(
        &mut self,
        bctx: &mut BlockCtx,
        term: &'static Term,
        follows: &'static [Spanned<Follow>],
        null_jumps: &mut Vec<usize>,
        patch_trailing_unary: bool,
    ) -> CResult<()> {
        if let Some((last, prefix)) = follows.split_last() {
            if let Follow::Unary(op) = last.elem {
                if let Some(delta) = unary_incr_delta(op) {
                    if let ([], Term::Ident(name)) = (prefix, term) {
                        let sym = self.vm.intern(name.as_str());
                        if !bctx.ambiguous.contains(&sym) && !bctx.bound_statics.contains_key(&sym) {
                            if let Some(&slot) = bctx.bound_locals.get(&sym) {
                                bctx.emit(Op::IncrSlot(slot, delta));
                                return Ok(());
                            }
                        }
                    }
                    let skips = self.emit_place(bctx, term, prefix, Some(delta))?;
                    if patch_trailing_unary {
                        let target = bctx.code.len();
                        for j in skips { bctx.patch_jump(j, target); }
                    } else {
                        null_jumps.extend(skips);
                    }
                    return Ok(());
                }
                if op == UnaryOp::Reference {
                    let skips = self.emit_place(bctx, term, prefix, None)?;
                    bctx.emit(Op::AddressPlace);
                    if !skips.is_empty() {
                        let j_done = bctx.emit(Op::Jump(0));
                        let err_pc = bctx.code.len();
                        for j in skips { bctx.patch_jump(j, err_pc); }
                        bctx.emit(Op::Pop);
                        self.emit_runtime_error(bctx, "cannot take the address of this expression".to_owned());
                        bctx.emit(Op::LoadNull);
                        bctx.patch_jump(j_done, bctx.code.len());
                    }
                    return Ok(());
                }
            }
        }
        let mut start_follow = 0usize;
        if let Some(mid_idx) = follows
            .iter()
            .take(follows.len().saturating_sub(1))
            .rposition(|f| matches!(f.elem, Follow::Unary(u) if unary_incr_delta(u).is_some() || u == UnaryOp::Reference))
        {
            self.emit_base_collecting(bctx, term, &follows[..=mid_idx], null_jumps, false)?;
            start_follow = mid_idx + 1;
        } else if let (Some(f0), Term::Ident(id)) = (follows.first(), term) {
            if let Follow::Field(kind, fname) = &f0.elem {
                let sym = self.vm.intern(fname.as_str());
                if self.vm.static_member_names.contains(&sym) {
                    if let Some(owner) = self.try_static_member_owner(bctx, id.as_str(), sym) {
                        let spec_idx = self.static_members.len() as u32;
                        self.static_members.push(StaticMemberSpec {
                            owner: Some(owner),
                            sym,
                            name: intern_static_str(fname.as_str()),
                            from_base_expr: false,
                        });
                        bctx.emit(Op::LoadTypeStatic(spec_idx));
                        start_follow = 1;
                    } else if self.may_have_static_member(bctx, term, &f0.elem) {
                        let ic = self.add_field_ic(fname.as_str());
                        if matches!(kind, PropertyAccessKind::SafeDot | PropertyAccessKind::SafeColon) {
                            let spec = self.add_member_safe(id.as_str(), ic)?;
                            null_jumps.push(bctx.emit(Op::ReadMemberSafe(spec, 0)));
                            start_follow = 1;
                        } else if let Ok(id16) = u16::try_from(self.intern_sym(id.as_str())) {
                            bctx.emit(Op::ReadMember(id16, ic));
                            start_follow = 1;
                        } else {
                            let spec = self.add_member_safe(id.as_str(), ic)?;
                            let j = bctx.emit(Op::ReadMemberSafe(spec, 0));
                            bctx.patch_jump(j, bctx.code.len());
                            start_follow = 1;
                        }
                    }
                }
            }
        }

        let rest = &follows[start_follow..];
        let has_safe = patch_trailing_unary && (!null_jumps.is_empty() || has_safe_nav(rest));
        let mut fused_first = false;
        if start_follow == 0 {
            if let (Term::Ident(id), Some(Follow::Index(ListAccessKind::Normal, idx_expr))) =
                (term, rest.first().map(|f| &f.elem))
            {
                if id == "vars" {
                    self.emit_expr(bctx, idx_expr)?;
                    bctx.emit(Op::GetSrcVarsIndex);
                    fused_first = true;
                }
            }
            if !fused_first {
                self.emit_term(bctx, term)?;
            }
        }

        let skip_point = if has_safe {
            let cut = rest.iter().rposition(|f| !matches!(f.elem, Follow::Unary(UnaryOp::Not | UnaryOp::Neg | UnaryOp::BitNot | UnaryOp::Dereference)))
                .map(|p| p + 1)
                .unwrap_or(0);
            Some(cut)
        } else {
            None
        };
        let mut skip_next = fused_first;
        for (i, fo) in rest.iter().enumerate() {
            if skip_point == Some(i) && !null_jumps.is_empty() {
                let target = bctx.code.len();
                for j in null_jumps.drain(..) {
                    bctx.patch_jump(j, target);
                }
            }
            if skip_next {
                skip_next = false;
                continue;
            }
            if let (Follow::Field(fkind, fname), Some(Follow::Index(ListAccessKind::Normal, idx_expr))) =
                (&fo.elem, rest.get(i + 1).map(|x| &x.elem))
            {
                if fname.as_str() == "vars" && matches!(fkind, PropertyAccessKind::Dot | PropertyAccessKind::Colon) {
                    bctx.emit(Op::KeepExprRoot);
                    self.emit_expr(bctx, idx_expr)?;
                    bctx.emit(Op::GetVarsIndex);
                    skip_next = true;
                    continue;
                }
            }
            match &fo.elem {
                Follow::Field(kind, name) => {
                    if matches!(kind, PropertyAccessKind::SafeDot | PropertyAccessKind::SafeColon) {
                        null_jumps.push(bctx.emit(Op::JumpIfNullKeep(0)));
                    }
                    let ic = self.add_field_ic(name.as_str());
                    bctx.emit(Op::GetField(ic));
                }
                Follow::Index(kind, idx) => {
                    if matches!(kind, ListAccessKind::Safe) {
                        null_jumps.push(bctx.emit(Op::JumpIfNullKeep(0)));
                    }
                    bctx.emit(Op::KeepExprRoot);
                    self.emit_expr(bctx, idx)?;
                    bctx.emit(Op::GetIndex);
                }
                Follow::Call(kind, name, args) => {
                    if matches!(kind, PropertyAccessKind::SafeDot | PropertyAccessKind::SafeColon) {
                        null_jumps.push(bctx.emit(Op::JumpIfNullKeep(0)));
                    }
                    self.emit_method_call(bctx, name.as_str(), args)?;
                }
                Follow::Unary(u) => match u {
                    UnaryOp::Neg => { bctx.emit(Op::Neg); }
                    UnaryOp::Not => { bctx.emit(Op::Not); }
                    UnaryOp::BitNot => { bctx.emit(Op::BitNot); }
                    UnaryOp::Dereference => { bctx.emit(Op::Deref); }
                    _ => return Err(Unsupported("expression follow")),
                },
                Follow::StaticField(name) => {
                    let hint = if i == 0 && start_follow == 0 {
                        if let Term::Ident(id) = term {
                            self.try_ident_decl_ty(bctx, id.as_str())
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    let si = self.static_members.len() as u32;
                    self.static_members.push(StaticMemberSpec {
                        owner: hint,
                        sym: self.vm.intern(name.as_str()),
                        name: intern_static_str(name.as_str()),
                        from_base_expr: true,
                    });
                    bctx.emit(Op::LoadTypeStatic(si));
                }
                Follow::ProcReference(name) => {
                    let si = self.intern_sym(name.as_str());
                    bctx.emit(Op::ProcRef(si));
                }
            }
        }
        Ok(())
    }

    fn interp_field_parts(
        &self,
        e: &'static Expression,
    ) -> Option<(&'static Spanned<Term>, &'static [Spanned<Follow>], PropertyAccessKind, &'static str)> {
        let Expression::Base { term, follow } = e else {
            return None;
        };
        let (last, prefix) = follow.split_last()?;
        let Follow::Field(kind, name) = &last.elem else {
            return None;
        };
        if has_safe_nav(prefix) {
            return None;
        }
        if follow.len() == 1 && is_static_member_candidate(self.vm, &term.elem, &last.elem) {
            return None;
        }
        Some((term, prefix, *kind, name.as_str()))
    }

    fn emit_loop_reset(&mut self, bctx: &mut BlockCtx, reset: &'static [Expression]) -> CResult<()> {
        for e in reset {
            self.emit_expr_discard(bctx, e)?;
            bctx.emit(Op::StmtEnd);
        }
        Ok(())
    }

    fn reset_decl_ty(&mut self, bctx: &BlockCtx, reset: &[Expression]) -> Option<NodeIndex> {
        let Some(Expression::AssignOp { lhs, .. }) = reset.last() else { return None };
        self.expr_decl_ty(bctx, lhs)
    }

    fn expr_decl_ty(&mut self, bctx: &BlockCtx, expr: &Expression) -> Option<NodeIndex> {
        let Expression::Base { term, follow } = expr else { return None };
        let root = self.vm.tree.root().index();
        let ty = match &term.elem {
            Term::Ident(name) if name == "src" => (self.owner_ty != root).then_some(self.owner_ty),
            Term::Ident(name) => self.try_ident_decl_ty(bctx, name),
            Term::GlobalIdent(name) => self.vm.declared_type(root, name),
            Term::Expr(inner) => self.expr_decl_ty(bctx, inner),
            _ => None,
        };
        follow.iter().try_fold(ty?, |ty, part| match &part.elem {
            Follow::Field(PropertyAccessKind::Dot | PropertyAccessKind::Colon, name) => {
                self.vm.declared_type(ty, name)
            }
            _ => None,
        })
    }

    fn try_ident_decl_ty(&mut self, bctx: &BlockCtx, id: &str) -> Option<NodeIndex> {
        if id == "global" {
            return Some(self.vm.tree.root().index());
        }
        if id == "src" {
            return None;
        }
        let sym = self.vm.intern(id);
        if let Some(&ty) = bctx.lexical_types.get(&sym) {
            return ty;
        }
        if let Some(t) = self.vm.declared_type(self.owner_ty, id) {
            return Some(t);
        }
        self.vm.declared_type(self.vm.tree.root().index(), id)
    }

    fn may_have_static_member(&self, bctx: &BlockCtx, term: &Term, follow: &Follow) -> bool {
        if !is_static_member_candidate(self.vm, term, follow) { return false; }
        let (Term::Ident(id), Follow::Field(_, field)) = (term, follow) else { return false };
        let Some(sym) = self.vm.sym_opt(id) else { return true };
        if !bctx.ambiguous.contains(&sym) {
            if let Some(&slot) = bctx.bound_locals.get(&sym) {
                let ty = self.slot_types[slot as usize];
                return ty.zip(self.vm.sym_opt(field)).and_then(|(ty, field)| self.vm.static_owner_sym(ty, field)).is_some();
            }
        }
        true
    }

    fn try_static_member_owner(&mut self, bctx: &BlockCtx, id: &str, member: Sym) -> Option<NodeIndex> {
        let sym = self.vm.intern(id);
        if bctx.ambiguous.contains(&sym) {
            return None;
        }
        if let Some(&slot) = bctx.bound_locals.get(&sym) {
            return self.slot_types[slot as usize].and_then(|t| self.vm.static_owner_sym(t, member));
        }
        if self.owner_ty == self.vm.tree.root().index() || self.global_before_subtype_field(sym) {
            let root = self.vm.tree.root().index();
            return self.vm.declared_type(root, id).and_then(|t| self.vm.static_owner_sym(t, member));
        }
        None
    }

    fn emit_term(&mut self, bctx: &mut BlockCtx, term: &'static Term) -> CResult<()> {
        match term {
            Term::Null => { bctx.emit(Op::LoadNull); }
            Term::Int(i) => { bctx.emit(Op::LoadNum(*i as f32)); }
            Term::Float(x) => { bctx.emit(Op::LoadNum(*x)); }
            Term::String(s) => {
                let k = s.as_ptr() as usize;
                let idx = self.add_const(1, k, |this| {
                    let t = if crate::compiled_cache::ast_pruning_enabled() {
                        crate::text::Text::plain(&text::parse_string_literal(s))
                    } else if let Some(cached) = this.vm.str_cache.get(&k) {
                        cached.clone()
                    } else {
                        let parsed = crate::text::Text::plain(&text::parse_string_literal(s));
                        this.vm.str_cache.insert(k, parsed.clone());
                        parsed
                    };
                    ConstVal::Text(t)
                });
                bctx.emit(Op::LoadConst(idx));
            }
            Term::Resource(r) => {
                let k = r.as_ptr() as usize;
                let idx = self.add_const(2, k, |this| {
                    ConstVal::Resource(this.vm.res_name(intern_static_str(r.as_str())))
                });
                bctx.emit(Op::LoadConst(idx));
            }
            Term::As(t) => {
                let idx = self.add_const(3, t.bits() as usize, |_| ConstVal::As(t.bits() as f32));
                bctx.emit(Op::LoadConst(idx));
            }
            Term::__PROC__ => {
                let root = self.vm.tree.root().index();
                let is_root = self.owner_ty == root;
                let k = (self.owner_ty.index() << 16) ^ (self.proc_idx << 1) ^ (is_root as usize);
                let idx = self.add_const(8, k, |this| {
                    ConstVal::ProcRef(Value::proc_ref_at(
                        if is_root { None } else { Some(this.owner_ty) },
                        this.pname,
                        is_root,
                        Some(this.proc_idx),
                    ))
                });
                bctx.emit(Op::LoadConst(idx));
            }
            Term::__TYPE__ => {
                let root = self.vm.tree.root().index();
                if self.owner_ty == root {
                    bctx.emit(Op::LoadNull);
                } else {
                    let idx = { let ot = self.owner_ty; self.add_const(4, ot.index(), |_| ConstVal::Path(ot)) };
                    bctx.emit(Op::LoadConst(idx));
                }
            }
            Term::__IMPLIED_TYPE__ => { bctx.emit(Op::LoadImplied(false)); }
            Term::Expr(inner) => self.emit_expr(bctx, inner)?,
            Term::Ident(name) => {
                let sym = self.vm.intern(name.as_str());
                if !bctx.ambiguous.contains(&sym) {
                    if let Some(&key) = bctx.bound_statics.get(&sym) {
                        let kidx = key_idx_or_push(&mut self.static_vars, sym, key);
                        bctx.emit(Op::LoadProcStatic(kidx));
                        return Ok(());
                    }
                    if let Some(&slot) = bctx.bound_locals.get(&sym) {
                        bctx.emit(Op::LoadSlot(slot));
                        return Ok(());
                    }
                    match sym {
                        sym::DOT => { bctx.emit(Op::LoadDot); return Ok(()); }
                        sym::SRC => { bctx.emit(Op::LoadSrc); return Ok(()); }
                        sym::USR => { bctx.emit(Op::LoadUsr); return Ok(()); }
                        sym::WORLD => { bctx.emit(Op::LoadWorld); return Ok(()); }
                        sym::ARGS => { bctx.emit(Op::LoadArgs); return Ok(()); }
                        sym::GLOBAL => { bctx.emit(Op::LoadGlobalObj); return Ok(()); }
                        sym::CALLEE => { bctx.emit(Op::LoadCallee); return Ok(()); }
                        sym::CALLER => { bctx.emit(Op::LoadCaller); return Ok(()); }
                        sym if self.global_before_subtype_field(sym) => {
                            let si = self.intern_sym(name.as_str());
                            bctx.emit(Op::LoadGlobal(si));
                            return Ok(());
                        }
                        _ => {}
                    }
                }
                let si = self.intern_sym(name.as_str());
                // Dynamic src, special datums and missing fields still use normal
                // identifier resolution. Common instance reads skip frame lookup.
                let instance = !bctx.ambiguous.contains(&sym) && !self.any_local_syms.contains(&sym)
                    && self.owner_ty != self.vm.tree.root().index()
                    && !self.vm.global_decl_names.contains(&sym) && !self.vm.static_member_names.contains(&sym)
                    && !crate::vm_exec::is_special_read_field_sym(sym);
                bctx.emit(if instance { Op::LoadInstanceVar(si) } else { Op::LoadIdent(si) });
            }
            Term::GlobalIdent(name) => {
                let si = self.intern_sym(name.as_str());
                bctx.emit(Op::LoadGlobal(si));
            }
            Term::Prefab(pf) => {
                let resolved = if pf.path.last().is_some_and(|(_, n)| n == "proc" || n == "verb") && pf.path.len() > 1 {
                    let (group, owner) = pf.path.split_last().unwrap();
                    self.resolve_prefab_path(owner)
                        .map(|t| ConstVal::ProcRef(Value::proc_ref(Some(t), group.1.as_str(), false)))
                } else if pf.path.len() == 1 && pf.path[0].1 == "proc" {
                    Ok(ConstVal::ProcRef(Value::proc_ref(None, "proc", true)))
                } else if let Some(i) = pf.path.iter().position(|(_, n)| n == "proc" || n == "verb") {
                    if i + 1 < pf.path.len() {
                        let pname = intern_static_str(pf.path[i + 1].1.as_str());
                        if i == 0 {
                            if matches!(pf.path[0].0, PathOp::Slash) {
                                Ok(ConstVal::ProcRef(self.vm.declared_proc_ref(None, pname)))
                            } else {
                                Ok(ConstVal::ProcRef(Value::proc_ref(None, pname, false)))
                            }
                        } else {
                            self.resolve_prefab_path(&pf.path[..i])
                                .map(|t| ConstVal::ProcRef(self.vm.declared_proc_ref(Some(t), pname)))
                        }
                    } else {
                        self.resolve_prefab_path(&pf.path).map(ConstVal::Path)
                    }
                } else {
                    self.resolve_prefab_path(&pf.path)
                        .map(|t| match self.vm.path_or_override(t) {
                            Value::Path(t) => ConstVal::Path(t),
                            v => ConstVal::ProcRef(v),
                        })
                        .or_else(|e| {
                            if pf.path.iter().all(|(op, _)| matches!(op, PathOp::Slash)) {
                                self.vm.override_ref_path(&pf.path).map(ConstVal::ProcRef).ok_or(e)
                            } else {
                                Err(e)
                            }
                        })
                };
                match resolved {
                    Ok(val) => {
                        let idx = self.add_const(5, pf.as_ref() as *const Prefab as usize, |_| val);
                        bctx.emit(Op::LoadConst(idx));
                    }
                    Err(e) => {
                        self.emit_runtime_error(bctx, e.msg);
                        bctx.emit(Op::LoadNull);
                    }
                }
            }
            Term::InterpString(lead, parts) => {
                let tpl = self.add_template(lead, parts);
                let pop_scope = parts.len() > 1
                    || parts
                        .iter()
                        .any(|(e, _)| e.as_ref().is_some_and(|ex| self.interp_field_parts(ex).is_some()));
                if pop_scope {
                    bctx.emit(Op::PushInterpScope);
                }
                for (i, (e, _)) in parts.iter().enumerate() {
                    if let Some(e) = e {
                        // Keep receiver alive across interpolation just like AST eval_term.
                        if let Some((iterm, prefix, kind, fname)) = self.interp_field_parts(e) {
                            self.emit_base(bctx, &iterm.elem, prefix)?;
                            bctx.emit(Op::KeepRoot);
                            let safe = matches!(kind, PropertyAccessKind::SafeDot | PropertyAccessKind::SafeColon);
                            let j_null = if safe { Some(bctx.emit(Op::JumpIfNullKeep(0))) } else { None };
                            let ic = self.add_field_ic(fname);
                            bctx.emit(Op::GetField(ic));
                            if let Some(j) = j_null {
                                let target = bctx.code.len();
                                bctx.patch_jump(j, target);
                            }
                        } else {
                            self.emit_expr(bctx, e)?;
                        }
                    } else {
                        bctx.emit(Op::LoadNull);
                    }
                    if e.is_some() && tpl.is_icon_arg(i) {
                        bctx.emit(Op::InterpIcon);
                    } else if i + 1 < parts.len() {
                        bctx.emit(Op::KeepExprRoot);
                    }
                }
                let spec_idx = self.interps.len() as u32;
                self.interps.push(InterpSpec::new(tpl, parts.len(), pop_scope));
                bctx.emit(Op::InterpStr(spec_idx));
            }
            Term::List(items) => {
                if items.is_empty() {
                    bctx.emit(Op::MakeListPos(0));
                    return Ok(());
                }
                if items.len() >= 2 {
                    if let Some(list) = literal_list(items) {
                        let idx = self.literal_lists.len() as u32;
                        self.literal_lists.push(list);
                        bctx.emit(Op::CopyLiteralList(idx));
                        return Ok(());
                    }
                }
                let mut has_assoc = false;
                let mut assoc_flags = Vec::with_capacity(items.len());
                for (i, item) in items.iter().enumerate() {
                    if let Expression::AssignOp { op: AssignOp::Assign, lhs, rhs } = item {
                        has_assoc = true;
                        assoc_flags.push(true);
                        match lhs.as_term() {
                            Some(Term::Ident(name)) => {
                                let idx = self.add_const(6, name.as_ptr() as usize, |_| ConstVal::Text(crate::text::Text::plain(name.as_str())));
                                bctx.emit(Op::LoadConst(idx));
                            }
                            Some(Term::Null) => {
                                let idx = self.add_const(6, "null".as_ptr() as usize, |_| ConstVal::Text(crate::text::Text::plain("null")));
                                bctx.emit(Op::LoadConst(idx));
                            }
                            _ => self.emit_expr(bctx, lhs)?,
                        }
                        bctx.emit(Op::KeepExprRoot);
                        self.emit_expr(bctx, rhs)?;
                    } else {
                        assoc_flags.push(false);
                        self.emit_expr(bctx, item)?;
                    }
                    if i + 1 < items.len() {
                        bctx.emit(Op::KeepExprRoot);
                    }
                }
                if !has_assoc {
                    bctx.emit(Op::MakeListPos(items.len() as u32));
                } else {
                    let idx = self.list_specs.len() as u32;
                    self.list_specs.push(ListSpec { is_alist: false, is_assoc: assoc_flags.into_boxed_slice() });
                    bctx.emit(Op::MakeListSpec(idx));
                }
            }
            Term::Call(name, args) => self.emit_unscoped_call(bctx, name.as_str(), args)?,
            Term::GlobalCall(name, args) => self.emit_global_call(bctx, name.as_str(), args)?,
            Term::SelfCall(args) => {
                if !is_pure_pos_args(args) || args.len() > 240 {
                    let spec = self.emit_named_args(bctx, "", args)?;
                    bctx.emit(Op::CallSelfNamed(spec));
                    return Ok(());
                }
                for (i, a) in args.iter().enumerate() {
                    self.emit_expr(bctx, a)?;
                    if i + 1 < args.len() {
                        bctx.emit(Op::KeepExprRoot);
                    }
                }
                bctx.emit(Op::CallSelfPos(args.len() as u8));
            }
            Term::ParentCall(args) => {
                if args.is_empty() {
                    bctx.emit(Op::CallParentPos(0xFF));
                } else {
                    if !is_pure_pos_args(args) || args.len() > 240 {
                        let spec = self.emit_named_args(bctx, "", args)?;
                        bctx.emit(Op::CallParentNamed(spec));
                        return Ok(());
                    }
                    for (i, a) in args.iter().enumerate() {
                        self.emit_expr(bctx, a)?;
                        if i + 1 < args.len() {
                            bctx.emit(Op::KeepExprRoot);
                        }
                    }
                    bctx.emit(Op::CallParentPos(args.len() as u8));
                }
            }
            Term::NewImplicit { args } => {
                bctx.emit(Op::LoadImplied(true));
                let (count, named) = self.emit_new_args(bctx, args.as_deref(), false)?;
                bctx.emit(named.map_or(Op::NewMiniExpr(count), Op::NewMiniNamed));
            }
            Term::NewPrefab { prefab, args } => {
                let ty = match self.resolve_prefab_path(&prefab.path) {
                    Ok(t) => t,
                    Err(e) => {
                        self.emit_runtime_error(bctx, e.msg);
                        bctx.emit(Op::LoadNull);
                        return Ok(());
                    }
                };
                let (argc, named) = self.emit_new_args(bctx, args.as_deref(), !prefab.vars.is_empty())?;
                let mut overrides = Vec::with_capacity(prefab.vars.len());
                for (i, (vname, ve)) in prefab.vars.iter().enumerate() {
                    self.emit_expr(bctx, ve)?;
                    if i + 1 < prefab.vars.len() {
                        bctx.emit(Op::KeepExprRoot);
                    }
                    overrides.push((self.vm.intern(vname.as_str()), i));
                }
                let idx = self.news.len() as u32;
                self.news.push(NewSpec { ty: Some(ty), argc, named, overrides: overrides.into_boxed_slice() });
                bctx.emit(Op::NewPrefab(idx));
            }
            Term::NewMiniExpr { expr, args } => {
                let sym = self.vm.intern(expr.ident.as_str());
                if sym == sym::DOT {
                    bctx.emit(Op::LoadDot);
                } else if !bctx.ambiguous.contains(&sym) && !bctx.bound_statics.contains_key(&sym) {
                    if let Some(&slot) = bctx.bound_locals.get(&sym) {
                        bctx.emit(Op::LoadSlot(slot));
                    } else {
                        let si = self.intern_sym(expr.ident.as_str());
                        bctx.emit(Op::LoadIdent(si));
                    }
                } else {
                    let si = self.intern_sym(expr.ident.as_str());
                    bctx.emit(Op::LoadIdent(si));
                }
                for field in &expr.fields {
                    bctx.emit(Op::GetField(self.add_field_ic(field.ident.as_str())));
                }
                bctx.emit(Op::KeepExprRoot);
                let (count, named) = self.emit_new_args(bctx, args.as_deref(), false)?;
                bctx.emit(named.map_or(Op::NewMiniExpr(count), Op::NewMiniNamed));
            }
            Term::Locate { args, .. } if args.len() == 3 && is_pure_pos_args(args) => {
                for (i, arg) in args.iter().enumerate() {
                    self.emit_expr(bctx, arg)?;
                    if i + 1 < args.len() {
                        bctx.emit(Op::KeepExprRoot);
                    }
                }
                bctx.emit(Op::LocateCoords);
            }
            Term::Pick(choices) => {
                match choices.len() {
                    0 => { bctx.emit(Op::LoadNull); }
                    1 => {
                        self.emit_expr(bctx, &choices[0].1)?;
                        bctx.emit(Op::PickOne);
                    }
                    n => {
                        if choices.iter().any(|(w, _)| w.is_some()) {
                            for (weight, _) in choices {
                                if let Some(weight) = weight {
                                    self.emit_expr(bctx, weight)?;
                                } else {
                                    bctx.emit(Op::LoadNum(100.0));
                                }
                            }
                            bctx.emit(Op::PickWeighted(n as u32));
                        } else {
                            bctx.emit(Op::PickBranch(n as u32));
                        }
                        let table = bctx.code.len();
                        bctx.code.resize(table + n, Op::Jump(0));
                        let mut exits = Vec::with_capacity(n - 1);
                        for (i, (_, expr)) in choices.iter().enumerate() {
                            bctx.patch_jump(table + i, bctx.code.len());
                            self.emit_expr(bctx, expr)?;
                            if i + 1 < n { exits.push(bctx.emit(Op::Jump(0))); }
                        }
                        for exit in exits { bctx.patch_jump(exit, bctx.code.len()); }
                    }
                }
            }
            Term::Locate { args, in_list } if (1..=2).contains(&args.len()) && is_pure_pos_args(args)
                && (args.len() == 1 || in_list.is_none()) => {
                self.emit_expr(bctx, &args[0])?;
                bctx.emit(Op::KeepExprRoot);
                let container = in_list.as_deref().or_else(|| args.get(1));
                if let Some(e) = container { self.emit_expr(bctx, e)?; }
                bctx.emit(Op::Locate(container.is_some()));
            }
            Term::DynamicCall(target, args) => {
                let selector = self.emit_named_args(bctx, "", target)?;
                bctx.emit(Op::SaveArgs(selector));
                let spec = self.emit_named_args(bctx, "", args)?;
                bctx.emit(Op::DynamicCall(spec));
            }
            Term::ExternalCall { library, function, args } => {
                if let Some(lib) = library {
                    self.emit_expr(bctx, lib)?;
                    bctx.emit(Op::ExternalLibrary);
                }
                self.emit_expr(bctx, function)?;
                bctx.emit(Op::ExternalTarget(library.is_some()));
                let spec = self.emit_named_args(bctx, "", args)?;
                bctx.emit(Op::ExternalCall(spec));
            }
            Term::Locate { args, in_list } if args.is_empty() => {
                bctx.emit(Op::LoadImplied(false));
                if let Some(e) = in_list { self.emit_expr(bctx, e)?; }
                bctx.emit(Op::Locate(in_list.is_some()));
            }
            Term::Locate { args, in_list } => {
                bctx.emit(Op::LoadImplied(false));
                let args = self.emit_named_args(bctx, "", args)?;
                if let Some(container) = in_list {
                    bctx.emit(Op::LocateArgsIn(args));
                    let coords = bctx.emit(Op::JumpIfFalse(0));
                    self.emit_expr(bctx, container)?;
                    bctx.emit(Op::Locate(true));
                    bctx.patch_jump(coords, bctx.code.len());
                } else {
                    bctx.emit(Op::LocateArgs(args));
                }
            }
            Term::Input { args, input_type, in_list } => {
                let arg_spec = self.emit_named_args(bctx, "", args)?;
                if let Some(list_expr) = in_list {
                    self.emit_expr(bctx, list_expr)?;
                }
                let spec_idx = self.inputs.len() as u32;
                self.inputs.push(InputSpec {
                    input_type: *input_type,
                    has_in_list: in_list.is_some(),
                    arg_spec,
                });
                bctx.emit(Op::Input(spec_idx));
            }
        }
        Ok(())
    }

    fn emit_new_implicit(&mut self, bctx: &mut BlockCtx, args: Option<&'static [Expression]>, ty: NodeIndex) -> CResult<()> {
        let (argc, named) = self.emit_new_args(bctx, args, false)?;
        let idx = self.news.len() as u32;
        self.news.push(NewSpec { ty: Some(ty), argc, named, overrides: Box::new([]) });
        bctx.emit(Op::NewImplicit(idx));
        Ok(())
    }

    fn emit_new_args(&mut self, bctx: &mut BlockCtx, args: Option<&'static [Expression]>, has_overrides: bool) -> CResult<(u8, Option<u32>)> {
        let args = args.unwrap_or_default();
        if !is_pure_pos_args(args) || args.len() > 240 {
            return Ok((0, Some(self.emit_named_args(bctx, "", args)?)));
        }
        for (i, e) in args.iter().enumerate() {
            self.emit_expr(bctx, e)?;
            if i + 1 < args.len() || has_overrides { bctx.emit(Op::KeepExprRoot); }
        }
        Ok((args.len() as u8, None))
    }

    // Compile fixed named arguments in source order; arglist() expands at runtime.
    fn emit_named_args(&mut self, bctx: &mut BlockCtx, name: &'static str, args: &'static [Expression]) -> CResult<u32> {
        let spread = |arg: &'static Expression| match arg.as_term() {
            Some(Term::Call(n, inner)) if n == "arglist" && inner.len() == 1 => Some(&inner[0]),
            _ => None,
        };
        let expanding = args.iter().any(|e| spread(e).is_some());
        let mut keys = (!expanding).then(|| Vec::with_capacity(args.len()));
        if expanding { bctx.emit(Op::BeginArgs); }
        for arg in args {
            if let Some(list) = spread(arg) {
                self.emit_expr(bctx, list)?;
                bctx.emit(Op::SpreadArgs);
                continue;
            }
            let (key, expr) = match arg {
                Expression::AssignOp { op: AssignOp::Assign, lhs, rhs } => match lhs.as_term() {
                    Some(Term::Ident(n)) => (Some(n.as_str()), rhs.as_ref()),
                    Some(Term::String(n)) => (Some(n.as_str()), rhs.as_ref()),
                    _ => (None, arg),
                },
                _ => (None, arg),
            };
            self.emit_expr(bctx, expr)?;
            bctx.emit(Op::KeepExprRoot);
            if let Some(keys) = &mut keys {
                keys.push(key.map(intern_static_str));
            } else {
                bctx.emit(Op::AppendArg(key.map_or(0, |k| self.intern_sym(k) + 1)));
            }
        }
        let index = self.named_calls.len() as u32;
        self.named_calls.push(NamedCallSpec {
            sym: self.vm.intern(name), name: intern_static_str(name), keys: keys.map(Vec::into_boxed_slice),
        });
        Ok(index)
    }

    fn emit_method_call(&mut self, bctx: &mut BlockCtx, name: &'static str, args: &'static [Expression]) -> CResult<()> {
        if is_pure_pos_args(args) && args.len() < 240 {
            if !args.is_empty() {
                bctx.emit(Op::KeepExprRoot);
            }
            for (i, a) in args.iter().enumerate() {
                self.emit_expr(bctx, a)?;
                if i + 1 < args.len() {
                    bctx.emit(Op::KeepExprRoot);
                }
            }
            let ic = self.add_call_ic(name);
            bctx.emit(Op::CallProcPos(pack_u24_u8(ic, args.len() as u8)));
            return Ok(());
        }
        bctx.emit(Op::KeepExprRoot);
        let idx = self.emit_named_args(bctx, name, args)?;
        bctx.emit(Op::CallProcNamed(idx));
        Ok(())
    }

    fn emit_global_call(&mut self, bctx: &mut BlockCtx, name: &'static str, args: &'static [Expression]) -> CResult<()> {
        let sym = self.vm.intern(name);
        if is_pure_pos_args(args) && args.len() < 240 {
            for (i, a) in args.iter().enumerate() {
                self.emit_expr(bctx, a)?;
                if i + 1 < args.len() {
                    bctx.emit(Op::KeepExprRoot);
                }
            }
            if !self.vm.root_user_procs.contains_key(&sym) {
                if let Some(op) = try_native_op(name, args.len()) {
                    bctx.emit(Op::CallNative(op, args.len() as u8));
                    return Ok(());
                }
                let si = self.intern_sym(name);
                bctx.emit(Op::CallBuiltinSlice(pack_u24_u8(si, args.len() as u8)));
                return Ok(());
            }
            let ic = self.add_global_call_ic(name);
            bctx.emit(Op::CallGlobalPos(pack_u24_u8(ic, args.len() as u8)));
            return Ok(());
        }
        let idx = self.emit_named_args(bctx, name, args)?;
        bctx.emit(Op::CallGlobalNamed(idx));
        Ok(())
    }

    fn emit_unscoped_call(&mut self, bctx: &mut BlockCtx, name: &'static str, args: &'static [Expression]) -> CResult<()> {
        match (name, args.len()) {
            ("issaved", 1) => {
                if let Expression::Base { term, follow } = &args[0] {
                    let start = bctx.code.len();
                    if !has_safe_nav(follow) && self.emit_place(bctx, &term.elem, follow, None).is_ok() {
                        bctx.emit(Op::IsSavedPlace);
                        return Ok(());
                    }
                    bctx.code.truncate(start);
                }
                let idx = self.add_expr(&args[0]);
                bctx.emit(Op::AstIssaved(idx));
                return Ok(());
            }
            ("istype", 1) => {
                self.emit_expr(bctx, &args[0])?;
                let idx = self.add_expr(&args[0]);
                bctx.emit(Op::IsTypeDeclared(idx));
                return Ok(());
            }
            ("initial", 1) => {
                let mut arg = &args[0];
                loop {
                    match arg.as_term() {
                        Some(Term::Expr(inner)) => arg = inner,
                        Some(Term::Call(n, inner)) if n == "arglist" && inner.len() == 1 => {
                            arg = match inner[0].as_term() {
                                Some(Term::List(items)) if items.len() == 1 => &items[0],
                                _ => &inner[0],
                            };
                        }
                        _ => break,
                    }
                }
                if let Expression::Base { term, follow } = arg {
                    if let Some((last, prefix)) = follow.split_last() {
                        if let Follow::Field(_, name) = &last.elem {
                            self.emit_base(bctx, &term.elem, prefix)?;
                            bctx.emit(Op::InitialField(self.intern_sym(name.as_str())));
                            return Ok(());
                        }
                        if let Follow::Index(_, idx) = &last.elem {
                            self.emit_base(bctx, &term.elem, prefix)?;
                            bctx.emit(Op::KeepExprRoot);
                            self.emit_expr(bctx, idx)?;
                            bctx.emit(Op::InitialIndex);
                            return Ok(());
                        }
                    } else if let Term::Ident(name) = &term.elem {
                        bctx.emit(Op::InitialIdent(self.intern_sym(name.as_str())));
                        return Ok(());
                    }
                }
                return self.emit_expr(bctx, arg);
            }
            ("nameof", 1) => {
                let mut arg = &args[0];
                let name = loop {
                    let Expression::Base { term, follow } = arg else { break None };
                    if let Some(last) = follow.last() {
                        break match &last.elem {
                            Follow::Field(_, n) | Follow::StaticField(n) | Follow::ProcReference(n)
                            | Follow::Call(PropertyAccessKind::Scope, n, _) => Some(n.as_str()),
                            _ => None,
                        };
                    }
                    match &term.elem {
                        Term::Expr(e) => arg = e,
                        Term::Ident(n) => break Some(n.as_str()),
                        Term::Prefab(p) => break Some(p.path.last().map_or("", |(_, n)| n.as_str())),
                        _ => break None,
                    }
                };
                if let Some(name) = name {
                    let idx = self.add_const(6, name.as_ptr() as usize, |_| ConstVal::Text(text::Text::plain(name)));
                    bctx.emit(Op::LoadConst(idx));
                    return Ok(());
                }
                return self.emit_expr(bctx, arg);
            }
            ("text", n) if n > 1 => {
                if let Some(Term::InterpString(lead, parts)) = args[0].as_term() {
                    let tpl = self.add_template(lead, parts);
                    let pop_scope = parts.len() > 1;
                    if pop_scope {
                        bctx.emit(Op::PushInterpScope);
                    }
                    let mut extra = args[1..].iter();
                    for (i, (e, _)) in parts.iter().enumerate() {
                        if let Some(arg_e) = e.as_ref().or_else(|| extra.next()) {
                            self.emit_expr(bctx, arg_e)?;
                        } else {
                            bctx.emit(Op::LoadNull);
                        }
                        if tpl.is_icon_arg(i) {
                            bctx.emit(Op::InterpIcon);
                        } else if i + 1 < parts.len() {
                            bctx.emit(Op::KeepExprRoot);
                        }
                    }
                    let spec_idx = self.interps.len() as u32;
                    self.interps.push(InterpSpec::new(tpl, parts.len(), pop_scope));
                    bctx.emit(Op::PlainText(spec_idx));
                    return Ok(());
                }
            }
            ("alist", _) => {
                let mut assoc_flags = Vec::with_capacity(args.len());
                for (i, item) in args.iter().enumerate() {
                    if let Expression::AssignOp { op: AssignOp::Assign, lhs, rhs } = item {
                        assoc_flags.push(true);
                        match lhs.as_term() {
                            Some(Term::Ident(n)) => {
                                let idx = self.add_const(6, n.as_ptr() as usize, |_| ConstVal::Text(crate::text::Text::plain(n.as_str())));
                                bctx.emit(Op::LoadConst(idx));
                            }
                            Some(Term::Null) => {
                                let idx = self.add_const(6, "null".as_ptr() as usize, |_| ConstVal::Text(crate::text::Text::plain("null")));
                                bctx.emit(Op::LoadConst(idx));
                            }
                            _ => self.emit_expr(bctx, lhs)?,
                        }
                        bctx.emit(Op::KeepExprRoot);
                        self.emit_expr(bctx, rhs)?;
                    } else {
                        assoc_flags.push(false);
                        self.emit_expr(bctx, item)?;
                    }
                    if i + 1 < args.len() {
                        bctx.emit(Op::KeepExprRoot);
                    }
                }
                let idx = self.list_specs.len() as u32;
                self.list_specs.push(ListSpec { is_alist: true, is_assoc: assoc_flags.into_boxed_slice() });
                bctx.emit(Op::MakeListSpec(idx));
                return Ok(());
            }
            (name, n) if n >= 2 && !has_arglist(args) => {
                if let Some(op) = predicate_native_op(name) {
                    let mut jumps = Vec::with_capacity(args.len() - 1);
                    for (i, arg) in args.iter().enumerate() {
                        self.emit_expr(bctx, arg)?;
                        bctx.emit(Op::CallNative(op, 1));
                        if i + 1 < args.len() {
                            jumps.push(bctx.emit(Op::JumpIfFalseKeep(0)));
                        }
                    }
                    let end = bctx.code.len();
                    for j in jumps {
                        bctx.patch_jump(j, end);
                    }
                    return Ok(());
                }
            }
            _ => {}
        }

        let sym = self.vm.intern(name);
        if is_pure_pos_args(args) && args.len() < 240 {
            for (i, a) in args.iter().enumerate() {
                self.emit_expr(bctx, a)?;
                if i + 1 < args.len() {
                    bctx.emit(Op::KeepExprRoot);
                }
            }
            // Neither user procs nor (when inside a type) builtin methods can match this name.
            let root_idx = self.vm.tree.root().index();
            if !self.vm.user_proc_names.contains(&sym)
                && !(self.owner_ty != root_idx && self.vm.builtin_method_names.contains(&sym))
            {
                if let Some(op) = try_native_op(name, args.len()) {
                    bctx.emit(Op::CallNative(op, args.len() as u8));
                    return Ok(());
                }
                let si = self.intern_sym(name);
                bctx.emit(Op::CallBuiltinSlice(pack_u24_u8(si, args.len() as u8)));
                return Ok(());
            }
            if self.can_devirtualize_unscoped_to_global(name, sym) {
                let ic = self.add_global_call_ic(name);
                bctx.emit(Op::CallGlobalPos(pack_u24_u8(ic, args.len() as u8)));
                return Ok(());
            }
            let ic = self.add_unscoped_call_ic(name);
            bctx.emit(Op::CallUnscopedPos(pack_u24_u8(ic, args.len() as u8)));
            return Ok(());
        }
        let idx = self.emit_named_args(bctx, name, args)?;
        bctx.emit(Op::CallUnscopedNamed(idx));
        Ok(())
    }
}

fn key_idx_or_push(vars: &mut Vec<StaticVarSpec>, sym: Sym, key: usize) -> u32 {
    if let Some(pos) = vars.iter().position(|s| s.key == key && s.sym == sym) {
        return pos as u32;
    }
    unreachable!("bound static key must be registered first");
}

fn is_static_member_candidate(vm: &Vm, term: &Term, follow0: &Follow) -> bool {
    if let (Term::Ident(_), Follow::Field(_, name)) = (term, follow0) {
        if let Some(sym) = vm.sym_opt(name.as_str()) {
            return vm.static_member_names.contains(&sym);
        }
    }
    false
}

fn has_safe_nav(follow: &[Spanned<Follow>]) -> bool {
    follow.iter().any(|f| matches!(
        f.elem,
        Follow::Field(PropertyAccessKind::SafeDot | PropertyAccessKind::SafeColon, _)
        | Follow::Call(PropertyAccessKind::SafeDot | PropertyAccessKind::SafeColon, ..)
        | Follow::Index(ListAccessKind::Safe, _)
    ))
}

fn expr_uses_implied(e: &Expression) -> bool {
    match e {
        Expression::Base { term, follow } => {
            term_uses_implied(&term.elem)
                || follow.iter().any(|f| match &f.elem {
                    Follow::Index(_, idx) => expr_uses_implied(idx),
                    Follow::Call(_, _, args) => args.iter().any(expr_uses_implied),
                    _ => false,
                })
        }
        Expression::BinaryOp { lhs, rhs, .. } | Expression::AssignOp { lhs, rhs, .. } => {
            expr_uses_implied(lhs) || expr_uses_implied(rhs)
        }
        Expression::TernaryOp { cond, if_, else_ } => {
            expr_uses_implied(cond) || expr_uses_implied(if_) || expr_uses_implied(else_)
        }
    }
}

fn term_uses_implied(t: &Term) -> bool {
    match t {
        Term::NewImplicit { .. } | Term::__IMPLIED_TYPE__ => true,
        Term::Locate { args, in_list } => {
            // An omitted type or an arglist() that expands to no arguments
            // can use the assignment's declared type.
            args.is_empty() || !is_pure_pos_args(args) || args.iter().any(expr_uses_implied)
                || in_list.as_ref().is_some_and(|e| expr_uses_implied(e))
        }
        Term::Call(n, args) | Term::GlobalCall(n, args) => {
            (n == "astype" && args.len() == 1) || args.iter().any(expr_uses_implied)
        }
        Term::SelfCall(args) | Term::ParentCall(args) | Term::List(args) => args.iter().any(expr_uses_implied),
        Term::Expr(inner) => expr_uses_implied(inner),
        Term::InterpString(_, parts) => parts.iter().any(|(e, _)| e.as_ref().is_some_and(expr_uses_implied)),
        Term::NewPrefab { args, prefab } => args.as_ref().is_some_and(|a| a.iter().any(expr_uses_implied))
            || prefab.vars.iter().any(|(_, e)| expr_uses_implied(e)),
        Term::NewMiniExpr { args, .. } => args.as_ref().is_some_and(|a| a.iter().any(expr_uses_implied)),
        Term::ExternalCall { library, function, args } => library.as_deref().is_some_and(expr_uses_implied)
            || expr_uses_implied(function) || args.iter().any(expr_uses_implied),
        Term::DynamicCall(a, b) => a.iter().any(expr_uses_implied) || b.iter().any(expr_uses_implied),
        Term::Input { args, in_list, .. } => {
            args.iter().any(expr_uses_implied) || in_list.as_ref().is_some_and(|e| expr_uses_implied(e))
        }
        Term::Pick(choices) => choices.iter().any(|(w, e)| w.as_ref().is_some_and(expr_uses_implied) || expr_uses_implied(e)),
        _ => false,
    }
}

fn has_savefile_source_shape(e: &Expression) -> bool {
    let Expression::Base { term, follow } = e else { return false };
    matches!(term.elem, Term::Ident(_) | Term::GlobalIdent(_))
        && follow.iter().all(|f| matches!(f.elem, Follow::Field(..) | Follow::Index(..)))
}

fn is_provably_numeric_range_ident(bctx: &BlockCtx, vm: &Vm, e: &Expression) -> bool {
    let Expression::Base { term, follow } = e else { return false };
    if !follow.is_empty() {
        return false;
    }
    let Term::Ident(name) = &term.elem else { return false };
    let Some(sym) = vm.sym_opt(name.as_str()) else { return false };
    bctx.numeric_range_vars.contains(&sym)
        && !bctx.ambiguous.contains(&sym)
        && !bctx.bound_statics.contains_key(&sym)
}

fn is_provably_numeric_expr(bctx: &BlockCtx, vm: &Vm, e: &Expression) -> bool {
    match e {
        Expression::Base { term, follow } => {
            let base_num = match &term.elem {
                Term::Int(_) | Term::Float(_) => true,
                Term::Expr(inner) => is_provably_numeric_expr(bctx, vm, inner),
                Term::Ident(name) => vm.sym_opt(name.as_str()).is_some_and(|sym| {
                    bctx.numeric_range_vars.contains(&sym)
                        && !bctx.ambiguous.contains(&sym)
                        && !bctx.bound_statics.contains_key(&sym)
                }),
                _ => false,
            };
            base_num
                && follow.iter().all(|f| {
                    matches!(
                        f.elem,
                        Follow::Unary(UnaryOp::Neg | UnaryOp::Not | UnaryOp::BitNot)
                    )
                })
        }
        Expression::BinaryOp { op, lhs, rhs } => {
            !matches!(op, BinaryOp::In | BinaryOp::To)
                && is_provably_numeric_expr(bctx, vm, lhs)
                && is_provably_numeric_expr(bctx, vm, rhs)
        }
        Expression::TernaryOp { cond, if_, else_ } => {
            is_provably_numeric_expr(bctx, vm, cond)
                && is_provably_numeric_expr(bctx, vm, if_)
                && is_provably_numeric_expr(bctx, vm, else_)
        }
        Expression::AssignOp { .. } => false,
    }
}

fn expr_mentions_ident(e: &Expression, target: &str) -> bool {
    match e {
        Expression::Base { term, follow } => {
            term_mentions_ident(&term.elem, target)
                || follow.iter().any(|f| match &f.elem {
                    Follow::Index(_, idx) => expr_mentions_ident(idx, target),
                    Follow::Call(_, _, args) => args.iter().any(|a| expr_mentions_ident(a, target)),
                    _ => false,
                })
        }
        Expression::BinaryOp { lhs, rhs, .. } | Expression::AssignOp { lhs, rhs, .. } => {
            expr_mentions_ident(lhs, target) || expr_mentions_ident(rhs, target)
        }
        Expression::TernaryOp { cond, if_, else_ } => {
            expr_mentions_ident(cond, target)
                || expr_mentions_ident(if_, target)
                || expr_mentions_ident(else_, target)
        }
    }
}

fn term_mentions_ident(t: &Term, target: &str) -> bool {
    match t {
        Term::Ident(name) => name.as_str() == target,
        Term::Expr(inner) => expr_mentions_ident(inner, target),
        Term::Call(_, args) | Term::GlobalCall(_, args) | Term::SelfCall(args)
        | Term::ParentCall(args) | Term::List(args) => args.iter().any(|a| expr_mentions_ident(a, target)),
        Term::InterpString(_, parts) => parts.iter().any(|(e, _)| e.as_ref().is_some_and(|x| expr_mentions_ident(x, target))),
        Term::NewImplicit { args } | Term::NewMiniExpr { args, .. } => {
            args.as_ref().is_some_and(|a| a.iter().any(|x| expr_mentions_ident(x, target)))
        }
        Term::NewPrefab { prefab, args } => {
            args.as_ref().is_some_and(|a| a.iter().any(|x| expr_mentions_ident(x, target)))
                || prefab.vars.iter().any(|(_, e)| expr_mentions_ident(e, target))
        }
        Term::Locate { args, in_list } | Term::Input { args, in_list, .. } => {
            args.iter().any(|x| expr_mentions_ident(x, target))
                || in_list.as_ref().is_some_and(|e| expr_mentions_ident(e, target))
        }
        Term::Pick(choices) => choices.iter().any(|(w, e)| {
            w.as_ref().is_some_and(|x| expr_mentions_ident(x, target)) || expr_mentions_ident(e, target)
        }),
        Term::DynamicCall(a, b) => {
            a.iter().any(|x| expr_mentions_ident(x, target)) || b.iter().any(|x| expr_mentions_ident(x, target))
        }
        Term::ExternalCall { library, function, args } => {
            library.as_deref().is_some_and(|x| expr_mentions_ident(x, target))
                || expr_mentions_ident(function, target)
                || args.iter().any(|x| expr_mentions_ident(x, target))
        }
        _ => false,
    }
}

fn block_mutates_ident(block: &[Spanned<Statement>], target: &str) -> bool {
    block.iter().any(|s| stmt_mutates_ident(&s.elem, target))
}

fn stmt_mutates_ident(stmt: &Statement, target: &str) -> bool {
    match stmt {
        Statement::Expr(e) | Statement::Throw(e) | Statement::Del(e) => expr_mutates_ident(e, target),
        Statement::Return(e) | Statement::Crash(e) => e.as_ref().is_some_and(|x| expr_mutates_ident(x, target)),
        Statement::Var(v) => v.name.as_str() == target || v.value.as_ref().is_some_and(|x| expr_mutates_ident(x, target)),
        Statement::Vars(vs) => vs.iter().any(|v| v.name.as_str() == target || v.value.as_ref().is_some_and(|x| expr_mutates_ident(x, target))),
        Statement::If { arms, else_arm } => {
            arms.iter().any(|(c, b)| expr_mutates_ident(&c.elem, target) || block_mutates_ident(b, target))
                || else_arm.as_ref().is_some_and(|b| block_mutates_ident(b, target))
        }
        Statement::While { condition, block } => expr_mutates_ident(condition, target) || block_mutates_ident(block, target),
        Statement::DoWhile { block, condition } => block_mutates_ident(block, target) || expr_mutates_ident(&condition.elem, target),
        Statement::ForInfinite { block } | Statement::Block(block) | Statement::Label { block, .. } => block_mutates_ident(block, target),
        Statement::ForLoop { init, test, inc, block } => {
            init.as_deref().is_some_and(|s| stmt_mutates_ident(s, target))
                || test.as_deref().is_some_and(|e| expr_mutates_ident(e, target))
                || inc.as_deref().is_some_and(|s| stmt_mutates_ident(s, target))
                || block_mutates_ident(block, target)
        }
        Statement::ForList(fl) => {
            fl.name.as_str() == target
                || fl.in_list.as_ref().is_some_and(|e| expr_mutates_ident(e, target))
                || block_mutates_ident(&fl.block, target)
        }
        Statement::ForKeyValue(kv) => {
            kv.key.as_str() == target
                || kv.value.as_str() == target
                || kv.in_list.as_ref().is_some_and(|e| expr_mutates_ident(e, target))
                || block_mutates_ident(&kv.block, target)
        }
        Statement::ForRange(fr) => {
            fr.name.as_str() == target
                || expr_mutates_ident(&fr.start, target)
                || expr_mutates_ident(&fr.end, target)
                || fr.step.as_ref().is_some_and(|e| expr_mutates_ident(e, target))
                || block_mutates_ident(&fr.block, target)
        }
        Statement::Switch { input, cases, default } => {
            expr_mutates_ident(input, target)
                || cases.iter().any(|(cl, b)| {
                    cl.elem.iter().any(|c| match c {
                        Case::Exact(e) => expr_mutates_ident(e, target),
                        Case::Range(a, b) => expr_mutates_ident(a, target) || expr_mutates_ident(b, target),
                    }) || block_mutates_ident(b, target)
                })
                || default.as_ref().is_some_and(|b| block_mutates_ident(b, target))
        }
        Statement::TryCatch { try_block, catch_params, catch_block } => {
            block_mutates_ident(try_block, target)
                || catch_params.iter().any(|p| p.last().is_some_and(|n| n.as_str() == target))
                || block_mutates_ident(catch_block, target)
        }
        Statement::Spawn { delay, block } => {
            delay.as_ref().is_some_and(|e| expr_mutates_ident(e, target)) || block_mutates_ident(block, target)
        }
        _ => false,
    }
}

fn is_plain_ident_expr(e: &Expression, target: &str) -> bool {
    match e {
        Expression::Base { term, follow } if follow.is_empty() => match &term.elem {
            Term::Ident(name) => name.as_str() == target,
            Term::Expr(inner) => is_plain_ident_expr(inner, target),
            _ => false,
        },
        _ => false,
    }
}

fn expr_mutates_ident(e: &Expression, target: &str) -> bool {
    match e {
        Expression::AssignOp { lhs, rhs, .. } => {
            is_plain_ident_expr(lhs, target) || expr_mutates_ident(lhs, target) || expr_mutates_ident(rhs, target)
        }
        Expression::BinaryOp { op, lhs, rhs } => {
            if matches!(op, BinaryOp::RShift) && is_plain_ident_expr(rhs, target) {
                return true;
            }
            expr_mutates_ident(lhs, target) || expr_mutates_ident(rhs, target)
        }
        Expression::TernaryOp { cond, if_, else_ } => {
            expr_mutates_ident(cond, target) || expr_mutates_ident(if_, target) || expr_mutates_ident(else_, target)
        }
        Expression::Base { term, follow } => {
            if matches!(&term.elem, Term::Ident(name) if name.as_str() == target) {
                if let Some(first) = follow.first() {
                    if matches!(
                        first.elem,
                        Follow::Unary(
                            UnaryOp::PreIncr
                                | UnaryOp::PostIncr
                                | UnaryOp::PreDecr
                                | UnaryOp::PostDecr
                                | UnaryOp::Reference
                        )
                    ) {
                        return true;
                    }
                }
            }
            term_mutates_ident(&term.elem, target)
                || follow.iter().any(|f| match &f.elem {
                    Follow::Index(_, idx) => expr_mutates_ident(idx, target),
                    Follow::Call(_, _, args) => args.iter().any(|a| expr_mutates_ident(a, target)),
                    _ => false,
                })
        }
    }
}

fn term_mutates_ident(t: &Term, target: &str) -> bool {
    match t {
        Term::Expr(inner) => expr_mutates_ident(inner, target),
        Term::Call(_, args) | Term::GlobalCall(_, args) | Term::SelfCall(args)
        | Term::ParentCall(args) | Term::List(args) => args.iter().any(|a| expr_mutates_ident(a, target)),
        Term::InterpString(_, parts) => parts.iter().any(|(e, _)| e.as_ref().is_some_and(|x| expr_mutates_ident(x, target))),
        Term::NewImplicit { args } | Term::NewMiniExpr { args, .. } => {
            args.as_ref().is_some_and(|a| a.iter().any(|x| expr_mutates_ident(x, target)))
        }
        Term::NewPrefab { prefab, args } => {
            args.as_ref().is_some_and(|a| a.iter().any(|x| expr_mutates_ident(x, target)))
                || prefab.vars.iter().any(|(_, e)| expr_mutates_ident(e, target))
        }
        Term::Locate { args, in_list } | Term::Input { args, in_list, .. } => {
            args.iter().any(|x| expr_mutates_ident(x, target))
                || in_list.as_ref().is_some_and(|e| expr_mutates_ident(e, target))
        }
        Term::Pick(choices) => choices.iter().any(|(w, e)| {
            w.as_ref().is_some_and(|x| expr_mutates_ident(x, target)) || expr_mutates_ident(e, target)
        }),
        Term::DynamicCall(a, b) => {
            a.iter().any(|x| expr_mutates_ident(x, target)) || b.iter().any(|x| expr_mutates_ident(x, target))
        }
        Term::ExternalCall { library, function, args } => {
            library.as_deref().is_some_and(|x| expr_mutates_ident(x, target))
                || expr_mutates_ident(function, target)
                || args.iter().any(|x| expr_mutates_ident(x, target))
        }
        _ => false,
    }
}

fn unary_incr_delta(u: UnaryOp) -> Option<i8> {
    match u {
        UnaryOp::PreIncr => Some(1),
        UnaryOp::PostIncr => Some(2),
        UnaryOp::PreDecr => Some(-1),
        UnaryOp::PostDecr => Some(-2),
        _ => None,
    }
}

/// Describe a constant list without constructing it or evaluating user code.
/// Prefix lengths keep nested lists and associations distinct. Unknown
/// expressions stay on the existing runtime path.
pub(crate) fn list_template(items: &[Expression], constructor: bool) -> Option<crate::value::ListTemplate> {
    use crate::value::{ListTemplate, ListToken as Token};

    fn append_value(expr: &Expression, out: &mut Vec<Token>) -> Option<()> {
        match expr.as_term() {
            Some(Term::Expr(inner)) => return append_value(inner, out),
            Some(Term::List(items)) => {
                out.push(Token::List(items.len()));
                for item in items { append_list_item(item, out)?; }
            }
            Some(Term::Resource(path)) => out.push(Token::Resource(path.clone())),
            Some(Term::Prefab(p)) if p.vars.is_empty() && p.path.iter().all(|(op, _)| *op == PathOp::Slash) => {
                out.push(Token::Path(p.path.iter().map(|(_, name)| name.clone()).collect()));
            }
            _ => out.push(match try_fold_const(expr)? {
                FoldVal::Null => Token::Null,
                FoldVal::Num(n) => Token::Number(crate::value::num_key_bits(n)),
                FoldVal::Str(s) => Token::Text(s),
            }),
        }
        Some(())
    }

    fn append_list_item(expr: &Expression, out: &mut Vec<Token>) -> Option<()> {
        if let Expression::AssignOp { op: AssignOp::Assign, lhs, rhs } = expr {
            out.push(Token::Association);
            match lhs.as_term() {
                Some(Term::Ident(s)) => out.push(Token::Text(s.to_string())),
                Some(Term::Null) => out.push(Token::Text("null".into())),
                _ => append_value(lhs, out)?,
            }
            return append_value(rhs, out);
        }
        append_value(expr, out)
    }

    let mut tokens = Vec::with_capacity(items.len() + 1);
    tokens.push(if constructor { Token::Constructor(items.len()) } else { Token::List(items.len()) });
    for item in items {
        if constructor {
            append_value(item, &mut tokens)?;
        } else {
            append_list_item(item, &mut tokens)?;
        }
    }
    Some(ListTemplate(tokens))
}

// Only immutable scalars go in the prototype. Every evaluation copies the
// item vector and associations. Nested list expressions build their own lists.
pub(crate) fn literal_list(items: &[Expression]) -> Option<DmList> {
    fn scalar(expr: &Expression) -> Option<Value> {
        let Expression::Base { term, follow } = expr else { return None };
        let value = match &term.elem {
            Term::Null => Value::Null,
            Term::Int(i) => Value::Num(*i as f32),
            Term::Float(f) => Value::Num(*f),
            Term::String(s) => Value::str(&text::parse_string_literal(s)),
            _ => return None,
        };
        match follow.as_ref() {
            [] => Some(value),
            [op] if matches!(op.elem, Follow::Unary(UnaryOp::Neg)) => {
                if let Value::Num(n) = value { Some(Value::Num(-n)) } else { None }
            }
            _ => None,
        }
    }

    let mut list = DmList::default();
    for expr in items {
        if let Expression::AssignOp { op: AssignOp::Assign, lhs, rhs } = expr {
            let key = match lhs.as_term() {
                Some(Term::Ident(s)) => Value::str(s.as_str()),
                Some(Term::Null) => Value::str("null"),
                _ => scalar(lhs)?,
            };
            let known = list.contains(&key);
            list.assoc.insert(key.key(), scalar(rhs)?);
            if !known {
                list.items.push(key);
            }
        } else {
            list.items.push(scalar(expr)?);
        }
    }
    Some(list)
}

fn is_pure_pos_args(args: &[Expression]) -> bool {
    for a in args {
        if let Some(Term::Call(name, inner)) = a.as_term() {
            if name.as_str() == "arglist" && inner.len() == 1 {
                return false;
            }
        }
        if let Expression::AssignOp { op: AssignOp::Assign, lhs, .. } = a {
            if matches!(lhs.as_term(), Some(Term::Ident(_) | Term::String(_))) {
                return false;
            }
        }
    }
    true
}

fn has_arglist(args: &[Expression]) -> bool {
    args.iter().any(|a| {
        matches!(a.as_term(), Some(Term::Call(name, inner)) if name.as_str() == "arglist" && inner.len() == 1)
    })
}

fn predicate_native_op(name: &str) -> Option<NativeOp> {
    match name {
        "ismob" => Some(NativeOp::IsMob),
        "isobj" => Some(NativeOp::IsObj),
        "isturf" => Some(NativeOp::IsTurf),
        "isarea" => Some(NativeOp::IsArea),
        "isloc" => Some(NativeOp::IsLoc),
        "ismovable" => Some(NativeOp::IsMovable),
        _ => None,
    }
}

fn try_native_op(name: &str, argc: usize) -> Option<NativeOp> {
    match (name, argc) {
        ("values_sum", 1) => Some(NativeOp::ValuesSum),
        ("get_step", 2) => Some(NativeOp::GetStep),
        ("isnull", 1) => Some(NativeOp::IsNull),
        ("istext", 1) => Some(NativeOp::IsText),
        ("isnum", 1) => Some(NativeOp::IsNum),
        ("islist", 1) => Some(NativeOp::IsList),
        ("ispath", 1 | 2) => Some(NativeOp::IsPath),
        ("ismob", 1) => Some(NativeOp::IsMob),
        ("isobj", 1) => Some(NativeOp::IsObj),
        ("isturf", 1) => Some(NativeOp::IsTurf),
        ("isarea", 1) => Some(NativeOp::IsArea),
        ("isloc", 1) => Some(NativeOp::IsLoc),
        ("ismovable", 1) => Some(NativeOp::IsMovable),
        ("length" | "lentext", 1) => Some(NativeOp::Length),
        ("lowertext", 1) => Some(NativeOp::LowerText),
        ("uppertext", 1) => Some(NativeOp::UpperText),
        ("trimtext", 1 | 2) => Some(NativeOp::TrimText),
        ("findtext", 2..=4) => Some(NativeOp::FindText),
        ("findtextEx", 2..=4) => Some(NativeOp::FindTextEx),
        ("spantext", 2 | 3) => Some(NativeOp::SpanText),
        ("copytext", 1..=3) => Some(NativeOp::CopyText),
        ("text2num", 1 | 2) => Some(NativeOp::Text2Num),
        ("num2text", 1 | 2) => Some(NativeOp::Num2Text),
        ("istype", 2) => Some(NativeOp::IsType),
        ("min", 1..=250) => Some(NativeOp::Min),
        ("max", 1..=250) => Some(NativeOp::Max),
        ("abs", 1) => Some(NativeOp::Abs),
        ("floor", 1) => Some(NativeOp::Floor),
        ("ceil", 1) => Some(NativeOp::Ceil),
        ("round", 1 | 2) => Some(NativeOp::Round),
        ("clamp", 3) => Some(NativeOp::Clamp),
        ("sin", 1) => Some(NativeOp::Sin),
        ("cos", 1) => Some(NativeOp::Cos),
        ("sqrt", 1) => Some(NativeOp::Sqrt),
        ("jointext", 1..=4) => Some(NativeOp::JoinText),
        ("replacetext", 2..=5) => Some(NativeOp::ReplaceText),
        ("replacetextEx", 2..=5) => Some(NativeOp::ReplaceTextEx),
        ("splittext", 1..=5) => Some(NativeOp::SplitText),
        ("get_dist", 2) => Some(NativeOp::GetDist),
        ("get_dir", 2) => Some(NativeOp::GetDir),
        ("sign", 1) => Some(NativeOp::Sign),
        ("lerp", 3) => Some(NativeOp::Lerp),
        ("trunc", 1) => Some(NativeOp::Trunc),
        ("fract", 1) => Some(NativeOp::Fract),
        ("tan", 1) => Some(NativeOp::Tan),
        ("arctan", 1 | 2) => Some(NativeOp::ArcTan),
        ("log", 1 | 2) => Some(NativeOp::Log),
        ("isinf", 1) => Some(NativeOp::IsInf),
        ("isnan", 1) => Some(NativeOp::IsNan),
        _ => None,
    }
}

#[derive(Clone, Debug)]
enum FoldVal {
    Null,
    Num(f32),
    Str(String),
}

impl FoldVal {
    fn truthy(&self) -> bool {
        match self {
            FoldVal::Null => false,
            FoldVal::Num(n) => *n != 0.0,
            FoldVal::Str(s) => !s.is_empty(),
        }
    }
}

/// A constant `~`, `<<` or `>>`, for the AST interpreter: the compiler folds these by other rules than at run time.
pub(crate) fn fold_const_bits(expr: &Expression) -> Option<f32> {
    let bits = match expr {
        Expression::Base { follow, .. } => follow.iter().any(|f| matches!(f.elem, Follow::Unary(UnaryOp::BitNot))),
        Expression::BinaryOp { op, .. } => matches!(op, BinaryOp::LShift | BinaryOp::RShift),
        _ => false,
    };
    match bits.then(|| try_fold_const(expr))?? {
        FoldVal::Num(n) => Some(n),
        _ => None,
    }
}

fn try_fold_const(expr: &Expression) -> Option<FoldVal> {
    match expr {
        Expression::Base { term, follow } => {
            let mut val = match &term.elem {
                Term::Null => FoldVal::Null,
                Term::Int(i) => FoldVal::Num(*i as f32),
                Term::Float(x) if !x.is_nan() => FoldVal::Num(*x),
                Term::String(s) => FoldVal::Str(text::parse_string_literal(s)),
                Term::As(t) => FoldVal::Num(t.bits() as f32),
                Term::Expr(inner) => try_fold_const(inner)?,
                _ => return None,
            };
            for f in follow.iter() {
                match f.elem {
                    Follow::Unary(UnaryOp::Neg) => {
                        val = match val {
                            FoldVal::Num(n) => FoldVal::Num(-n),
                            FoldVal::Null => FoldVal::Num(-0.0),
                            FoldVal::Str(_) => return None,
                        };
                    }
                    Follow::Unary(UnaryOp::Not) => {
                        val = FoldVal::Num(if val.truthy() { 0.0 } else { 1.0 });
                    }
                    Follow::Unary(UnaryOp::BitNot) => {
                        val = match val {
                            FoldVal::Num(n) => FoldVal::Num(bits::fold_not(n)),
                            FoldVal::Null => FoldVal::Num(bits::fold_not(0.0)),
                            FoldVal::Str(_) => return None,
                        };
                    }
                    _ => return None,
                }
            }
            Some(val)
        }
        Expression::TernaryOp { cond, if_, else_ } => {
            let cv = try_fold_const(cond)?;
            try_fold_const(if cv.truthy() { if_ } else { else_ })
        }
        Expression::BinaryOp { op, lhs, rhs } => match op {
            BinaryOp::And => {
                let lv = try_fold_const(lhs)?;
                if !lv.truthy() { Some(lv) } else { try_fold_const(rhs) }
            }
            BinaryOp::Or => {
                let lv = try_fold_const(lhs)?;
                if lv.truthy() { Some(lv) } else { try_fold_const(rhs) }
            }
            BinaryOp::In => {
                let mut inner_rhs = rhs.as_ref();
                while let Expression::Base { term, follow } = inner_rhs {
                    if follow.is_empty() {
                        if let Term::Expr(inner) = &term.elem {
                            inner_rhs = inner;
                            continue;
                        }
                    }
                    break;
                }
                let Expression::BinaryOp { op: BinaryOp::To, lhs: a, rhs: b } = inner_rhs else {
                    return None;
                };
                let lv = try_fold_const(lhs)?;
                let av = try_fold_const(a)?;
                let bv = try_fold_const(b)?;
                let x = match lv {
                    FoldVal::Num(n) if n.is_finite() => n,
                    FoldVal::Null => 0.0,
                    _ => return None,
                };
                let (FoldVal::Num(lo), FoldVal::Num(hi)) = (av, bv) else { return None };
                if !lo.is_finite() || !hi.is_finite() {
                    return None;
                }
                Some(FoldVal::Num(if x >= lo && x <= hi { 1.0 } else { 0.0 }))
            }
            BinaryOp::To => None,
            _ => {
                let lv = try_fold_const(lhs)?;
                let rv = try_fold_const(rhs)?;
                match op {
                    BinaryOp::Add => match (lv, rv) {
                        (FoldVal::Null, FoldVal::Null) => Some(FoldVal::Null),
                        (FoldVal::Str(a), FoldVal::Null) => Some(FoldVal::Str(a)),
                        (FoldVal::Null, FoldVal::Str(b)) => Some(FoldVal::Str(b)),
                        (FoldVal::Str(mut a), FoldVal::Str(b)) if a.len() + b.len() <= 4096 => {
                            a.push_str(&b);
                            Some(FoldVal::Str(a))
                        }
                        (FoldVal::Num(a), FoldVal::Num(b)) if a.is_finite() && b.is_finite() => {
                            let r = a + b;
                            r.is_finite().then_some(FoldVal::Num(r))
                        }
                        (FoldVal::Num(a), FoldVal::Null) if a.is_finite() => Some(FoldVal::Num(a)),
                        (FoldVal::Null, FoldVal::Num(b)) if b.is_finite() => Some(FoldVal::Num(b)),
                        _ => None,
                    },
                    BinaryOp::Sub => match (lv, rv) {
                        (FoldVal::Null, FoldVal::Null) => Some(FoldVal::Num(0.0)),
                        (FoldVal::Num(a), FoldVal::Null) if a.is_finite() => Some(FoldVal::Num(a)),
                        (FoldVal::Null, FoldVal::Num(b)) if b.is_finite() => Some(FoldVal::Num(-b)),
                        (FoldVal::Num(a), FoldVal::Num(b)) if a.is_finite() && b.is_finite() => {
                            let r = a - b;
                            r.is_finite().then_some(FoldVal::Num(r))
                        }
                        _ => None,
                    },
                    BinaryOp::Mul => match (lv, rv) {
                        (FoldVal::Null, FoldVal::Null) => Some(FoldVal::Num(0.0)),
                        (FoldVal::Num(a), FoldVal::Null) | (FoldVal::Null, FoldVal::Num(a)) if a.is_finite() => {
                            Some(FoldVal::Num(0.0))
                        }
                        (FoldVal::Num(a), FoldVal::Num(b)) if a.is_finite() && b.is_finite() => {
                            let r = a * b;
                            r.is_finite().then_some(FoldVal::Num(r))
                        }
                        _ => None,
                    },
                    BinaryOp::Div => match (lv, rv) {
                        (FoldVal::Num(a), FoldVal::Num(b)) if a.is_finite() && b.is_finite() && b != 0.0 => {
                            let r = a / b;
                            r.is_finite().then_some(FoldVal::Num(r))
                        }
                        (FoldVal::Null, FoldVal::Num(b)) if b.is_finite() && b != 0.0 => {
                            Some(FoldVal::Num(0.0 / b))
                        }
                        _ => None,
                    },
                    BinaryOp::Mod => match (lv, rv) {
                        (FoldVal::Num(a), FoldVal::Num(b)) if a.is_finite() && b.is_finite() => {
                            bits::rem(a, b).map(FoldVal::Num)
                        }
                        _ => None,
                    },
                    BinaryOp::FloatMod => match (lv, rv) {
                        (FoldVal::Num(a), FoldVal::Num(b)) if a.is_finite() && b.is_finite() && b != 0.0 => {
                            let r = a % b;
                            r.is_finite().then_some(FoldVal::Num(r))
                        }
                        _ => None,
                    },
                    BinaryOp::Pow => match (lv, rv) {
                        (FoldVal::Num(a), FoldVal::Num(b)) if a.is_finite() && b.is_finite() => {
                            let r = a.powf(b);
                            r.is_finite().then_some(FoldVal::Num(r))
                        }
                        _ => None,
                    },
                    BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor | BinaryOp::LShift | BinaryOp::RShift => {
                        let (FoldVal::Num(a), FoldVal::Num(b)) = (lv, rv) else { return None };
                        let r = match op {
                            BinaryOp::BitAnd => bits::and(a, b),
                            BinaryOp::BitOr => bits::or(a, b),
                            BinaryOp::BitXor => bits::xor(a, b),
                            BinaryOp::LShift => bits::fold_shl(a, b),
                            _ => bits::fold_shr(a, b),
                        };
                        Some(FoldVal::Num(r))
                    }
                    BinaryOp::Eq | BinaryOp::NotEq | BinaryOp::Equiv | BinaryOp::NotEquiv => {
                        let eq = match (&lv, &rv) {
                            (FoldVal::Num(a), FoldVal::Num(b)) => a == b,
                            (FoldVal::Str(a), FoldVal::Str(b)) => a == b,
                            (FoldVal::Null, FoldVal::Null) => true,
                            _ => false,
                        };
                        let res = if matches!(op, BinaryOp::NotEq | BinaryOp::NotEquiv) { !eq } else { eq };
                        Some(FoldVal::Num(if res { 1.0 } else { 0.0 }))
                    }
                    BinaryOp::Less | BinaryOp::Greater | BinaryOp::LessEq | BinaryOp::GreaterEq | BinaryOp::LessOrGreater => {
                        use std::cmp::Ordering as O;
                        let ord = match (&lv, &rv) {
                            (FoldVal::Num(a), FoldVal::Num(b)) => a.partial_cmp(b)?,
                            (FoldVal::Str(a), FoldVal::Str(b)) => a.cmp(b),
                            (FoldVal::Null, FoldVal::Null) => O::Equal,
                            (FoldVal::Null, FoldVal::Num(b)) => 0.0f32.partial_cmp(b)?,
                            (FoldVal::Num(a), FoldVal::Null) => a.partial_cmp(&0.0f32)?,
                            _ => return None,
                        };
                        let out = match op {
                            BinaryOp::Less => if ord == O::Less { 1.0 } else { 0.0 },
                            BinaryOp::Greater => if ord == O::Greater { 1.0 } else { 0.0 },
                            BinaryOp::LessEq => if ord != O::Greater { 1.0 } else { 0.0 },
                            BinaryOp::GreaterEq => if ord != O::Less { 1.0 } else { 0.0 },
                            BinaryOp::LessOrGreater => match ord {
                                O::Less => -1.0,
                                O::Equal => 0.0,
                                O::Greater => 1.0,
                            },
                            _ => unreachable!(),
                        };
                        Some(FoldVal::Num(out))
                    }
                    BinaryOp::And | BinaryOp::Or | BinaryOp::In | BinaryOp::To => unreachable!(),
                }
            }
        },
        Expression::AssignOp { .. } => None,
    }
}

enum SwitchLit {
    Null,
    Num(u32),
    Str(Box<str>),
}

fn try_const_switch(cases: &'static SwitchCases) -> Option<Vec<(SwitchLit, usize)>> {
    let total_cases: usize = cases.iter().map(|(c, _)| c.elem.len()).sum();
    if total_cases < 3 {
        return None;
    }
    let mut out = Vec::with_capacity(total_cases);
    for (arm_idx, (case_list, _)) in cases.iter().enumerate() {
        for case in case_list.elem.iter() {
            let Case::Exact(e) = case else { return None };
            let lit = match try_fold_const(e)? {
                FoldVal::Null => SwitchLit::Null,
                FoldVal::Num(x) if !x.is_nan() => {
                    SwitchLit::Num(if x == 0.0 { 0.0f32.to_bits() } else { x.to_bits() })
                }
                FoldVal::Str(s) => SwitchLit::Str(s.into_boxed_str()),
                _ => return None,
            };
            out.push((lit, arm_idx));
        }
    }
    Some(out)
}

fn contains_goto_or_label(s: &Statement) -> bool {
    match s {
        Statement::Goto(_) | Statement::Label { .. } => true,
        Statement::If { arms, else_arm } => {
            arms.iter().any(|(_, b)| b.iter().any(|x| contains_goto_or_label(&x.elem)))
                || else_arm.as_ref().is_some_and(|b| b.iter().any(|x| contains_goto_or_label(&x.elem)))
        }
        Statement::While { block, .. }
        | Statement::DoWhile { block, .. }
        | Statement::ForInfinite { block }
        | Statement::Spawn { block, .. }
        | Statement::Block(block) => block.iter().any(|x| contains_goto_or_label(&x.elem)),
        Statement::ForLoop { init, inc, block, .. } => {
            init.as_deref().is_some_and(contains_goto_or_label)
                || inc.as_deref().is_some_and(contains_goto_or_label)
                || block.iter().any(|x| contains_goto_or_label(&x.elem))
        }
        Statement::ForList(f) => f.block.iter().any(|x| contains_goto_or_label(&x.elem)),
        Statement::ForKeyValue(f) => f.block.iter().any(|x| contains_goto_or_label(&x.elem)),
        Statement::ForRange(f) => f.block.iter().any(|x| contains_goto_or_label(&x.elem)),
        Statement::Switch { cases, default, .. } => {
            cases.iter().any(|(_, b)| b.iter().any(|x| contains_goto_or_label(&x.elem)))
                || default.as_ref().is_some_and(|b| b.iter().any(|x| contains_goto_or_label(&x.elem)))
        }
        Statement::TryCatch { try_block, catch_block, .. } => {
            try_block.iter().any(|x| contains_goto_or_label(&x.elem))
                || catch_block.iter().any(|x| contains_goto_or_label(&x.elem))
        }
        _ => false,
    }
}

// All targets refer to this block (including switch and exception side tables).
// Never absorb a branch destination into its predecessor. A pick's inline table
// contains only Jump opcodes, so its entries stay contiguous through compaction.
fn visit_targets(op: &mut Op, handlers: &mut [TryHandlerSpec], tables: &mut [SwitchTable], mut visit: impl FnMut(&mut u32)) {
    match op {
        Op::Jump(pc) | Op::JumpIfFalse(pc) | Op::JumpIfFalseKeep(pc) | Op::JumpIfTrueKeep(pc)
        | Op::JumpIfEq(pc) | Op::JumpIfNotEq(pc) | Op::JumpIfNotLess(pc) | Op::JumpIfNotLessEq(pc)
        | Op::JumpIfNotGreater(pc) | Op::JumpIfNotGreaterEq(pc)
        | Op::LtNumJump(pc) | Op::LeNumJump(pc) | Op::GtNumJump(pc) | Op::GeNumJump(pc)
        | Op::EqNumJump(pc) | Op::NeNumJump(pc)
        | Op::JumpIfNullKeep(pc) | Op::PlaceAnd(pc) | Op::PlaceOr(pc)
        | Op::ReadMemberSafe(_, pc) | Op::PlaceMemberSafe(_, pc) | Op::SavefileCheck(pc)
        | Op::IterNext(pc) | Op::RangeNext(pc) | Op::NotJumpIfFalse(pc) | Op::SlotJumpIfFalse(_, pc)
        | Op::RangeNextSlot(_, pc) | Op::IterNextSlot(_, pc)
        | Op::SwitchMatchExact(pc) | Op::SwitchMatchRange(pc) => visit(pc),
        Op::EnterTry(i) => visit(&mut handlers[*i as usize].catch_pc),
        Op::SwitchTable(i) => {
            let tab = &mut tables[*i as usize];
            visit(&mut tab.default_target);
            if let Some(pc) = &mut tab.null_target { visit(pc); }
            for pc in tab.nums.values_mut().chain(tab.strs.values_mut()) { visit(pc); }
        }
        _ => {}
    }
}

#[inline]
fn is_pure_non_gc_load(op: Op) -> bool {
    matches!(
        op,
        Op::LoadNull
            | Op::LoadNum(_)
            | Op::LoadConst(_)
            | Op::LoadSlot(_)
            | Op::LoadSrc
            | Op::LoadUsr
            | Op::LoadWorld
            | Op::LoadGlobalObj
            | Op::LoadDot
            | Op::LoadSlotField(_, _)
            | Op::LoadSelfField(_)
            | Op::LoadInstanceVar(_)
    )
}

#[inline]
fn is_direct_consumer_2(op: Op) -> bool {
    matches!(
        op,
        Op::Add
            | Op::Sub
            | Op::Mul
            | Op::Div
            | Op::Pow
            | Op::Mod
            | Op::FloatMod
            | Op::BitAnd
            | Op::BitOr
            | Op::BitXor
            | Op::LShift
            | Op::RShift
            | Op::Eq
            | Op::NotEq
            | Op::Less
            | Op::Greater
            | Op::LessEq
            | Op::GreaterEq
            | Op::LessOrGreater
            | Op::Equiv
            | Op::NotEquiv
            | Op::JumpIfEq(_)
            | Op::JumpIfNotEq(_)
            | Op::JumpIfNotLess(_)
            | Op::JumpIfNotLessEq(_)
            | Op::JumpIfNotGreater(_)
            | Op::JumpIfNotGreaterEq(_)
            | Op::InList
            | Op::GetIndex
            | Op::GetVarsIndex
            | Op::SetField(_)
            | Op::SetFieldPop(_)
            | Op::CallNative(_, 2)
    )
}

#[inline]
fn consumer_pop_count(op: Op, field_ics: &[FieldIC]) -> Option<usize> {
    if is_direct_consumer_2(op) {
        return Some(2);
    }
    match op {
        Op::CallProcPos(packed) => Some(1 + unpack_u24_u8(packed).1),
        Op::CallGlobalPos(packed) | Op::CallUnscopedPos(packed) | Op::CallBuiltinSlice(packed) => {
            Some(unpack_u24_u8(packed).1)
        }
        Op::CallNative(_, argc) | Op::CallSelfPos(argc) => Some(argc as usize),
        Op::CallParentPos(argc) if argc != 0xFF => Some(argc as usize),
        Op::FieldCompound(_) => Some(2),
        Op::StoreSelfField(ic) if (field_ics[ic as usize].flags & FIELD_IC_PLAIN_WRITE) != 0 => Some(1),
        Op::SelfFieldCompound(ic, _) | Op::SelfFieldCompoundPop(ic, _)
            if (field_ics[ic as usize].flags & FIELD_IC_PLAIN_WRITE) != 0 =>
        {
            Some(1)
        }
        Op::SetIndex
        | Op::SetIndexPop
        | Op::SetVarsIndex
        | Op::SetVarsIndexPop
        | Op::IndexCompound(_)
        | Op::InRange => Some(3),
        Op::MakeListPos(n) => Some(n as usize),
        _ => None,
    }
}

/// True iff a `KeepExprRoot` at `read` can be elided because every op between `read`
/// and the consumer that pops the kept value is provably GC-free (no DM code, no GC).
fn is_dead_keep_expr_root(code: &[Op], target: &[bool], field_ics: &[FieldIC], read: usize) -> bool {
    let mut pushed = 0usize;
    let limit = (read + 1 + 16).min(code.len());
    let mut p = read + 1;
    while p < limit {
        if target[p] {
            return false;
        }
        let next = code[p];
        if matches!(next, Op::KeepExprRoot) {
            p += 1;
            continue;
        }
        if is_pure_non_gc_load(next) {
            pushed += 1;
            p += 1;
            continue;
        }
        if matches!(next, Op::Not) && pushed >= 1 {
            p += 1;
            continue;
        }
        if let Some(pop_n) = consumer_pop_count(next, field_ics) {
            return pushed < pop_n;
        }
        return false;
    }
    false
}

fn mark_targets(code: &mut [Op], handlers: &mut [TryHandlerSpec], tables: &mut [SwitchTable]) -> Vec<bool> {
    let mut target = vec![false; code.len() + 1];
    for op in code.iter_mut() {
        visit_targets(op, handlers, tables, |pc| target[*pc as usize] = true);
    }
    target
}

fn remap_targets(code: &mut [Op], handlers: &mut [TryHandlerSpec], tables: &mut [SwitchTable], offsets: &[u32]) {
    for op in code.iter_mut() {
        visit_targets(op, handlers, tables, |pc| *pc = offsets[*pc as usize]);
    }
}

fn fuse_block(code: &mut Vec<Op>, handlers: &mut [TryHandlerSpec], tables: &mut [SwitchTable], field_ics: &[FieldIC]) {
    // Pass 1: primary instruction fusions (fields, compare-jumps, local inc/const, iterators).
    {
        let target = mark_targets(code, handlers, tables);
        let mut offsets = vec![0; code.len() + 1];
        let (mut read, mut write) = (0, 0);
        while read < code.len() {
            offsets[read] = write as u32;
            let mut op = code[read];
            if read + 1 < code.len() && !target[read + 1] {
                let fused = match (op, code[read + 1]) {
                    // None of the constant-pool variants carry DM references.
                    (Op::LoadConst(_) | Op::LoadNum(_) | Op::LoadNull, Op::KeepExprRoot) => Some(op),
                    (Op::LoadSlot(slot), Op::GetField(ic)) => Some(Op::LoadSlotField(slot, ic)),
                    (Op::LoadSrc, Op::GetField(ic)) => Some(Op::LoadSelfField(ic)),
                    (Op::LoadSrc, Op::SetFieldPop(ic)) => Some(Op::StoreSelfField(ic)),
                    (Op::LoadSrc, Op::FieldCompound(packed)) => {
                        let (ic, aop) = unpack_slot_op(packed);
                        Some(Op::SelfFieldCompound(ic as u16, aop))
                    }
                    (Op::LoadSlot(slot), Op::JumpIfFalse(pc)) => Some(Op::SlotJumpIfFalse(slot, pc)),
                    (Op::LoadSrc, Op::CallProcPos(ic)) if ic >> 24 == 0 => Some(Op::SelfMethod0(ic)),
                    (Op::LoadSlot(slot), Op::CallProcPos(ic)) if ic >> 24 == 0 => Some(Op::SlotMethod0(slot, ic)),
                    (Op::IterNext(pc), Op::InitSlot(slot) | Op::StoreSlot(slot)) => Some(Op::IterNextSlot(slot, pc)),
                    (Op::RangeNext(pc), Op::InitSlot(slot) | Op::StoreSlot(slot)) => Some(Op::RangeNextSlot(slot, pc)),
                    (Op::Not, Op::JumpIfFalse(pc)) => Some(Op::NotJumpIfFalse(pc)),
                    (Op::Eq, Op::JumpIfFalse(pc)) => Some(Op::JumpIfNotEq(pc)),
                    (Op::NotEq, Op::JumpIfFalse(pc)) => Some(Op::JumpIfEq(pc)),
                    (Op::Less, Op::JumpIfFalse(pc)) => Some(Op::JumpIfNotLess(pc)),
                    (Op::LessEq, Op::JumpIfFalse(pc)) => Some(Op::JumpIfNotLessEq(pc)),
                    (Op::Greater, Op::JumpIfFalse(pc)) => Some(Op::JumpIfNotGreater(pc)),
                    (Op::GreaterEq, Op::JumpIfFalse(pc)) => Some(Op::JumpIfNotGreaterEq(pc)),
                    (Op::IncrSlot(slot, delta), Op::Pop) => Some(Op::IncrSlotPop(slot, delta)),
                    (Op::LoadNum(n), Op::SlotAddNum(slot))
                        if n.to_bits() != (-0.0f32).to_bits() && n == (n as i16 as f32) =>
                    {
                        Some(Op::SlotAddConst(slot, n as i16))
                    }
                    _ => None,
                };
                if let Some(fused) = fused {
                    read += 1;
                    op = fused;
                }
            }
            code[write] = op;
            write += 1;
            read += 1;
        }
        offsets[read] = write as u32;
        code.truncate(write);
        remap_targets(code, handlers, tables, &offsets);
    }

    // Pass 2: elide provably dead KeepExprRoot before pure non-GC loads + direct consumer.
    {
        let target = mark_targets(code, handlers, tables);
        let mut offsets = vec![0; code.len() + 1];
        let (mut read, mut write) = (0, 0);
        while read < code.len() {
            offsets[read] = write as u32;
            let op = code[read];
            if matches!(op, Op::KeepExprRoot) && is_dead_keep_expr_root(code, &target, field_ics, read) {
                read += 1;
                continue;
            }
            code[write] = op;
            write += 1;
            read += 1;
        }
        offsets[read] = write as u32;
        code.truncate(write);
        remap_targets(code, handlers, tables, &offsets);
    }

    // Pass 3: secondary fusions unlocked after KeepExprRoot elision.
    {
        let target = mark_targets(code, handlers, tables);
        let mut offsets = vec![0; code.len() + 1];
        let (mut read, mut write) = (0, 0);
        while read < code.len() {
            offsets[read] = write as u32;
            let mut op = code[read];
            if read + 2 < code.len() && !target[read + 1] && !target[read + 2] {
                let fused3 = match (op, code[read + 1], code[read + 2]) {
                    (Op::LoadSlot(list_slot), Op::LoadSlot(idx_slot), Op::GetIndex) => {
                        Some(Op::LoadSlotIndex(list_slot, idx_slot))
                    }
                    (Op::LoadSlot(list_slot), Op::LoadSlot(idx_slot), Op::SetIndexPop) => {
                        Some(Op::SetSlotIndexPop(list_slot, idx_slot))
                    }
                    _ => None,
                };
                if let Some(fused) = fused3 {
                    read += 2;
                    op = fused;
                    code[write] = op;
                    write += 1;
                    read += 1;
                    continue;
                }
            }
            if read + 1 < code.len() && !target[read + 1] {
                let fused = match (op, code[read + 1]) {
                    (Op::LoadSlot(slot), Op::KeepExprRoot) => Some(Op::LoadSlotRoot(slot)),
                    (Op::LoadSlot(src), Op::SlotAddNum(dst)) => Some(Op::SlotAddSlot(dst, src)),
                    (Op::GetField(ic), Op::KeepExprRoot) => Some(Op::GetFieldRoot(ic)),
                    (Op::LoadSlotField(slot, ic), Op::Add) => Some(Op::AddSlotField(slot, ic)),
                    (Op::SelfFieldCompound(ic, aop), Op::Pop) => Some(Op::SelfFieldCompoundPop(ic, aop)),
                    (Op::StmtEnd, Op::Stmt(loc)) => Some(Op::NextStmt(loc)),
                    (Op::Pop, Op::StmtEnd) => Some(Op::PopStmtEnd),
                    _ => None,
                };
                if let Some(fused) = fused {
                    read += 1;
                    op = fused;
                    if matches!(op, Op::PopStmtEnd) && !target[read + 1] {
                        if let Some(&Op::Stmt(loc)) = code.get(read + 1) {
                            op = Op::PopNextStmt(loc);
                            read += 1;
                        }
                    }
                }
            }
            code[write] = op;
            write += 1;
            read += 1;
        }
        offsets[read] = write as u32;
        code.truncate(write);
        remap_targets(code, handlers, tables, &offsets);
    }
}

fn compile_proc(
    vm: &mut Vm,
    ty: NodeIndex,
    idx: usize,
    pname: &'static str,
    pv: &'static ProcValue,
) -> CResult<CProc> {
    let code = pv.code.as_ref().ok_or(Unsupported("missing body"))?;
    let proc_assigns_src = block_mutates_ident(code, "src");
    let mut comp = CompProc::new(vm, ty, idx, pname, proc_assigns_src);
    let mut param_defaults = Vec::new();
    let mut param_has_code = false;
    let mut initial_bound = HashMap::default();
    let mut initial_types = HashMap::default();
    for p in pv.parameters.iter().take_while(|p| p.name != "...") {
        let decl_ty = comp.resolve_tree_path(&p.var_type.type_path);
        let (slot, sym) = comp.alloc_param_slot(p.name.as_str(), decl_ty)?;
        initial_bound.insert(sym, slot);
        initial_types.insert(sym, decl_ty);
        // Only earlier parameters and this parameter have acquired local slots
        // while a default runs. Mutable defaults must be evaluated on every call.
        let default = if let Some(expr) = &p.default {
            let mut ctx = BlockCtx::new(initial_bound.clone(), initial_types.clone());
            comp.emit_expr(&mut ctx, expr)?;
            match ctx.code.as_slice() {
                [Op::LoadNull] => None,
                [Op::LoadNum(n)] => Some(ParamDefault::Literal(Value::Num(*n))),
                [Op::LoadConst(i)] => Some(ParamDefault::Literal(comp.consts[*i as usize].value())),
                _ => {
                    ctx.emit(Op::ReturnDefault);
                    fuse_block(&mut ctx.code, &mut comp.try_handlers, &mut comp.switch_tables, &comp.field_ics);
                    Some(ParamDefault::Code(CBlock {
                        code: CodeBuf::from_boxed(ctx.code.into_boxed_slice()),
                        locs: ctx.locs.into_boxed_slice(),
                    }))
                }
            }
        } else {
            None
        };
        param_has_code |= matches!(default, Some(ParamDefault::Code(_)));
        param_defaults.push(default);
    }
    let fixed_params = param_defaults.len();
    comp.collect_local_names_block(code);

    let mut bctx = BlockCtx::new(initial_bound, initial_types);
    comp.compile_block_body(&mut bctx, code)?;
    bctx.emit(Op::RetVoid);

    if !bctx.patches.is_empty() {
        let end_pc = bctx.code.len() - 1;
        for (pc, _) in std::mem::take(&mut bctx.patches) {
            bctx.patch_jump(pc, end_pc);
        }
    }

    if comp.sym_slot_counts.values().any(|&c| c > 1) {
        let rewrite = |ops: &mut [Op]| {
            for op in ops.iter_mut() {
                if let Op::InitSlot(slot) = *op {
                    let sym = comp.slot_syms[slot as usize];
                    if comp.sym_slot_counts.get(&sym).copied().unwrap_or(0) > 1 {
                        *op = Op::RebindSlot(slot);
                    }
                }
            }
        };
        rewrite(&mut bctx.code);
        for (scode, _) in &mut comp.spawns {
            rewrite(scode);
        }
    }

    fuse_block(&mut bctx.code, &mut comp.try_handlers, &mut comp.switch_tables, &comp.field_ics);
    let spawns: Box<[CBlock]> = comp
        .spawns
        .into_iter()
        .map(|(mut code, locs)| {
            fuse_block(&mut code, &mut comp.try_handlers, &mut comp.switch_tables, &comp.field_ics);
            CBlock { code: CodeBuf::from_boxed(code.into_boxed_slice()), locs: locs.into_boxed_slice() }
        })
        .collect();

    let is_operator_dot_src = matches!(
        pname,
        "operator+=" | "operator-=" | "operator*=" | "operator/=" | "operator%=" | "operator%%="
            | "operator|=" | "operator&=" | "operator^=" | "operator<<=" | "operator>>="
            | "operator:=" | "operator++" | "operator--"
    );

    let pure_leaf = pv.parameters.iter().all(|p| p.default.is_none())
        && spawns.is_empty()
        && comp.try_handlers.is_empty()
        && comp.named_calls.is_empty()
        && comp.news.is_empty()
        && bctx.code.iter().all(|op| {
            matches!(
                op,
                Op::LoadNull
                    | Op::LoadNum(_)
                    | Op::LoadConst(_)
                    | Op::LoadSlot(_)
                    | Op::LoadDot
                    | Op::StoreDot
                    | Op::StoreDotPop
                    | Op::LoadSrc
                    | Op::LoadUsr
                    | Op::LoadWorld
                    | Op::LoadGlobalObj
                    | Op::LoadGlobal(_)
                    | Op::LoadInstanceVar(_)
                    | Op::GetIndex
                    | Op::LoadSlotIndex(_, _)
                    | Op::Add
                    | Op::Sub
                    | Op::Mul
                    | Op::Div
                    | Op::BitAnd
                    | Op::BitOr
                    | Op::BitXor
                    | Op::Eq
                    | Op::NotEq
                    | Op::Less
                    | Op::Greater
                    | Op::LessEq
                    | Op::GreaterEq
                    | Op::Neg
                    | Op::Not
                    | Op::Pop
                    | Op::Jump(_)
                    | Op::SlotJumpIfFalse(_, _)
                    | Op::NotJumpIfFalse(_)
                    | Op::JumpIfFalse(_)
                    | Op::JumpIfFalseKeep(_)
                    | Op::JumpIfTrueKeep(_)
                    | Op::JumpIfEq(_)
                    | Op::JumpIfNotEq(_)
                    | Op::JumpIfNotLess(_)
                    | Op::JumpIfNotLessEq(_)
                    | Op::JumpIfNotGreater(_)
                    | Op::JumpIfNotGreaterEq(_)
                    | Op::JumpIfNullKeep(_)
                    | Op::Stmt(_)
                    | Op::StmtEnd
                    | Op::NextStmt(_)
                    | Op::PopNextStmt(_)
                    | Op::PopStmtEnd
                    | Op::Ret
                    | Op::RetVoid
            )
        });

    let pure_numeric_leaf = pure_leaf
        && bctx.code.iter().all(|op| {
            matches!(
                op,
                Op::LoadNum(_)
                    | Op::LoadSlot(_)
                    | Op::LoadDot
                    | Op::StoreDot
                    | Op::StoreDotPop
                    | Op::LoadInstanceVar(_)
                    | Op::Add
                    | Op::Sub
                    | Op::Mul
                    | Op::Div
                    | Op::BitAnd
                    | Op::BitOr
                    | Op::BitXor
                    | Op::Eq
                    | Op::NotEq
                    | Op::Less
                    | Op::Greater
                    | Op::LessEq
                    | Op::GreaterEq
                    | Op::Neg
                    | Op::Not
                    | Op::Pop
                    | Op::Jump(_)
                    | Op::SlotJumpIfFalse(_, _)
                    | Op::NotJumpIfFalse(_)
                    | Op::JumpIfFalse(_)
                    | Op::JumpIfFalseKeep(_)
                    | Op::JumpIfTrueKeep(_)
                    | Op::JumpIfEq(_)
                    | Op::JumpIfNotEq(_)
                    | Op::JumpIfNotLess(_)
                    | Op::JumpIfNotLessEq(_)
                    | Op::JumpIfNotGreater(_)
                    | Op::JumpIfNotGreaterEq(_)
                    | Op::Stmt(_)
                    | Op::StmtEnd
                    | Op::NextStmt(_)
                    | Op::PopNextStmt(_)
                    | Op::PopStmtEnd
                    | Op::Ret
                    | Op::RetVoid
            )
        });

    let field_getter = match bctx.code.as_slice() {
        [Op::Stmt(_), Op::LoadInstanceVar(i), Op::Ret, Op::RetVoid] if fixed_params == 0 => Some(comp.syms[*i as usize].0),
        _ => None,
    };

    let leaf_mutator = if !is_operator_dot_src
        && !param_has_code
        && pv.parameters.iter().all(|p| p.default.is_none() && p.name != "...")
        && spawns.is_empty()
        && comp.try_handlers.is_empty()
        && comp.static_vars.is_empty()
    {
        let mutator_rhs = |op: Op| -> Option<MutatorRhs> {
            match op {
                Op::LoadSlot(s) if (s as usize) < fixed_params && s < u8::MAX as u16 => Some(MutatorRhs::Param(s as u8)),
                Op::LoadNum(k) => Some(MutatorRhs::Const(k)),
                _ => None,
            }
        };
        let mutator_op = |aop: AssignOp| -> Option<MutatorOp> {
            match aop {
                AssignOp::AddAssign => Some(MutatorOp::Add),
                AssignOp::SubAssign => Some(MutatorOp::Sub),
                AssignOp::MulAssign => Some(MutatorOp::Mul),
                _ => None,
            }
        };
        match bctx.code.as_slice() {
            [Op::Stmt(_), rhs_op, Op::StoreSelfField(ic), Op::StmtEnd, Op::RetVoid] => {
                let ic16 = u16::try_from(*ic).ok();
                ic16.and_then(|field_ic| {
                    ((comp.field_ics[field_ic as usize].flags & FIELD_IC_PURE_DATA) != 0)
                        .then(|| mutator_rhs(*rhs_op))
                        .flatten()
                        .map(|rhs| SimpleLeafMutator {
                            field_ic,
                            op: MutatorOp::Assign,
                            rhs,
                            return_new: false,
                        })
                })
            }
            [Op::Stmt(_), rhs_op, Op::SelfFieldCompoundPop(ic, aop), Op::StmtEnd, Op::RetVoid] => {
                ((comp.field_ics[*ic as usize].flags & FIELD_IC_PURE_DATA) != 0)
                    .then(|| mutator_rhs(*rhs_op).zip(mutator_op(*aop)))
                    .flatten()
                    .map(|(rhs, op)| SimpleLeafMutator {
                        field_ic: *ic,
                        op,
                        rhs,
                        return_new: false,
                    })
            }
            [Op::Stmt(_), rhs_op, Op::SelfFieldCompound(ic, aop), Op::Ret, Op::RetVoid] => {
                ((comp.field_ics[*ic as usize].flags & FIELD_IC_PURE_DATA) != 0)
                    .then(|| mutator_rhs(*rhs_op).zip(mutator_op(*aop)))
                    .flatten()
                    .map(|(rhs, op)| SimpleLeafMutator {
                        field_ic: *ic,
                        op,
                        rhs,
                        return_new: true,
                    })
            }
            _ => None,
        }
    } else {
        None
    };

    // Straight-line numeric helpers can use an unboxed stack. Reject loops,
    // arguments and anything that could call back into DM or inspect a frame.
    let numeric_leaf = fixed_params == 0 && field_getter.is_none() && bctx.code.len() <= 64
        && bctx.code.iter().any(|op| matches!(op, Op::Add | Op::Sub | Op::Mul | Op::Div))
        && bctx.code.iter().enumerate().all(|(i, op)| match op {
            Op::Jump(pc) | Op::JumpIfFalse(pc) => *pc as usize > i,
            Op::Stmt(_) | Op::StmtEnd | Op::NextStmt(_) | Op::LoadNum(_) | Op::LoadInstanceVar(_)
                | Op::CallNative(NativeOp::ValuesSum, 1) | Op::KeepExprRoot
                | Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Ret | Op::RetVoid => true,
            _ => false,
        });
    let mut may_sleep = analyze_block_may_sleep(
        &bctx.code,
        &comp.field_ics,
        &comp.syms,
        &comp.call_ics,
        &comp.named_calls,
    );
    for default in &param_defaults {
        if let Some(ParamDefault::Code(blk)) = default {
            may_sleep |= blk.code.read_slice(|ops| {
                analyze_block_may_sleep(ops, &comp.field_ics, &comp.syms, &comp.call_ics, &comp.named_calls)
            });
        }
    }
    Ok(CProc {
        version: pv,
        ty,
        idx,
        pname,
        fixed_params,
        num_slots: comp.slot_syms.len() as u16,
        slot_syms: comp.slot_syms.into_boxed_slice(),
        slot_types: comp.slot_types.into_boxed_slice(),
        param_has_code,
        is_operator_dot_src,
        pure_leaf,
        pure_numeric_leaf,
        field_getter,
        numeric_leaf,
        leaf_mutator,
        may_sleep,
        param_defaults: param_defaults.into_boxed_slice(),
        main: CBlock { code: CodeBuf::from_boxed(bctx.code.into_boxed_slice()), locs: bctx.locs.into_boxed_slice() },
        spawns,
        consts: comp.consts.into_boxed_slice(),
        syms: comp.syms.into_boxed_slice(),
        parent_entry: Default::default(),
        field_ics: IcTable::new(comp.field_ics),
        call_ics: IcTable::new(comp.call_ics),
        unscoped_call_ics: IcTable::new(comp.unscoped_call_ics),
        global_call_ics: IcTable::new(comp.global_call_ics),
        static_vars: comp.static_vars.into_boxed_slice(),
        static_members: comp.static_members.into_boxed_slice(),
        member_safes: comp.member_safes.into_boxed_slice(),
        inputs: comp.inputs.into_boxed_slice(),
        iter_lists: comp.iter_lists.into_boxed_slice(),
        iter_range_turfs: comp.iter_range_turfs.into_boxed_slice(),
        iter_kvs: comp.iter_kvs.into_boxed_slice(),
        try_handlers: comp.try_handlers.into_boxed_slice(),
        list_specs: comp.list_specs.into_boxed_slice(),
        literal_lists: comp.literal_lists.into_boxed_slice(),
        interps: comp.interps.into_boxed_slice(),
        news: comp.news.into_boxed_slice(),
        named_calls: comp.named_calls.into_boxed_slice(),
        assigns: comp.assigns.into_boxed_slice(),
        switch_tables: comp.switch_tables.into_boxed_slice(),
        spawn_specs: comp.spawn_specs.into_boxed_slice(),
        exprs: comp.exprs.into_boxed_slice(),
        heat: std::cell::Cell::new(0),
        call_count: std::cell::Cell::new(0),
        deopt_mask: std::cell::Cell::new(0),
        deopt_count: std::cell::Cell::new(0),
        jit_state: std::cell::Cell::new(JIT_STATE_UNCOMPILED),
        jit_bailouts: std::cell::Cell::new(0),
        jit_code_ptr: std::cell::Cell::new(0),
        jit_osr_ptr: std::cell::Cell::new(0),
        osr_rejected_mask: std::cell::Cell::new(0),
    })
}

/// Pure list methods that cannot sleep when not shadowed by a user proc of the same name.
#[inline]
pub(crate) fn is_pure_list_method_sym(sym: Sym) -> bool {
    matches!(
        sym,
        sym::ADD
            | sym::REMOVE
            | sym::REMOVE_ALL
            | sym::CUT
            | sym::COPY
            | sym::FIND
            | sym::INSERT
            | sym::SWAP
            | sym::SPLICE
    )
}

#[inline]
fn is_hook_write_sym(sym: Sym) -> bool {
    matches!(
        sym,
        sym::LOC
            | sym::CONTENTS
            | sym::MOB
            | sym::KEY
            | sym::CKEY
            | sym::CLIENT
            | sym::MAXX
            | sym::MAXY
            | sym::MAXZ
    )
}

/// Conservatively classify whether a compiled bytecode block may suspend the current fiber.
fn analyze_block_may_sleep(
    ops: &[Op],
    field_ics: &[FieldIC],
    syms: &[(Sym, &'static str)],
    call_ics: &[CallIC],
    named_calls: &[NamedCallSpec],
) -> u8 {
    let mut flags = 0u8;
    for &op in ops {
        match op {
            Op::LoadNull
            | Op::LoadNum(_)
            | Op::LoadConst(_)
            | Op::LoadSlot(_)
            | Op::StoreSlot(_)
            | Op::StoreSlotKeep(_)
            | Op::InitSlot(_)
            | Op::RebindSlot(_)
            | Op::PlaceSlot(_)
            | Op::PlaceGlobal(_)
            | Op::PlaceStaticField(_)
            | Op::PrepareVarsPlace
            | Op::IsSavedPlace
            | Op::AddressPlace
            | Op::ReadMember(_, _)
            | Op::ReadMemberSafe(_, _)
            | Op::WritePlace
            | Op::ProcRef(_)
            | Op::Swap
            | Op::ImpliedForLhs(_)
            | Op::ImpliedForPlace
            | Op::RestoreImplied
            | Op::LoadImplied(_)
            | Op::StoreProcStatic(_)
            | Op::StoreProcStaticKeep(_)
            | Op::LoadSrc
            | Op::LoadUsr
            | Op::LoadWorld
            | Op::LoadGlobalObj
            | Op::LoadArgs
            | Op::LoadDot
            | Op::StoreDot
            | Op::StoreDotPop
            | Op::LoadCallee
            | Op::LoadCaller
            | Op::StoreSrc
            | Op::StoreSrcPop
            | Op::StoreUsr
            | Op::StoreUsrPop
            | Op::LoadIdent(_)
            | Op::LoadInstanceVar(_)
            | Op::LoadGlobal(_)
            | Op::StoreGlobal(_)
            | Op::StoreGlobalKeep(_)
            | Op::LoadTypeStatic(_)
            | Op::Pop
            | Op::KeepExprRoot
            | Op::KeepRoot
            | Op::PushInterpScope
            | Op::GetField(_)
            | Op::LoadSlotField(_, _)
            | Op::SlotJumpIfFalse(_, _)
            | Op::NotJumpIfFalse(_)
            | Op::GetFieldRoot(_)
            | Op::LoadSelfField(_)
            | Op::LoadSlotRoot(_)
            | Op::JumpIfNullKeep(_)
            | Op::Eq
            | Op::NotEq
            | Op::Not
            | Op::Deref
            | Op::Jump(_)
            | Op::JumpIfFalse(_)
            | Op::JumpIfFalseKeep(_)
            | Op::JumpIfTrueKeep(_)
            | Op::JumpIfEq(_)
            | Op::JumpIfNotEq(_)
            | Op::JumpIfNotLess(_)
            | Op::JumpIfNotLessEq(_)
            | Op::JumpIfNotGreater(_)
            | Op::JumpIfNotGreaterEq(_)
            | Op::Stmt(_)
            | Op::StmtEnd
            | Op::NextStmt(_)
            | Op::PopStmtEnd
            | Op::PopNextStmt(_)
            | Op::EnterTry(_)
            | Op::LeaveTry
            | Op::Throw
            | Op::CatchBindSlot(_)
            | Op::IterStart(_)
            | Op::IterStartRangeTurfs(_)
            | Op::IterStartViewTurfs(_)
            | Op::IterStartKv(_)
            | Op::IterNext(_)
            | Op::IterNextSlot(_, _)
            | Op::IterPop(_)
            | Op::RangeInit
            | Op::RangeNext(_)
            | Op::RangeNextSlot(_, _)
            | Op::RangePop(_)
            | Op::SwitchPush
            | Op::SwitchMatchExact(_)
            | Op::SwitchMatchRange(_)
            | Op::SwitchTable(_)
            | Op::SwitchPop
            | Op::Spawn(_)
            | Op::Del
            | Op::DelSrc
            | Op::Crash(_)
            | Op::BeginArgs
            | Op::AppendArg(_)
            | Op::SpreadArgs
            | Op::SaveArgs(_)
            | Op::CopyLiteralList(_)
            | Op::MakeListPos(_)
            | Op::MakeListSpec(_)
            | Op::InterpIcon
            | Op::LocateCoords
            | Op::Locate(_)
            | Op::LocateArgs(_)
            | Op::LocateArgsIn(_)
            | Op::PickOne
            | Op::PickBranch(_)
            | Op::PickWeighted(_)
            | Op::ImpliedType(_)
            | Op::InitialField(_)
            | Op::InitialIdent(_)
            | Op::InitialIndex
            | Op::AstIssaved(_)
            | Op::IsTypeDeclared(_)
            | Op::AddNum
            | Op::SubNum
            | Op::MulNum
            | Op::DivNum
            | Op::ModNum
            | Op::BitAndNum
            | Op::BitOrNum
            | Op::BitXorNum
            | Op::SlotAddNumFast(_)
            | Op::SlotSubNumFast(_)
            | Op::SlotAddConstNum(_, _)
            | Op::SlotAddSlotNum(_, _)
            | Op::SlotListPush(_)
            | Op::SlotListPushSlot(_, _)
            | Op::IncrSlotPopNum(_, _)
            | Op::LtNumJump(_)
            | Op::LeNumJump(_)
            | Op::GtNumJump(_)
            | Op::GeNumJump(_)
            | Op::EqNumJump(_)
            | Op::NeNumJump(_)
            | Op::GetFieldNumIC(_)
            | Op::LoadSlotFieldNumIC(_, _)
            | Op::AddSlotFieldNumIC(_, _)
            | Op::LoadSelfFieldNumIC(_)
            | Op::ReturnDefault
            | Op::Ret
            | Op::RetVoid => {}

            Op::SetField(ic) | Op::SetFieldPop(ic) | Op::StoreSelfField(ic)
            | Op::StoreSelfFieldNumIC(ic) | Op::SetFieldPopNumIC(ic) => {
                if is_hook_write_sym(field_ics[ic as usize].sym) {
                    flags |= MAY_SLEEP_DIRECT;
                }
            }
            Op::StoreIdent(idx) | Op::StoreIdentKeep(idx) | Op::PlaceIdent(idx) | Op::PlaceField(idx) => {
                if is_hook_write_sym(syms[idx as usize].0) {
                    flags |= MAY_SLEEP_DIRECT;
                }
            }
            Op::PlaceMember(_, idx) | Op::PlaceMemberSafe(_, idx) => {
                if is_hook_write_sym(syms[idx as usize].0) {
                    flags |= MAY_SLEEP_DIRECT;
                }
            }
            Op::IdentCompound(packed) => {
                let (si, _) = unpack_slot_op(packed);
                if is_hook_write_sym(syms[si].0) {
                    flags |= MAY_SLEEP_DIRECT;
                } else {
                    flags |= MAY_SLEEP_OPERATOR;
                }
            }
            Op::FieldCompound(packed) | Op::FieldCompoundNumIC(packed) => {
                let (ic_idx, _) = unpack_slot_op(packed);
                if is_hook_write_sym(field_ics[ic_idx].sym) {
                    flags |= MAY_SLEEP_DIRECT;
                } else {
                    flags |= MAY_SLEEP_OPERATOR;
                }
            }
            Op::SelfFieldCompound(ic, _) | Op::SelfFieldCompoundPop(ic, _) | Op::SelfFieldCompoundPopNumIC(ic, _) => {
                if is_hook_write_sym(field_ics[ic as usize].sym) {
                    flags |= MAY_SLEEP_DIRECT;
                } else {
                    flags |= MAY_SLEEP_OPERATOR;
                }
            }
            Op::IncrSlot(_, _)
            | Op::IncrSlotPop(_, _)
            | Op::SlotAddNum(_)
            | Op::SlotSubNum(_)
            | Op::SlotAddConst(_, _)
            | Op::SlotAddSlot(_, _)
            | Op::SlotCompound(_)
            | Op::GlobalCompound(_)
            | Op::IndexCompound(_)
            | Op::PlaceIndex
            | Op::ApplyPlace(_)
            | Op::PlaceAnd(_)
            | Op::PlaceOr(_)
            | Op::IncrPlace(_)
            | Op::IncrIndex(_)
            | Op::AddSlotField(_, _)
            | Op::GetIndex
            | Op::LoadSlotIndex(_, _)
            | Op::SetIndex
            | Op::SetIndexPop
            | Op::SetSlotIndexPop(_, _)
            | Op::GetVarsIndex
            | Op::GetSrcVarsIndex
            | Op::Add
            | Op::Sub
            | Op::Mul
            | Op::Div
            | Op::Pow
            | Op::Mod
            | Op::FloatMod
            | Op::BitAnd
            | Op::BitXor
            | Op::BitOr
            | Op::LShiftIndexPrep
            | Op::RShift
            | Op::Less
            | Op::Greater
            | Op::LessEq
            | Op::GreaterEq
            | Op::LessOrGreater
            | Op::Equiv
            | Op::NotEquiv
            | Op::InList
            | Op::InRange
            | Op::Neg
            | Op::BitNot => {
                flags |= MAY_SLEEP_OPERATOR;
            }
            Op::LShift | Op::LShiftIndexFinish => {
                flags |= MAY_SLEEP_OPERATOR | MAY_SLEEP_STRINGIFY;
            }
            Op::InterpStr(_) | Op::PlainText(_) => {
                flags |= MAY_SLEEP_STRINGIFY;
            }
            Op::CallNative(NativeOp::ReplaceText | NativeOp::ReplaceTextEx, _) => {
                flags |= MAY_SLEEP_DIRECT;
            }
            Op::CallNative(NativeOp::JoinText, _) => {
                flags |= MAY_SLEEP_STRINGIFY;
            }
            Op::CallNative(_, _) => {}
            Op::CallParentPos(_) | Op::CallParentNamed(_) => {
                flags |= MAY_SLEEP_PARENT;
            }
            Op::CallProcPos(packed) => {
                let (ic_idx, _) = unpack_u24_u8(packed);
                if is_pure_list_method_sym(call_ics[ic_idx].sym) {
                    flags |= MAY_SLEEP_LIST_METHOD;
                } else {
                    flags |= MAY_SLEEP_DIRECT;
                }
            }
            Op::SelfMethod0(ic_idx) | Op::SlotMethod0(_, ic_idx) => {
                if is_pure_list_method_sym(call_ics[ic_idx as usize].sym) {
                    flags |= MAY_SLEEP_LIST_METHOD;
                } else {
                    flags |= MAY_SLEEP_DIRECT;
                }
            }
            Op::CallProcNamed(idx) => {
                if is_pure_list_method_sym(named_calls[idx as usize].sym) {
                    flags |= MAY_SLEEP_LIST_METHOD;
                } else {
                    flags |= MAY_SLEEP_DIRECT;
                }
            }
            Op::PlaceDeref
            | Op::VarsPlace
            | Op::SrcVarsPlace
            | Op::BindProcStatic(_)
            | Op::LoadProcStatic(_)
            | Op::SetVarsIndex
            | Op::SetVarsIndexPop
            | Op::SetSrcVarsIndex
            | Op::SetSrcVarsIndexPop
            | Op::SavefileCheck(_)
            | Op::SavefileRead
            | Op::SavefileReadKey
            | Op::SavefileRShift(_)
            | Op::CallBuiltinSlice(_)
            | Op::CallGlobalPos(_)
            | Op::CallUnscopedPos(_)
            | Op::CallSelfPos(_)
            | Op::CallUnscopedNamed(_)
            | Op::CallGlobalNamed(_)
            | Op::CallSelfNamed(_)
            | Op::DynamicCall(_)
            | Op::ExternalLibrary
            | Op::ExternalTarget(_)
            | Op::ExternalCall(_)
            | Op::NewPrefab(_)
            | Op::NewImplicit(_)
            | Op::NewMiniExpr(_)
            | Op::NewMiniNamed(_)
            | Op::Input(_)
            | Op::EvalExpr(_)
            | Op::ExecAssign(_) => {
                flags |= MAY_SLEEP_DIRECT;
            }
        }
    }
    flags
}

impl Vm {
    pub(crate) fn get_or_compile_proc(&mut self, ty: NodeIndex, idx: usize, pname: &'static str) -> Option<Rc<CProc>> {
        if let Some(cached) = self.compiled_procs.get(&(ty, idx, pname)) {
            return cached.clone();
        }
        let pv = self.active_proc_at(ty, idx, pname).expect("proc must exist");
        let compiled = match compile_proc(self, ty, idx, pname, pv) {
            Ok(cp) => {
                self.vm_stats.compiled_ok += 1;
                if vm_stats_enabled() {
                    for block in std::iter::once(&cp.main).chain(&cp.spawns).chain(cp.default_blocks()) {
                        self.vm_stats.compiled_ops += block.code.len() as u64;
                        self.vm_stats.ast_sites += block.code.read_slice(|ops| {
                            ops.iter().filter(|op| matches!(op,
                                Op::EvalExpr(_) | Op::ExecAssign(_) | Op::AstIssaved(_) | Op::SavefileRShift(_))).count()
                        }) as u64;
                    }
                }
                // Post-compile AST pruning: once compiled to 100% bytecode with zero
                // retained AST pointers (and hot-reload / DMRUN_KEEP_AST inactive),
                // drop executable statements + hydrated BodyStore expression arenas.
                if self.vm_enabled
                    && self.hot_procs.is_empty()
                    && self.hot_proc_chains.is_empty()
                    && self.hot_var_decls.is_empty()
                    && cp.static_vars.is_empty()
                    && cp.spawn_specs.is_empty()
                    && cp.exprs.is_empty()
                    && cp.assigns.is_empty()
                {
                    let _ = crate::compiled_cache::prune_proc_body(pv);
                }
                Some(Rc::new(cp))
            }
            Err(Unsupported(reason)) => {
                self.vm_stats.compiled_fallback += 1;
                self.vm_stats.count("proc-fallback", reason);
                None
            }
        };
        self.compiled_procs.insert((ty, idx, pname), compiled.clone());
        compiled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vm_for(code: &str) -> Vm {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("test.dme");
        std::fs::write(&dme, code).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        vm
    }

    fn compile_global(vm: &mut Vm, name: &'static str) -> Rc<CProc> {
        let root = vm.tree.root().index();
        vm.get_or_compile_proc(root, 0, name).expect("proc must compile to bytecode")
    }

    fn compile_type_proc(vm: &mut Vm, path: &str, name: &'static str) -> Rc<CProc> {
        let ty = vm.find_type(path).expect("type must exist");
        vm.get_or_compile_proc(ty, 0, name).expect("proc must compile to bytecode")
    }

    fn count_ast_sites(cp: &CProc) -> usize {
        std::iter::once(&cp.main)
            .chain(cp.spawns.iter())
            .chain(cp.default_blocks())
            .map(|b| {
                b.code.read_slice(|ops| {
                    ops.iter()
                        .filter(|op| {
                            matches!(
                                op,
                                Op::EvalExpr(_) | Op::ExecAssign(_) | Op::AstIssaved(_) | Op::SavefileRShift(_)
                            )
                        })
                        .count()
                })
            })
            .sum()
    }

    fn get_global_str(vm: &mut Vm, name: &str) -> String {
        let sym = vm.intern(name);
        let val = vm.get_global_sym(sym).unwrap().unwrap_or(Value::Null);
        vm.flat(&val).to_string()
    }

    #[test]
    fn vm_const_folding_and_runtime_errors() {
        let mut vm = vm_for(r#"
var/global/OUT = ""

/proc/folded()
    return (1 + 2 * 3) | (1 << 5)

/proc/folded_str()
    return "he" + "llo" + "!"

/proc/div_zero()
    try
        return 1 / 0
    catch(var/exception/e)
        return "div0"

/proc/mod_zero()
    try
        return 5 % 0
    catch(var/exception/e)
        return "mod0"

/world/New()
    OUT = "[folded()]|[folded_str()]|[div_zero()]|[mod_zero()]"
"#);
        let cp_num = compile_global(&mut vm, "folded");
        assert!(cp_num.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::LoadNum(n) if *n == 39.0))));
        assert!(!cp_num.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::Add | Op::Mul | Op::BitOr | Op::LShift))));

        let cp_str = compile_global(&mut vm, "folded_str");
        assert!(!cp_str.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::Add))));

        let cp_div = compile_global(&mut vm, "div_zero");
        assert!(cp_div.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::Div))));

        let cp_mod = compile_global(&mut vm, "mod_zero");
        assert!(cp_mod.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::Mod))));

        assert_eq!(vm.vm_stats.compiled_fallback, 0);
        assert_eq!(get_global_str(&mut vm, "OUT"), "39|hello!|div0|mod0");
    }

    #[test]
    fn vm_dead_branch_elimination_and_goto_preservation() {
        let mut vm = vm_for(r#"
var/global/OUT = ""

/proc/never_called()
    return 999

/proc/dead_if()
    if(0)
        return never_called()
    else if(1)
        return 42
    else
        return never_called()

/proc/dead_while()
    var/n = 0
    while(0)
        never_called()
    while(1)
        n += 1
        if(n >= 3)
            break
    return n

/world/New()
    OUT = "[dead_if()]|[dead_while()]"
"#);
        let cp_if = compile_global(&mut vm, "dead_if");
        assert!(!cp_if.main.code.read_slice(|ops| ops.iter().any(|op| matches!(
            op,
            Op::CallGlobalPos(_) | Op::CallUnscopedPos(_) | Op::JumpIfFalse(_)
        ))));
        assert!(cp_if.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::LoadNum(n) if *n == 42.0))));

        let cp_w = compile_global(&mut vm, "dead_while");
        assert!(!cp_w.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::CallGlobalPos(_) | Op::CallUnscopedPos(_)))));
        assert_eq!(vm.vm_stats.compiled_fallback, 0);
        assert_eq!(get_global_str(&mut vm, "OUT"), "42|3");
    }

    #[test]
    fn vm_superinstructions_and_pure_leaf() {
        let mut vm = vm_for(r#"
var/global/OUT = ""

/datum/tile
    var/flags = 7
    var/glow = 4
    var/shade = 1
    proc/sum()
        return flags + glow + shade

/proc/read_entry(list/L, idx)
    return L[idx]

/proc/acc_fields(list/tiles)
    var/total = 0
    for(var/datum/tile/T in tiles)
        total += T.flags + T.glow + T.shade
    return total

/proc/count_loop(n)
    var/total = 0
    for(var/i = 1; i <= n; i++)
        total += 2
    return total

/world/New()
    var/list/ts = list(new /datum/tile(), new /datum/tile())
    OUT = "[acc_fields(ts)]|[count_loop(5)]|[read_entry(list(10, 20, 30), 2)]|[ts[1]:sum()]"
"#);
        let cp_acc = compile_global(&mut vm, "acc_fields");
        assert!(cp_acc.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::LoadSlotField(_, _) | Op::LoadSlotFieldNumIC(_, _)))));
        assert!(cp_acc.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::AddSlotField(_, _) | Op::AddSlotFieldNumIC(_, _)))));
        assert!(!cp_acc.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::KeepExprRoot))));

        let cp_loop = compile_global(&mut vm, "count_loop");
        assert!(cp_loop.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::JumpIfNotLessEq(_) | Op::LeNumJump(_)))));
        assert!(cp_loop.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::IncrSlotPop(_, _) | Op::IncrSlotPopNum(_, _)))));
        assert!(cp_loop.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::SlotAddConst(_, 2) | Op::SlotAddConstNum(_, 2)))));

        let cp_entry = compile_global(&mut vm, "read_entry");
        assert!(cp_entry.pure_leaf, "read_entry must qualify for frameless pure_leaf");

        let cp_sum = compile_type_proc(&mut vm, "/datum/tile", "sum");
        assert!(cp_sum.pure_leaf, "tile/sum must qualify for frameless pure_leaf");

        assert_eq!(vm.vm_stats.compiled_fallback, 0);
        assert_eq!(get_global_str(&mut vm, "OUT"), "24|10|20|12");
    }

    #[test]
    fn vm_100pct_edge_constructs_zero_fallback_zero_ast() {
        let mut vm = vm_for(r#"
var/global/OUT = ""

/datum/a
    var/tag_v = "A"
    var/static/sv = 10
    proc/hi()
        return "hi_a"
/datum/b
    var/tag_v = "B"

/proc/edge_cases()
    var/p
    var/res = ""
    if(1)
        var/datum/a/x = new()
        p = &x
        res += "[x.tag_v]:[istype(x)]|"
    if(1)
        var/datum/b/x = new()
        res += "[x.tag_v]:[istype(x)]|p=[(*p):tag_v]|"
    var/list/L = list(10, 20)
    var/pl = &L[2]
    var/old = (*pl)++
    var/now = ++(*pl)
    res += "ptr=[old],[now],[L[2]]|"
    var/lo = 1
    var/hi = 10
    res += "rng=[5 in (lo to hi)]|"
    /datum/a::sv += 5
    var/inc_sv = ++(/datum/a::sv)
    res += "sv=[inc_sv]|"
    var/list/sh = list(3, 64)
    res += "sh=[sh[1] << 2],[sh[2] >> 2]"
    return res

/proc/compile_only_input()
    return input("prompt") as text

/world/New()
    OUT = edge_cases()
"#);
        let cp = compile_global(&mut vm, "edge_cases");
        assert_eq!(count_ast_sites(&cp), 0, "edge_cases must have 0 AST delegation sites");
        let cp_in = compile_global(&mut vm, "compile_only_input");
        assert_eq!(count_ast_sites(&cp_in), 0, "Term::Input must compile with 0 AST sites");
        assert!(cp_in.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::Input(_)))));
        assert_eq!(vm.vm_stats.compiled_fallback, 0);
        assert_eq!(
            get_global_str(&mut vm, "OUT"),
            "A:1|B:1|p=A|ptr=20,22,22|rng=1|sv=16|sh=12,16"
        );
    }

    #[test]
    fn vm_post_compile_ast_pruning_preserves_settings_and_respects_keep_ast() {
        let src = r#"
var/global/OUT = ""

/proc/with_settings()
    set name = "Pruned Verb"
    set waitfor = FALSE
    var/s = 0
    for(var/i in 1 to 10)
        s += i
    return s

/proc/plain_work(n)
    var/acc = 0
    for(var/i = 1; i <= n; i++)
        acc += i
    return acc

/world/New()
    OUT = "[with_settings()]|[plain_work(5)]"
"#;
        // 1. Default pruning ON: executable statements dropped, Statement::Setting preserved.
        crate::compiled_cache::with_ast_pruning_override(false, || {
            let mut vm = vm_for(src);
            assert_eq!(get_global_str(&mut vm, "OUT"), "55|15");
            let root = vm.tree.root().index();
            let pv_set = &vm.tree[root].procs["with_settings"].value[0];
            let code_set = pv_set.code.as_ref().expect("pruned proc must keep code.is_some()");
            assert_eq!(code_set.len(), 2, "only the 2 Statement::Setting entries should remain");
            assert!(code_set.iter().all(|s| matches!(s.elem, Statement::Setting { .. })));
            assert!(vm.no_wait(root, 0, "with_settings"), "set waitfor = FALSE must survive pruning");
            let settings = vm.proc_settings(root, "with_settings");
            assert!(settings.iter().any(|(k, v)| *k == "name" && &*vm.flat(v) == "Pruned Verb"));

            let pv_plain = &vm.tree[root].procs["plain_work"].value[0];
            let code_plain = pv_plain.code.as_ref().expect("pruned plain proc must keep code.is_some()");
            assert!(code_plain.is_empty(), "all executable statements should be pruned");
        });

        // 2. DMRUN_KEEP_AST=1: executable AST statements remain intact.
        crate::compiled_cache::with_ast_pruning_override(true, || {
            let mut vm = vm_for(src);
            assert_eq!(get_global_str(&mut vm, "OUT"), "55|15");
            let root = vm.tree.root().index();
            let pv_plain = &vm.tree[root].procs["plain_work"].value[0];
            let code_plain = pv_plain.code.as_ref().unwrap();
            assert!(!code_plain.is_empty(), "DMRUN_KEEP_AST=1 must retain AST body");
        });
    }

    #[test]
    fn vm_adaptive_quickening_specializes_and_deopts_cleanly() {
        let src = r#"
var/global/OUT = ""

/datum/cell
    var/a = 3
    var/b = 4

/proc/hot_loop(n)
    var/acc = 0
    for(var/i = 1; i <= n; i++)
        acc += 2
        acc = acc + i
    return acc

/proc/hot_cells(list/cells)
    var/s = 0
    for(var/pass in 1 to 4)
        for(var/datum/cell/C in cells)
            s += C.a + C.b
    return s

/proc/poly_add(x, y)
    var/r = 0
    for(var/i = 0; i < 3; i++)
        r = x + y
    return r

/world/New()
    var/list/cs = list(new /datum/cell(), new /datum/cell())
    var/a = hot_loop(10)
    var/b = hot_cells(cs)
    var/p1 = poly_add(10, 20)
    var/p2 = poly_add("hi_", "ok")
    var/p3 = poly_add(5, 6)
    OUT = "[a]|[b]|[p1]|[p2]|[p3]"
"#;
        // 1. Quickening ON (with JIT disabled if compiled with --features jit):
        with_quicken_override(true, || {
            #[cfg(feature = "jit")]
            let run = || with_jit_override(false, 64, || vm_for(src));
            #[cfg(not(feature = "jit"))]
            let run = || vm_for(src);

            let mut vm = run();
            assert_eq!(get_global_str(&mut vm, "OUT"), "75|56|30|hi_ok|11");
            let cp_loop = compile_global(&mut vm, "hot_loop");
            assert!(cp_loop.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::AddNum))));
            assert!(cp_loop.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::LeNumJump(_)))));
            assert!(cp_loop.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::IncrSlotPopNum(_, _)))));
            assert!(cp_loop.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::SlotAddConstNum(_, 2)))));

            let cp_cells = compile_global(&mut vm, "hot_cells");
            assert!(cp_cells.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::LoadSlotFieldNumIC(_, _)))));
            assert!(cp_cells.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::AddSlotFieldNumIC(_, _)))));

            let cp_poly = compile_global(&mut vm, "poly_add");
            assert!(cp_poly.deopt_mask.get() != 0, "polymorphic site must record deopt mask");
            assert!(!cp_poly.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::AddNum))),
                "deopted polymorphic Add site must stay generic and not thrash");
        });

        // 2. Quickening OFF (`DMRUN_QUICKEN=0`): zero quickened opcodes emitted.
        with_quicken_override(false, || {
            #[cfg(feature = "jit")]
            let run = || with_jit_override(false, 64, || vm_for(src));
            #[cfg(not(feature = "jit"))]
            let run = || vm_for(src);

            let mut vm = run();
            assert_eq!(get_global_str(&mut vm, "OUT"), "75|56|30|hi_ok|11");
            let cp_loop = compile_global(&mut vm, "hot_loop");
            assert!(!cp_loop.main.code.read_slice(|ops| ops.iter().any(|op| matches!(
                op,
                Op::AddNum | Op::LeNumJump(_) | Op::IncrSlotPopNum(_, _) | Op::SlotAddConstNum(_, _)
            ))));
        });
    }

    #[cfg(feature = "jit")]
    #[test]
    fn vm_cranelift_jit_compiles_hot_procs_and_bails_out_cleanly() {
        let src = r#"
var/global/OUT = ""

/datum/cell
    var/a = 3
    var/b = 5

/proc/jit_kernel(n)
    var/acc = 0
    for(var/i in 1 to n)
        acc += (i * 2) - (i % 3)
    return acc

/proc/jit_cells(list/cells)
    var/total = 0
    for(var/datum/cell/C in cells)
        total += C.a + C.b
    return total

/proc/jit_div(a, b)
    var/r = 0
    for(var/i = 0; i < 2; i++)
        r = a / b
    return r

/proc/jit_poly(x, y)
    var/r = x + y
    return r

/world/New()
    var/list/cs = list(new /datum/cell(), new /datum/cell())
    var/k = 0
    var/c = 0
    var/d = 0
    for(var/iter in 1 to 10)
        k = jit_kernel(20)
        c = jit_cells(cs)
        d = jit_div(20, 4)
        jit_poly(1, 2)
    var/p_last = ""
    for(var/iter in 1 to 20)
        p_last = jit_poly("a", "b")
    var/caught = 0
    try
        jit_div(20, 0)
    catch(var/exception/e)
        caught = 1
    var/datum/cell/C1 = cs[1]
    C1.a = null
    var/c_after = jit_cells(cs)
    OUT = "[k]|[c]|[d]|[caught]|[c_after]|[p_last]"
"#;
        with_jit_override(true, 4, || {
            let mut vm = vm_for(src);
            assert_eq!(get_global_str(&mut vm, "OUT"), "399|16|5|1|13|ab");
            let cp_k = compile_global(&mut vm, "jit_kernel");
            let cp_c = compile_global(&mut vm, "jit_cells");
            let cp_d = compile_global(&mut vm, "jit_div");
            let cp_p = compile_global(&mut vm, "jit_poly");
            assert_eq!(cp_k.jit_state.get(), JIT_STATE_READY, "jit_kernel must compile to Cranelift native code");
            assert_eq!(cp_c.jit_state.get(), JIT_STATE_READY, "jit_cells must compile to Cranelift native code");
            assert_eq!(cp_d.jit_state.get(), JIT_STATE_READY, "jit_div must compile to Cranelift native code");
            assert_eq!(cp_p.jit_state.get(), JIT_STATE_REJECTED, "polymorphic thrashing proc must flip to JIT_STATE_REJECTED after bailout cap");
            assert!(vm.vm_stats.jit_compiled >= 4);
            assert!(vm.vm_stats.jit_calls >= 15);
            assert!(vm.vm_stats.jit_bailouts >= 10 && vm.vm_stats.jit_bailouts <= 12,
                "bailout cap must stop thrashing after 8 consecutive bailouts (got {})", vm.vm_stats.jit_bailouts);
        });
    }

    #[cfg(feature = "jit")]
    #[test]
    fn jit_bitwise_ops_match_the_interpreter_for_large_operands_and_shift_counts() {
        let src = r#"
var/global/OUT = ""

/proc/jit_mask(a, b)
    var/r = 0
    for(var/i in 1 to 3)
        r = (r ^ a) & b
    return r

/proc/jit_shift(a, n)
    var/r = 0
    for(var/i in 1 to 3)
        r += (a << n) + (a + 0 >> n)
    return r

/world/New()
    for(var/iter in 1 to 10)
        jit_mask(5, 7)
        jit_shift(5, 1)
    OUT = "[jit_mask(-3, 255)]|[jit_mask(4294967296, 15)]|[jit_mask(5, -4294967296)]|[jit_shift(5, 33)]|[jit_shift(5, -1)]|[jit_shift(-4294967296, 1)]"
"#;
        for jit in [true, false] {
            with_jit_override(jit, 4, || {
                let mut vm = vm_for(src);
                assert_eq!(get_global_str(&mut vm, "OUT"), "253|15|1|36|30|6", "jit={jit}");
                for name in ["jit_mask", "jit_shift"] {
                    let ready = compile_global(&mut vm, name).jit_state.get() == JIT_STATE_READY;
                    assert_eq!(ready, jit, "{name}");
                }
            });
        }
    }

    #[test]
    fn for_in_exhaustion_clears_loop_vars_like_byond() {
        let src = r#"
var/global/OUT = ""

/datum/holder
    var/member = "init_m"
    proc/check()
        for(member in list("x", "y"))
            if(member == "z")
                break
        var/a = isnull(member) ? "NULL" : member
        member = "init_m2"
        for(member in list())
            a = "bad"
        var/b = isnull(member) ? "NULL" : member
        for(member in list("x", "y"))
            if(member == "x")
                break
        var/c = isnull(member) ? "NULL" : member
        return "[a]/[b]/[c]"

/proc/discover_offset_probe(list/models, target)
    var/key
    for(key in models)
        if(findtext(models[key], target))
            break
    return isnull(key) ? "NULL" : key

/world/New()
    var/list/L = list("a" = 1, "b" = 2, "Y" = 3)
    var/k = "init"
    for(k in L)
        if(k == "z")
            break
    var/r1 = isnull(k) ? "NULL" : k
    for(k in L)
        if(k == "b")
            break
    var/r2 = isnull(k) ? "NULL" : k
    k = "keep"
    for(k in list())
        r1 = "bad"
    var/r3 = isnull(k) ? "NULL" : k
    var/k2 = "ik"
    var/v2 = "iv"
    for(k2, v2 in L)
        if(k2 == "z")
            break
    var/r4 = "[isnull(k2) ? "NULL" : k2],[isnull(v2) ? "NULL" : v2]"
    k2 = "ik"
    v2 = "iv"
    for(k2, v2 in L)
        if(k2 == "a")
            break
    var/r5 = "[isnull(k2) ? "NULL" : k2],[isnull(v2) ? "NULL" : v2]"
    var/datum/holder/H = new
    var/r6 = H.check()
    var/r7 = discover_offset_probe(list("a" = "/turf/open", "Y" = "/obj/light"), "/obj/modular_map_connector")
    OUT = "[r1]|[r2]|[r3]|[r4]|[r5]|[r6]|[r7]"
"#;
        let expected = "NULL|b|NULL|NULL,NULL|a,1|NULL/NULL/x|NULL";
        let mut vm_on = vm_for(src);
        assert_eq!(get_global_str(&mut vm_on, "OUT"), expected);
        let mut vm_off = {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("test.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = false;
            vm.boot(&[]).unwrap();
            vm
        };
        assert_eq!(get_global_str(&mut vm_off, "OUT"), expected);
    }

    #[test]
    fn labeled_loop_continue_and_break_match_between_vm_and_ast() {
        let src = r#"
var/OUT1 = ""
var/OUT2 = ""
var/OUT3 = ""
var/OUT4 = ""

/world/New()
    // 1. Labeled continue across all 7 loop kinds (including const-true while(1))
    var/c_in = ""
    outer_in:
        for(var/x in list("A", "B", "C"))
            for(var/y in list(1, 2))
                if(x == "A" && y == 1)
                    continue outer_in
            c_in += x

    var/c_any = ""
    outer_any:
        for(var/x as anything in list("P", "Q", "R"))
            for(var/y in list(1, 2))
                if(x == "Q")
                    continue outer_any
            c_any += x

    var/c_kv = ""
    outer_kv:
        for(var/k, v in list("A" = 1, "B" = 2, "C" = 3))
            for(var/j in 1 to 2)
                if(k == "A")
                    continue outer_kv
            c_kv += "[k][v]"

    var/c_rng = ""
    outer_rng:
        for(var/i in 1 to 3)
            for(var/j in 1 to 2)
                if(i == 1)
                    continue outer_rng
            c_rng += "[i]"

    var/c_wh = ""
    var/w = 0
    outer_wh:
        while(w < 3)
            w++
            for(var/j in 1 to 2)
                if(w == 1)
                    continue outer_wh
            c_wh += "[w]"

    var/c_wh1 = ""
    var/w1 = 0
    outer_wh1:
        while(1)
            w1++
            if(w1 > 3)
                break outer_wh1
            for(var/j in 1 to 2)
                if(w1 == 2)
                    continue outer_wh1
            c_wh1 += "[w1]"

    var/c_do = ""
    var/d = 0
    outer_do:
        do
            d++
            for(var/j in 1 to 2)
                if(d == 1)
                    continue outer_do
            c_do += "[d]"
        while(d < 3)

    var/c_inf = ""
    var/inf = 0
    outer_inf:
        for()
            inf++
            if(inf > 3)
                break outer_inf
            for(var/j in 1 to 2)
                if(inf == 2)
                    continue outer_inf
            c_inf += "[inf]"

    var/c_cfor = ""
    outer_cfor:
        for(var/k = 1; k <= 3; k++)
            for(var/j in 1 to 2)
                if(k == 1)
                    continue outer_cfor
            c_cfor += "[k]"

    OUT1 = "[c_in]|[c_any]|[c_kv]|[c_rng]|[c_wh]|[c_wh1]|[c_do]|[c_inf]|[c_cfor]"

    // 2. Pre-existing loop var preservation on labeled break vs nulling on labeled continue-last
    var/k_brk = "init"
    var/inner_keep = "init"
    brk_list:
        for(k_brk in list("a", "b", "c"))
            for(inner_keep in list("x", "y"))
                if(k_brk == "b" && inner_keep == "x")
                    break brk_list
    var/k_cont_last = "init"
    var/inner_cont = "init"
    cont_last:
        for(k_cont_last in list("a", "b"))
            for(inner_cont in list("p", "q"))
                if(k_cont_last == "b" && inner_cont == "p")
                    continue cont_last

    var/kv_k = "ik"
    var/kv_v = "iv"
    brk_kv:
        for(kv_k, kv_v in list("a" = 10, "b" = 20))
            for(var/j in 1 to 2)
                if(kv_k == "a")
                    break brk_kv
    var/kv_k2 = "ik"
    var/kv_v2 = "iv"
    cont_kv_last:
        for(kv_k2, kv_v2 in list("a" = 10, "b" = 20))
            for(var/j in 1 to 2)
                if(kv_k2 == "b")
                    continue cont_kv_last

    OUT2 = "[isnull(k_brk) ? "NULL" : k_brk],[inner_keep]|[isnull(k_cont_last) ? "NULL" : k_cont_last],[inner_cont]|[kv_k]=[kv_v]|[isnull(kv_k2) ? "NULL" : kv_k2],[isnull(kv_v2) ? "NULL" : kv_v2]"

    // 3. Chained labels (continue/break/goto) + unwind through try/catch
    var/chain = ""
    var/restarts = 0
    lbl_a:
        lbl_b:
            for(var/i in 1 to 5)
                try
                    for(var/j in 1 to 2)
                        if(i == 1)
                            continue lbl_a
                        if(i == 2 && restarts == 0)
                            restarts++
                            goto lbl_b
                        if(i == 3)
                            continue lbl_b
                        if(i == 5)
                            break lbl_a
                catch()
                    chain += "ERR"
                chain += "[i]"
    OUT3 = "[chain]:[restarts]"

    // 4. Non-loop labeled block, goto to outer labeled loop, and shadowed inner label
    var/blk = ""
    nonloop:
        blk += "1"
        for(var/i in 1 to 3)
            if(i == 2)
                break nonloop
            blk += "a"
        blk += "NEVER"
    blk += "2"

    var/g_restarts = 0
    var/g_out = ""
    g_loop:
        for(var/x in list("m", "n"))
            g_out += x
            if(x == "m" && g_restarts == 0)
                g_restarts++
                goto g_loop

    var/dup_out = ""
    dup:
        for(var/i in 1 to 2)
            dup:
                for(var/j in 1 to 3)
                    if(j == 2)
                        continue dup
                    dup_out += "[i][j]"
            dup_out += ";"
    OUT4 = "[blk]|[g_out]|[dup_out]"
"#;
        let expected1 = "BC|PR|B2C3|23|23|13|23|13|23";
        let expected2 = "b,x|NULL,p|a=10|NULL,NULL";
        let expected3 = "24:1";
        let expected4 = "1a2|mmn|1113;2123;";

        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("labeled_loops.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.gc_verify_override = Some((1, true));
            vm.boot(&[]).unwrap();
            assert_eq!(get_global_str(&mut vm, "OUT1"), expected1, "OUT1 vm={vm_enabled}");
            assert_eq!(get_global_str(&mut vm, "OUT2"), expected2, "OUT2 vm={vm_enabled}");
            assert_eq!(get_global_str(&mut vm, "OUT3"), expected3, "OUT3 vm={vm_enabled}");
            assert_eq!(get_global_str(&mut vm, "OUT4"), expected4, "OUT4 vm={vm_enabled}");
        }
    }

    #[test]
    fn alist_istype_for_filter_and_new_match_between_vm_and_ast() {
        let src = r#"
var/OUT = ""

/datum/job_design
    var/name = ""
    New(n)
        name = n

/world/New()
    var/list/plain = list("design" = new /datum/job_design("plain"))
    var/alist/al = alist("design" = new /datum/job_design("helmet"))
    var/alist/al2 = new /alist("design" = new /datum/job_design("boots"))
    var/list/queue = list(plain, al, al2, new /datum/job_design("raw"))

    var/t1 = "[islist(al)],[istype(al, /list)],[istype(al, /alist)],[istype(al)]"
    var/t2 = "[islist(plain)],[istype(plain, /list)],[istype(plain, /alist)],[istype(plain)]"
    var/t3 = "[islist(al2)],[istype(al2, /list)],[istype(al2, /alist)],[istype(al2)]"

    // Exact ExosuitFabricator ui_data() pattern: `for(var/alist/queue_item in queue)`
    var/list/seen = list()
    for(var/alist/queue_item in queue)
        var/datum/job_design/d = queue_item["design"]
        seen += d.name

    // An alist is not a /list.
    var/list_count = 0
    for(var/list/item in queue)
        list_count++

    OUT = "[t1]|[t2]|[t3]|[jointext(seen, ",")]|[list_count]"
"#;
        let expected = "1,0,1,1|1,1,0,1|1,0,1,1|helmet,boots|1";
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("alist_istype.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.gc_verify_override = Some((1, true));
            vm.boot(&[]).unwrap();
            assert_eq!(get_global_str(&mut vm, "OUT"), expected, "OUT vm={vm_enabled}");
        }
    }

    #[test]
    fn hot_proc_chains_invalidate_call_ics_method_layout_and_parent_calls() {
        let v1_src = r#"
/datum/base
    proc/greet()
        return "base"
    proc/with_static()
        var/static/counter = 0
        counter++
        return counter

/datum/base/mid

/datum/base/mid/leaf
    greet()
        return "leaf:" + ..()

/proc/run_greet(datum/base/x)
    return x.greet()

/proc/call_helper()
    return 1

/world/New()
    return
"#;
        let v2_src = r#"
/datum/base
    proc/greet()
        return "base"
    greet()
        return ..() + "!"
    proc/brand_new()
        return new_global(7)
    proc/hot_new_static()
        var/static/count = 0
        count++
        return count
    proc/with_static()
        var/static/counter = 0
        counter += 10
        return counter

/datum/base/mid
    greet()
        return "mid:" + ..()

/datum/base/mid/leaf
    greet()
        return "leaf:" + ..()

/proc/new_global(n)
    return n * 3

/proc/call_helper()
    return new_global(10)

/proc/run_greet(datum/base/x)
    return x.greet()

/world/New()
    return
"#;
        let dir1 = tempfile::tempdir().unwrap();
        let dme1 = dir1.path().join("v1.dme");
        std::fs::write(&dme1, v1_src).unwrap();
        let (ctx1, tree1, _) = crate::load(&dme1, false, None).unwrap();
        let mut vm = Vm::new(ctx1, tree1, dir1.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let dir2 = tempfile::tempdir().unwrap();
        let dme2 = dir2.path().join("v2.dme");
        std::fs::write(&dme2, v2_src).unwrap();
        let (_ctx2, tree2, _) = crate::load(&dme2, false, None).unwrap();

        let ty_base = vm.find_type("/datum/base").unwrap();
        let ty_mid = vm.find_type("/datum/base/mid").unwrap();
        let ty_leaf = vm.find_type("/datum/base/mid/leaf").unwrap();
        let root = vm.tree.root().index();

        let mid_id = vm.instantiate(ty_mid).unwrap();
        let leaf_id = vm.instantiate(ty_leaf).unwrap();
        vm.set_var(&Value::Global, "G_MID", Value::Ref(mid_id)).unwrap();
        vm.set_var(&Value::Global, "G_LEAF", Value::Ref(leaf_id)).unwrap();

        // Warm up CallIC, proc_dispatch, method_layout, and parent_entry on v1.
        let mut frame = crate::interp::Frame::new(Value::Null, Value::Null);
        let r_mid = vm.call_global_pub(&mut frame, "run_greet", vec![(None, Value::Ref(mid_id))]).unwrap();
        let r_leaf = vm.call_global_pub(&mut frame, "run_greet", vec![(None, Value::Ref(leaf_id))]).unwrap();
        let r_help = vm.call_global_pub(&mut frame, "call_helper", vec![]).unwrap();
        let r_st1 = vm.call_proc(Value::Ref(mid_id), "with_static", vec![], Value::Null).unwrap();
        assert_eq!(vm.flat(&r_mid).as_ref(), "base");
        assert_eq!(vm.flat(&r_leaf).as_ref(), "leaf:base");
        assert_eq!(r_help.as_num(), Some(1.0));
        assert_eq!(r_st1.as_num(), Some(1.0));

        // Validation checks before applying (empty removal & shrunk chains are now allowed!).
        let v2_base = tree2.find("/datum/base").unwrap().index();
        let v2_mid = tree2.find("/datum/base/mid").unwrap().index();
        let v2_root = tree2.root().index();

        assert!(vm.can_install_proc_chain(ty_base, "greet", &[]));
        assert!(vm.can_install_proc_chain(
            ty_base,
            "hot_new_static",
            &tree2[v2_base].procs["hot_new_static"].value,
        ));
        assert!(vm.can_install_proc_chain(
            ty_base,
            "greet",
            &tree2[v2_base].procs["greet"].value,
        ));
        assert!(vm.can_install_proc_chain(
            ty_mid,
            "greet",
            &tree2[v2_mid].procs["greet"].value,
        ));
        assert!(vm.can_install_proc_chain(
            ty_base,
            "brand_new",
            &tree2[v2_base].procs["brand_new"].value,
        ));
        assert!(vm.can_install_proc_chain(
            root,
            "new_global",
            &tree2[v2_root].procs["new_global"].value,
        ));
        assert!(vm.can_install_proc(
            ty_base,
            0,
            "with_static",
            &tree2[v2_base].procs["with_static"].value[0],
        ));

        // Install structural proc chains + in-place proc body patches.
        let mut affected = crate::fast::HashSet::default();
        let mut names = crate::fast::HashSet::default();

        for (ty, name, proc_ref) in [
            (ty_base, "greet", &tree2[v2_base].procs["greet"]),
            (ty_mid, "greet", &tree2[v2_mid].procs["greet"]),
            (ty_base, "brand_new", &tree2[v2_base].procs["brand_new"]),
            (ty_base, "hot_new_static", &tree2[v2_base].procs["hot_new_static"]),
            (root, "new_global", &tree2[v2_root].procs["new_global"]),
        ] {
            let pname = vm
                .install_proc_chain(crate::interp::HotProcChainPatch {
                    target: crate::interp::HotTypeTarget::Boot(ty),
                    name: name.to_owned(),
                    values: proc_ref.value.clone(),
                    declaration: proc_ref
                        .declaration
                        .as_deref()
                        .map(crate::interp::HotProcDecl::from),
                })
                .expect("chain install must succeed");
            affected.insert(ty);
            names.insert(pname);
        }
        assert!(vm.install_proc(
            root,
            0,
            "call_helper",
            tree2[v2_root].procs["call_helper"].value[0].clone(),
        ));
        names.insert("call_helper");
        assert!(vm.install_proc(
            ty_base,
            0,
            "with_static",
            tree2[v2_base].procs["with_static"].value[0].clone(),
        ));
        names.insert("with_static");

        vm.invalidate_structural_procs(&affected, &names);

        // Verify CallIC invalidation, method_layout recomputation, extended chain `..()`,
        // intermediate override insertion into `parent_entry`, brand-new global/method,
        // and preserved proc-local static state!
        let r_mid2 = vm.call_global_pub(&mut frame, "run_greet", vec![(None, Value::Ref(mid_id))]).unwrap();
        let r_leaf2 = vm.call_global_pub(&mut frame, "run_greet", vec![(None, Value::Ref(leaf_id))]).unwrap();
        let r_help2 = vm.call_global_pub(&mut frame, "call_helper", vec![]).unwrap();
        let r_new = vm.call_proc(Value::Ref(mid_id), "brand_new", vec![], Value::Null).unwrap();
        let r_new_st1 = vm.call_proc(Value::Ref(mid_id), "hot_new_static", vec![], Value::Null).unwrap();
        let r_new_st2 = vm.call_proc(Value::Ref(mid_id), "hot_new_static", vec![], Value::Null).unwrap();
        let r_st2 = vm.call_proc(Value::Ref(mid_id), "with_static", vec![], Value::Null).unwrap();
        assert_eq!(vm.flat(&r_mid2).as_ref(), "mid:base!");
        assert_eq!(vm.flat(&r_leaf2).as_ref(), "leaf:mid:base!");
        assert_eq!(r_help2.as_num(), Some(30.0));
        assert_eq!(r_new.as_num(), Some(21.0));
        assert_eq!(r_new_st1.as_num(), Some(1.0));
        assert_eq!(r_new_st2.as_num(), Some(2.0));
        assert_eq!(r_st2.as_num(), Some(11.0));

        // Shrinking an extended override chain AND removing a subtype override via empty tombstone
        // are now supported live, restoring slot 0 and invalidating CallIC + parent_entry!
        assert!(vm.can_install_proc_chain(
            ty_base,
            "greet",
            &tree2[v2_base].procs["greet"].value[..1],
        ));
        let mut shrink_types = crate::fast::HashSet::default();
        let mut shrink_names = crate::fast::HashSet::default();
        shrink_names.insert(
            vm.install_proc_chain(crate::interp::HotProcChainPatch {
                target: crate::interp::HotTypeTarget::Boot(ty_base),
                name: "greet".to_owned(),
                values: tree2[v2_base].procs["greet"].value[..1].to_vec(),
                declaration: tree2[v2_base].procs["greet"]
                    .declaration
                    .as_deref()
                    .map(crate::interp::HotProcDecl::from),
            })
            .expect("shrinking override chain must succeed"),
        );
        shrink_types.insert(ty_base);
        shrink_names.insert(
            vm.install_proc_chain(crate::interp::HotProcChainPatch {
                target: crate::interp::HotTypeTarget::Boot(ty_mid),
                name: "greet".to_owned(),
                values: Vec::new(),
                declaration: None,
            })
            .expect("empty removal tombstone must succeed"),
        );
        shrink_types.insert(ty_mid);
        vm.invalidate_structural_procs(&shrink_types, &shrink_names);

        let r_mid3 = vm.call_global_pub(&mut frame, "run_greet", vec![(None, Value::Ref(mid_id))]).unwrap();
        let r_leaf3 = vm.call_global_pub(&mut frame, "run_greet", vec![(None, Value::Ref(leaf_id))]).unwrap();
        assert_eq!(vm.flat(&r_mid3).as_ref(), "base");
        assert_eq!(vm.flat(&r_leaf3).as_ref(), "leaf:base");
    }

    #[test]
    fn hot_vars_swap_live_defaults_and_reject_conflicts_or_impure_inits() {
        let v1_src = r#"
var/global/G_EXISTING = 1

/datum/gear
    var/tier = 1

/datum/unit
    var/hp = 100
    var/static/total = 5

/datum/unit/boss
    hp = 500

/proc/read_hp(datum/unit/u)
    return u.hp

/world/New()
    return
"#;
        let v2_src = r#"
var/global/G_EXISTING = 1
var/global/G_HOT = 42

/datum/gear
    var/tier = 1

/datum/unit
    var/hp = 200
    var/armor = 25
    var/list/buffs = list()
    var/datum/unit/target = null
    var/static/total = 5
    var/static/bonus = 12
    var/list/bad_list = list(1, 2)
    var/bad_new = new /datum/gear()

/datum/unit/boss
    hp = 500

/world/New()
    return
"#;
        let dir1 = tempfile::tempdir().unwrap();
        let dme1 = dir1.path().join("v1_vars.dme");
        std::fs::write(&dme1, v1_src).unwrap();
        let (ctx1, tree1, _) = crate::load(&dme1, false, None).unwrap();
        let mut vm = Vm::new(ctx1, tree1, dir1.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let dir2 = tempfile::tempdir().unwrap();
        let dme2 = dir2.path().join("v2_vars.dme");
        std::fs::write(&dme2, v2_src).unwrap();
        let (_ctx2, tree2, _) = crate::load(&dme2, false, None).unwrap();

        let ty_unit = vm.find_type("/datum/unit").unwrap();
        let ty_boss = vm.find_type("/datum/unit/boss").unwrap();
        let root = vm.tree.root().index();
        let v2_unit = tree2.find("/datum/unit").unwrap().index();
        let v2_root = tree2.root().index();

        let u1 = vm.instantiate(ty_unit).unwrap();
        let u2 = vm.instantiate(ty_unit).unwrap();
        let b1 = vm.instantiate(ty_boss).unwrap();
        vm.set_var(&Value::Global, "G_U1", Value::Ref(u1)).unwrap();
        vm.set_var(&Value::Global, "G_U2", Value::Ref(u2)).unwrap();
        vm.set_var(&Value::Global, "G_B1", Value::Ref(b1)).unwrap();

        // Mutate u2.hp, live global G_EXISTING, and live static total.
        vm.set_var(&Value::Ref(u2), "hp", Value::Num(77.0)).unwrap();
        vm.set_var(&Value::Global, "G_EXISTING", Value::Num(999.0)).unwrap();
        vm.set_var(&Value::Ref(u1), "total", Value::Num(888.0)).unwrap();

        // Warm up FieldIC on read_hp.
        let mut frame = crate::interp::Frame::new(Value::Null, Value::Null);
        assert_eq!(vm.call_global_pub(&mut frame, "read_hp", vec![(None, Value::Ref(u1))]).unwrap().as_num(), Some(100.0));
        assert_eq!(vm.call_global_pub(&mut frame, "read_hp", vec![(None, Value::Ref(u2))]).unwrap().as_num(), Some(77.0));
        assert_eq!(vm.call_global_pub(&mut frame, "read_hp", vec![(None, Value::Ref(b1))]).unwrap().as_num(), Some(500.0));

        let make_patch = |ty: NodeIndex, src_ty: NodeIndex, name: &str, is_static: bool| {
            let tv = &tree2[src_ty].vars[name];
            let decl_flags = tv.declaration.as_ref().map(|d| {
                let mut f = dm::ast::VarTypeFlags::empty();
                if d.var_type.flags.is_const() {
                    f |= dm::ast::VarTypeFlags::CONST;
                }
                if d.var_type.flags.is_tmp() {
                    f |= dm::ast::VarTypeFlags::TMP;
                }
                if is_static && ty != root {
                    f |= dm::ast::VarTypeFlags::STATIC;
                }
                f
            });
            crate::interp::HotVarPatch {
                target: crate::interp::HotTypeTarget::Boot(ty),
                name: name.to_owned(),
                is_new: !tree1[ty].vars.contains_key(name),
                op: crate::interp::HotVarOp::Set {
                    value: tv.value.clone(),
                    decl_flags,
                    is_static,
                    decl_type_path: tv
                        .declaration
                        .as_ref()
                        .and_then(|d| (!d.var_type.type_path.is_empty()).then(|| d.var_type.type_path.to_vec())),
                },
            }
        };

        // Arbitrary/complex initializers (`list(1, 2)`, `new /datum/unit()`) and static flips
        // are now supported cleanly!
        assert!(vm.can_install_hot_var(&make_patch(ty_unit, v2_unit, "bad_list", false)));
        assert!(vm.can_install_hot_var(&make_patch(ty_unit, v2_unit, "bad_new", false)));
        assert!(vm.can_install_hot_var(&make_patch(ty_unit, v2_unit, "hp", true)));
        assert!(vm.can_install_hot_var(&make_patch(ty_unit, v2_unit, "total", false)));

        let patches = vec![
            make_patch(ty_unit, v2_unit, "hp", false),
            make_patch(ty_unit, v2_unit, "armor", false),
            make_patch(ty_unit, v2_unit, "buffs", false),
            make_patch(ty_unit, v2_unit, "target", false),
            make_patch(ty_unit, v2_unit, "bad_list", false),
            make_patch(ty_unit, v2_unit, "bad_new", false),
            make_patch(ty_unit, v2_unit, "total", true),
            make_patch(ty_unit, v2_unit, "bonus", true),
            make_patch(root, v2_root, "G_EXISTING", true),
            make_patch(root, v2_root, "G_HOT", true),
        ];
        for p in &patches {
            assert!(vm.can_install_hot_var(p), "patch {} must be valid", p.name);
        }
        assert_eq!(vm.install_hot_vars(patches), 10);

        // Live heap defaults swap + FieldIC automatic invalidation.
        assert_eq!(vm.call_global_pub(&mut frame, "read_hp", vec![(None, Value::Ref(u1))]).unwrap().as_num(), Some(200.0));
        assert_eq!(vm.call_global_pub(&mut frame, "read_hp", vec![(None, Value::Ref(u2))]).unwrap().as_num(), Some(77.0));
        assert_eq!(vm.call_global_pub(&mut frame, "read_hp", vec![(None, Value::Ref(b1))]).unwrap().as_num(), Some(500.0));

        // Newly added complex initializers (`list(1, 2)` and `new /datum/unit()`) materialized cleanly on live & new instances!
        let u3 = vm.instantiate(ty_unit).unwrap();
        let l_u1 = vm.get_var(&Value::Ref(u1), "bad_list").unwrap();
        let l_u3 = vm.get_var(&Value::Ref(u3), "bad_list").unwrap();
        if let (Value::List(a), Value::List(b)) = (&l_u1, &l_u3) {
            assert!(!Rc::ptr_eq(a, b));
            assert_eq!(a.borrow().items.len(), 2);
            assert_eq!(b.borrow().items.len(), 2);
            assert_eq!(a.borrow().items[0].as_num(), Some(1.0));
            assert_eq!(a.borrow().items[1].as_num(), Some(2.0));
        } else {
            panic!("expected list values for bad_list");
        }
        let n_u1 = vm.get_var(&Value::Ref(u1), "bad_new").unwrap();
        let n_u3 = vm.get_var(&Value::Ref(u3), "bad_new").unwrap();
        assert!(matches!(n_u1, Value::Ref(id) if id != u1));
        assert!(matches!(n_u3, Value::Ref(id) if id != u3 && Some(id) != n_u1.as_ref()));

        // Newly added instance var on live objects, subclass, and freshly instantiated object.
        assert_eq!(vm.get_var(&Value::Ref(u1), "armor").unwrap().as_num(), Some(25.0));
        assert_eq!(vm.get_var(&Value::Ref(b1), "armor").unwrap().as_num(), Some(25.0));
        assert_eq!(vm.get_var(&Value::Ref(u3), "armor").unwrap().as_num(), Some(25.0));

        // Lazy empty list materializes distinct lists per live instance.
        let buffs1 = vm.get_var(&Value::Ref(u1), "buffs").unwrap();
        let buffs2 = vm.get_var(&Value::Ref(u2), "buffs").unwrap();
        if let (Value::List(l1), Value::List(l2)) = (&buffs1, &buffs2) {
            assert!(!Rc::ptr_eq(l1, l2));
            assert!(l1.borrow().items.is_empty());
            l1.borrow_mut().items.push(Value::Num(1.0));
            assert_eq!(l1.borrow().items.len(), 1);
            assert_eq!(l2.borrow().items.len(), 0);
        } else {
            panic!("expected list values for buffs");
        }

        // Static and global vars preserve existing live state and initialize brand-new ones.
        assert_eq!(vm.get_var(&Value::Ref(u1), "total").unwrap().as_num(), Some(888.0));
        assert_eq!(vm.get_var(&Value::Global, "G_EXISTING").unwrap().as_num(), Some(999.0));
        assert_eq!(vm.get_var(&Value::Global, "G_HOT").unwrap().as_num(), Some(42.0));
        assert_eq!(vm.get_var(&Value::Ref(b1), "bonus").unwrap().as_num(), Some(12.0));
        vm.set_var(&Value::Ref(u1), "bonus", Value::Num(99.0)).unwrap();
        assert_eq!(vm.get_var(&Value::Ref(b1), "bonus").unwrap().as_num(), Some(99.0));

        // Declared type, initial(), and vars lists reflect hot vars.
        assert_eq!(vm.declared_type(ty_boss, "target"), Some(ty_unit));
        assert_eq!(vm.initial_type_var(ty_unit, "hp").unwrap().as_num(), Some(200.0));
        assert_eq!(vm.initial_type_var(ty_unit, "armor").unwrap().as_num(), Some(25.0));
        assert_eq!(vm.type_var_default(ty_boss, "hp").unwrap().as_num(), Some(500.0));

        // Now flip `hp` non-static -> static AND `total` static -> non-static live!
        assert_eq!(
            vm.install_hot_vars(vec![
                make_patch(ty_unit, v2_unit, "hp", true),
                make_patch(ty_unit, v2_unit, "total", false),
            ]),
            2
        );
        // `hp` is now static (stale own value `77` on u2 was stripped so u1/u2/b1 share static hp=200!).
        assert_eq!(vm.call_global_pub(&mut frame, "read_hp", vec![(None, Value::Ref(u1))]).unwrap().as_num(), Some(200.0));
        assert_eq!(vm.call_global_pub(&mut frame, "read_hp", vec![(None, Value::Ref(u2))]).unwrap().as_num(), Some(200.0));
        vm.set_var(&Value::Ref(u1), "hp", Value::Num(333.0)).unwrap();
        assert_eq!(vm.call_global_pub(&mut frame, "read_hp", vec![(None, Value::Ref(u2))]).unwrap().as_num(), Some(333.0));
        // `total` is now non-static per-instance (defaults to 5, independent across instances!).
        assert_eq!(vm.get_var(&Value::Ref(u1), "total").unwrap().as_num(), Some(5.0));
        assert_eq!(vm.get_var(&Value::Ref(u2), "total").unwrap().as_num(), Some(5.0));
        vm.set_var(&Value::Ref(u1), "total", Value::Num(11.0)).unwrap();
        assert_eq!(vm.get_var(&Value::Ref(u1), "total").unwrap().as_num(), Some(11.0));
        assert_eq!(vm.get_var(&Value::Ref(u2), "total").unwrap().as_num(), Some(5.0));
    }

    #[test]
    fn else_if_condition_runtime_error_reports_else_if_line() {
        let code = "\
/datum/probe
    proc/truthy_no()
        return 0

/proc/check_arms(a, b, c)
    if(a)
        return 1
    else if(b.truthy_no())
        return 2
    else if(c.truthy_no())
        return 3
    return 0

/proc/check_folded(b)
    if(0)
        return 1
    else if(b.truthy_no())
        return 2
    return 0
";
        let mut vm = vm_for(code);
        vm.vm_enabled = true;
        compile_global(&mut vm, "check_arms");
        compile_global(&mut vm, "check_folded");

        let probe_ty = vm.find_type("/datum/probe").unwrap();
        let probe = vm.instantiate(probe_ty).unwrap();
        let mut frame = crate::interp::Frame::new(Value::Null, Value::Null);
        // Propagate runtime errors directly so we inspect RtError.loc independent of DEBUG.
        vm.try_depth = 1;

        // First `else if` condition is on line 8 (not opening `if` on line 6).
        let err1 = vm
            .call_global_pub(
                &mut frame,
                "check_arms",
                vec![(None, Value::Num(0.0)), (None, Value::Null), (None, Value::Null)],
            )
            .expect_err("first else if must fail on null.truthy_no()");
        assert_eq!(err1.loc.map(|l| l.line), Some(8), "err1={err1:?}");

        // Second `else if` condition is on line 10.
        let err2 = vm
            .call_global_pub(
                &mut frame,
                "check_arms",
                vec![(None, Value::Num(0.0)), (None, Value::Ref(probe)), (None, Value::Null)],
            )
            .expect_err("second else if must fail on null.truthy_no()");
        assert_eq!(err2.loc.map(|l| l.line), Some(10), "err2={err2:?}");

        // `else if` after dead constant-folded `if(0)` still reports line 17 (not line 15).
        let err3 = vm
            .call_global_pub(&mut frame, "check_folded", vec![(None, Value::Null)])
            .expect_err("else if after folded if(0) must fail on null.truthy_no()");
        assert_eq!(err3.loc.map(|l| l.line), Some(17), "err3={err3:?}");
    }

    #[test]
    fn hot_proc_chains_updates_overrides_proc_refs_display_and_dispatch() {
        let v1_src = r#"
/datum/base
    proc/greet()
        return "base:[__PROC__]:[callee.proc]"

/datum/base/mid

/world/New()
    return
"#;
        let v2_src = r#"
/datum/base
    proc/greet()
        return "base:[__PROC__]:[callee.proc]"
    greet()
        return "base2:[__PROC__]:[callee.proc]([..()])"

/datum/base/mid
    greet()
        return "mid:[__PROC__]:[callee.proc]([..()])"

/world/New()
    return
"#;
        let dir1 = tempfile::tempdir().unwrap();
        let dme1 = dir1.path().join("v1.dme");
        std::fs::write(&dme1, v1_src).unwrap();
        let (ctx1, tree1, _) = crate::load(&dme1, false, None).unwrap();
        let mut vm = Vm::new(ctx1, tree1, dir1.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let dir2 = tempfile::tempdir().unwrap();
        let dme2 = dir2.path().join("v2.dme");
        std::fs::write(&dme2, v2_src).unwrap();
        let (_ctx2, tree2, _) = crate::load(&dme2, false, None).unwrap();

        let ty_base = vm.find_type("/datum/base").unwrap();
        let ty_mid = vm.find_type("/datum/base/mid").unwrap();
        assert!(!vm.overrides_proc(ty_base, "greet"));
        assert!(!vm.overrides_proc(ty_mid, "greet"));
        assert!(vm.override_ref(["datum", "base", "mid", "greet"].into_iter()).is_none());

        let v2_base = tree2.find("/datum/base").unwrap().index();
        let v2_mid = tree2.find("/datum/base/mid").unwrap().index();
        let mut affected = crate::fast::HashSet::default();
        let mut names = crate::fast::HashSet::default();
        for (ty, proc_ref) in [
            (ty_base, &tree2[v2_base].procs["greet"]),
            (ty_mid, &tree2[v2_mid].procs["greet"]),
        ] {
            let pname = vm
                .install_proc_chain(crate::interp::HotProcChainPatch {
                    target: crate::interp::HotTypeTarget::Boot(ty),
                    name: "greet".to_owned(),
                    values: proc_ref.value.clone(),
                    declaration: proc_ref
                        .declaration
                        .as_deref()
                        .map(crate::interp::HotProcDecl::from),
                })
                .expect("chain install must succeed");
            affected.insert(ty);
            names.insert(pname);
        }
        vm.invalidate_structural_procs(&affected, &names);

        assert!(vm.overrides_proc(ty_base, "greet"));
        assert!(vm.overrides_proc(ty_mid, "greet"));

        let decl_base = vm.declared_proc_ref(Some(ty_base), "greet");
        let ov_base = vm.override_ref(["datum", "base", "greet"].into_iter()).expect("base override ref");
        let ov_mid = vm.override_ref(["datum", "base", "mid", "greet"].into_iter()).expect("mid override ref");
        let greet_sym = vm.intern("greet");
        let scope_base = vm.proc_reference(&Value::Path(ty_base), greet_sym, "greet").unwrap();
        let scope_mid = vm.proc_reference(&Value::Path(ty_mid), greet_sym, "greet").unwrap();

        assert_eq!(vm.flat(&decl_base).as_ref(), "/datum/base/proc/greet");
        assert_eq!(vm.flat(&ov_base).as_ref(), "/datum/base/greet");
        assert_eq!(vm.flat(&ov_mid).as_ref(), "/datum/base/mid/greet");
        assert_eq!(vm.flat(&scope_base).as_ref(), "/datum/base/greet");
        assert_eq!(vm.flat(&scope_mid).as_ref(), "/datum/base/mid/greet");
        assert!(!decl_base.dm_eq(&ov_base));
        assert!(ov_base.dm_eq(&scope_base));
        assert!(ov_mid.dm_eq(&scope_mid));

        let mid_obj = Value::Ref(vm.instantiate(ty_mid).unwrap());
        let mut frame = crate::interp::Frame::new(Value::Null, Value::Null);
        let r_decl = vm.dynamic_call(&mut frame, &[(None, mid_obj.clone()), (None, decl_base)], vec![]).unwrap();
        let r_ov_base = vm.dynamic_call(&mut frame, &[(None, mid_obj.clone()), (None, ov_base)], vec![]).unwrap();
        let r_ov_mid = vm.dynamic_call(&mut frame, &[(None, mid_obj), (None, ov_mid)], vec![]).unwrap();
        assert_eq!(vm.flat(&r_decl).as_ref(), "base:/datum/base/proc/greet:/datum/base/proc/greet");
        assert_eq!(
            vm.flat(&r_ov_base).as_ref(),
            "base2:/datum/base/greet:/datum/base/greet(base:/datum/base/proc/greet:/datum/base/proc/greet)"
        );
        assert_eq!(
            vm.flat(&r_ov_mid).as_ref(),
            "mid:/datum/base/mid/greet:/datum/base/mid/greet(base2:/datum/base/greet:/datum/base/greet(base:/datum/base/proc/greet:/datum/base/proc/greet))"
        );
    }

    #[test]
    fn leading_colon_override_paths_are_rejected_in_vm_ast_and_vars() {
        // Leading-colon override paths fail at compile time with `undefined type path`
        // in var initializers, global procs, and type procs (matching BYOND 516.1689).
        for snippet in [
            r#"/datum/a/proc/f()
	return "a"
/datum/a/b/f()
	return "b"
/datum/holder
	var/bad = :datum/a/b/f
"#,
            r#"/datum/a/proc/f()
	return "a"
/datum/a/b/f()
	return "b"
/proc/read_bad_in_global()
	return :datum/a/b/f
"#,
            r#"/datum/a/proc/f()
	return "a"
/datum/a/b/f()
	return "b"
/datum/a/proc/read_bad_in_type()
	return :datum/a/b/f
"#,
        ] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("test.dme");
            std::fs::write(&dme, snippet).unwrap();
            let err = crate::load(&dme, false, None)
                .err()
                .expect("leading-colon override path must fail to compile");
            assert!(err.to_string().contains("failed to parse"), "{snippet}: {err}");
        }

        // Defense-in-depth: runtime path resolution also refuses unresolved non-slash override paths.
        let vm = vm_for(r#"/datum/a/proc/f()
	return "a"
/datum/a/b/f()
	return "b"
"#);
        let colon_path: &'static [(dm::ast::PathOp, dm::ast::Ident)] = Box::leak(Box::new([
            (dm::ast::PathOp::Colon, "datum".to_owned()),
            (dm::ast::PathOp::Slash, "a".to_owned()),
            (dm::ast::PathOp::Slash, "b".to_owned()),
            (dm::ast::PathOp::Slash, "f".to_owned()),
        ]));
        let err = vm
            .resolve_path_value(colon_path)
            .expect_err("resolve_path_value must reject leading-colon override path");
        assert!(err.msg.contains("unknown type"), "{err:?}");
    }

    fn vm_for_mode(code: &str, use_vm: bool, verify_gc: bool) -> Vm {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("test.dme");
        let sav = dir.path().join("test.sav").to_string_lossy().replace('\\', "/");
        let rendered = code.replace("__TMP_SAV__", &sav);
        std::fs::write(&dme, rendered).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.vm_enabled = use_vm;
        if verify_gc {
            vm.gc_verify_override = Some((1, true));
        }
        vm.boot(&[]).unwrap();
        vm
    }

    fn run_all_tiers<F: Fn(&mut Vm, &'static str)>(code: &str, verify_gc: bool, check: F) {
        // 1. AST interpreter
        {
            let mut vm = vm_for_mode(code, false, verify_gc);
            check(&mut vm, "ast");
        }
        // 2. Bytecode VM (with JIT disabled when built with --features jit)
        {
            #[cfg(feature = "jit")]
            let mut vm = with_jit_override(false, 64, || vm_for_mode(code, true, verify_gc));
            #[cfg(not(feature = "jit"))]
            let mut vm = vm_for_mode(code, true, verify_gc);
            check(&mut vm, "vm");
        }
        // 3. Cranelift JIT at threshold=1
        #[cfg(feature = "jit")]
        {
            with_jit_override(true, 1, || {
                let mut vm = vm_for_mode(code, true, verify_gc);
                check(&mut vm, "jit");
            });
        }
    }

    #[test]
    fn wave2_d01_pure_leaf_short_circuit_stack_parity() {
        let src = r#"
var/global/OUT = ""

/proc/leaf_add_and(a, b)
    return 10 + (a && b)

/proc/leaf_eq_and(a, b)
    return 10 == (a && b)

/proc/leaf_add_or(a, b)
    return 10 + (a || b)

/proc/leaf_eq_or(a, b)
    return 10 == (a || b)

/proc/leaf_combo(a, b, c, d)
    return (a && b) + (c || d)

/world/New()
    OUT = "[leaf_add_and(1, 5)]|[leaf_add_and(0, 5)]|[leaf_eq_and(1, 10)]|[leaf_eq_and(0, 10)]|[leaf_add_or(0, 7)]|[leaf_add_or(3, 7)]|[leaf_eq_or(0, 10)]|[leaf_eq_or(10, 2)]|[leaf_combo(1, 4, 0, 6)]|[leaf_combo(0, 4, 9, 6)]"
"#;
        run_all_tiers(src, false, |vm, tier| {
            assert_eq!(
                get_global_str(vm, "OUT"),
                "15|10|1|0|17|13|1|1|10|9",
                "tier={tier}"
            );
            if tier == "vm" {
                let cp = compile_global(vm, "leaf_add_and");
                assert!(cp.pure_leaf, "leaf_add_and should use pure_leaf fast path");
            }
        });
    }

    #[test]
    fn wave2_d05_int_mod_overflow_and_special_floats() {
        let src = r#"
var/global/OUT = ""

/proc/do_mod(a, b)
    return a % b

/proc/mod_zero_caught(a)
    try
        return do_mod(a, 0)
    catch(var/exception/e)
        return "err"

/world/New()
    var/inf = 1.#INF
    var/ninf = -1.#INF
    var/nan = 1.#IND
    var/r1 = do_mod(-1e20, -1)
    var/r2 = do_mod(ninf, -1)
    var/r3 = do_mod(inf, ninf)
    var/r4 = do_mod(1, nan)
    var/r5 = do_mod(nan, nan)
    var/r6 = do_mod(nan, 3)
    var/r7 = do_mod(inf, 2)
    var/r8 = do_mod(ninf, 2)
    var/r9 = do_mod(3e9, 100)
    var/r10 = mod_zero_caught(5)
    OUT = "[r1]|[r2]|[r3]|[r4]|[r5]|[r6]|[r7]|[r8]|[r9]|[r10]"
"#;
        run_all_tiers(src, false, |vm, tier| {
            // Exact BYOND 516.1689 results (verified via i32-clamped safe i64 mod, zero Rust panics):
            // -2147483647 % -1 == 0, 2147483647 % -2147483647 == 0, 1 % -2147483648 == 1,
            // -2147483648 % -2147483648 == 0, -2147483648 % 3 == -2, 2147483647 % 2 == 1,
            // -2147483647 % 2 == -1, 2147483647 % 100 == 47
            assert_eq!(
                get_global_str(vm, "OUT"),
                "0|0|0|1|0|-2|1|-1|47|err",
                "tier={tier}"
            );
        });
    }

    #[test]
    fn wave2_b01_stack_overflow_aborts_fiber_cleanly() {
        // Run with a 16 MiB OS stack (matching standby.rs) so unoptimized `dev-fast` builds
        // reach `MAX_DEPTH = 400` in AST mode without tripping the default 2 MiB test thread stack.
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(|| {
                let src = r#"
var/global/CAUGHT = 0
var/global/AFTER_LOOP = 0
var/global/RESUMED = 0

/proc/rec_inf()
    while(1)
        rec_inf()

/proc/rec_plain()
    return rec_plain() + 1

/world/New()
    try
        rec_plain()
    catch(var/exception/e)
        CAUGHT = 1
    RESUMED = 1
    spawn(0)
        rec_inf()
        AFTER_LOOP = 1
"#;
                for use_vm in [false, true] {
                    let mut vm = vm_for_mode(src, use_vm, false);
                    assert_eq!(get_global_str(&mut vm, "CAUGHT"), "1", "use_vm={use_vm}");
                    assert_eq!(get_global_str(&mut vm, "RESUMED"), "1", "use_vm={use_vm}");
                    // Stepping the scheduler must abort the overflowing `while(1) rec_inf()` fiber cleanly
                    // without hanging or reaching `AFTER_LOOP = 1`.
                    let start = std::time::Instant::now();
                    vm.run_scheduler();
                    assert!(
                        start.elapsed() < std::time::Duration::from_secs(5),
                        "stack overflow fiber must abort promptly (use_vm={use_vm})"
                    );
                    assert_eq!(get_global_str(&mut vm, "AFTER_LOOP"), "0", "use_vm={use_vm}");
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn wave2_d02_d03_d04_d09_d11_d15_and_perf11_unified_semantics() {
        let src = r#"
var/global/OUT = ""

/proc/range_sum(s, e, st)
    var/acc = 0
    for(var/i = s to e step st)
        acc += i
    return acc

/proc/range_err(s, e, st)
    try
        return range_sum(s, e, st)
    catch(var/exception/ex)
        return "err"

/proc/cmp_nan(x, y)
    var/a = (x < y) ? 1 : 0
    var/b = (x <= y) ? 1 : 0
    var/c = (x > y) ? 1 : 0
    var/d = (x >= y) ? 1 : 0
    return a * 8 + b * 4 + c * 2 + d

/proc/sw_range(v)
    switch(v)
        if(-5 to 5)
            return "hit"
        else
            return "miss"

/proc/fmod_op(a, b)
    return a %% b

/proc/pow_op(a, b)
    return a ** b

/proc/sqrt_op(x)
    return sqrt(x)

/proc/shift_ops(a, n)
    return (a << n) + (a >> n)

/proc/math_builtins_check(x, y)
    var/s1 = sign(x)
    var/s2 = sign(y)
    var/l = lerp(10, 20, 0.25)
    var/t = trunc(-3.9)
    var/f1 = fract(3.25)
    var/f2 = fract(1.#INF)
    var/f3 = fract(-1.#INF)
    var/ii = isinf(1.#INF)
    var/in1 = isnan(1.#IND)
    return s1 + s2 + l + t + f1 + f2 + f3 + ii + in1

/world/New()
    var/nan = 1.#IND
    // Warm up JIT procs first so error paths test JIT bailouts too.
    for(var/w in 1 to 4)
        range_sum(1, 3, 1)
        cmp_nan(1, 2)
        fmod_op(5, 2)
        pow_op(2, 3)
        sqrt_op(9)
        shift_ops(16, 1)
        math_builtins_check(5, -5)

    // D-02: step == 0 -> 0 iters, non-Num -> error, NaN step -> cur >= end branch (terminates if cur < end)
    var/r_step0 = range_sum(1, 5, 0)
    var/r_null = range_err(null, 5, 1)
    var/r_text = range_err(1, "5", 1)
    var/r_nan = range_sum(1, 5, nan)

    // D-03: NaN ordered comparisons always false (0)
    var/c1 = cmp_nan(nan, 1)
    var/c2 = cmp_nan(null, nan)
    var/c3 = cmp_nan(nan, null)
    var/c4 = cmp_nan(nan, nan)

    // D-04: string range `in`
    var/in_yes = ("b" in "a" to "c") ? 1 : 0
    var/in_no = ("d" in "a" to "c") ? 1 : 0

    // D-09: switch(null) must not match numeric range
    var/sw_null = sw_range(null)
    var/sw_zero = sw_range(0)

    // D-11: %% 0, (-a)**frac, sqrt(-1) raise errors cleanly across AST/VM/JIT
    var/e_fmod = "ok"
    try
        fmod_op(5, 0)
    catch(var/exception/e)
        e_fmod = "err"
    var/e_fmod_neg0 = "ok"
    try
        fmod_op(5, -0.0)
    catch(var/exception/e)
        e_fmod_neg0 = "err"
    var/e_pow = "ok"
    try
        pow_op(-2, 0.5)
    catch(var/exception/e)
        e_pow = "err"
    var/ok_pow = pow_op(-2, 2)
    var/e_sqrt = "ok"
    try
        sqrt_op(-1)
    catch(var/exception/e)
        e_sqrt = "err"

    // D-15: shift counts >= 2^32 (f32 2^32 -> count 0, next_up 2^32+512=4294967808 -> saturates to 31, mod 32 for 33 -> 1)
    var/sh1 = shift_ops(16, 4294967296)
    var/sh2 = shift_ops(16, 33)
    var/sh3 = shift_ops(16, 4294967808) + (1 << 4294967808)

    // PERF-11: promoted builtins + JIT intrinsics
    var/mb = math_builtins_check(nan, -7)
    var/jt = jointext(list("a", "b", "c"), "-")
    var/rt1 = replacetext("Hello hello", "hello", "X")
    var/rt2 = replacetextEx("Hello hello", "hello", "X")
    var/sp = jointext(splittext("x:y:z", ":"), ",")
    var/lg = round(log(10, 100) + 0.001)
    var/tn = round(tan(45) * 100 + 0.5)
    var/at = round(arctan(1) + 0.5)

    OUT = "[r_step0]|[r_null]|[r_text]|[r_nan]|[c1]|[c2]|[c3]|[c4]|[in_yes]|[in_no]|[sw_null]|[sw_zero]|[e_fmod]|[e_fmod_neg0]|[e_pow]|[ok_pow]|[e_sqrt]|[sh1]|[sh2]|[sh3]|[mb]|[jt]|[rt1]|[rt2]|[sp]|[lg]|[tn]|[at]"
"#;
        run_all_tiers(src, false, |vm, tier| {
            // mb = sign(nan)=0 + sign(-7)=-1 + lerp=12.5 + trunc=-3 + fract(3.25)=0.25 + 0 + 0 + 1 + 1 = 10.75
            // sh1 = (16 << 0) + (16 >> 0) = 32; sh2 = (16 << 1) + (16 >> 1) = 40; sh3 = (16 << 31)&0xFFFFFF + (16 >> 31) + (1 << 31)&0xFFFFFF = 0
            assert_eq!(
                get_global_str(vm, "OUT"),
                "0|err|err|0|0|0|0|0|1|0|miss|hit|err|err|err|4|err|32|40|0|10.75|a-b-c|X X|Hello X|x,y,z|2|100|45",
                "tier={tier}"
            );
        });
    }

    #[test]
    fn wave2_b03_b05_b11_b14_b02_and_handoffs() {
        let src = r#"
var/global/OUT = ""

/datum/negable
    var/v = 7
    proc/operator-()
        return -v

/datum/named_proc
    proc/foo()
        return 1

/datum/holder
    var/x = 42
    var/num_field = 10

/obj/actor
    bounds = "1,1 to 16,16"
    alpha = 200
    dir = NORTH
    opacity = 0

/proc/check_initial_arglist()
    return initial(arglist(args))

/proc/check_for_predecl()
    var/i = 9
    var/out = 0
    for(var/i = i, i < 12, i++)
        out += i
    return out

/world/New()
    // B-03: 0-arg operator-() + strict text+non-text error + text+null
    var/datum/negable/N = new
    var/neg_val = -N
    var/tnull = "hi" + null
    var/tnum_err = "ok"
    try
        var/bad = "hi" + 1
        tnum_err = "[bad]"
    catch(var/exception/e)
        tnum_err = "err"

    // B-05: savefile indexing + compound assignment + unified invalid index write error
    var/savefile/SF = new("__TMP_SAV__")
    SF["k"] = 10
    SF["k"] += 5
    var/sf_v = SF["k"]
    var/obj/actor/A = new
    var/idx_err = "ok"
    try
        A.contents[1] = A
    catch(var/exception/e)
        idx_err = e.name

    // B-11: ProcRef::name
    var/pname = /datum/named_proc/proc/foo::name

    // B-14 & B-02: initial(non_obj.var), initial(arglist(list(H.x))), initial(arglist(args)), for(var/i = i, ...)
    var/non_obj = null
    var/init_null = isnull(initial(non_obj.x)) ? 1 : 0
    var/num_v = 5
    var/init_num = isnull(initial(num_v.x)) ? 1 : 0
    var/datum/holder/H = new
    H.x = 99
    var/init_al = "[initial(arglist(list(H.x)))],[check_initial_arglist(H.x)]"
    var/predecl = check_for_predecl()

    // Wave 1C handoffs: direct VM bounds/gender & locate(list_tag)
    A.bounds = "2,3 to 18,19"
    var/b_str = A.bounds
    var/gender_err = "ok"
    try
        A.gender = "invalid_gender_xyz"
    catch(var/exception/e)
        gender_err = "err"
    var/list/tagged = list(11, 22)
    tagged.tag = "w2_tagged_list"
    var/located_ok = (locate("w2_tagged_list") == tagged) ? 1 : 0

    // Wave 1C+1B handoffs: D-07 dead proxies (savedir, vars, contents, overlays), D-08 alist dead key pruning, vector.size f64
    var/list/p_vars = A.vars
    var/list/p_contents = A.contents
    var/list/p_overlays = A.overlays
    var/list/p_dir = SF.dir
    del(SF)
    var/sf_dir_dead = isnull(p_dir) ? 1 : 0

    // PERF-13: ALPHA, DIR, OPACITY fast paths & FieldCompound
    A.alpha = 300
    var/a_clamped = A.alpha
    A.dir = 0
    var/d_kept = A.dir
    A.dir = EAST
    var/d_east = A.dir
    A.opacity = 1
    A.opacity = 1
    var/op_on = A.opacity
    H.num_field += 5
    H.num_field -= 3
    H.num_field *= 2
    var/fc_val = H.num_field

    del(A)
    var/proxies_dead = (isnull(p_vars) && isnull(p_contents) && isnull(p_overlays)) ? 1 : 0

    // D-08: dead datum key pruning across assoc literal, bare literal, index, Add, +=, Copy
    var/datum/holder/K1 = new
    var/datum/holder/K2 = new
    var/datum/holder/K3 = new
    var/datum/holder/K4 = new
    var/datum/holder/K5 = new
    var/alist/AL = alist((K1) = "v1", K5)
    AL[K2] = "v2"
    AL.Add(K3)
    AL += K4
    var/alist/AL_COPY = AL.Copy()
    del(K1)
    del(K2)
    del(K3)
    del(K4)
    del(K5)
    var/al_len = AL.len
    var/al_copy_len = AL_COPY.len

    // vector(1,1).Normalize().size == 1
    var/vector/V = vector(1, 1)
    var/v_norm_size = V.Normalize().size

    // PERF-09 & PERF-10: plain-list assoc & methods
    var/list/PL = list("a" = 10, "b" = 20)
    PL.Add("c")
    PL["c"] = 30
    var/pl_check = "[PL["a"]],[PL.Find("b")],[PL.Join("-")]"

    OUT = "[neg_val]|[tnull]|[tnum_err]|[sf_v]|[idx_err]|[pname]|[init_null]|[init_num]|[init_al]|[predecl]|[b_str]|[gender_err]|[located_ok]|[sf_dir_dead]|[proxies_dead]|[a_clamped]|[d_kept]|[d_east]|[op_on]|[fc_val]|[al_len]|[al_copy_len]|[v_norm_size]|[pl_check]"
"#;
        run_all_tiers(src, true, |vm, tier| {
            assert_eq!(
                get_global_str(vm, "OUT"),
                "-7|hi|err|15|cannot write to indexed value in this type of list|foo|1|1|42,/list|66|2,3 to 18,19|err|1|1|1|255|1|4|1|24|0|0|1|10,2,a-b-c",
                "tier={tier}"
            );
        });
    }

    #[test]
    fn wave2_finish_world_does_not_exit_process_on_builtin_or_parent_world_del() {
        // 1. Default built-in /world/Del() (no user override)
        let mut vm1 = vm_for_mode("/world/New()\n    return\n", true, false);
        vm1.finish_world();

        // 2. User-overridden /world/Del() calling ..()
        let mut vm2 = vm_for_mode(
            r#"
var/global/DEL_RAN = 0
/world/Del()
    DEL_RAN = 1
    ..()
"#,
            true,
            false,
        );
        vm2.finish_world();
        assert_eq!(get_global_str(&mut vm2, "DEL_RAN"), "1");
    }

    #[cfg(feature = "jit")]
    #[test]
    fn wave2_jit_rshift_frameless_globals_and_2way_pic() {
        // Verify Value stays 16B and value_num_jit_layout discovers exact offsets.
        assert_eq!(std::mem::size_of::<Value>(), 16);
        assert_eq!(std::mem::size_of::<Option<Value>>(), 16);
        assert!(
            crate::value::value_num_jit_layout().is_some(),
            "value_num_jit_layout() must succeed on 16-byte Value"
        );

        let src = r#"
var/global/G_SCALE = 3
var/global/G_MAYBE = null
var/global/OUT = ""

/datum/item
    var/mass = 21
    var/energy = 10

/proc/jit_rshift_loop(n, shift_by = 1)
    var/acc = 0
    for(var/i = 1 to n)
        acc += (i >> shift_by) + (n >> shift_by)
    return acc

/proc/jit_rshift_list(list/nums)
    var/acc = 0
    for(var/i = 1 to nums.len)
        acc += nums[i] >> 2
    return acc

/proc/jit_rshift_sf(target)
    var/x = 0
    target >> x
    return x

/proc/jit_global_scan(list/items)
    var/total = 0
    for(var/datum/item/I in items)
        total += (I.mass + I.energy) * G_SCALE
    if(G_MAYBE)
        total += G_MAYBE
    return total

/world/New()
    // Build 2 distinct VarStore shapes:
    // - shape A (i % 2 == 0): mass == 21 (default-elided -> own=[energy])
    // - shape B (i % 2 == 1): mass == 25 (materialized -> own=[mass, energy])
    var/list/items = list()
    for(var/i = 1 to 20)
        var/datum/item/I = new
        if(i % 2 == 1)
            I.mass = 25
        else
            I.mass = 21
        I.energy = i
        items += I

    var/r_def = 0
    var/r_exp = 0
    var/r_lst = 0
    var/r_scan = 0
    var/list/nums = list(8, 16, 32, 64)
    for(var/pass = 1 to 6)
        r_def = jit_rshift_loop(10)
        r_exp = jit_rshift_loop(10, 2)
        r_lst = jit_rshift_list(nums)
        r_scan = jit_global_scan(items)

    // Mutate global from null -> num, then non-num (tests LoadGlobal bailout),
    // and delete an item + overwrite field with null (tests 2-way PIC invalidation & bailout).
    G_MAYBE = 100
    var/r_scan2 = jit_global_scan(items)
    var/datum/item/victim = items[1]
    del(victim)
    var/r_scan_del = jit_global_scan(items)
    var/datum/item/second = items[2]
    second.mass = null
    var/r_scan_null = jit_global_scan(items)

    // Savefile >> still executes exact savefile read (bails/skips JIT cleanly).
    var/savefile/SF = new("__TMP_SAV__")
    SF << 777
    var/sf_out = jit_rshift_sf(SF)
    del(SF)

    OUT = "[r_def]|[r_exp]|[r_lst]|[r_scan]|[r_scan2]|[r_scan_del]|[r_scan_null]|[sf_out]"
"#;
        // Run with JIT OFF first as oracle, then JIT ON (threshold=1) + GC verify ON.
        let expected = with_jit_override(false, 64, || {
            let mut vm = vm_for_mode(src, true, true);
            get_global_str(&mut vm, "OUT")
        });
        with_jit_override(true, 1, || {
            let mut vm = vm_for_mode(src, true, true);
            assert_eq!(get_global_str(&mut vm, "OUT"), expected);
            for name in ["jit_rshift_loop", "jit_rshift_list", "jit_global_scan"] {
                let cp = compile_global(&mut vm, name);
                assert_eq!(
                    cp.jit_state.get(),
                    JIT_STATE_READY,
                    "{name} must compile to Cranelift native code"
                );
            }
            assert!(vm.vm_stats.jit_compiled >= 3, "jit_compiled={}", vm.vm_stats.jit_compiled);
            assert!(vm.vm_stats.jit_calls >= 18, "jit_calls={}", vm.vm_stats.jit_calls);
        });
    }

    #[test]
    fn vm_opt_layout_invariants() {
        assert_eq!(std::mem::size_of::<Value>(), 16);
        assert_eq!(std::mem::size_of::<Option<Value>>(), 16);
        assert_eq!(std::mem::size_of::<crate::interp::Obj>(), 80);
        assert_eq!(std::mem::offset_of!(crate::interp::ObjPage, slots), 0);
        assert_eq!(std::mem::size_of::<Op>(), 8);
    }

    #[test]
    fn vm_opt_bare_ident_self_field_writes_and_shadowing_edge_cases() {
        let src = r#"
var/global/OUT = ""
var/global/G_SHARED = 100

/datum/base
    var/n = 0
    var/m = 10
    var/const/C_LOCKED = 7
    var/static/S_SHARED = 50
    var/G_SHARED = 200
    var/v_subconst = 3

    proc/set_n(x)
        n = x

    proc/bump_n(x)
        n += x

    proc/ops_n(x)
        n += x
        n -= 2
        n *= 3
        n /= 2
        n |= 1
        n &= 255
        n ^= 4
        return n

    proc/write_v_subconst(x)
        v_subconst = x
        v_subconst += 1

    proc/shadow_param(n)
        n = 99
        n += 1
        return n

    proc/shadow_local()
        var/n = 11
        n = 22
        n += 3
        return n

    proc/shadow_proc_static()
        var/static/n = 5
        n += 2
        return n

    proc/shadow_type_static()
        S_SHARED = 60
        S_SHARED += 5
        return S_SHARED

    proc/write_const_direct()
        C_LOCKED = 99

    proc/write_const_compound()
        C_LOCKED += 1

    proc/write_global_shadowed()
        G_SHARED += 1
        return G_SHARED

    proc/div_zero()
        n /= 0

    proc/write_after_del()
        var/datum/base/me = src
        try
            del(me)
        catch
            n = 123

/datum/base/sub_const
    var/const/v_subconst = 3

/obj/special_tester
    var/anchored = 0
    var/plain_num = 1

    proc/mutate_specials()
        density = 5
        pixel_x += 40000
        dir = EAST
        anchored = 1
        plain_num += 4
        return "[density],[pixel_x],[dir],[anchored],[plain_num]"

/world/New()
    var/datum/base/B = new
    B.set_n(5)
    B.bump_n(3)
    B.bump_n(2)
    var/r_ops = B.ops_n(4)
    var/r_param = B.shadow_param(1)
    var/r_local = B.shadow_local()
    var/r_pstat = "[B.shadow_proc_static()],[B.shadow_proc_static()]"
    var/r_tstat = B.shadow_type_static()
    var/r_gsh = B.write_global_shadowed()

    var/e_const1 = ""
    var/e_const2 = ""
    var/e_subconst = ""
    var/e_div0 = ""
    try { B.write_const_direct() } catch(var/exception/e) { e_const1 = e.name }
    try { B.write_const_compound() } catch(var/exception/e) { e_const2 = e.name }
    B.write_v_subconst(10)
    var/datum/base/sub_const/SC = new
    try { SC.write_v_subconst(10) } catch(var/exception/e) { e_subconst = e.name }
    try { B.div_zero() } catch(var/exception/e) { e_div0 = e.name }

    var/obj/special_tester/O = new
    var/r_spec = O.mutate_specials()

    var/datum/base/D = new
    var/e_del = "ok"
    try { D.write_after_del() } catch(var/exception/e) { e_del = e.name }

    OUT = "[B.n]|[r_ops]|[r_param]|[r_local]|[r_pstat]|[r_tstat]|[r_gsh]|[G_SHARED]|[B.v_subconst]|[SC.v_subconst]|[e_const1]|[e_const2]|[e_subconst]|[e_div0]|[r_spec]|[e_del]"
"#;
        run_all_tiers(src, true, |vm, tier| {
            assert_eq!(
                get_global_str(vm, "OUT"),
                "23|23|100|25|7,9|65|201|100|11|3|Cannot write to /datum/base/var/const/C_LOCKED|Cannot write to /datum/base/var/const/C_LOCKED|Cannot write to /datum/base/sub_const/var/const/v_subconst|Division by zero|1,32767,4,1,5|ok",
                "tier={tier}"
            );
        });

        // Verify bytecode emission & quickening directly.
        with_quicken_override(true, || {
            #[cfg(feature = "jit")]
            let mut vm = with_jit_override(false, 64, || vm_for(src));
            #[cfg(not(feature = "jit"))]
            let mut vm = vm_for(src);

            let cp_set = compile_type_proc(&mut vm, "/datum/base", "set_n");
            assert!(cp_set.main.code.read_slice(|ops| ops.iter().any(|op| matches!(
                op, Op::StoreSelfField(_) | Op::StoreSelfFieldNumIC(_)
            ))), "bare-ident plain write must emit StoreSelfField");
            assert!(!cp_set.main.code.read_slice(|ops| ops.iter().any(|op| matches!(
                op, Op::StoreIdent(_) | Op::StoreIdentKeep(_)
            ))));

            let cp_bump = compile_type_proc(&mut vm, "/datum/base", "bump_n");
            assert!(cp_bump.main.code.read_slice(|ops| ops.iter().any(|op| matches!(
                op, Op::SelfFieldCompoundPop(_, AssignOp::AddAssign) | Op::SelfFieldCompoundPopNumIC(_, AssignOp::AddAssign)
            ))), "bare-ident compound write must emit SelfFieldCompoundPop");
            assert!(!cp_bump.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::IdentCompound(_)))));

            // Shadowed/static/const procs must NOT emit StoreSelfField/SelfFieldCompoundPop.
            for pname in ["shadow_param", "shadow_local", "shadow_proc_static", "shadow_type_static", "write_const_direct", "write_const_compound"] {
                let cp = compile_type_proc(&mut vm, "/datum/base", pname);
                assert!(!cp.main.code.read_slice(|ops| ops.iter().any(|op| matches!(
                    op,
                    Op::StoreSelfField(_) | Op::StoreSelfFieldNumIC(_)
                    | Op::SelfFieldCompound(_, _) | Op::SelfFieldCompoundPop(_, _) | Op::SelfFieldCompoundPopNumIC(_, _)
                ))), "{pname} must not emit self-field write opcodes");
            }
        });
    }

    #[test]
    fn vm_opt_hud_watchers_fast_gate_tracks_register_invalidate_and_reset() {
        use std::cell::Cell;
        use std::rc::Rc;

        crate::interp::reset_huds();
        assert!(crate::interp::hud_watchers_empty());

        let mut vm = vm_for(r#"
/datum/thing
    var/n = 0
    proc/bump(x)
        n += x
/world/New()
    return
"#);
        let ty = vm.find_type("/datum/thing").unwrap();
        let id = vm.instantiate(ty).unwrap();
        // Promote `n` to `own` first so subsequent `bump` takes the frameless `try_update_own_num_slot` fast path.
        vm.call_proc(Value::Ref(id), "bump", vec![(None, Value::Num(1.0))], Value::Null).unwrap();
        assert!(crate::interp::hud_watchers_empty());

        // Register a watcher on the datum's VarStore -> gate flips non-empty.
        let valid = Rc::new(Cell::new(true));
        vm.obj(id).unwrap().vars.watch_hud(&valid);
        assert!(!crate::interp::hud_watchers_empty());
        assert!(valid.get());

        // Fast frameless numeric mutator write must still invalidate the HUD watcher AND re-arm empty gate.
        vm.call_proc(Value::Ref(id), "bump", vec![(None, Value::Num(2.0))], Value::Null).unwrap();
        assert!(!valid.get(), "HUD watcher must be invalidated by fast own-slot datum write");
        assert!(crate::interp::hud_watchers_empty(), "empty HUD_WATCHERS map must re-arm fast gate");

        // Explicit reset_huds() also resets the fast gate.
        let valid2 = Rc::new(Cell::new(true));
        vm.obj(id).unwrap().vars.watch_hud(&valid2);
        assert!(!crate::interp::hud_watchers_empty());
        crate::interp::reset_huds();
        assert!(crate::interp::hud_watchers_empty());
        assert_eq!(vm.get_var(&Value::Ref(id), "n").unwrap().as_num(), Some(3.0));
    }

    #[test]
    fn vm_opt_devirtualize_unscoped_to_global_respects_subtype_overrides_and_src_reassign() {
        let src = r#"
var/global/OUT = ""

/proc/only_global(x)
    return x + 10

/proc/shared_proc(x)
    return "global:[x]"

/proc/overridden_proc(x)
    return "global_ov:[x]"

/datum/unrelated
    proc/shared_proc(x)
        return "unrelated:[x]"

/datum/clean
    proc/call_both()
        return "[only_global(5)]|[shared_proc(1)]"

/datum/base
    proc/call_ov()
        return overridden_proc(7)

/datum/base/child
    proc/overridden_proc(x)
        return "child_ov:[x]"

/datum/reassigns_src
    proc/call_after_reassign()
        src = new /datum/unrelated()
        return shared_proc(2)

/world/New()
    var/datum/clean/C = new
    var/datum/base/B = new
    var/datum/base/child/CH = new
    var/datum/reassigns_src/R = new
    OUT = "[C.call_both()]|[B.call_ov()]|[CH.call_ov()]|[R.call_after_reassign()]|[only_global(1)]"
"#;
        run_all_tiers(src, true, |vm, tier| {
            assert_eq!(
                get_global_str(vm, "OUT"),
                "15|global:1|global_ov:7|child_ov:7|unrelated:2|11",
                "tier={tier}"
            );
        });

        let mut vm = vm_for(src);
        // 1. /datum/clean/proc/call_both: both `only_global` and `shared_proc` must devirtualize to CallGlobalPos.
        let cp_clean = compile_type_proc(&mut vm, "/datum/clean", "call_both");
        let global_calls = cp_clean.main.code.read_slice(|ops| ops.iter().filter(|op| matches!(op, Op::CallGlobalPos(_))).count());
        let unscoped_calls = cp_clean.main.code.read_slice(|ops| ops.iter().filter(|op| matches!(op, Op::CallUnscopedPos(_))).count());
        assert_eq!(global_calls, 2, "clean proc must devirtualize both global calls");
        assert_eq!(unscoped_calls, 0, "clean proc must emit zero CallUnscopedPos");

        // 2. /datum/base/proc/call_ov: subtype /datum/base/child defines `overridden_proc` -> MUST NOT devirtualize!
        let cp_base = compile_type_proc(&mut vm, "/datum/base", "call_ov");
        assert!(cp_base.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::CallUnscopedPos(_)))),
            "subtype override must prevent devirtualization to CallGlobalPos");
        assert!(!cp_base.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::CallGlobalPos(_)))));

        // 3. /datum/reassigns_src/proc/call_after_reassign: mutates `src` -> MUST NOT devirtualize `shared_proc`!
        let cp_re = compile_type_proc(&mut vm, "/datum/reassigns_src", "call_after_reassign");
        assert!(cp_re.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::CallUnscopedPos(_)))),
            "src reassignment must prevent devirtualizing proc name defined on another type");
    }

    #[test]
    fn vm_opt_dead_keep_expr_root_elision_and_if_without_else_stmt_end() {
        let src = r#"
var/global/OUT = ""

/datum/box
    var/n = 0
    proc/bump(x)
        n += x

/datum/holder
    var/datum/box/b
    proc/drop_and_val()
        b = null
        return 7
    proc/call_with_gc_arg()
        b = new /datum/box()
        b.bump(drop_and_val())
        return isnull(b)

/proc/side_flag(x)
    return x == 0

/proc/hot_bench_shape()
    var/datum/box/T = new
    var/list/L = list()
    var/s = 0
    for(var/i = 1 to 200)
        T.bump(1)
        if(i % 100 == 0)
            L += i
        if(i % 50 == 0)
            s += 1
    if(side_flag(0))
        s += 10
    s += 1
    var/ln = length(L)
    return T.n + ln + s

/world/New()
    var/datum/holder/H = new
    var/dropped = H.call_with_gc_arg()
    OUT = "[hot_bench_shape()]|[dropped]"
"#;
        run_all_tiers(src, true, |vm, tier| {
            assert_eq!(get_global_str(vm, "OUT"), "217|1", "tier={tier}");
        });

        let mut vm = vm_for(src);
        let cp_hot = compile_global(&mut vm, "hot_bench_shape");
        // `T.bump(1)` has a pure GC-free arg -> ZERO KeepExprRoot / LoadSlotRoot in `hot_bench_shape`.
        assert!(
            !cp_hot.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::KeepExprRoot | Op::LoadSlotRoot(_)))),
            "GC-free call args must elide KeepExprRoot / LoadSlotRoot"
        );
        // Neither pure numeric `if` nor impure `if` without `else` may jump to an unfused `Op::StmtEnd`.
        cp_hot.main.code.read_slice(|ops| {
            let mut branch_count = 0usize;
            for &op in ops {
                let target = match op {
                    Op::JumpIfFalse(pc)
                    | Op::JumpIfNotEq(pc)
                    | Op::NeNumJump(pc)
                    | Op::JumpIfEq(pc)
                    | Op::EqNumJump(pc) => Some(pc as usize),
                    _ => None,
                };
                if let Some(t) = target {
                    branch_count += 1;
                    assert!(
                        !matches!(ops[t], Op::StmtEnd),
                        "if-without-else false branch must never target an unfused StmtEnd (got {:?} at pc {t})",
                        ops[t]
                    );
                }
            }
            assert!(branch_count >= 3, "expected at least 3 if-branches in hot_bench_shape");
        });

        // `b.bump(drop_and_val())` MUST keep its GC root on `b` across `drop_and_val()`.
        let cp_gc = compile_type_proc(&mut vm, "/datum/holder", "call_with_gc_arg");
        assert!(
            cp_gc.main.code.read_slice(|ops| ops.iter().any(|op| matches!(
                op, Op::KeepExprRoot | Op::LoadSlotRoot(_) | Op::GetFieldRoot(_)
            ))),
            "call with GC-capable argument must preserve receiver KeepExprRoot"
        );
    }

    #[test]
    fn vm_opt_frameless_leaf_mutator_inline_ranges_and_pure_leaf_jit_promotion() {
        let src = r#"
var/global/OUT = ""

/datum/thing
    var/n = 0
    var/const/locked = 5
    proc/bump(x)
        n += x
    proc/set_n(x)
        n = x
    proc/bump_ret(x)
        return (n += x)
    proc/inc_const()
        n += 2
    proc/bad_const(x)
        locked += x

/proc/add2(a, b)
    return a + b

/proc/boxes_overlap(ax1, ay1, ax2, ay2, bx1, by1, bx2, by2)
    return ax1 <= bx2 && ax2 >= bx1 && ay1 <= by2 && ay2 >= by1

/proc/deep_nested_ranges()
    var/s = 0
    for(var/a = 1 to 2)
        for(var/b = 1 to 2)
            for(var/c = 1 to 2)
                for(var/d = 1 to 2)
                    for(var/e = 1 to 2)
                        for(var/f = 1 to 2)
                            s += 1
    var/caught = 0
    try
        for(var/i = 1 to 5)
            for(var/j = 1 to 5)
                if(i == 2 && j == 3)
                    throw "stop"
                caught += 1
    catch(var/e)
        caught += 100
    return "[s],[caught]"

/world/New()
    var/datum/thing/T = new
    for(var/i = 1 to 20)
        T.bump(1)
    T.inc_const()
    var/r_ret = T.bump_ret(3)
    T.set_n(40)
    T.bump(2)
    // Ephemeral unreferenced receiver: GC verify ensures frameless mutator still queues candidates.
    (new /datum/thing()).bump(1)
    // Non-numeric fallback parity (text + null).
    var/datum/thing/S = new
    S.set_n("hi")
    S.bump("_ok")
    var/datum/thing/U = new
    U.bump(null)
    // Deleted src fallback.
    var/datum/thing/Dead = new
    del(Dead)
    var/e_del = ""
    try { Dead.bump(1) } catch(var/exception/e) { e_del = "del_err" }
    // Const var rejection.
    var/e_const = ""
    try { T.bad_const(1) } catch(var/exception/e) { e_const = "const_err" }

    var/sum = 0
    var/hits = 0
    for(var/k = 1 to 20)
        sum = add2(sum, k)
        if(boxes_overlap(0, 0, 10, 10, k - 5, 0, k, 5))
            hits += 1
    var/str_add = add2("a", "b")
    OUT = "[T.n]|[r_ret]|[S.n]|[U.n]|[e_del]|[e_const]|[sum]|[hits]|[str_add]|[deep_nested_ranges()]"
"#;
        run_all_tiers(src, true, |vm, tier| {
            assert_eq!(
                get_global_str(vm, "OUT"),
                "42|25|hi_ok|0|del_err|const_err|210|15|ab|64,107",
                "tier={tier}"
            );
        });

        // Verify SimpleLeafMutator detection, unboxed pure_numeric_leaf, and >12-op pure_leaf JIT promotion.
        #[cfg(feature = "jit")]
        with_jit_override(true, 4, || {
            let mut vm = vm_for(src);
            for name in ["bump", "set_n", "bump_ret", "inc_const"] {
                let cp = compile_type_proc(&mut vm, "/datum/thing", name);
                assert!(cp.leaf_mutator.is_some(), "{name} must detect SimpleLeafMutator");
            }
            let cp_const = compile_type_proc(&mut vm, "/datum/thing", "bad_const");
            assert!(cp_const.leaf_mutator.is_none(), "var/const write must not detect SimpleLeafMutator");

            let cp_add = compile_global(&mut vm, "add2");
            assert!(cp_add.pure_leaf && cp_add.pure_numeric_leaf);
            assert!(
                cp_add.call_count.get() >= 2
                    && (cp_add.call_count.get() as u64 + vm.vm_stats.jit_inlined_calls) >= 20,
                "frameless pure_leaf must bump call_count (calls={}, inlined={})",
                cp_add.call_count.get(),
                vm.vm_stats.jit_inlined_calls
            );

            let cp_box = compile_global(&mut vm, "boxes_overlap");
            assert!(cp_box.pure_leaf && cp_box.pure_numeric_leaf);
            assert!(cp_box.main.code.len() > 12, "boxes_overlap must have > 12 ops");
            assert!(
                cp_box.jit_state.get() == JIT_STATE_READY || vm.vm_stats.jit_inlined_calls >= 16,
                "larger pure_leaf (> 12 ops) must promote to Cranelift JIT or inline via OSR"
            );

            // Verify JIT invalidation hook resets jit_state, jit_code_ptr, & jit_osr_ptr cleanly.
            let prev_epoch = vm.jit_epoch.get();
            vm.invalidate_all_jit();
            assert_eq!(cp_box.jit_state.get(), JIT_STATE_UNCOMPILED);
            assert_eq!(cp_box.jit_code_ptr.get(), 0);
            assert_eq!(cp_box.jit_osr_ptr.get(), 0);
            assert_ne!(vm.jit_epoch.get(), prev_epoch);
        });
    }

    #[test]
    fn alist_fast_lookup_dead_ref_pruning_numeric_keys_and_o1_dedup() {
        let src = r#"
/var/global/OUT = ""
/datum/item
    var/id = 0
    New(i)
        id = i

/world/New()
    // 1. String-keyed alist lookup & mutation after unrelated del()s
    var/alist/S = alist("alpha" = 10, "beta" = 20)
    var/datum/item/tmp = new(1)
    del(tmp)
    S["gamma"] = 30
    S["alpha"] += 5
    var/s_out = "[S["alpha"]],[S["beta"]],[S["gamma"]],[isnull(S["missing"])],[S.len]"

    // 2. Numeric-keyed alist lookup is associative (NOT positional index 1!)
    var/alist/N = alist(10 = "ten", 2 = "two")
    var/n1 = isnull(N[1])
    var/n2 = N[2]
    var/n10 = N[10]
    N[1] = "one"
    N[0] = "zero"
    N[-1] = "neg"
    N[1.5] = "frac"
    var/n_out = "[n1],[n2],[n10],[N[1]],[N[0]],[N[-1]],[N[1.5]],[N.len]"

    // 3. Dead-ref pruning after del()
    var/datum/item/D1 = new(1)
    var/datum/item/D2 = new(2)
    var/datum/item/D3 = new(3)
    var/alist/R = alist((D1) = "d1", (D2) = "d2", "keep" = "str")
    R += D3
    del(D2)
    var/r_len_after_del = R.len
    var/r_keys = ""
    for(var/k in R)
        r_keys += "[istype(k, /datum/item) ? k:id : k]:[R[k]];"
    del(D1)
    del(D3)
    var/r_final = "[R.len],[R["keep"]]"

    // 4. O(1) dedup via alist += / |= / ^= with many datum refs
    var/alist/SET = alist()
    var/list/objs = list()
    for(var/i = 1 to 500)
        var/datum/item/O = new(i)
        objs += O
        SET += O
        SET += O
    var/in_hit = (objs[250] in SET)
    SET |= objs[1]
    var/set_len = SET.len
    SET ^= objs[1]
    var/after_xor_len = SET.len
    var/in_removed = (objs[1] in SET)

    OUT = "[s_out]|[n_out]|[r_len_after_del]|[r_keys]|[r_final]|[in_hit],[set_len],[after_xor_len],[in_removed]"
"#;
        run_all_tiers(src, true, |vm, tier| {
            assert_eq!(
                get_global_str(vm, "OUT"),
                "15,20,30,1,3|1,two,ten,one,zero,neg,frac,6|3|keep:str;1:d1;3:;|1,str|1,500,499,0",
                "tier={tier}"
            );
        });
    }

    #[test]
    fn index_compound_list_xor_and_positional_dynamic_call_parity() {
        let src = r#"
/var/global/OUT = ""

/datum/over
    var/list/data = list("x" = 10)
    proc/operator[](k)
        return data[k]
    proc/operator[]=(k, v)
        data[k] = v + 100

/datum/sig_target
    var/acc = 0
    proc/on_sig(a, b, c = 1)
        acc += a * 10 + b + c
        return acc
    proc/named_proc(a = 1, b = 2)
        return a * 100 + b

/proc/global_sig(x, y)
    return x + y * 2

/world/New()
    // 1. IndexCompound on plain positional list, plain assoc list, clean alist, missing key, div0, text, overload
    var/list/P = list(10, 20, "hi")
    var/r1 = (P[1] += 5)
    var/r2 = (P[2] -= 3)
    var/r3 = (P[1] *= 2)
    var/r4 = (P[1] /= 5)
    P[3] += "!"
    var/div0_err = 0
    try
        P[1] /= 0
    catch(var/exception/e)
        div0_err = 1
    var/oob_err = 0
    try
        P[99] += 1
    catch(var/exception/e)
        oob_err = 1

    var/list/A = list("k" = 4)
    A["k"] += 6
    A["k"] *= 3
    A["new"] += 7

    var/alist/AL = alist("x" = 8, 2 = 12)
    AL["x"] /= 2
    AL[2] -= 5
    AL["fresh"] += 9

    var/datum/over/OV = new
    OV["x"] += 5

    // 2. List ^ List: identical, distinct assoc, duplicates with assoc drop, alist
    var/list/L1 = list("a" = 1, "b" = 2)
    var/list/L2 = list("a" = 9, "b" = 8)
    var/x_self = length(L1 ^ L1)
    var/x_same = length(L1 ^ L2)
    var/list/L3 = list("a" = 1, "b" = 2, "c" = 3)
    var/list/L4 = list("b" = 20, "d" = 4)
    var/list/XD = L3 ^ L4
    var/xd_str = "[XD.len]:[XD[1]]=[XD[XD[1]]],[XD[2]]=[XD[XD[2]]],[XD[3]]=[XD[XD[3]]]"
    var/list/DUP1 = list("a" = 1, "b" = 2, "a")
    var/list/DUP2 = list("a", "c" = 3)
    var/list/XDUP = DUP1 ^ DUP2
    var/xdup_str = "[XDUP.len]:[XDUP[1]]=[isnull(XDUP["a"])],[XDUP[2]]=[XDUP["b"]],[XDUP[3]]=[XDUP["c"]]"
    var/alist/AL1 = alist("k1" = 1, "k2" = 2)
    var/alist/AL2 = alist("k2" = 9, "k3" = 3)
    var/alist/ALX = AL1 ^ AL2
    var/alx_str = "[istype(ALX, /alist)]:[ALX.len]:[ALX["k1"]],[ALX["k3"]]"

    // 3. Positional DynamicCall (direct pos, arglist pos, text proc name, global procref, named arglist fallback, errors)
    var/datum/sig_target/T = new
    var/list/pos_args = list(2, 3, 4)
    var/dc1 = 0
    for(var/i = 1 to 20)
        dc1 = call(T, /datum/sig_target/proc/on_sig)(arglist(pos_args))
    var/dc2 = call(T, /datum/sig_target/proc/on_sig)(1, 2)
    var/dc3 = call(T, "on_sig")(1, 0, 0)
    var/dc4 = call(/proc/global_sig)(3, 4)
    var/dc5 = call("/proc/global_sig")(5, 6)
    var/dc6 = call(T, /datum/sig_target/proc/named_proc)(b = 7, a = 3)
    var/list/named_al = list("b" = 9, "a" = 4)
    var/dc7 = call(T, /datum/sig_target/proc/named_proc)(arglist(named_al))
    var/dc_null_err = 0
    try
        call(null, "nope")()
    catch(var/exception/e)
        dc_null_err = 1

    OUT = "[r1],[r2],[r3],[r4],[P[3]],[div0_err],[oob_err]|[A["k"]],[A["new"]]|[AL["x"]],[AL[2]],[AL["fresh"]]|[OV.data["x"]]|[x_self],[x_same]|[xd_str]|[xdup_str]|[alx_str]|[dc1],[dc2],[dc3],[dc4],[dc5],[dc6],[dc7],[dc_null_err]"
"#;
        run_all_tiers(src, true, |vm, tier| {
            assert_eq!(
                get_global_str(vm, "OUT"),
                "15,17,30,6,hi!,1,1|30,7|4,7,9|115|0,0|3:a=1,c=3,d=4|3:a=1,b=2,c=3|1:2:1,3|540,553,563,11,17,307,409,1",
                "tier={tier}"
            );
        });
    }

    #[test]
    fn fused_iter_start_view_turfs_matches_view_list_across_los_sight_and_subtypes() {
        let src = r#"
/var/global/OUT = ""

/world
    maxx = 9
    maxy = 9
    maxz = 1

/turf/open
    opacity = 0

/turf/wall
    opacity = 1

/turf/invis_low
    opacity = 0
    invisibility = 50

/turf/invis_abs
    opacity = 0
    invisibility = 101

/mob/observer

/proc/fused_view_all(dist, atom/center)
    var/list/res = list()
    for(var/turf/T in view(dist, center))
        res += "[T.x],[T.y]"
    return jointext(res, ";")

/proc/list_view_all(dist, atom/center)
    var/list/L = view(dist, center)
    var/list/res = list()
    for(var/turf/T in L)
        res += "[T.x],[T.y]"
    return jointext(res, ";")

/proc/fused_oview_all(dist, atom/center)
    var/list/res = list()
    for(var/turf/T in oview(dist, center))
        res += "[T.x],[T.y]"
    return jointext(res, ";")

/proc/list_oview_all(dist, atom/center)
    var/list/L = oview(dist, center)
    var/list/res = list()
    for(var/turf/T in L)
        res += "[T.x],[T.y]"
    return jointext(res, ";")

/proc/fused_view_open(dist, atom/center)
    var/list/res = list()
    for(var/turf/open/T in view(dist, center))
        res += "[T.x],[T.y]"
    return jointext(res, ";")

/proc/list_view_open(dist, atom/center)
    var/list/L = view(dist, center)
    var/list/res = list()
    for(var/turf/open/T in L)
        res += "[T.x],[T.y]"
    return jointext(res, ";")

/world/New()
    for(var/x = 1 to 9)
        for(var/y = 1 to 9)
            new /turf/open(locate(x, y, 1))
    // Place opaque walls casting both straight and diagonal shadows from (5,5)
    new /turf/wall(locate(6, 5, 1))
    new /turf/wall(locate(5, 7, 1))
    new /turf/wall(locate(4, 4, 1))
    // Place invisible turfs
    new /turf/invis_low(locate(5, 6, 1))
    new /turf/invis_abs(locate(4, 5, 1))

    var/turf/C = locate(5, 5, 1)
    var/mob/observer/M = new(C)

    var/list/mismatches = list()
    // 1. Turf center: view & oview, numeric & text view specs, subtype filter
    for(var/d in list(3, 0, -1, "7x7", "6x6", "7x5"))
        if(fused_view_all(d, C) != list_view_all(d, C))
            mismatches += "turf_view_[d]"
        if(fused_oview_all(d, C) != list_oview_all(d, C))
            mismatches += "turf_oview_[d]"
        if(fused_view_open(d, C) != list_view_open(d, C))
            mismatches += "turf_open_[d]"

    // 2. Mob center: normal sight, SEE_TURFS, SEE_THRU, BLIND, high see_invisible
    var/list/sight_modes = list(0, SEE_TURFS, SEE_THRU, SEE_TURFS | SEE_THRU, BLIND, SEE_MOBS | SEE_OBJS | SEE_TURFS)
    for(var/s in sight_modes)
        M.sight = s
        M.see_invisible = 0
        if(fused_view_all(3, M) != list_view_all(3, M))
            mismatches += "mob_view_s[s]"
        if(fused_oview_all(3, M) != list_oview_all(3, M))
            mismatches += "mob_oview_s[s]"
        if(fused_view_open(3, M) != list_view_open(3, M))
            mismatches += "mob_open_s[s]"
    M.sight = 0
    M.see_invisible = 101
    if(fused_view_all(3, M) != list_view_all(3, M))
        mismatches += "mob_invis101"

    // 3. Null center & non-atom center
    if(fused_view_all(3, null) != list_view_all(3, null))
        mismatches += "null_center"

    // Sanity check that walls actually occluded tiles behind (6,5) e.g. (7,5)
    var/wall_occluded = !findtext(fused_view_all(3, C), "7,5")
    M.sight = SEE_THRU
    var/seethru_sees = !!findtext(fused_view_all(3, M), "7,5")
    M.sight = BLIND
    var/blind_empty = (fused_view_all(3, M) == "")

    OUT = "[mismatches.len]|[jointext(mismatches, ",")]|[wall_occluded],[seethru_sees],[blind_empty]"
"#;
        run_all_tiers(src, true, |vm, tier| {
            assert_eq!(
                get_global_str(vm, "OUT"),
                "0||1,1,1",
                "tier={tier}"
            );
        });

        let mut vm = vm_for(src);
        let cp_view = compile_global(&mut vm, "fused_view_all");
        assert!(
            cp_view.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::IterStartViewTurfs(_)))),
            "fused_view_all must emit Op::IterStartViewTurfs"
        );
        let cp_oview = compile_global(&mut vm, "fused_oview_all");
        assert!(
            cp_oview.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::IterStartViewTurfs(_)))),
            "fused_oview_all must emit Op::IterStartViewTurfs"
        );
        let cp_open = compile_global(&mut vm, "fused_view_open");
        assert!(
            cp_open.main.code.read_slice(|ops| ops.iter().any(|op| matches!(op, Op::IterStartViewTurfs(_)))),
            "fused_view_open must emit Op::IterStartViewTurfs"
        );
    }
}
