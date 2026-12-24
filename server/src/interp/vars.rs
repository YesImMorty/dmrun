use super::*;

type ProcContext = (NodeIndex, usize, &'static str);
type StaticVar = &'static VarStatement;

fn push_direct_block_vars<'a>(
    block: &'a Block,
    statics: &mut Vec<&'a VarStatement>,
    consts: &mut Vec<&'a VarStatement>,
) {
    for statement in block.iter() {
        match &statement.elem {
            Statement::Var(v) => {
                if v.var_type.flags.is_static() {
                    statics.push(v);
                } else if v.var_type.flags.is_const() {
                    consts.push(v);
                }
            }
            Statement::Vars(vs) => {
                for v in vs.iter() {
                    if v.var_type.flags.is_static() {
                        statics.push(v);
                    } else if v.var_type.flags.is_const() {
                        consts.push(v);
                    }
                }
            }
            _ => {}
        }
    }
}

fn visit_static_block<'a>(
    block: &'a Block,
    statics: &mut Vec<&'a VarStatement>,
    consts: &mut Vec<&'a VarStatement>,
    visit: &mut impl FnMut(&'a VarStatement, &[&'a VarStatement], &[&'a VarStatement]),
) {
    let outer_statics = statics.len();
    let outer_consts = consts.len();
    push_direct_block_vars(block, statics, consts);
    for statement in block.iter() {
        visit_static_statement(&statement.elem, statics, consts, visit);
    }
    statics.truncate(outer_statics);
    consts.truncate(outer_consts);
}

fn visit_static_statement<'a>(
    statement: &'a Statement,
    statics: &mut Vec<&'a VarStatement>,
    consts: &mut Vec<&'a VarStatement>,
    visit: &mut impl FnMut(&'a VarStatement, &[&'a VarStatement], &[&'a VarStatement]),
) {
    match statement {
        Statement::Var(v) if v.var_type.flags.is_static() => {
            visit(v, statics, consts);
        }
        Statement::Vars(vs) => {
            for v in vs.iter().filter(|v| v.var_type.flags.is_static()) {
                visit(v, statics, consts);
            }
        }
        Statement::If { arms, else_arm } => {
            for (_, block) in arms { visit_static_block(block, statics, consts, visit); }
            if let Some(block) = else_arm { visit_static_block(block, statics, consts, visit); }
        }
        Statement::ForLoop { init, inc, block, .. } => {
            let outer_statics = statics.len();
            let outer_consts = consts.len();
            if let Some(init) = init {
                match init.as_ref() {
                    Statement::Var(v) => {
                        if v.var_type.flags.is_static() {
                            statics.push(v);
                        } else if v.var_type.flags.is_const() {
                            consts.push(v);
                        }
                    }
                    Statement::Vars(vs) => {
                        for v in vs.iter() {
                            if v.var_type.flags.is_static() {
                                statics.push(v);
                            } else if v.var_type.flags.is_const() {
                                consts.push(v);
                            }
                        }
                    }
                    Statement::Block(init_block) => push_direct_block_vars(init_block, statics, consts),
                    _ => {}
                }
                visit_static_statement(init, statics, consts, visit);
            }
            visit_static_block(block, statics, consts, visit);
            if let Some(inc) = inc {
                visit_static_statement(inc, statics, consts, visit);
            }
            statics.truncate(outer_statics);
            consts.truncate(outer_consts);
        }
        Statement::While { block, .. } | Statement::DoWhile { block, .. }
        | Statement::ForInfinite { block } | Statement::Spawn { block, .. }
        | Statement::Label { block, .. } | Statement::Block(block) => {
            visit_static_block(block, statics, consts, visit);
        }
        Statement::Switch { cases, default, .. } => {
            for (_, block) in cases.iter() { visit_static_block(block, statics, consts, visit); }
            if let Some(block) = default { visit_static_block(block, statics, consts, visit); }
        }
        Statement::TryCatch { try_block, catch_block, .. } => {
            visit_static_block(try_block, statics, consts, visit);
            visit_static_block(catch_block, statics, consts, visit);
        }
        Statement::ForList(f) => visit_static_block(&f.block, statics, consts, visit),
        Statement::ForRange(f) => visit_static_block(&f.block, statics, consts, visit),
        Statement::ForKeyValue(f) => visit_static_block(&f.block, statics, consts, visit),
        _ => {}
    }
}

pub(super) fn static_sites(value: &dm::objtree::ProcValue) -> Vec<&VarStatement> {
    let mut sites = Vec::new();
    if let Some(block) = &value.code {
        visit_static_block(block, &mut Vec::new(), &mut Vec::new(), &mut |v, _, _| sites.push(v));
    }
    sites
}

pub(super) fn proc_static_local_consts(
    value: &'static dm::objtree::ProcValue,
    target: &'static VarStatement,
) -> Vec<&'static VarStatement> {
    let mut found = Vec::new();
    if let Some(block) = &value.code {
        visit_static_block(block, &mut Vec::new(), &mut Vec::new(), &mut |v, _, consts| {
            if std::ptr::eq(v, target) {
                found = consts.to_vec();
            }
        });
    }
    found
}

fn proc_static_sites(
    tree: &'static ObjectTree,
    mut visit: impl FnMut(ProcContext, usize, StaticVar, &[StaticVar], &[StaticVar]),
) {
    let mut visible_statics = Vec::new();
    let mut visible_consts = Vec::new();
    for ty in tree.iter_types() {
        for (name, p) in &ty.get().procs {
            for (idx, def) in p.value.iter().enumerate() {
                if let Some(code) = &def.code {
                    visit_static_block(code, &mut visible_statics, &mut visible_consts, &mut |v, scope, consts| {
                        visit((ty.index(), idx, name), def.declaration_order, v, scope, consts);
                    });
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum StaticSlot {
    Type(NodeIndex),
    Member(NodeIndex, Sym), // root members are globals
    Local(usize),
}

struct Initializer {
    slot: StaticSlot,
    order: usize,
    tie_break: (u8, usize),
    owner: NodeIndex,
    implied: Option<NodeIndex>,
    proc: Option<ProcContext>,
    locals: Vec<(Sym, usize)>,
    local_consts: Vec<(Sym, &'static VarStatement)>,
    expr: Option<&'static Expression>,
    dependencies: Vec<StaticSlot>,
    forward: bool,
    is_const: bool,
}

impl Initializer {
    fn frame(&self, root: NodeIndex) -> Frame {
        let mut f = Frame::new(Value::Null, Value::Null);
        f.ctx_ty = (self.owner != root).then_some(self.owner);
        f.proc = self.proc;
        f.implied = self.implied;
        f.statics.extend(self.locals.iter().copied());
        if let StaticSlot::Member(owner, sym) = self.slot {
            if owner == root && matches!(self.expr.and_then(Expression::as_term),
                Some(Term::NewImplicit { .. } | Term::NewPrefab { .. } | Term::NewMiniExpr { .. })) {
                f.init_global = Some(sym);
            }
        }
        f
    }

    fn place(&self, root: NodeIndex) -> Place {
        match self.slot {
            StaticSlot::Type(_) => unreachable!("type slot has no storage place"),
            StaticSlot::Local(key) => Place::ProcStatic(key),
            StaticSlot::Member(owner, sym) if owner == root => Place::Global(sym),
            StaticSlot::Member(owner, sym) => Place::Static(owner, sym),
        }
    }
}

fn is_scalar_constant(c: &dm::constants::Constant) -> bool {
    match c {
        dm::constants::Constant::Null(_)
        | dm::constants::Constant::Float(_)
        | dm::constants::Constant::String(_)
        | dm::constants::Constant::Resource(_) => true,
        dm::constants::Constant::Prefab(pop) => pop.vars.is_empty(),
        _ => false,
    }
}

thread_local! {
    static ACTIVE_CONTEXT_CONSTS: std::cell::RefCell<Vec<(usize, NodeIndex, Sym)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

struct ContextConstGuard;

impl Drop for ContextConstGuard {
    fn drop(&mut self) {
        ACTIVE_CONTEXT_CONSTS.with(|active| {
            active.borrow_mut().pop();
        });
    }
}

impl Vm {
    fn is_type_const(&self, ty: NodeIndex, name: &str) -> bool {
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

    fn folded_const_is_scalar(&self, ty: NodeIndex, name: &str) -> bool {
        let root = self.tree.root().index();
        let mut cur = Some(ty);
        while let Some(t) = cur {
            if t == root && ty != root {
                return false;
            }
            if let Some(var) = self.ty(t).vars.get(name) {
                return var.value.constant.as_ref().is_some_and(is_scalar_constant);
            }
            if t == root {
                return false;
            }
            cur = self.ty(t).parent_type_index();
        }
        false
    }

    // Constant scalar values are visible even to an earlier initializer that
    // reads through a proc. Mutable values such as lists are created in order.
    fn startup_literal(&self, job: &Initializer, expr: &Expression) -> bool {
        self.startup_literal_depth(job, expr, 0)
    }

    fn startup_literal_depth(&self, job: &Initializer, expr: &Expression, depth: u8) -> bool {
        if depth >= 16 {
            return false;
        }
        match expr {
            Expression::Base { term, follow } => {
                let pure = match &term.elem {
                    Term::Null | Term::Int(_) | Term::Float(_) | Term::String(_) | Term::Resource(_)
                        | Term::__TYPE__ | Term::__PROC__ | Term::__IMPLIED_TYPE__ => true,
                    Term::Expr(e) => self.startup_literal_depth(job, e, depth + 1),
                    Term::Prefab(p) => p.vars.is_empty(),
                    Term::Ident(name) => self.startup_const_ident(job, name, false, depth + 1),
                    Term::GlobalIdent(name) => self.startup_const_ident(job, name, true, depth + 1),
                    Term::Call(n, args) if matches!(&**n, "sin" | "cos" | "sqrt" | "abs" | "round" | "rgb") => {
                        args.iter().all(|a| self.startup_literal_depth(job, a, depth + 1))
                    }
                    _ => false,
                };
                pure && follow.iter().all(|f| matches!(f.elem, Follow::Unary(UnaryOp::Neg | UnaryOp::Not | UnaryOp::BitNot)))
            }
            Expression::BinaryOp { lhs, rhs, .. } => {
                self.startup_literal_depth(job, lhs, depth + 1) && self.startup_literal_depth(job, rhs, depth + 1)
            }
            Expression::TernaryOp { cond, if_, else_ } => {
                self.startup_literal_depth(job, cond, depth + 1)
                    && self.startup_literal_depth(job, if_, depth + 1)
                    && self.startup_literal_depth(job, else_, depth + 1)
            }
            _ => false,
        }
    }

    fn startup_const_ident(&self, job: &Initializer, name: &str, global: bool, depth: u8) -> bool {
        let root = self.tree.root().index();
        if !global {
            if let Some(sym) = self.sym_opt(name) {
                if job.locals.iter().any(|(s, _)| *s == sym) {
                    return false;
                }
                if let Some((_, c)) = job.local_consts.iter().rev().find(|(s, _)| *s == sym) {
                    return c.value.as_ref().is_none_or(|e| self.startup_literal_depth(job, e, depth));
                }
            }
            if job.owner != root {
                let mut cur = Some(job.owner);
                while let Some(t) = cur {
                    if t == root {
                        break;
                    }
                    if let Some(decl) = self.ty(t).vars.get(name).and_then(|v| v.declaration.as_ref()) {
                        if !decl.var_type.flags.is_const() {
                            return false;
                        }
                        return self.folded_const_is_scalar(job.owner, name);
                    }
                    cur = self.ty(t).parent_type_index();
                }
            }
        }
        self.ty(root)
            .vars
            .get(name)
            .and_then(|v| v.declaration.as_ref())
            .is_some_and(|d| d.var_type.flags.is_const())
            && self.folded_const_is_scalar(root, name)
    }

    pub(super) fn populate_proc_local_consts(
        &mut self,
        f: &mut Frame,
        local_consts: &[&'static VarStatement],
    ) {
        for &c in local_consts {
            let sym = self.intern(&c.name);
            if f.statics.contains_key(&sym) {
                continue;
            }
            let val = match &c.value {
                Some(expr) => {
                    let prev_implied = f.implied;
                    f.implied = self.tree_path_type(&c.var_type.type_path);
                    let res = self.eval(f, expr);
                    f.implied = prev_implied;
                    match res {
                        Ok(v) => v,
                        Err(_) => Value::Null,
                    }
                }
                None => Value::Null,
            };
            self.gc_push_expression_root(val.clone());
            f.locals.insert(sym, val);
        }
    }

    /// Reserve proc storage before initializers can call into another proc.
    pub fn init_proc_statics(&mut self) {
        proc_static_sites(self.tree, |_, _, site, _, _| {
            self.proc_statics.entry(site as *const _ as usize).or_insert(Value::Null);
        });
    }

    /// Process declarations in lexical tree order. DreamMaker revisits a
    /// declaration if a name in its initializer is still unresolved. A name
    /// read indirectly by a callee does not introduce such a dependency.
    pub fn init_globals(&mut self) {
        let root = self.tree.root().index();
        let mut type_start: HashMap<NodeIndex, usize> = HashMap::default();
        let mut user_types: Vec<(usize, NodeIndex)> = Vec::new();
        for ty in self.tree.iter_types() {
            let idx = ty.index();
            if idx == root || ty.get().declaration_end == usize::MAX { continue; }
            let mut start = ty.get().declaration_end;
            for (_, var) in &ty.get().vars {
                if !var.value.location.is_builtins() {
                    start = start.min(var.value.declaration_order);
                }
            }
            for (_, proc) in &ty.get().procs {
                for def in &proc.value {
                    if !def.location.is_builtins() {
                        start = start.min(def.declaration_order);
                    }
                }
            }
            type_start.insert(idx, start);
            user_types.push((ty.get().path.len(), idx));
        }
        // Propagate lexical descendants' earliest declaration order up to their
        // lexical parent types so parent type resolution precedes child members.
        user_types.sort_unstable_by(|a, b| b.0.cmp(&a.0));
        for &(_, idx) in &user_types {
            let child_start = type_start[&idx];
            let parent_path = self.ty(idx).parent_path_str();
            if !parent_path.is_empty() {
                if let Some(parent) = self.tree.find(parent_path).map(|t| t.index()) {
                    if let Some(entry) = type_start.get_mut(&parent) {
                        *entry = (*entry).min(child_start);
                    }
                }
            }
        }

        let mut jobs = Vec::new();
        for &(_, idx) in &user_types {
            let ty = self.ty(idx);
            let order = type_start[&idx];
            let has_explicit_parent = ty.vars.get("parent_type").is_some_and(|v| !v.value.location.is_builtins());
            let parent = ty.parent_type_index().filter(|&p| p != root);
            let mut dependencies = Vec::new();
            let mut forward = false;
            if has_explicit_parent {
                if let Some(p) = parent {
                    if type_start.contains_key(&p) {
                        dependencies.push(StaticSlot::Type(p));
                    } else {
                        forward = true;
                    }
                }
            } else if let Some(p) = parent {
                let parent_path = ty.parent_path_str();
                if !parent_path.is_empty()
                    && self.tree.find(parent_path).is_some_and(|t| t.index() == p)
                    && type_start.contains_key(&p)
                {
                    dependencies.push(StaticSlot::Type(p));
                }
            }
            jobs.push(Initializer {
                slot: StaticSlot::Type(idx),
                order,
                tie_break: (0, ty.path.len()),
                owner: idx,
                implied: None,
                proc: None,
                locals: Vec::new(),
                local_consts: Vec::new(),
                expr: None,
                dependencies,
                forward,
                is_const: false,
            });
        }

        for ty in self.tree.iter_types() {
            for (name, var) in &ty.get().vars {
                if var.value.location.is_builtins() { continue; }
                let owner = ty.index();
                let Some(decl) = &var.declaration else { continue };
                if owner != root && !decl.var_type.flags.is_static() { continue; }
                let sym = self.intern(name);
                let already_set = if owner == root {
                    self.globals.contains_key(&sym)
                } else {
                    self.statics.contains_key(&(owner, sym))
                };
                // A map/world default may already have forced this slot.
                if already_set { continue; }
                if owner == root { self.globals.insert(sym, Value::Null); }
                else { self.statics.insert((owner, sym), Value::Null); }
                let mut dependencies = Vec::new();
                if owner != root && type_start.contains_key(&owner) {
                    dependencies.push(StaticSlot::Type(owner));
                }
                jobs.push(Initializer {
                    slot: StaticSlot::Member(owner, sym), order: var.value.declaration_order,
                    tie_break: (1, 0),
                    owner, implied: self.tree_path_type(&decl.var_type.type_path),
                    proc: None, locals: Vec::new(), local_consts: Vec::new(),
                    expr: var.value.expression.as_ref(),
                    dependencies, forward: false,
                    is_const: decl.var_type.flags.is_const(),
                });
            }
        }
        proc_static_sites(self.tree, |proc, order, site, scope, consts| {
            let mut dependencies = Vec::new();
            if proc.0 != root && type_start.contains_key(&proc.0) {
                dependencies.push(StaticSlot::Type(proc.0));
            }
            jobs.push(Initializer {
                slot: StaticSlot::Local(site as *const _ as usize), order, tie_break: (2, 0),
                owner: proc.0, proc: Some(proc),
                implied: self.tree_path_type(&site.var_type.type_path),
                locals: scope.iter().map(|&v| (self.intern(&v.name), v as *const _ as usize)).collect(),
                local_consts: consts.iter().map(|&v| (self.intern(&v.name), v)).collect(),
                expr: site.value.as_ref(), dependencies, forward: false,
                is_const: site.var_type.flags.is_const(),
            });
        });
        jobs.sort_by_key(|job| (job.order, job.tie_break));
        for job in &mut jobs {
            if let Some(expr) = job.expr {
                self.initializer_dependencies(job, expr, &type_start);
            }
        }
        // Pre-populate constant scalar slots first (in dependency order for
        // chained global/static constants), then remaining startup_literal
        // slots that may reference those constants.
        let mut pending_const: HashSet<StaticSlot> = jobs
            .iter()
            .filter(|j| j.is_const && j.expr.is_some())
            .map(|j| j.slot)
            .collect();
        loop {
            let mut progressed = false;
            for job in &mut jobs {
                if !job.is_const { continue; }
                let Some(expr) = job.expr else { continue };
                if job.dependencies.iter().any(|d| pending_const.contains(d)) {
                    continue;
                }
                if self.startup_literal(job, expr) {
                    let _roots = crate::gc::TemporaryRoots::new(self);
                    let mut f = job.frame(root);
                    let local_consts: Vec<_> = job.local_consts.iter().map(|&(_, v)| v).collect();
                    self.populate_proc_local_consts(&mut f, &local_consts);
                    if let Ok(value) = self.eval(&mut f, expr) {
                        let _ = self.write(&mut f, &job.place(root), value);
                        job.expr = None;
                        pending_const.remove(&job.slot);
                        progressed = true;
                    }
                }
            }
            if !progressed { break; }
        }
        for job in &mut jobs {
            let Some(expr) = job.expr else { continue };
            if self.startup_literal(job, expr) {
                let _roots = crate::gc::TemporaryRoots::new(self);
                let mut f = job.frame(root);
                let local_consts: Vec<_> = job.local_consts.iter().map(|&(_, v)| v).collect();
                self.populate_proc_local_consts(&mut f, &local_consts);
                if let Ok(value) = self.eval(&mut f, expr) {
                    let _ = self.write(&mut f, &job.place(root), value);
                    job.expr = None;
                }
            }
        }

        let mut pending: HashSet<_> = jobs.iter().map(|job| job.slot).collect();
        let mut first = true;
        while !jobs.is_empty() {
            let before = jobs.len();
            jobs.retain(|job| {
                if (first && job.forward) || job.dependencies.iter().any(|d| pending.contains(d)) {
                    return true;
                }
                self.run_initializer(job, root);
                pending.remove(&job.slot);
                false
            });
            if !first && jobs.len() == before {
                // Mutually dependent declarations cannot compile in stock DM.
                // Lenient trees still get one evaluation per remaining slot.
                for job in &jobs { self.run_initializer(job, root); }
                break;
            }
            first = false;
        }
    }

    fn run_initializer(&mut self, job: &Initializer, root: NodeIndex) {
        let Some(expr) = job.expr else { return };
        let _roots = crate::gc::TemporaryRoots::new(self);
        let mut f = job.frame(root);
        let local_consts: Vec<_> = job.local_consts.iter().map(|&(_, v)| v).collect();
        self.populate_proc_local_consts(&mut f, &local_consts);
        if let Err(e) = self.eval(&mut f, expr).and_then(|v| self.write(&mut f, &job.place(root), v)) {
            self.report(&e);
        }
    }

    fn initializer_name(&self, job: &mut Initializer, name: &str, global: bool) {
        let Some(sym) = self.sym_opt(name) else { return };
        if !global {
            if let Some((_, key)) = job.locals.iter().rev().find(|(s, _)| *s == sym) {
                let dep = StaticSlot::Local(*key);
                if dep != job.slot {
                    job.dependencies.push(dep);
                }
                return;
            }
            if job.local_consts.iter().rev().any(|(s, _)| *s == sym) {
                return;
            }
            if let Some(t) = self.static_owner_sym(job.owner, sym) {
                let dep = StaticSlot::Member(t, sym);
                if dep != job.slot {
                    job.dependencies.push(dep);
                }
                return;
            }
            if job.owner != self.tree.root().index() && self.is_type_const(job.owner, name) {
                return;
            }
        }
        if self.global_decl_names.contains(&sym) {
            let dep = StaticSlot::Member(self.tree.root().index(), sym);
            if dep != job.slot {
                job.dependencies.push(dep);
            }
        }
    }

    fn initializer_dependencies(&self, job: &mut Initializer, expr: &'static Expression, type_start: &HashMap<NodeIndex, usize>) {
        use Expression::*;
        let (base, follow) = match expr {
            BinaryOp { lhs, rhs, .. } | AssignOp { lhs, rhs, .. } => {
                self.initializer_dependencies(job, lhs, type_start);
                self.initializer_dependencies(job, rhs, type_start);
                return;
            }
            TernaryOp { cond, if_, else_ } => {
                for e in [cond, if_, else_] { self.initializer_dependencies(job, e, type_start); }
                return;
            }
            Base { term, follow } => (term, follow),
        };
        let term = &base.elem;
        let mut ty = None;
        let args: &[Expression] = match term {
            Term::__PROC__ => { job.forward = true; &[] }
            Term::__TYPE__ | Term::__IMPLIED_TYPE__ => {
                ty = if matches!(term, Term::__IMPLIED_TYPE__) { job.implied }
                    else { (job.owner != self.tree.root().index()).then_some(job.owner) };
                &[]
            }
            Term::Ident(n) => {
                self.initializer_name(job, n, false);
                let root = self.tree.root().index();
                let shadowed_by_const = self.sym_opt(n).is_some_and(|s| job.local_consts.iter().any(|(cs, _)| *cs == s))
                    || (job.owner != root && self.is_type_const(job.owner, n));
                ty = match n.as_str() {
                    "world" => self.find_type("/world"),
                    "src" => Some(job.owner),
                    _ => self.declared_type(job.owner, n)
                        .or_else(|| (!shadowed_by_const).then(|| self.declared_type(root, n)).flatten()),
                };
                &[]
            }
            Term::GlobalIdent(n) => {
                self.initializer_name(job, n, true);
                ty = self.declared_type(self.tree.root().index(), n);
                &[]
            }
            Term::Call(n, args) | Term::GlobalCall(n, args) => {
                let p = match term {
                    Term::Call(..) => self.find_proc(job.owner, n).and_then(|(t, _)| self.ty(t).procs.get(n)),
                    _ => None,
                }.or_else(|| self.tree.root().get().procs.get(n));
                if let Some(def) = p.and_then(|p| p.value.first()) {
                    job.forward |= def.declaration_order > job.order;
                }
                args
            }
            Term::NewPrefab { args, .. } if base.location.is_builtins() => {
                // The parser lowers bracket-sized declarations to a synthetic
                // new /list. BYOND schedules these using only their dimensions'
                // dependencies, so they can run before a deferred initializer.
                args.as_deref().unwrap_or(&[])
            }
            Term::Prefab(p) | Term::NewPrefab { prefab: p, .. } => {
                ty = self.resolve_type_path(&p.path).ok();
                for (_, e) in p.vars.iter() { self.initializer_dependencies(job, e, type_start); }
                if let Term::NewPrefab { args: Some(args), .. } = term { args } else { &[] }
            }
            Term::NewImplicit { args } => { ty = job.implied; args.as_deref().unwrap_or(&[]) }
            Term::NewMiniExpr { expr, args } => {
                self.initializer_name(job, &expr.ident, false);
                args.as_deref().unwrap_or(&[])
            }
            Term::Expr(e) => { self.initializer_dependencies(job, e, type_start); &[] }
            Term::InterpString(_, parts) => {
                for (e, _) in parts.iter() { if let Some(e) = e { self.initializer_dependencies(job, e, type_start); } }
                &[]
            }
            Term::DynamicCall(callee, args) => {
                for e in callee.iter() { self.initializer_dependencies(job, e, type_start); }
                args
            }
            Term::ExternalCall { library, function, args } => {
                if let Some(e) = library { self.initializer_dependencies(job, e, type_start); }
                self.initializer_dependencies(job, function, type_start);
                args
            }
            Term::Pick(choices) => {
                for (weight, e) in choices.iter() {
                    if let Some(w) = weight { self.initializer_dependencies(job, w, type_start); }
                    self.initializer_dependencies(job, e, type_start);
                }
                &[]
            }
            Term::Input { args, in_list, .. } | Term::Locate { args, in_list } => {
                if let Some(e) = in_list { self.initializer_dependencies(job, e, type_start); }
                args
            }
            Term::List(args) | Term::ParentCall(args) | Term::SelfCall(args) => args,
            _ => &[],
        };
        if let Some(t) = ty {
            job.forward |= self.ty(t).declaration_end >= job.order;
            if type_start.contains_key(&t) && StaticSlot::Type(t) != job.slot {
                job.dependencies.push(StaticSlot::Type(t));
            }
        }
        for e in args {
            // Named arguments (and named list keys) use the identifier literally.
            if let AssignOp { op: dm::ast::AssignOp::Assign, lhs, rhs } = e {
                if matches!(lhs.as_term(), Some(Term::Ident(_))) {
                    self.initializer_dependencies(job, rhs, type_start);
                    continue;
                }
            }
            self.initializer_dependencies(job, e, type_start);
        }
        for (i, f) in follow.iter().enumerate() {
            match &f.elem {
                Follow::StaticField(_) if i == 0 => {
                    if let Some(t) = ty {
                        let root = self.tree.root().index();
                        let mut cur = Some(t);
                        while let Some(c) = cur.filter(|&c| c != root) {
                            for (vname, var) in &self.ty(c).vars {
                                if var.value.location.is_builtins() { continue; }
                                if var.declaration.as_ref().is_some_and(|d| d.var_type.flags.is_static()) {
                                    if let Some(vsym) = self.sym_opt(vname) {
                                        let dep = StaticSlot::Member(c, vsym);
                                        if dep != job.slot {
                                            job.dependencies.push(dep);
                                        }
                                    }
                                }
                            }
                            cur = self.ty(c).parent_type_index();
                        }
                    }
                }
                Follow::Field(_, name) if i == 0 && matches!(term, Term::Ident(n) if n == "global") =>
                    self.initializer_name(job, name, true),
                Follow::Index(_, e) => self.initializer_dependencies(job, e, type_start),
                Follow::Field(_, name) => ty = ty.and_then(|t| self.declared_type(t, name)),
                Follow::Call(kind, name, args) => {
                    if matches!(kind, PropertyAccessKind::Dot | PropertyAccessKind::SafeDot) {
                        if let Some((t, _)) = ty.and_then(|t| self.find_proc(t, name)) {
                            job.forward |= self.ty(t).procs[name.as_ref()].value[0].declaration_order > job.order;
                        }
                    }
                    ty = None;
                    for e in args.iter() { self.initializer_dependencies(job, e, type_start); }
                }
                _ => {}
            }
        }
    }

    #[inline]
    pub(super) fn get_global(&mut self, name: &str) -> RtResult<Option<Value>> {
        let sym = self.intern(name);
        self.get_global_sym(sym)
    }

    pub(crate) fn get_global_sym(&mut self, sym: Sym) -> RtResult<Option<Value>> {
        if let Some(v) = self.globals.get(&sym) {
            return Ok(Some(self.live(v.clone())));
        }
        let root_idx = self.tree.root().index();
        if !self.hot_var_types.is_empty() && self.hot_var_types.contains(&root_idx) {
            if let Some(entry) = self.hot_var_decls.get(&(root_idx, sym)) {
                let val = entry.value;
                let v = self.hot_var_initial_value(val, false);
                self.gc_retain(&v);
                self.globals.insert(sym, v.clone());
                return Ok(Some(self.live(v)));
            }
        }
        let root = self.tree.root().get();
        let Some(var) = root.vars.get(self.sym_str(sym)) else { return Ok(None) };
        // A global initializer may read global.vars, including its own slot.
        // Expose its initial null value until the initializer finishes.
        self.globals.insert(sym, Value::Null);
        let mut f = Frame::new(Value::Null, Value::Null);
        f.implied = var.declaration.as_ref().and_then(|d| self.tree_path_type(&d.var_type.type_path));
        if matches!(&var.value.expression, Some(Expression::Base { term, follow }) if follow.is_empty() && matches!(term.elem, Term::NewImplicit { .. } | Term::NewPrefab { .. } | Term::NewMiniExpr { .. })) {
            f.init_global = Some(sym);
        }
        let v = self.eval_var_value(&mut f, &var.value)?;
        let published = self.globals.get(&sym).is_some_and(|old| old.dm_eq(&v));
        if !published {
            self.gc_retain(&v);
            if let Some(old) = self.globals.insert(sym, v.clone()) {
                self.gc_release(&old);
            }
        }
        Ok(Some(self.live(v)))
    }

    pub(super) fn static_owner(&self, ty: NodeIndex, name: &str) -> Option<NodeIndex> {
        let sym = self.sym_opt(name)?;
        self.static_owner_sym(ty, sym)
    }

    #[inline]
    pub(crate) fn static_owner_sym(&self, ty: NodeIndex, sym: Sym) -> Option<NodeIndex> {
        if !self.static_member_names.contains(&sym) {
            return None;
        }
        self.static_owner_sym_cached(ty, sym)
    }

    #[inline(never)]
    fn static_owner_sym_cached(&self, ty: NodeIndex, sym: Sym) -> Option<NodeIndex> {
        let ty = self.caches.declaration_layout[ty.index()];
        if let Some(r) = self.caches.statics.borrow().get(&(ty, sym)) {
            return *r;
        }
        let r = self.static_owner_uncached(ty, self.sym_str(sym));
        self.caches.statics.borrow_mut().insert((ty, sym), r);
        r
    }

    pub(super) fn static_owner_uncached(&self, ty: NodeIndex, name: &str) -> Option<NodeIndex> {
        // Root-level vars are globals, stored separately (`get_global`).
        let root = self.tree.root().index();
        let sym = (!self.hot_var_types.is_empty()).then(|| self.sym_opt(name)).flatten();
        let mut cur = Some(ty);
        while let Some(t) = cur {
            if t == root {
                return None;
            }
            if let Some(s) = sym {
                if self.hot_var_types.contains(&t) {
                    if let Some(entry) = self.hot_var_decls.get(&(t, s)) {
                        if entry.is_static {
                            return Some(t);
                        }
                    }
                }
            }
            if let Some(var) = self.ty(t).vars.get(name) {
                if let Some(decl) = &var.declaration {
                    return decl.var_type.flags.is_static().then_some(t);
                }
            }
            cur = self.ty(t).parent_type_index();
        }
        None
    }

    pub(crate) fn get_static_sym(&mut self, owner: NodeIndex, sym: Sym) -> RtResult<Value> {
        let key = (owner, sym);
        if let Some(v) = self.statics.get(&key) {
            return Ok(v.clone());
        }
        if !self.hot_var_types.is_empty() && self.hot_var_types.contains(&owner) {
            if let Some(entry) = self.hot_var_decls.get(&(owner, sym)) {
                let val = entry.value;
                let v = self.hot_var_initial_value(val, false);
                self.gc_retain(&v);
                self.statics.insert(key, v.clone());
                return Ok(v);
            }
        }
        let var = &self.ty(owner).vars[self.sym_str(sym)];
        let mut f = Frame::new(Value::Null, Value::Null);
        f.ctx_ty = Some(owner);
        f.implied = var.declaration.as_ref().and_then(|d| self.tree_path_type(&d.var_type.type_path));
        let v = self.eval_var_value(&mut f, &var.value)?;
        self.gc_retain(&v);
        self.statics.insert(key, v.clone());
        Ok(v)
    }

    /// `datum.vars`: a live list of variable names and values.
    pub(super) fn vars_list(&mut self, id: ObjId) -> RtResult<Value> {
        let ty = self.obj(id).unwrap().ty;
        let mut names: Vec<String> = Vec::new();
        let mut seen = HashSet::default();
        let mut cur = Some(ty);
        let root = self.tree.root().index();
        while let Some(t) = cur {
            if t == root {
                break;
            }
            if !self.hot_var_types.is_empty() && self.hot_var_types.contains(&t) {
                for &(ht, sym) in self.hot_var_decls.keys() {
                    if ht == t {
                        let name = self.sym_str(sym).to_owned();
                        if seen.insert(name.clone()) {
                            names.push(name);
                        }
                    }
                }
            }
            for name in self.ty(t).vars.keys() {
                if seen.insert(name.clone()) {
                    names.push(name.clone());
                }
            }
            cur = self.ty(t).parent_type_index();
        }
        let l = Value::list(Vec::new());
        let Value::List(lr) = &l else { unreachable!() };
        lr.borrow_mut().set_vars_of(id);
        for n in names {
            let v = if n == "vars" { Value::Null } else { self.get_var(&Value::Ref(id), &n).unwrap_or(Value::Null) };
            let key = Value::str(&n);
            let mut lm = lr.borrow_mut();
            lm.items.push(key.clone());
            lm.assoc.insert(key.key(), v);
        }
        Ok(l)
    }

    /// Like datum.vars, global.vars is a live keyed view with snapshot copies.
    pub(super) fn global_vars_list(&mut self) -> RtResult<Value> {
        let mut names: Vec<String> = self.tree.root().get().vars.iter()
            .filter(|(_, var)| !var.value.location.is_builtins())
            .map(|(name, _)| name.clone()).collect();
        let root = self.tree.root().index();
        if !self.hot_var_types.is_empty() && self.hot_var_types.contains(&root) {
            let mut seen: HashSet<&str> = names.iter().map(String::as_str).collect();
            let mut extra = Vec::new();
            for &(ht, sym) in self.hot_var_decls.keys() {
                if ht == root {
                    let s = self.sym_str(sym);
                    if seen.insert(s) {
                        extra.push(s.to_owned());
                    }
                }
            }
            names.extend(extra);
        }
        let list = Value::list(Vec::new());
        let Value::List(l) = &list else { unreachable!() };
        l.borrow_mut().global_vars = true;
        l.borrow_mut().items.extend(names.iter().map(|name| Value::str(name)));
        Ok(list)
    }

    pub fn has_var(&self, id: ObjId, name: &str) -> bool {
        let Some(sym) = self.sym_opt(name) else { return false };
        self.has_var_sym(id, sym)
    }

    pub fn has_var_sym(&self, id: ObjId, sym: Sym) -> bool {
        let Some(o) = self.obj(id) else { return false };
        if self.ty_dm_filter == Some(o.ty) {
            if o.vars.contains_sym(sym) {
                return true;
            }
            let key = self.sym_str(sym);
            let kind = o
                .vars
                .get_sym(sym::TYPE)
                .map(|v| self.flat(v).to_string())
                .unwrap_or_default();
            return crate::natives::appearance::filter_allowed_fields(&kind)
                .is_some_and(|allowed| allowed.contains(&key));
        }
        o.vars.contains_sym(sym)
            || matches!(sym, sym::TYPE | sym::PARENT_TYPE | sym::LOC | sym::X | sym::Y | sym::Z | sym::VARS)
            || (sym == sym::CONTENTS && (o.kind.is_atom() || o.kind == Kind::World))
            || (sym == sym::PIXLOC && o.kind.is_atom())
            || (sym == sym::VERBS && (o.kind.is_atom() || o.kind == Kind::Client))
            || self.static_owner_sym(o.ty, sym).is_some()
            || (o.kind == Kind::World
                && matches!(
                    sym,
                    sym::TIME
                        | sym::MAXX
                        | sym::MAXY
                        | sym::MAXZ
                        | sym::LOG
                        | sym::CPU
                        | sym::TICK_USAGE
                        | sym::REALTIME
                        | sym::TIMEOFDAY
                        | sym::SYSTEM_TYPE
                        | sym::TIMEZONE
                        | sym::REACHABLE
                        | sym::FPS
                        | sym::TICK_LAG
                        | sym::VIEW
                ))
    }

    #[inline]
    pub fn get_var(&mut self, target: &Value, name: &str) -> RtResult<Value> {
        let sym = self.intern(name);
        self.get_var_sym(target, sym)
    }

    #[cold]
    pub(crate) fn materialize_empty_list_var(&mut self, id: ObjId, sym: Sym) -> Value {
        let value = Value::list(Vec::new());
        self.gc_assign_own_sym(id, sym, value.clone());
        value
    }

    pub fn get_var_sym(&mut self, target: &Value, sym: Sym) -> RtResult<Value> {
        if let (Value::Ref(id), sym::CALLER) = (target, sym) {
            if let Some(&depth) = self.callee_depth.get(id) {
                return if depth > 0 { self.make_callee(depth - 1) } else { Ok(Value::Null) };
            }
        }
        let id = match target {
            Value::Ref(id) => *id,
            Value::Global if sym == sym::VARS => return self.global_vars_list(),
            Value::Global => return Ok(self.get_global_sym(sym)?.unwrap_or(Value::Null)),
            // Reading a var through a type path gives the compile-time default.
            // A var read on a type path at run time (`path:var`) gives its
            // compile-time default, or null if the type has no such var.
            Value::Path(t) => {
                let t = *t;
                let Some(val) = self.type_var_default_opt(t, sym)? else {
                    return Ok(Value::Null);
                };
                if matches!(sym, sym::DIR | sym::TRANSFORM)
                    && (self.kind_of_type(t).is_atom() || self.has_type_flag(t, tflags::IMAGE))
                {
                    return if sym == sym::DIR {
                        Ok(compile_time_dir(&val))
                    } else {
                        self.transform_matrix_or_identity(val)
                    };
                }
                return Ok(val);
            }
            Value::List(l) if sym == sym::LEN => {
                return Ok(Value::Num(self.list_len(l) as f32));
            }
            Value::List(l) if sym == sym::TYPE && l.borrow().filters_of().is_none() => {
                return Ok(Value::Path(self.list_type(l)));
            }
            Value::List(l) if matches!(sym, sym::PARENT_TYPE | sym::TAG) && l.borrow().filters_of().is_none() => {
                return Ok(Value::Null);
            }
            // A verb or proc used as a value (`for(var/procpath/P in verbs)`):
            // its `set` settings, as BYOND exposes them on /procpath.
            Value::ProcRef(pr) => return Ok(self.proc_var(pr, self.sym_str(sym))),
            Value::Null => return err(format!("Cannot read null.{}", self.sym_str(sym))),
            other => return err(format!("Cannot read {}.{}", other.type_name(), self.sym_str(sym))),
        };
        if self.is_pixloc(target) {
            if let Some(v) = self.pixloc_get(id, self.sym_str(sym)) { return Ok(v); }
        }
        if let Some(v) = self.savefile_var(id, self.sym_str(sym)) {
            return Ok(v);
        }
        if sym == sym::VIS_CONTENTS && self.is_vis_holder(id) {
            return Ok(self.ensure_vis_contents_list(id).map(Value::List).unwrap_or(Value::Null));
        }
        if sym == sym::VIS_LOCS && self.has_vis_locs(id) {
            return Ok(self.ensure_vis_locs_list(id).map(Value::List).unwrap_or(Value::Null));
        }
        if sym == sym::PIXLOC && self.obj(id).is_some_and(|o| o.kind.is_atom()) {
            return match self.atom_pixloc(id) {
                Some((x, y, z)) => self.new_pixloc(x, y, z),
                None => Ok(Value::Null),
            };
        }
        if sym == sym::SIZE && self.is_vector(target) {
            let (v, _) = self.vector_parts(id);
            return Ok(Value::Num((v[0]*v[0] + v[1]*v[1] + v[2]*v[2]).sqrt()));
        }
        let Some(o) = self.obj(id) else { return err(format!("Cannot read deleted object.{}", self.sym_str(sym))) };
        if self.ty_dm_filter == Some(o.ty) {
            return self.get_filter_field(id, sym);
        }
        let kind = o.kind;
        match sym {
            sym::TYPE => return Ok(Value::Path(o.ty)),
            sym::PARENT_TYPE => return Ok(self.ty(o.ty).parent_type_index().map(Value::Path).unwrap_or(Value::Null)),
            // An image's loc is a plain var: images are never in contents.
            sym::LOC if !kind.is_atom() && o.vars.contains_sym(sym::LOC) => return Ok(self.live(o.vars.get_sym(sym::LOC).cloned().unwrap_or(Value::Null))),
            sym::LOC => return Ok(o.loc.map(Value::Ref).unwrap_or(Value::Null)),
            sym::CONTENTS if kind.is_atom() || kind == Kind::World => {
                return Ok(self.contents_list(id));
            }
            sym::VARS => return self.vars_list(id),
            sym::X | sym::Y | sym::Z if kind.is_atom() => {
                let (x, y, z) = self.atom_var_coords(id);
                if kind == Kind::Area && z == 0 { return Ok(Value::Null) }
                return Ok(Value::Num(match sym {
                    sym::X => x,
                    sym::Y => y,
                    _ => z,
                } as f32));
            }
            _ => {}
        }
        if kind == Kind::World {
            if self.sym_str(sym) == "hub_password" {
                return Ok(Value::str(&self.hub_password().runtime()));
            }
            match sym {
                sym::TIME => return Ok(Value::Num(self.time)),
                sym::MAXX => return Ok(Value::Num(self.maxx as f32)),
                sym::MAXY => return Ok(Value::Num(self.maxy as f32)),
                sym::MAXZ => return Ok(Value::Num(self.maxz as f32)),
                sym::AREA | sym::TURF if !o.vars.contains_sym(sym) => return Ok(Value::Null),
                sym::LOG => return Ok(Value::WorldLog),
                sym::REALTIME => return Ok(Value::Num(crate::natives::realtime_ds() as f32)),
                sym::TIMEOFDAY => return Ok(Value::Num(crate::natives::timeofday_ds() as f32)),
                sym::SYSTEM_TYPE => return Ok(Value::str(if cfg!(windows) { "MS Windows" } else { "UNIX" })),
                sym::TIMEZONE => return Ok(Value::Num(crate::natives::timezone_hours() as f32)),
                sym::PROCESS => return Ok(Value::Num(std::process::id() as f32)),
                sym::PORT => return Ok(Value::Num(f32::from(self.ext.world_port))),
                sym::ADDRESS => {
                    if let Some(address) = &self.ext.world_address {
                        return Ok(Value::Text(address.clone()));
                    }
                }
                sym::REACHABLE => return Ok(Value::Num(0.0)),
                // Percent of the current tick already spent, as BYOND reports it;
                // tg's CHECK_TICK sleeps when this passes its limit.
                sym::CPU | sym::TICK_USAGE if {
                    static ZERO: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                    *ZERO.get_or_init(|| crate::settings::env_var_os("DMRUN_ZERO_TICK_USAGE").is_some())
                } => return Ok(Value::Num(0.0)),
                sym::TICK_USAGE => {
                    let lag = o.vars.get_sym(sym::TICK_LAG).and_then(|v| v.as_num()).unwrap_or(1.0).max(0.01);
                    let scale = self.fast_init_tick_budget_scale();
                    let budget_ms = if !self.clients.is_empty() && scale <= 1.0 && self.avg_map_ms > 2.0 {
                        let raw_ms = lag * 100.0;
                        let reserve_ms = self.avg_map_ms * 1.15 + 3.0;
                        (raw_ms - reserve_ms).clamp(raw_ms * 0.55, raw_ms)
                    } else {
                        lag * 100.0 * scale
                    };
                    let used = self.tick_start.elapsed().as_secs_f32() * 1000.0 / budget_ms * 100.0;
                    return Ok(Value::Num(used));
                }
                _ => {}
            }
        }
        // Odd square view = "15x15" reads back as 7; even squares like "4x4" stay text (BYOND).
        if sym == sym::VIEW && matches!(kind, Kind::World | Kind::Client) {
            if let Some(Value::Text(t)) = o.vars.get_sym(sym::VIEW) {
                let t = t.flat();
                if let Some((w, h)) = t.split_once(['x', 'X']) {
                    if let (Ok(w), Ok(h)) = (w.trim().parse::<i32>(), h.trim().parse::<i32>()) {
                        if w == h && w > 0 && w % 2 == 1 {
                            return Ok(Value::Num(((w - 1) / 2) as f32));
                        }
                    }
                }
            }
        }
        // The turfs a movable stands on (overlapping bounds, or list(loc) when non-turf).
        if sym == sym::LOCS && kind.is_movable() {
            return Ok(Value::list(self.movable_locs(id).into_iter().map(Value::Ref).collect()));
        }
        if sym == sym::APPEARANCE && (kind == Kind::Appearance || o.vars.contains_sym(sym::APPEARANCE)) {
            return self.to_appearance(&Value::Ref(id));
        }
        // `transform` reads as a new matrix (identity when unset), never null.
        if sym == sym::TRANSFORM && (kind.is_atom() || kind == Kind::Appearance || self.has_type_flag(o.ty, tflags::IMAGE)) {
            let cur = o.vars.get_sym(sym::TRANSFORM).cloned();
            let m = cur.as_ref().and_then(|v| self.as_matrix(v)).unwrap_or(crate::natives::matrix::IDENTITY);
            return self.new_matrix(m);
        }
        // `maptext_width`/`maptext_height` store `0` internally and expand to
        // `world.icon_size` on read for atoms, images, and immutable appearances.
        if matches!(sym, sym::MAPTEXT_WIDTH | sym::MAPTEXT_HEIGHT)
            && (kind.is_atom()
                || kind == Kind::Appearance
                || (self.has_type_flag(o.ty, tflags::IMAGE) && !self.has_type_flag(o.ty, tflags::MUTABLE_APPEARANCE)))
        {
            if matches!(o.vars.get_sym(sym), Some(Value::Num(0.0))) {
                let (w, h) = self.world_icon_size();
                return Ok(Value::Num(f32::from(if sym == sym::MAPTEXT_WIDTH { w } else { h })));
            }
        }
        if sym == sym::ALPHA && (kind.is_atom() || kind == Kind::Appearance || self.has_type_flag(o.ty, tflags::IMAGE)) {
            if let Some(Value::List(color)) = o.vars.get_sym(sym::COLOR) {
                let color = color.borrow();
                if let Some(aa) = color.items.get(15).and_then(Value::as_num) {
                    // For 5x4 color matrices, an opaque source pixel (0,0,0,1) maps
                    // to `aa + ca` (items[15] + items[19]). TG lighting_object uses
                    // aa=0, ca=1 (opaque alpha=255), which getFlatIcon() inspects.
                    let ca = color.items.get(19).and_then(Value::as_num).unwrap_or(0.0);
                    return Ok(Value::Num(((aa + ca) * 255.0).clamp(0.0, 255.0).trunc()));
                }
            }
        }
        if kind == Kind::Client && matches!(sym, sym::SCREEN | sym::IMAGES) {
            return self.client_display_list(id, sym).map(Value::List);
        }
        if kind == Kind::Appearance && matches!(sym, sym::OVERLAYS | sym::UNDERLAYS) {
            // BYOND: reading an immutable appearance's overlays/underlays returns
            // a fresh plain list copy rather than a live owner-bound list.
            let items = match o.vars.get_sym(sym) {
                Some(Value::List(l)) => l.borrow().items.to_vec(),
                _ => Vec::new(),
            };
            return Ok(Value::list(items));
        }
        let special_list = self.is_special_list_var_sym(kind, o.ty, sym);
        let live_overlay_owner = self.is_live_overlay_owner(kind, o.ty);
        if let Some(v) = o.vars.get_sym(sym) {
            if matches!(v, Value::LazyEmptyList) {
                let l = self.materialize_empty_list_var(id, sym);
                if live_overlay_owner && matches!(sym, sym::OVERLAYS | sym::UNDERLAYS) {
                    if let Value::List(r) = &l {
                        r.borrow_mut().set_appearances(id);
                    }
                }
                return Ok(l);
            }
            if matches!(v, Value::Null) && special_list {
                // Overlays, verbs and other built-in lists are materialized lazily.
                let l = if sym == sym::VERBS { self.type_verbs_list(o.ty) } else { Value::list(Vec::new()) };
                if live_overlay_owner && matches!(sym, sym::OVERLAYS | sym::UNDERLAYS) {
                    if let Value::List(r) = &l {
                        r.borrow_mut().set_appearances(id);
                    }
                }
                if sym == sym::FILTERS {
                    if let Value::List(r) = &l { r.borrow_mut().set_filters_of(id); }
                }
                if sym == sym::VERBS {
                    if let Value::List(r) = &l { r.borrow_mut().set_verbs_of(id); }
                }
                self.gc_retain(&l);
                let old = self.obj_mut(id).unwrap().vars.insert_sym(sym, l.clone());
                if let Some(old) = old {
                    self.gc_release(&old);
                }
                return Ok(l);
            }
            // A live owner's overlay list from a type default: adopt it on first read.
            if live_overlay_owner && matches!(sym, sym::OVERLAYS | sym::UNDERLAYS) {
                if let Value::List(l) = v {
                    if l.borrow().appearances().is_none() {
                        let l = ListCell::new_rc(l.borrow().copy());
                        self.adopt_overlay_list(id, &l)?;
                        let value = Value::List(l.clone());
                        self.gc_retain(&value);
                        let old = self.obj_mut(id).unwrap().vars.insert_sym(sym, value.clone());
                        if let Some(old) = old {
                            self.gc_release(&old);
                        }
                        return Ok(value);
                    }
                }
            }
            if sym == sym::FILTERS && special_list {
                if let Value::List(list) = v {
                    if list.borrow().filters_of().is_none() {
                        let copy = self.assign_filters(&Value::List(list.clone()))?;
                        if let Value::List(r) = &copy { r.borrow_mut().set_filters_of(id); }
                        self.gc_retain(&copy);
                        let old = self.obj_mut(id).unwrap().vars.insert_sym(sym, copy.clone());
                        if let Some(old) = old {
                            self.gc_release(&old);
                        }
                        return Ok(copy);
                    }
                }
            }
            if sym == sym::VERBS && special_list {
                if let Value::List(list) = v {
                    if list.borrow().verbs_of().is_none() {
                        let items = self.verb_dedup_values(list.borrow().items.iter().cloned());
                        let copy = Value::list(items);
                        if let Value::List(r) = &copy { r.borrow_mut().set_verbs_of(id); }
                        self.gc_retain(&copy);
                        let old = self.obj_mut(id).unwrap().vars.insert_sym(sym, copy.clone());
                        if let Some(old) = old {
                            self.gc_release(&old);
                        }
                        return Ok(copy);
                    }
                }
            }
            return Ok(self.live(v.clone()));
        }
        if sym == sym::VERBS && (kind.is_atom() || kind == Kind::Client) {
            // BYOND's verbs list starts with the verbs the type defines.
            let l = self.type_verbs_list(o.ty);
            if let Value::List(r) = &l { r.borrow_mut().set_verbs_of(id); }
            self.gc_retain(&l);
            self.obj_mut(id).unwrap().vars.insert_sym(sym, l.clone());
            return Ok(l);
        }
        let ty = o.ty;
        if let Some(owner) = self.static_owner_sym(ty, sym) {
            return self.get_static_sym(owner, sym);
        }
        err(format!("undefined var {}.{}", self.type_path(ty), self.sym_str(sym)))
    }

    #[inline]
    pub fn set_var(&mut self, target: &Value, name: &str, v: Value) -> RtResult<()> {
        let sym = self.intern(name);
        self.set_var_sym(target, sym, v)
    }

    pub fn set_var_sym(&mut self, target: &Value, sym: Sym, v: Value) -> RtResult<()> {
        let id = match target {
            Value::Ref(id) => *id,
            Value::Global => {
                self.gc_retain(&v);
                if let Some(old) = self.globals.insert(sym, v) {
                    self.gc_release(&old);
                }
                return Ok(());
            }
            Value::List(l) if sym == sym::LEN => {
                return self.set_list_len(l, v);
            }
            other => return err(format!("Cannot modify {}.{}.", other.type_name(), self.sym_str(sym))),
        };
        let Some((ty, kind)) = self.obj(id).map(|o| (o.ty, o.kind)) else {
            return err(format!("Cannot modify deleted object.{}", self.sym_str(sym)));
        };
        let special_flags = self.type_flags.get(ty.index()).copied().unwrap_or(0);
        if (special_flags & (tflags::PIXLOC | tflags::SAVEFILE | tflags::VECTOR | tflags::DM_FILTER)) != 0 {
            if (special_flags & tflags::DM_FILTER) != 0 {
                return self.set_filter_field_sym(id, sym, v);
            }
            if (special_flags & tflags::PIXLOC) != 0 {
                let name = self.sym_str(sym).to_string();
                if self.pixloc_set(id, &name, &v)? {
                    return Ok(());
                }
            }
            if (special_flags & tflags::SAVEFILE) != 0 && self.ext.sf.handles.contains_key(&id) {
                let name = self.sym_str(sym).to_string();
                if self.savefile_set_var(id, &name, &v) {
                    return Ok(());
                }
            }
            if (special_flags & tflags::VECTOR) != 0 {
                if matches!(sym, sym::X | sym::Y | sym::Z) {
                    let (mut values, len) = self.vector_parts(id);
                    let i = match sym { sym::X => 0, sym::Y => 1, _ => 2 };
                    if i >= len { return err(format!("cannot write to vector/var/{}", self.sym_str(sym))); }
                    values[i] = v.as_num().unwrap_or(0.0);
                    self.set_vector(id, values, len);
                    return Ok(());
                }
                if matches!(sym, sym::SIZE | sym::LEN) {
                    let (mut values, mut len) = self.vector_parts(id);
                    if sym == sym::SIZE {
                        let size = (values[0]*values[0] + values[1]*values[1] + values[2]*values[2]).sqrt();
                        if size != 0.0 { values = values.map(|x| x * v.as_num().unwrap_or(0.0) / size); }
                    } else {
                        let n = v.as_num().unwrap_or(0.0) as i32;
                        if n != 2 && n != 3 {
                            return err("bad vector size");
                        }
                        len = n as usize;
                        if len == 2 { values[2] = 0.0; }
                    }
                    self.set_vector(id, values, len);
                    return Ok(());
                }
            }
        }
        if sym == sym::VIS_CONTENTS && self.is_vis_holder(id) {
            self.vis_assign_contents(id, &v);
            return Ok(());
        }
        if sym == sym::VIS_LOCS && self.has_vis_locs(id) {
            self.vis_assign_locs(id, &v);
            return Ok(());
        }
        if sym == sym::PIXLOC && kind.is_movable() {
            return self.set_atom_pixloc(target, &v);
        }
        let o = self.obj(id).unwrap();
        let atom = o.kind.is_atom();
        if o.kind == Kind::Appearance {
            return err(format!("Cannot modify an appearance ({})", self.sym_str(sym)));
        }
        if sym == sym::DIR && (atom || special_flags & tflags::IMAGE != 0) {
            let dir = v.as_num().unwrap_or_default() as u8;
            if atom && (dir == 0 || matches!(o.vars.get_sym(sym), Some(Value::Num(n)) if *n == f32::from(dir))) {
                return Ok(());
            }
            self.obj_mut(id).unwrap().dir_mode.set_overridden(dir != 0);
            self.gc_assign_own_sym(id, sym, Value::Num(f32::from(dir)));
            return Ok(());
        }
        if sym == sym::APPEARANCE && o.vars.contains_sym(sym::APPEARANCE) {
            return self.set_appearance(id, &v);
        }
        // DMRUN_TRACE_WRITE=client,key: log writes of those vars with the DM caller.
        if let Some(names) = trace_write_names() {
            let name = self.sym_str(sym);
            if names.iter().any(|n| n == name) {
                let at = self.call_stack.last().map(|(t, n)| format!("{}/{n}", self.type_path(*t))).unwrap_or_default();
                eprintln!("[write] {}#{}.{name} = {:?} in {at}", self.type_path(ty), id.0, v);
            }
        }
        if kind == Kind::Client && sym == sym::SHOW_POPUP_MENUS {
            self.send(id, serde_json::json!({"t":"popup_mode","enabled":v.truthy()}));
        }
        // Moving a player: `client.mob = M`, or `M.key = "ckey"`.
        let k = self.obj(id).unwrap().kind;
        if (k == Kind::Client && sym == sym::MOB) || (k == Kind::Mob && matches!(sym, sym::KEY | sym::CKEY)) {
            let name = self.sym_str(sym).to_string();
            return self.transfer_client(id, &name, v);
        }
        // `M.client = C` connects that player to M; null does nothing (tg's
        // observe does `observer.client = client` after the client has moved).
        if k == Kind::Mob && sym == sym::CLIENT {
            if let Some(c) = v.as_ref().filter(|c| self.obj(*c).is_some_and(|o| o.kind == Kind::Client)) {
                return self.transfer_client(c, "mob", Value::Ref(id));
            }
            return Ok(());
        }
        // world.fps and world.tick_lag set each other.
        if self.obj(id).unwrap().kind == Kind::World && matches!(sym, sym::FPS | sym::TICK_LAG) {
            if let Some(n) = v.as_num().filter(|n| *n > 0.0) {
                let (fps, lag) = if sym == sym::FPS { (n, 10.0 / n) } else { (10.0 / n, n) };
                let o = self.obj_mut(id).unwrap();
                o.vars.insert_sym(sym::FPS, Value::Num(fps));
                o.vars.insert_sym(sym::TICK_LAG, Value::Num(lag));
            }
            return Ok(());
        }
        if self.obj(id).unwrap().kind == Kind::World && matches!(sym, sym::MAXX | sym::MAXY | sym::MAXZ) {
            let n = v.as_num().unwrap_or(0.0).max(0.0) as i32;
            let name = self.sym_str(sym).to_string();
            return self.resize_world(&name, n);
        }
        if k == Kind::World && matches!(sym, sym::TURF | sym::AREA) {
            return err(format!("Cannot write to world.{}.", self.sym_str(sym)));
        }
        if k == Kind::World && self.sym_str(sym) == "hub_password" {
            self.hub_password_written = true;
        }
        match sym {
            sym::LOC if !atom => {}
            sym::LOC => {
                let new = v.as_ref();
                return self.place_at(id, new);
            }
            sym::X | sym::Y | sym::Z if k.is_movable() => {
                let (x, y, z) = self.atom_var_coords(id);
                let mut coords = (x.max(1), y.max(1), z.max(1));
                let n = v.as_num().unwrap_or(0.0) as i32;
                match sym {
                    sym::X => coords.0 = n,
                    sym::Y => coords.1 = n,
                    _ => coords.2 = n,
                }
                let destination = self.grid.get(&coords).copied();
                self.relocate(id, destination);
                return Ok(());
            }
            sym::X | sym::Y | sym::Z if !atom => {}
            sym::CONTENTS if atom => {
                return self.contents_assign(id, &v);
            }
            sym::CONTENTS if k != Kind::World => {}
            sym::TYPE | sym::PARENT_TYPE | sym::CONTENTS | sym::X | sym::Y | sym::Z => {
                return err(format!("Cannot modify read-only var {} (prototype)", self.sym_str(sym)));
            }
            _ => {}
        }
        if let Some(owner) = self.static_owner_sym(ty, sym) {
            self.gc_retain(&v);
            if let Some(old) = self.statics.insert((owner, sym), v) {
                self.gc_release(&old);
            }
            return Ok(());
        }
        let v = if converts_on_write(sym) && !kept_as_written(sym, &v) { self.stored_value(k, special_flags, sym, v) } else { v };
        if sym == sym::TAG {
            let old_tagged = self.obj(id).and_then(|o| o.vars.get_sym(sym::TAG)).is_some_and(|old| matches!(old, Value::Text(text) if !text.flat().is_empty()));
            let new_tagged = matches!(&v, Value::Text(text) if !text.flat().is_empty());
            if old_tagged != new_tagged {
                if new_tagged { self.gc_retain_id(id); } else { self.gc_release_id(id); }
            }
            self.gc_queue_candidate(id);
            if let Some(Value::Text(old)) = self.obj(id).and_then(|o| o.vars.get_sym(sym::TAG)) {
                let old = old.flat().to_string();
                if self.tags.get(&old) == Some(&id) {
                    self.tags.remove(&old);
                }
            }
            if let Value::Text(t) = &v {
                self.tags.insert(t.flat().to_string(), id);
            }
        }
        // `x.icon = some_icon_object` stores the file it renders to (BYOND
        // turns it into a cache resource), except on /icon itself.
        let v = if sym == sym::ICON && (matches!(v, Value::Ref(_) | Value::Icon(_)) || (atom || self.has_type_flag(ty, tflags::IMAGE)) && matches!(v, Value::Resource(_))) && self.ty_icon != Some(ty) { self.icon_var_value(v) } else { v };
        // `x.transform = M` keeps a copy of M.
        let v = if sym == sym::TRANSFORM && (atom || self.has_type_flag(ty, tflags::IMAGE)) {
            self.stored_transform(v)?
        } else {
            v
        };
        if k == Kind::Client && matches!(sym, sym::SCREEN | sym::IMAGES) {
            let target = self.client_display_list(id, sym)?;
            if matches!(&v, Value::List(source) if Rc::ptr_eq(&target, source)) {
                return Ok(());
            }
            self.set_list_len(&target, Value::Num(0.0))?;
            if matches!(v, Value::List(_)) {
                return self.append_client_display_list(&target, &v);
            }
            return Ok(());
        }
        // `overlays = x` stores a list of x (or of x's items).
        let v = if self.is_special_list_var_sym(k, ty, sym) {
            if matches!(sym, sym::OVERLAYS | sym::UNDERLAYS) {
                if self.is_mutable_appearance_obj(k, ty) {
                    match v {
                        Value::Null => Value::list(Vec::new()),
                        Value::List(l) => Value::List(ListCell::new_rc(l.borrow().copy())),
                        other => {
                            let snap = self.appearance_snapshot(&other, true)?;
                            if matches!(snap, Value::Null) {
                                Value::list(Vec::new())
                            } else {
                                Value::list(vec![snap])
                            }
                        }
                    }
                } else {
                    let l = match v {
                        Value::Null => Value::list(Vec::new()),
                        Value::List(l) => Value::List(ListCell::new_rc(l.borrow().copy())),
                        other => Value::list(vec![other]),
                    };
                    if let Value::List(r) = &l {
                        self.adopt_overlay_list(id, r)?;
                    }
                    l
                }
            } else {
                let l = match v {
                    Value::Null => Value::list(Vec::new()),
                    Value::List(l) => Value::List(ListCell::new_rc(l.borrow().copy())),
                    other => Value::list(vec![other]),
                };
                if sym == sym::FILTERS {
                    let copy = self.assign_filters(&l)?;
                    if let Value::List(r) = &copy { r.borrow_mut().set_filters_of(id); }
                    copy
                } else if sym == sym::VERBS {
                    let items = match &l {
                        Value::List(r) => self.verb_dedup_values(r.borrow().items.iter().cloned()),
                        _ => Vec::new(),
                    };
                    let copy = Value::list(items);
                    if let Value::List(r) = &copy { r.borrow_mut().set_verbs_of(id); }
                    copy
                } else { l }
            }
        } else {
            v
        };
        if sym == sym::ALPHA && (atom || self.has_type_flag(ty, tflags::IMAGE)) {
            if let Some(Value::List(color)) = self.obj(id).unwrap().vars.get_sym(sym::COLOR) {
                let mut items = color.borrow().items.to_vec();
                if items.len() >= 16 {
                    items[12..15].fill(Value::Num(0.0));
                    items[15] = Value::Num(v.as_num().unwrap_or(0.0).clamp(0.0, 255.0) / 255.0);
                    if items.len() >= 20 {
                        items[19] = Value::Num(0.0);
                    }
                    return self.set_var_sym(target, sym::COLOR, Value::list(items));
                }
            }
        }
        let o = self.obj_mut(id).unwrap();
        if !o.vars.contains_sym(sym) {
            return err(format!("undefined var {}", self.sym_str(sym)));
        }
        let appearance_color = sym == sym::COLOR && (atom || self.has_type_flag(ty, tflags::IMAGE));
        let anchored_truthy = k.is_movable() && sym == self.sym_anchored && v.truthy();
        let (v, alpha) = if appearance_color { crate::appearance::normalize_color(&v) } else { (v, None) };
        self.gc_assign_own_sym(id, sym, v);
        if k.is_movable()
            && (matches!(sym, sym::TRANSFORM | sym::ICON | sym::BOUND_WIDTH | sym::BOUND_HEIGHT)
                || (matches!(sym, sym::BOUND_X | sym::BOUND_Y)
                    && !self.ext.oversized_entries.is_empty()
                    && self.ext.oversized_entries.contains_key(&id)))
        {
            self.sync_oversized_transform(id);
        }
        if let Some(alpha) = alpha {
            if let Some(old) = self.obj_mut(id).unwrap().vars.insert_sym(sym::ALPHA, Value::Num(alpha)) {
                self.gc_release(&old);
            }
        }
        if k.is_atom() && sym == sym::OPACITY {
            self.invalidate_atom_opacity(id);
        }
        if anchored_truthy {
            self.clear_player_step(id);
        }
        if k.is_movable() && matches!(sym, sym::STEP_X | sym::STEP_Y | sym::BOUND_X | sym::BOUND_Y | sym::BOUND_WIDTH | sym::BOUND_HEIGHT) {
            if matches!(sym, sym::STEP_X | sym::STEP_Y) {
                self.obj_mut(id).unwrap().cell_step = false;
                self.invalidate_appearance_json_cache(id);
            }
            self.sync_bounds_locs(id);
        }
        Ok(())
    }

    /// `v` as `id` keeps it, for writes that do not go through `set_var_sym`.
    pub(crate) fn stored_var(&self, id: ObjId, sym: Sym, v: Value) -> Value {
        let Some(o) = self.obj(id).filter(|_| converts_on_write(sym)) else { return v };
        self.stored_value(o.kind, self.type_flags.get(o.ty.index()).copied().unwrap_or(0), sym, v)
    }

    /// A matrix is copied, a list of six numbers becomes one. Invalid values
    /// (and the identity matrix) become `null` so no dead references are
    /// retained and appearances deduplicate cleanly.
    pub(crate) fn stored_transform(&mut self, v: Value) -> RtResult<Value> {
        let m = match &v {
            Value::Ref(id) if self.is_matrix(&v) => self.mat_of(*id),
            Value::List(list) if !list.borrow().alist && list.borrow().items.len() == 6 => {
                let list = list.borrow();
                std::array::from_fn(|i| list.items[i].as_num().unwrap_or(0.0))
            }
            _ => return Ok(Value::Null),
        };
        if m == crate::natives::matrix::IDENTITY {
            return Ok(Value::Null);
        }
        self.new_matrix(m)
    }

    /// Resolve a default `transform` value to a fresh `/matrix` (or identity).
    pub(crate) fn transform_matrix_or_identity(&mut self, v: Value) -> RtResult<Value> {
        let m = match &v {
            Value::Ref(id) if self.is_matrix(&v) => self.mat_of(*id),
            Value::List(list) if !list.borrow().alist && list.borrow().items.len() == 6 => {
                let list = list.borrow();
                std::array::from_fn(|i| list.items[i].as_num().unwrap_or(0.0))
            }
            _ => crate::natives::matrix::IDENTITY,
        };
        self.new_matrix(m)
    }

    fn client_display_list(&mut self, id: ObjId, sym: Sym) -> RtResult<ListRef> {
        let initial = self.obj(id).unwrap().vars.get_sym(sym).cloned();
        if let Some(Value::List(existing)) = &initial {
            if existing.borrow().client_list().is_some() {
                return Ok(existing.clone());
            }
        }
        let kind = if sym == sym::SCREEN { ClientList::Screen } else { ClientList::Images };
        let mut list = DmList::default();
        list.set_client_list(id, kind);
        let list = ListCell::new_rc(list);
        self.gc_assign_own_sym(id, sym, Value::List(list.clone()));
        if let Some(value @ Value::List(_)) = initial {
            self.append_client_display_list(&list, &value)?;
        }
        Ok(list)
    }

    /// Display lists preserve insertion order and stop at the first invalid item.
    pub(crate) fn append_client_display_list(&mut self, target: &ListRef, value: &Value) -> RtResult<()> {
        let kind = target.borrow().client_list().unwrap();
        let snapshot;
        let items = match value {
            Value::List(source) => {
                if Rc::ptr_eq(target, source) {
                    return Ok(());
                }
                snapshot = self.list_items_vec(source);
                &snapshot[..]
            }
            item => std::slice::from_ref(item),
        };
        for item in items {
            let valid = item.as_ref().and_then(|id| self.obj(id)).is_some_and(|obj| match kind {
                ClientList::Screen => obj.kind.is_movable(),
                ClientList::Images => obj.kind != Kind::Appearance && self.has_type_flag(obj.ty, tflags::IMAGE),
            });
            if !valid {
                return err("wrong type of value for list");
            }
            if !target.borrow().contains(item) {
                self.gc_list_retain_item(target, item);
                target.borrow_mut().items.push(item.clone());
            }
        }
        Ok(())
    }

    /// Built-in list behavior is scoped to the types that actually own the
    /// built-in var; other datums may declare ordinary vars with these names.
    pub(super) fn is_special_list_var_sym(&self, kind: Kind, ty: NodeIndex, sym: Sym) -> bool {
        match sym {
            sym::SCREEN | sym::IMAGES => kind == Kind::Client,
            sym::VERBS => kind.is_atom() || kind == Kind::Client,
            sym::OVERLAYS | sym::UNDERLAYS | sym::FILTERS => kind.is_atom() || kind == Kind::Appearance
                || self.has_type_flag(ty, tflags::IMAGE),
            sym::VIS_CONTENTS => kind.is_atom() || kind == Kind::Appearance || self.has_type_flag(ty, tflags::IMAGE),
            sym::VIS_LOCS => kind == Kind::Turf || kind.is_movable(),
            _ => false,
        }
    }

    pub(crate) fn var_decl_type_sym(&self, target: &Value, sym: Sym) -> Option<NodeIndex> {
        let id = target.as_ref()?;
        let ty = self.obj(id)?.ty;
        self.declared_type_sym(ty, sym)
    }

    pub fn savefile_id(&self, v: &Value) -> Option<ObjId> {
        let id = v.as_ref()?;
        let o = self.obj(id)?;
        (self.ext.sf.handles.contains_key(&id) || self.type_path(o.ty) == "/savefile").then_some(id)
    }

    pub(crate) fn ident_place(&mut self, f: &Frame, name: &'static str) -> RtResult<Place> {
        let sym = self.intern(name);
        self.ident_place_sym(f, sym)
    }

    pub(crate) fn ident_place_sym(&mut self, f: &Frame, sym: Sym) -> RtResult<Place> {
        if let Some(k) = f.statics.get(&sym) {
            return Ok(Place::ProcStatic(*k));
        }
        if let (Value::Null, Some(t)) = (&f.src, f.ctx_ty) {
            if !f.has_local(sym) {
                if let Some(owner) = self.static_owner_sym(t, sym) {
                    return Ok(Place::Static(owner, sym));
                }
            }
        }
        if let Some(slot) = f.slot_of(sym) {
            return Ok(Place::LocalSlot(slot, sym));
        }
        if f.locals.contains_key(&sym) {
            return Ok(Place::Local(sym));
        }
        match sym {
            sym::DOT => return Ok(Place::Dot),
            // `usr = M` changes usr for this proc and the procs it calls.
            sym::USR => return Ok(Place::Special(Special::Usr)),
            sym::SRC => return Ok(Place::Special(Special::Src)),
            // The args var is read-only; writes are rejected in `write`.
            sym::ARGS => return Ok(Place::Special(Special::Args)),
            _ => {}
        }
        if self.global_before_subtype_field(f, sym) {
            return Ok(Place::Global(sym));
        }
        if let Value::Ref(id) = f.src {
            if self.has_var_sym(id, sym) {
                return Ok(Place::Var(f.src.clone(), sym));
            }
        }
        if self.get_global_sym(sym)?.is_some() {
            return Ok(Place::Global(sym));
        }
        if let Some(slot) = f.raw_slot_of(sym) {
            return Ok(Place::LocalSlot(slot, sym));
        }
        // Assignment to an undeclared name: DM would have rejected this at
        // compile time; treat as a new local.
        Ok(Place::Local(sym))
    }

    /// Does this place live in a proc call (so a pointer needs that call)?
    pub(super) fn frame_place(p: &Place) -> bool {
        matches!(p, Place::Local(_) | Place::LocalSlot(..) | Place::Dot | Place::Special(Special::Src | Special::Usr | Special::Args))
    }

    /// Reading `*p`. A local belongs to the call that took its address; that
    /// call may be a caller of this one (`proc(&x)` writing through it).
    pub(super) fn pointer_read(&mut self, f: &Frame, t: &Rc<PointerTarget>) -> RtResult<Value> {
        if !Self::frame_place(&t.place) {
            return self.read(f, &t.place);
        }
        let frame = self.resolve_spawn_frame(t.frame);
        if frame == f.id {
            return self.read(f, &t.place);
        }
        let Some(owner) = self.live_frame(frame).map(|live| live.ptr) else { return Ok(Value::Null) };
        // SAFETY: registered frames stay in place until their call returns,
        // when they unregister; nothing else borrows them during this read.
        let owner: &Frame = unsafe { &*owner };
        self.read(owner, &t.place)
    }

    pub(super) fn pointer_write(&mut self, f: &mut Frame, t: &Rc<PointerTarget>, v: Value) -> RtResult<()> {
        if !Self::frame_place(&t.place) {
            return self.write(f, &t.place, v);
        }
        let frame = self.resolve_spawn_frame(t.frame);
        if frame == f.id {
            return self.write(f, &t.place, v);
        }
        let Some(owner) = self.live_frame(frame).map(|live| live.ptr) else { return Ok(()) };
        // SAFETY: as in pointer_read.
        let owner: &mut Frame = unsafe { &mut *owner };
        self.write(owner, &t.place, v)
    }

    pub(crate) fn read(&mut self, f: &Frame, p: &Place) -> RtResult<Value> {
        let v = self.read_raw(f, p)?;
        // DMRUN_TRACE_READ=invoke_verb: log every read inside procs with that name.
        if let Some(pat) = trace_read_pattern() {
            if self.call_stack.last().is_some_and(|(_, n)| n.contains(pat.as_str())) {
                let what = match p {
                    Place::Var(t, n) => format!("{}.{}", self.flat(t), self.sym_str(*n)),
                    Place::Local(n) | Place::LocalSlot(_, n) => format!("local {}", self.sym_str(*n)),
                    Place::Global(n) => format!("global {}", self.sym_str(*n)),
                    Place::Static(_, n) => format!("static {}", self.sym_str(*n)),
                    _ => "other".into(),
                };
                eprintln!("[read] {what} = {:?}", v);
            }
        }
        if matches!(p, Place::Special(Special::Src)) && f.dead_catch.is_some() {
            return Ok(self.read_frame_src(f));
        }
        Ok(self.live(v))
    }

    pub(super) fn current_arguments(&self, f: &Frame) -> Vec<Value> {
        if f.args.is_empty() && f.cproc.is_some() {
            return f.slot_locals[..f.arg_params].to_vec();
        }
        let mut items = f.args.clone();
        // Parameters may have been written before the first
        // `args` read; the locals are authoritative for them.
        if let Some(cp) = &f.cproc {
            for (i, item) in items.iter_mut().take(cp.fixed_params).enumerate() {
                if f.is_slot_declared(i) {
                    *item = f.slot_locals[i].clone();
                }
            }
            return items;
        }
        if let Some((ty, pi, pname)) = f.proc {
            let Some(pv) = f
                .proc_version
                .or_else(|| f.cproc.as_ref().map(|cp| cp.version))
                .or_else(|| self.active_proc_at(ty, pi, pname))
            else {
                return items;
            };
            for (i, p) in pv.parameters.iter().take_while(|p| p.name != "...").enumerate() {
                if i >= items.len() {
                    break;
                }
                if let Some(sym) = self.sym_opt(p.name.as_str()) {
                    if let Some(value) = f.locals.get(&sym) {
                        items[i] = value.clone();
                    }
                }
            }
        }
        items
    }

    pub(super) fn read_raw(&mut self, f: &Frame, p: &Place) -> RtResult<Value> {
        match p {
            Place::Void => Ok(Value::Null),
            Place::ProcStatic(k) => Ok(self.proc_statics.get(k).cloned().unwrap_or(Value::Null)),
            Place::Static(owner, n) => self.get_static_sym(*owner, *n),
            Place::Local(n) => Ok(f.locals.get(n).cloned().unwrap_or(Value::Null)),
            Place::LocalSlot(slot, _) => Ok(f.slot_locals.get(*slot as usize).cloned().unwrap_or(Value::Null)),
            Place::Special(s) => Ok(match s {
                Special::Src => f.src.clone(),
                Special::Usr => f.usr.clone(),
                Special::World => Value::Ref(self.world),
                Special::Args => {
                    let mut slot = f.args_list.borrow_mut();
                    if slot.is_none() {
                        let items = self.current_arguments(f);
                        let mut list = DmList::default();
                        list.items = items.into();
                        list.set_args_of(f.id);
                        *slot = Some(ListCell::new_rc(list));
                        f.args_used.set(true);
                    }
                    let list = slot.as_ref().unwrap().clone();
                    Value::List(list)
                }
                Special::Global => Value::Global,
                Special::Callee | Special::Caller => {
                    let here = self.frame_stack.iter().rposition(|live| live.id == f.id);
                    match (here, s) {
                        (Some(i), Special::Callee) => self.make_callee(i)?,
                        (Some(i), _) if i > 0 => self.make_callee(i - 1)?,
                        _ => Value::Null,
                    }
                }
            }),
            Place::Dot => Ok(f.dot.clone()),
            Place::Var(t, n) => self.get_var_sym(t, *n),
            Place::Global(n) => Ok(self.get_global_sym(*n)?.unwrap_or(Value::Null)),
            Place::ListIdx(l, i) => self.list_get(l, i),
            Place::ListLen(l) => Ok(Value::Num(self.list_len(l) as f32)),
            Place::Deref(t) => self.pointer_read(f, t),
            Place::OverloadIdx(v, i) => {
                if !self.overload(v, "operator[]") {
                    return err("bad index");
                }
                self.call_overload(v, "operator[]", vec![i.clone()])
            }
        }
    }

    pub(crate) fn write(&mut self, f: &mut Frame, p: &Place, v: Value) -> RtResult<()> {
        match p {
            Place::Void => {}
            Place::ProcStatic(k) => {
                self.gc_retain(&v);
                if let Some(old) = self.proc_statics.insert(*k, v) {
                    self.gc_release(&old);
                }
            }
            Place::Static(owner, n) => {
                self.gc_retain(&v);
                if let Some(old) = self.statics.insert((*owner, *n), v) {
                    self.gc_release(&old);
                }
            }
            Place::Local(n) => {
                self.gc_retain(&v);
                if let Some(old) = f.locals.insert(*n, v) {
                    self.gc_release(&old);
                }
                // `args[i]` is the same variable while this frame's args view
                // exists, so a parameter write updates both.
                if f.args_used.get() {
                    let current = f.locals.get(n).cloned();
                    if let Some(current) = current {
                        let name = self.sym_str(*n).to_string();
                        self.sync_arg_local(f, &name, &current);
                    }
                }
            }
            Place::LocalSlot(slot, n) => {
                self.gc_retain(&v);
                let idx = *slot as usize;
                if idx >= f.slot_locals.len() {
                    f.slot_locals.resize(idx + 1, Value::Null);
                }
                let old = std::mem::replace(&mut f.slot_locals[idx], v.clone());
                self.gc_release(&old);
                f.set_slot_declared(idx);
                if f.args_used.get() {
                    if f.cproc.is_some() && idx < f.arg_params {
                        self.sync_arg_item(f, idx, &v);
                    } else {
                        let name = self.sym_str(*n).to_string();
                        self.sync_arg_local(f, &name, &v);
                    }
                }
            }
            Place::Special(Special::Src) => {
                f.dead_catch = None;
                self.gc_retain(&v);
                let old = std::mem::replace(&mut f.src, v);
                self.gc_release(&old);
            }
            Place::Special(Special::Usr) => {
                self.gc_retain(&v);
                let old = std::mem::replace(&mut f.usr, v);
                self.gc_release(&old);
            }
            Place::Special(Special::Args) => return err("writing to read-only variable"),
            Place::Special(_) => {}
            Place::Dot => {
                self.gc_retain(&v);
                let old = std::mem::replace(&mut f.dot, v);
                self.gc_release(&old);
            }
            Place::Var(t, n) => self.set_var_sym(t, *n, v)?,
            Place::Global(n) => {
                self.gc_retain(&v);
                if let Some(old) = self.globals.insert(*n, v) {
                    self.gc_release(&old);
                }
            }
            Place::ListIdx(l, i) => {
                if l.borrow().client_list().is_some() {
                    return err(if matches!(i, Value::Num(_)) {
                        "cannot write to indexed value in this type of list"
                    } else {
                        "bad index"
                    });
                }
                if l.borrow().vis_contents_of().is_some() || l.borrow().vis_locs_of().is_some() {
                    return err("cannot write to indexed value in this type of list");
                }
                let args_frame = { l.borrow().args_of() };
                if let Some(frame) = args_frame {
                    return self.args_index_write(f, frame, i.clone(), v);
                }
                if let Value::Text(name) = i {
                    if l.borrow().global_vars {
                        let sym = self.intern(&name.flat());
                        self.gc_retain(&v);
                        if let Some(old) = self.globals.insert(sym, v) {
                            self.gc_release(&old);
                        }
                        return Ok(());
                    }
                }
                if let (Some(id), Value::Text(name)) = (l.borrow().vars_of(), i) {
                    return self.set_var(&Value::Ref(id), &name.flat(), v);
                }
                if l.borrow().contents_of().is_some() || l.borrow().appearances().is_some() {
                    return err("cannot write to indexed value in this type of list");
                }
                if l.borrow().filters_of().is_some() {
                    self.set_filter_at(l, i, v)?;
                    self.bump_appearance_rev_for_list(l);
                    return Ok(());
                }
                self.gc_list_retain_item(l, &v);
                let mut released = Vec::new();
                {
                    let mut lm = l.borrow_mut();
                    let alist = lm.alist;
                    match i {
                        Value::Num(n) if !alist => {
                            let idx = *n as usize;
                            if idx == 0 || idx > lm.items.len() {
                                return err("list index out of bounds");
                            }
                            let old = std::mem::replace(&mut lm.items[idx - 1], v);
                            if let Some(association) = lm.assoc.remove(&old.key()) {
                                released.push(association);
                            }
                            released.push(old);
                        }
                        key => {
                            let k = key.key();
                            // Every item is an assoc key and this key is new: no scan needed.
                            let known = lm.assoc.contains_key(&k)
                                || (lm.assoc.len() != lm.items.len() && lm.contains(key));
                            if !known {
                                self.gc_list_retain_item(l, key);
                                lm.items.push(key.clone());
                            }
                            if let Some(old) = lm.assoc.insert(k, v) {
                                released.push(old);
                            }
                        }
                    }
                }
                for old in released {
                    self.gc_list_release_item(l, &old);
                }
                self.bump_appearance_rev_for_list(l);
            }
            Place::Deref(t) => return self.pointer_write(f, &t.clone(), v),
            Place::OverloadIdx(target, i) => {
                if !self.overload(target, "operator[]=") {
                    return err("bad index");
                }
                self.call_overload(target, "operator[]=", vec![i.clone(), v])?;
            }
            Place::ListLen(l) => {
                self.set_list_len(l, v)?;
            }
        }
        Ok(())
    }

    pub(crate) fn set_list_len(&mut self, l: &ListRef, v: Value) -> RtResult<()> {
        if l.borrow().args_of().is_some() {
            return err("special list may not be cut");
        }
        if let Some(owner) = l.borrow().contents_of() {
            if owner == self.world {
                return err("special list may not be cut");
            }
            let n = v.as_num().unwrap_or(0.0).max(0.0) as usize;
            let len = self.atom_contents_len(owner);
            if n < len {
                self.contents_cut(owner, n, len);
            }
            return Ok(());
        }
        if l.borrow().vis_contents_of().is_some() || l.borrow().vis_locs_of().is_some() {
            let n = v.as_num().unwrap_or(0.0).max(0.0) as usize;
            let len = l.borrow().items.len();
            if n < len {
                self.vis_cut(l, n, len);
                return Ok(());
            } else if n > len {
                return err("cannot append to list");
            }
            return Ok(());
        }
        let n = v.as_num().unwrap_or(0.0).max(0.0) as usize;
        let mut released = Vec::new();
        {
            let mut list = l.borrow_mut();
            if list.client_list().is_some() && n > list.items.len() {
                return err("list index out of bounds");
            }
            if list.alist && n > 0 {
                return err("length of strict associative list can only be set to 0");
            }
            if n < list.items.len() {
                let removed: Vec<_> = list.items.drain(n..).collect();
                for item in removed {
                    if let Some(association) = list.assoc.remove(&item.key()) {
                        released.push(association);
                    }
                    released.push(item);
                }
            } else {
                list.items.resize(n, Value::Null);
            }
        }
        for old in released {
            self.gc_list_release_item(l, &old);
        }
        self.bump_appearance_rev_for_list(l);
        Ok(())
    }

    /// Resolve an args identity through the current immediate-spawn context
    /// without changing the list value that can escape to another context.
    pub(crate) fn resolve_args_list(&self, list: &ListRef) -> Option<ListRef> {
        let owner = list.borrow().args_of()?;
        let target = self.resolve_spawn_frame(owner);
        if target == owner {
            return None;
        }
        self.live_frame(target).and_then(|frame| frame.args_backing.clone())
    }

    pub fn list_get(&mut self, l: &ListRef, i: &Value) -> RtResult<Value> {
        {
            let list = l.borrow();
            if !list.has_index_hooks() {
                return self.list_get_plain(&list, i);
            }
        }
        if let Some(owner) = l.borrow().contents_of() {
            return match i {
                Value::Num(n) => {
                    let idx = *n as usize;
                    if idx == 0 {
                        return err("list index out of bounds");
                    }
                    let Some(hit) = self.atom_contents_nth(owner, idx - 1) else {
                        return err("list index out of bounds");
                    };
                    Ok(self.live(Value::Ref(hit)))
                }
                _ => Ok(Value::Null),
            };
        }
        let backing = self.resolve_args_list(l);
        let l = backing.as_ref().unwrap_or(l);
        if let Value::Text(name) = i {
            if l.borrow().global_vars {
                return Ok(self.get_global(&name.flat())?.unwrap_or(Value::Null));
            }
        }
        if let (Some(id), Value::Text(name)) = (l.borrow().vars_of(), i) {
            return self.get_var(&Value::Ref(id), &name.flat());
        }
        let lb = l.borrow();
        if lb.client_list().is_some() && !matches!(i, Value::Num(_)) {
            return err("bad index");
        }
        if let Some(frame) = lb.args_of() {
            drop(lb);
            return self.args_index_read(l, frame, i);
        }
        if lb.filters_of().is_some() {
            let name = match i {
                Value::Text(t) => Some(t.flat()),
                Value::Num(n) if *n >= 1.0 && (*n as usize) <= lb.items.len() => self.filter_name(&lb.items[*n as usize - 1]),
                _ => None,
            };
            if let Some(name) = name {
                return Ok(lb.items.iter().rev().find(|v| self.filter_name(v).as_ref() == Some(&name)).cloned().map(|v| self.live(v)).unwrap_or(Value::Null));
            }
        }
        self.list_get_plain(&lb, i)
    }

    #[inline]
    pub(crate) fn list_get_plain(&self, lb: &DmList, i: &Value) -> RtResult<Value> {
        match i {
            Value::Num(_) if lb.alist => Ok(self.live(lb.assoc.get(&i.key()).cloned().unwrap_or(Value::Null))),
            Value::Num(n) => {
                let idx = *n as usize;
                if idx == 0 || idx > lb.items.len() {
                    return err("list index out of bounds");
                }
                Ok(self.live(lb.items[idx - 1].clone()))
            }
            key => Ok(self.live(lb.assoc.get(&key.key()).cloned().unwrap_or(Value::Null))),
        }
    }

    /// The declared parameter at `index`, if the 0-based slot is one.
    fn parameter_name(&self, f: &Frame, index: usize) -> Option<&'static str> {
        let (ty, idx, pname) = f.proc?;
        let pv = f
            .proc_version
            .or_else(|| f.cproc.as_ref().map(|cp| cp.version))
            .or_else(|| self.active_proc_at(ty, idx, pname))?;
        pv.parameters.iter().take_while(|p| p.name != "...").nth(index).map(|p| p.name.as_str())
    }

    fn parameter_index(&self, f: &Frame, name: &str) -> Option<usize> {
        let (ty, idx, pname) = f.proc?;
        let pv = f
            .proc_version
            .or_else(|| f.cproc.as_ref().map(|cp| cp.version))
            .or_else(|| self.active_proc_at(ty, idx, pname))?;
        pv.parameters.iter().take_while(|p| p.name != "...").position(|p| p.name == name)
    }

    /// A parameter local and its slot in `args` are the same variable.
    pub(super) fn sync_arg_local(&mut self, f: &mut Frame, name: &str, value: &Value) {
        if !f.args_used.get() {
            return;
        }
        let list = f.args_backing.clone().or_else(|| f.args_list.borrow().clone());
        let Some(list) = list else { return };
        let Some(index) = self.parameter_index(f, name) else { return };
        if let Some(argument) = f.args.get_mut(index) { *argument = value.clone(); }
        else if index >= f.arg_params { return; }
        if let Some(item) = list.borrow_mut().items.get_mut(index) {
            *item = value.clone();
        };
    }

    /// Mirror an already-updated `f.args[slot]` into the args view.
    pub(crate) fn sync_arg_item(&self, f: &Frame, index: usize, value: &Value) {
        if !f.args_used.get() {
            return;
        }
        let list = f.args_backing.clone().or_else(|| f.args_list.borrow().clone());
        if let Some(list) = list {
            if let Some(item) = list.borrow_mut().items.get_mut(index) {
                *item = value.clone();
            }
        }
    }

    fn args_index_read(&mut self, list: &ListRef, frame: u64, key: &Value) -> RtResult<Value> {
        if !self.has_live_frame(frame) {
            return match key {
                Value::Num(_) => err("list index out of bounds"),
                _ => err("bad index"),
            };
        }
        let lb = list.borrow();
        match key {
            Value::Num(_) => {
                let idx = key.as_num().unwrap_or(0.0) as usize;
                if idx == 0 || idx > lb.items.len() {
                    return err("list index out of bounds");
                }
                let value = lb.items[idx - 1].clone();
                drop(lb);
                Ok(self.live(value))
            }
            _ => err("bad index"),
        }
    }

    fn args_index_write(&mut self, current: &mut Frame, frame: u64, key: Value, value: Value) -> RtResult<()> {
        let Value::Num(n) = key else { return err("bad index") };
        let frame = self.resolve_spawn_frame(frame);
        if frame == current.id {
            return self.args_frame_write(current, n, value);
        }
        let Some(ptr) = self.live_frame(frame).map(|live| live.ptr) else {
            return err("list index out of bounds");
        };
        // SAFETY: a registered frame stays in place until it returns. This is
        // a different frame from `current`, as in pointer_write.
        self.args_frame_write(unsafe { &mut *ptr }, n, value)
    }

    fn args_frame_write(&mut self, f: &mut Frame, n: f32, value: Value) -> RtResult<()> {
        let idx = n as usize;
        if idx == 0 || idx > f.args.len().max(f.arg_params) {
            return err("list index out of bounds");
        }
        if idx <= f.arg_params {
            if let Some(cp) = f.cproc.as_ref() {
                if let Some(&sym) = cp.slot_syms.get(idx - 1) {
                    return self.write(f, &Place::LocalSlot((idx - 1) as u16, sym), value);
                }
            }
            let Some(name) = self.parameter_name(f, idx - 1) else {
                return err("list index out of bounds");
            };
            let sym = self.intern(name);
            // The local owns the slot and releases the old value.
            return self.write(f, &Place::Local(sym), value);
        }
        self.gc_retain(&value);
        let old = std::mem::replace(&mut f.args[idx - 1], value.clone());
        self.gc_release(&old);
        self.sync_arg_item(f, idx - 1, &value);
        Ok(())
    }

    /// A `var/const` of the type, read by a static initializer that has no `src`.
    pub(crate) fn context_const(&mut self, f: &Frame, name: &str) -> RtResult<Option<Value>> {
        let (Value::Null, Some(ty)) = (&f.src, f.ctx_ty) else { return Ok(None) };
        let sym = self.intern(name);
        if f.has_local(sym) || f.statics.contains_key(&sym) { return Ok(None); }
        if !self.is_type_const(ty, name) {
            return Ok(None);
        }
        let entry = (self as *const Vm as usize, ty, sym);
        let cyclic = ACTIVE_CONTEXT_CONSTS.with(|active| {
            let mut stack = active.borrow_mut();
            if stack.len() >= 64 || stack.contains(&entry) {
                true
            } else {
                stack.push(entry);
                false
            }
        });
        if cyclic {
            return err(format!("recursive constant reference: {name}"));
        }
        let _guard = ContextConstGuard;
        self.type_var_default_opt(ty, sym)
    }

    pub(crate) fn ident_place_read(&mut self, f: &Frame, name: &'static str) -> RtResult<Place> {
        let sym = self.intern(name);
        self.ident_place_read_sym(f, sym, name)
    }

    pub(crate) fn ident_place_read_sym(&mut self, f: &Frame, sym: Sym, name: &'static str) -> RtResult<Place> {
        if let Some(k) = f.statics.get(&sym) {
            return Ok(Place::ProcStatic(*k));
        }
        if let (Value::Null, Some(t)) = (&f.src, f.ctx_ty) {
            if !f.has_local(sym) {
                if let Some(owner) = self.static_owner_sym(t, sym) {
                    return Ok(Place::Static(owner, sym));
                }
            }
        }
        if let Some(slot) = f.slot_of(sym) {
            return Ok(Place::LocalSlot(slot, sym));
        }
        if f.locals.contains_key(&sym) {
            return Ok(Place::Local(sym));
        }
        match sym {
            sym::DOT => return Ok(Place::Dot),
            sym::SRC => return Ok(Place::Special(Special::Src)),
            sym::USR => return Ok(Place::Special(Special::Usr)),
            sym::WORLD => return Ok(Place::Special(Special::World)),
            sym::ARGS => return Ok(Place::Special(Special::Args)),
            sym::GLOBAL => return Ok(Place::Special(Special::Global)),
            sym::CALLEE if f.proc.is_some() => return Ok(Place::Special(Special::Callee)),
            sym::CALLER if f.proc.is_some() => return Ok(Place::Special(Special::Caller)),
            _ => {}
        }
        if self.global_before_subtype_field(f, sym) {
            return Ok(Place::Global(sym));
        }
        if let Value::Ref(id) = f.src {
            if self.has_var_sym(id, sym) {
                return Ok(Place::Var(f.src.clone(), sym));
            }
        }
        if self.get_global_sym(sym)?.is_some() {
            return Ok(Place::Global(sym));
        }
        err(format!("undefined variable {name}"))
    }

    /// Direct read counterpart to [`ident_place_read_sym`] for `Op::LoadIdent`,
    /// avoiding a duplicate var-store lookup when reading a `src` instance var.
    pub(crate) fn ident_read_sym(&mut self, f: &Frame, sym: Sym, name: &'static str) -> RtResult<Value> {
        if let Some(k) = f.statics.get(&sym) {
            return self.read(f, &Place::ProcStatic(*k));
        }
        if let (Value::Null, Some(t)) = (&f.src, f.ctx_ty) {
            if !f.has_local(sym) {
                if let Some(owner) = self.static_owner_sym(t, sym) {
                    return self.get_static_sym(owner, sym);
                }
            }
        }
        if let Some(slot) = f.slot_of(sym) {
            return Ok(self.live(f.slot_locals[slot as usize].clone()));
        }
        if let Some(v) = f.locals.get(&sym) {
            return Ok(self.live(v.clone()));
        }
        match sym {
            sym::DOT => return Ok(self.live(f.dot.clone())),
            sym::SRC => return self.read(f, &Place::Special(Special::Src)),
            sym::USR => return self.read(f, &Place::Special(Special::Usr)),
            sym::WORLD => return self.read(f, &Place::Special(Special::World)),
            sym::ARGS => return self.read(f, &Place::Special(Special::Args)),
            sym::GLOBAL => return Ok(Value::Global),
            sym::CALLEE if f.proc.is_some() => return self.read(f, &Place::Special(Special::Callee)),
            sym::CALLER if f.proc.is_some() => return self.read(f, &Place::Special(Special::Caller)),
            _ => {}
        }
        if self.global_before_subtype_field(f, sym) {
            return Ok(self.get_global_sym(sym)?.unwrap_or(Value::Null));
        }
        if let Value::Ref(id) = f.src {
            if let Some(o) = self.obj(id) {
                let special_flags = self.type_flags.get(o.ty.index()).copied().unwrap_or(0);
                if o.kind != Kind::World
                    && !self.static_member_names.contains(&sym)
                    && (special_flags & (tflags::PIXLOC | tflags::SAVEFILE | tflags::VECTOR)) == 0
                    && !crate::vm_exec::is_special_field_sym(sym)
                {
                    if let Some(v) = o.vars.get_sym(sym) {
                        if matches!(v, Value::LazyEmptyList) {
                            return Ok(self.materialize_empty_list_var(id, sym));
                        }
                        return Ok(self.live(v.clone()));
                    }
                } else if self.has_var_sym(id, sym) {
                    return self.get_var_sym(&f.src, sym);
                }
            }
        }
        if let Some(v) = self.get_global_sym(sym)? {
            return Ok(v);
        }
        err(format!("undefined variable {name}"))
    }

    pub(crate) fn vars_index_get(&mut self, base: &Value, idx: &Value) -> RtResult<Value> {
        if let Value::Text(name) = idx {
            match base {
                Value::Ref(_) => {
                    let sym = self.intern(name.as_str());
                    return self.get_var_sym(base, sym);
                }
                Value::Global => {
                    let sym = self.intern(name.as_str());
                    return Ok(self.get_global_sym(sym)?.unwrap_or(Value::Null));
                }
                _ => {}
            }
        }
        let vars = self.get_var_sym(base, sym::VARS)?;
        self.index_value(&vars, idx)
    }

    pub(crate) fn vars_index_set(&mut self, f: &mut Frame, base: Value, idx: Value, v: Value) -> RtResult<()> {
        if let Value::Text(name) = &idx {
            match &base {
                Value::Ref(_) => {
                    let sym = self.intern(name.as_str());
                    return self.set_var_sym(&base, sym, v);
                }
                Value::Global => {
                    let sym = self.intern(name.as_str());
                    self.gc_retain(&v);
                    if let Some(old) = self.globals.insert(sym, v) {
                        self.gc_release(&old);
                    }
                    return Ok(());
                }
                _ => {}
            }
        }
        let vars = self.get_var_sym(&base, sym::VARS)?;
        match vars {
            Value::List(l) => self.write(f, &Place::ListIdx(l, idx), v),
            other if self.is_vector(&other) => err("cannot write to indexed value in this type of list"),
            other => self.write(f, &Place::OverloadIdx(other, idx), v),
        }
    }

    pub(crate) fn vars_src_index_get(&mut self, f: &Frame, idx: &Value) -> RtResult<Value> {
        if !f.has_local(sym::VARS)
            && !f.statics.contains_key(&sym::VARS)
            && !self.global_before_subtype_field(f, sym::VARS)
        {
            if let Value::Ref(_) = f.src {
                return self.vars_index_get(&f.src.clone(), idx);
            }
        }
        let p = self.ident_place_read_sym(f, sym::VARS, "vars")?;
        let base = self.read(f, &p)?;
        self.index_value(&base, idx)
    }

    pub(crate) fn vars_src_index_set(&mut self, f: &mut Frame, idx: Value, v: Value) -> RtResult<()> {
        if !f.has_local(sym::VARS)
            && !f.statics.contains_key(&sym::VARS)
            && !self.global_before_subtype_field(f, sym::VARS)
        {
            if let Value::Ref(_) = f.src {
                return self.vars_index_set(f, f.src.clone(), idx, v);
            }
        }
        let p = self.ident_place_read_sym(f, sym::VARS, "vars")?;
        let base = self.read(f, &p)?;
        match base {
            Value::List(l) => self.write(f, &Place::ListIdx(l, idx), v),
            other if self.is_vector(&other) => err("cannot write to indexed value in this type of list"),
            other => self.write(f, &Place::OverloadIdx(other, idx), v),
        }
    }

    /// Bare names in a proc bind to its declaring type, not fields introduced
    /// by a runtime subtype. Explicit src.field remains dynamically resolved.
    pub(super) fn global_before_subtype_field(&self, f: &Frame, name: Sym) -> bool {
        let Some((owner, _, _)) = f.proc else { return false };
        let root = self.tree.root().index();
        if owner == root || !self.global_decl_names.contains(&name) {
            return false;
        }
        let name_str = self.sym_str(name);
        let mut cur = Some(owner);
        while let Some(t) = cur.filter(|t| *t != root) {
            if self.ty(t).vars.contains_key(name_str)
                || (!self.hot_var_types.is_empty() && self.hot_var_decls.contains_key(&(t, name)))
            {
                return false;
            }
            cur = self.ty(t).parent_type_index();
        }
        true
    }

    pub(crate) fn saved_place(&self, place: &Place) -> bool {
        let (id, name) = match place {
            Place::Var(Value::Ref(id), name) => (*id, self.sym_str(*name).to_string()),
            Place::ListIdx(list, Value::Text(name)) => {
                let Some(id) = list.borrow().vars_of() else { return false };
                (id, name.flat().to_string())
            }
            _ => return false,
        };
        let Some(obj) = self.obj(id) else { return false };
        let root = self.tree.root().index();
        let sym = self.sym_opt(&name);
        let mut cur = Some(obj.ty);
        while let Some(ty) = cur.filter(|ty| *ty != root) {
            if let Some(decl) = self.ty(ty).vars.get(&name).and_then(|v| v.declaration.as_ref()) {
                let flags = &decl.var_type.flags;
                return !flags.is_tmp() && !flags.is_const() && !flags.is_static();
            }
            if let Some(s) = sym {
                if !self.hot_var_types.is_empty() && self.hot_var_types.contains(&ty) {
                    if let Some(entry) = self.hot_var_decls.get(&(ty, s)) {
                        return !entry.is_static;
                    }
                }
            }
            cur = self.ty(ty).parent_type_index();
        }
        false
    }

}
